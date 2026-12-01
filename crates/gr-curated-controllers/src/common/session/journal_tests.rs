use super::*;
use crate::host_output::{
    HostForceFeedbackCommand, HostHidPartialRejection, HostHidSubmission, HostOutputCommand,
    HostOutputDiagnostic, HostOutputKind, HostOutputReadError, SequenceGap, StreamCloseReason,
};
use gr_realization_api::{EvdevEvent, ForceFeedbackEffect};

fn assert_overflow_and_close<D: HidDriver>(
    session: &mut ControllerSession<D>,
    initial: crate::host_output::HostOutputCursor,
    resumed: crate::host_output::HostOutputCursor,
    accepted: u64,
) {
    let first = session.read_host_output(initial, 1).unwrap();
    assert_eq!(
        first.gap,
        Some(SequenceGap {
            first_missing: 1,
            first_available: first.oldest_available
        })
    );
    assert!(first.records.is_empty());
    assert_eq!(first.next_cursor.next_sequence, first.oldest_available);
    assert_eq!(first.counters.evicted_records, first.oldest_available - 1);
    assert_eq!(first.counters.unstored_positions, 0);
    assert_eq!(first.counters.accepted_commands, accepted);
    assert!(first.terminal.is_none());
    let replay_cursor = session.read_host_output(resumed, 1).unwrap().next_cursor;
    let before_close = session.read_host_output(replay_cursor, 1).unwrap();
    let last = first.next_sequence - 1;
    session.close();
    session.close();
    let after_close = session.read_host_output(replay_cursor, 1).unwrap();
    assert_eq!(after_close.next_cursor, before_close.next_cursor);
    assert_eq!(after_close.high_water, Some(last));
    assert_eq!(after_close.counters, before_close.counters);
    assert_eq!(session.host_output_cursor().unwrap(), initial);
    assert_eq!(
        after_close.terminal,
        Some(crate::host_output::StreamTerminal {
            reason: StreamCloseReason::OrderlyClose,
            high_water: Some(last),
            potentially_incomplete: false,
        })
    );
    assert!(matches!(
        session.drain(&mut |_| {}),
        Err(ProviderError::Closed)
    ));
}

fn assert_feedback_replies(frames: &[ProviderFrame]) {
    assert_eq!(
        frames,
        [
            ProviderFrame::ForceFeedbackUploadReply {
                request_id: 4,
                status: -22
            },
            ProviderFrame::ForceFeedbackUploadReply {
                request_id: 4,
                status: 0
            },
            ProviderFrame::ForceFeedbackEraseReply {
                request_id: 5,
                status: 0
            },
            ProviderFrame::ForceFeedbackEraseReply {
                request_id: 6,
                status: -22
            },
        ]
    );
}

fn assert_ff_playback<C>(
    records: &[crate::host_output::HostOutputEntry<C>],
    observations: [Vec<RawReverseEvent>; 2],
    effect: gr_realization_api::RumbleEffect,
) {
    for (record, observed) in records.iter().zip(observations) {
        let HostOutputKind::Accepted(HostOutputCommand::ForceFeedback(command)) = &record.kind
        else {
            panic!("expected accepted playback");
        };
        let event = observed.into_iter().find_map(|event| match event {
            RawReverseEvent::ForceFeedback(event) => Some(event),
            _ => None,
        });
        assert!(event.is_some());
        assert_eq!(command.playback_event(), event);
    }
    assert_eq!(
        HostForceFeedbackCommand::Upload { effect }.playback_event(),
        None
    );
    assert_eq!(
        HostForceFeedbackCommand::Erase { effect_id: 3 }.playback_event(),
        None
    );
}

fn ff_family<D: HidDriver>(driver: D) {
    let (mut session, record) = evdev_rig(driver);
    let initial = session.host_output_cursor().unwrap();
    let other = rumble(99);
    let ForceFeedbackEffect::Rumble(effect) = rumble(3) else {
        unreachable!()
    };
    evdev_poll(
        &mut session,
        &record,
        RawReverseEvent::ForceFeedbackUpload {
            request_id: 4,
            effect: other,
        },
    );
    let rejected = session.read_host_output(initial, 1).unwrap();
    assert!(matches!(
        rejected.records[0].kind,
        HostOutputKind::Diagnostic(HostOutputDiagnostic::ForceFeedbackRejected(_))
    ));
    assert_eq!(rejected.counters.accepted_commands, 0);
    evdev_poll(
        &mut session,
        &record,
        RawReverseEvent::ForceFeedbackUpload {
            request_id: 4,
            effect: ForceFeedbackEffect::Rumble(effect),
        },
    );
    session.drain(&mut |_| {}).unwrap();
    let upload = session.read_host_output(rejected.next_cursor, 1).unwrap();
    assert!(matches!(upload.records[0].kind,
        HostOutputKind::Accepted(HostOutputCommand::ForceFeedback(HostForceFeedbackCommand::Upload { effect: observed })) if observed == effect));
    assert_eq!(upload.counters.accepted_commands, 1);

    let playback = |value| {
        RawReverseEvent::Evdev(vec![EvdevEvent {
            event_type: 21,
            code: 3,
            value,
        }])
    };
    let played = evdev_poll(&mut session, &record, playback(2));
    let stopped = evdev_poll(&mut session, &record, playback(0));
    evdev_poll(
        &mut session,
        &record,
        RawReverseEvent::ForceFeedbackErase {
            request_id: 5,
            effect_id: 3,
        },
    );
    evdev_poll(&mut session, &record, playback(2)); // Already erased.
    evdev_poll(
        &mut session,
        &record,
        RawReverseEvent::ForceFeedbackErase {
            request_id: 6,
            effect_id: 3,
        },
    );
    let effects = session.read_host_output(upload.next_cursor, 5).unwrap();
    assert_ff_playback(&effects.records, [played, stopped], effect);
    let expected = [
        HostForceFeedbackCommand::Play {
            effect,
            repetitions: 2,
        },
        HostForceFeedbackCommand::Stop { effect },
        HostForceFeedbackCommand::Erase { effect_id: 3 },
    ];
    for (record, command) in effects.records.iter().zip(expected) {
        assert!(
            matches!(record.kind, HostOutputKind::Accepted(HostOutputCommand::ForceFeedback(actual)) if actual == command)
        );
    }
    assert!(matches!(
        effects.records[3].kind,
        HostOutputKind::Diagnostic(HostOutputDiagnostic::ForceFeedbackInvalidPlayback {
            effect_id: 3,
            value: 2
        })
    ));
    assert!(matches!(
        effects.records[4].kind,
        HostOutputKind::Diagnostic(HostOutputDiagnostic::ForceFeedbackRejected(_))
    ));
    assert_eq!(effects.counters.accepted_commands, 4);
    assert_feedback_replies(&record.lock().unwrap().sent);

    evdev_poll(
        &mut session,
        &record,
        RawReverseEvent::ForceFeedbackUpload {
            request_id: 9,
            effect: ForceFeedbackEffect::Rumble(effect),
        },
    );
    for _ in 0..256 {
        evdev_poll(&mut session, &record, playback(1));
    }
    assert_overflow_and_close(&mut session, initial, effects.next_cursor, 261);
    assert_eq!(record.lock().unwrap().destroys, 1);
}

#[test]
fn uinput_journals_acceptance_after_completion_for_every_fixed_family() {
    ff_family(DualSenseDefinition::default());
    ff_family(DualShock4Definition::default());
    ff_family(SwitchProDefinition::default());
    ff_family(Xbox360Definition);
    ff_family(crate::xbox_series::XboxSeriesDefinition::default());
}

fn hid_rig<D: HidDriver>(
    driver: D,
    target: RealizationTarget,
    numbered: [bool; 3],
) -> (ControllerSession<D>, Arc<Mutex<Record>>) {
    let identity = super::super::test_address(2);
    let record = Arc::new(Mutex::new(Record::default()));
    let session_id = RealizationSessionId(7);
    let transport =
        HidTransport::from_session(Box::new(Fake(record.clone())), session_id, numbered);
    let protocol = driver.hid_protocol_for_target(session_id, identity, target);
    let runtime = Runtime::new(protocol, transport, session_id.0, Limits::default()).unwrap();
    (
        ControllerSession::injected_hid(driver, runtime, identity, target),
        record,
    )
}
fn assert_hid_payload<C>(
    record: &crate::host_output::HostOutputEntry<C>,
    report_id: u8,
    payload: &[u8],
    wire: &[u8],
) {
    let HostOutputKind::Accepted(HostOutputCommand::Hid { report, .. }) = &record.kind
    else {
        panic!("expected accepted native report");
    };
    assert_eq!(
        report.decode_payload(|id, payload| Some((id, payload.to_vec()))),
        Some((Some(report_id), payload.to_vec()))
    );
    assert!(
        matches!(&record.kind, HostOutputKind::Accepted(HostOutputCommand::Hid { report, .. })
        if report.wire() == wire && report.submission == HostHidSubmission::SetReport)
    );
}

fn hid_family<D: HidDriver>(
    driver: D,
    target: RealizationTarget,
    numbered: [bool; 3],
    report_id: u8,
    payload: &[u8],
) where
    D::HostCommand: std::fmt::Debug + PartialEq,
{
    let (mut session, record) = hid_rig(driver, target, numbered);
    let initial = session.host_output_cursor().unwrap();
    let wire = [&[report_id], payload].concat();
    session.service_hid().unwrap();
    let set = |report_id, bytes| RawReverseEvent::HidSetReportRequest {
        request_id: 91,
        report_id,
        report_type: 1,
        bytes,
    };
    {
        let mut record = record.lock().unwrap();
        record.events.push_back(set(report_id, wire.clone()));
        record.fail.push_back(ProviderError::WouldBlock);
    }
    session.service_hid().unwrap();
    let first = session.read_host_output(initial, 1).unwrap();
    assert_eq!(first.counters.accepted_commands, 1);
    assert_hid_payload(&first.records[0], report_id, payload, &wire);
    session.service_hid().unwrap();
    assert!(
        session
            .read_host_output(first.next_cursor, 1)
            .unwrap()
            .records
            .is_empty()
    );

    {
        let mut record = record.lock().unwrap();
        record.events.push_back(set(report_id, vec![report_id]));
        record
            .events
            .push_back(RawReverseEvent::HidLifecycle(gr_hid::Lifecycle::Stop));
        record
            .events
            .push_back(RawReverseEvent::HidLifecycle(gr_hid::Lifecycle::Start {
                numbered_input: numbered[0],
                numbered_output: numbered[1],
                numbered_feature: numbered[2],
            }));
        record.events.push_back(set(report_id, wire.clone()));
    }
    for _ in 0..4 {
        session.service_hid().unwrap();
    }
    let second = session.read_host_output(first.next_cursor, 4).unwrap();
    assert_eq!(second.counters.accepted_commands, 2);
    assert!(matches!(
        second.records[0].kind,
        HostOutputKind::Diagnostic(HostOutputDiagnostic::HidRejected { .. })
    ));
    assert!(matches!(
        second.records[1].kind,
        HostOutputKind::Diagnostic(HostOutputDiagnostic::HidLifecycle(gr_hid::Lifecycle::Stop))
    ));
    assert!(matches!(
        second.records[2].kind,
        HostOutputKind::Diagnostic(HostOutputDiagnostic::HidLifecycle(
            gr_hid::Lifecycle::Start { .. }
        ))
    ));
    assert_eq!(first.records[0].kind, second.records[3].kind);
    assert_eq!(
        first.records[0].retained_revision_after,
        second.records[3].retained_revision_after
    );
    let replies: Vec<_> = record
        .lock()
        .unwrap()
        .attempts
        .iter()
        .filter_map(|frame| match frame {
            ProviderFrame::HidSetReportReply {
                request_id: 91,
                status,
            } => Some(*status),
            _ => None,
        })
        .collect();
    // A truncated Sony Bluetooth and Switch report has the right ID and bad length.
    assert_eq!(replies, [0, 0, -22, 0]);
    for _ in 0..256 {
        record
            .lock()
            .unwrap()
            .events
            .push_back(RawReverseEvent::HidOutput {
                report_id: Some(report_id),
                bytes: payload.to_vec(),
            });
        session.service_hid().unwrap();
    }
    assert!(session.dropped_observations() > 0);
    assert_overflow_and_close(&mut session, initial, second.next_cursor, 258);
    assert_eq!(record.lock().unwrap().destroys, 1);
}

// Source framing fixture: CRC-32/IEEE over the HIDP output prefix and padded
// packet, independent of either Sony family's validator.
fn sony_output(id: u8, prefix: &[u8]) -> [u8; 77] {
    let mut payload = [0; 77];
    payload[..prefix.len()].copy_from_slice(prefix);
    let mut crc = u32::MAX;
    for byte in [0xa2, id].into_iter().chain(payload[..73].iter().copied()) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 == 0 { 0 } else { 0xedb8_8320 };
        }
    }
    payload[73..].copy_from_slice(&(!crc).to_le_bytes());
    payload
}

#[test]
fn uhid_journals_preserve_wire_order_and_replies_on_usb_and_bluetooth() {
    let usb = RealizationTarget::LINUX_UHID_USB;
    let bt = RealizationTarget::LINUX_UHID_BLUETOOTH;
    hid_family(DualSenseDefinition::default(), usb, [true; 3], 2, &[0; 62]);
    hid_family(
        DualSenseDefinition::default(),
        bt,
        [true; 3],
        0x31,
        &sony_output(0x31, &[2, 1, 0, 45, 67]),
    );
    hid_family(DualShock4Definition::default(), usb, [true; 3], 5, &[0; 31]);
    hid_family(
        DualShock4Definition::bluetooth(),
        bt,
        [true; 3],
        0x11,
        &sony_output(0x11, &[0xc0, 0, 7, 0, 0, 1, 2]),
    );
    hid_family(
        SwitchProDefinition::default(),
        usb,
        [true, true, false],
        0x10,
        &[6; 63],
    );
    hid_family(
        SwitchProDefinition::default(),
        bt,
        [true, true, false],
        0x10,
        &[7; 48],
    );
    hid_family(
        crate::xbox_series::XboxSeriesDefinition::default(),
        bt,
        [true, true, false],
        3,
        &[15, 11, 22, 33, 44, 55, 66, 77],
    );
}

#[test]
fn switch_mixed_spi_ack_journals_rumble_then_rejected_subcommand() {
    let (mut controller, io) = snapshot_session(
        SwitchProDefinition::default(),
        RealizationTarget::LINUX_UHID_USB,
        [true, true, false],
    );
    controller.service_hid().unwrap();
    let cursor = controller
        .read_host_output(controller.host_output_cursor().unwrap(), 1)
        .unwrap()
        .next_cursor;
    let wire = vec![1, 7, 1, 2, 3, 4, 5, 6, 7, 8, 0x11, 0, 0, 0, 0, 1, 0x42];
    io.lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidSetReportRequest {
            request_id: 12,
            report_id: 1,
            report_type: 1,
            bytes: wire.clone(),
        });
    controller.service_hid().unwrap();
    let read = controller.read_host_output(cursor, 2).unwrap();
    assert_eq!(read.counters.accepted_commands, 1);
    assert_eq!(read.records.len(), 2);
    assert_eq!(
        read.records[1].position.sequence,
        read.records[0].position.sequence + 1
    );
    assert!(matches!(&read.records[0].kind,
        HostOutputKind::Accepted(HostOutputCommand::Hid { command: crate::switch_pro::SwitchProHostCommand::Rumble(rumble), report })
        if report.wire() == wire && rumble.left == [1,2,3,4] && rumble.right == [5,6,7,8]));
    assert!(
        matches!(&read.records[1].kind, HostOutputKind::Diagnostic(HostOutputDiagnostic::HidPartRejected { report, rejection: HostHidPartialRejection::SwitchSubcommand { subcommand: 0x11, error: gr_hid::ReplyError::Unsupported } }) if report.wire() == wire)
    );
    let sent = &io.lock().unwrap().sent;
    assert!(sent.contains(&ProviderFrame::HidSetReportReply {
        request_id: 12,
        status: 0
    }));
    assert!(sent.iter().any(
        |frame| matches!(frame, ProviderFrame::HidInput { report_id: Some(0x21), bytes }
        if bytes[12..14] == [0x80, 0x11])
    ));
}

#[test]
fn worker_and_legacy_usb_refuse_replay_and_xbox360_uhid_only_has_diagnostics() {
    let worker = crate::create_dualsense_usb_worker(Box::new(FakeWorker(Arc::default())));
    assert_eq!(
        worker.host_output_cursor(),
        Err(HostOutputReadError::Unsupported(
            RealizationTarget::LINUX_USBIP_USB_AUDIO
        ))
    );
    let (legacy, _) = snapshot_session(
        Xbox360Definition,
        RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
        [false; 3],
    );
    assert_eq!(
        legacy.host_output_cursor(),
        Err(HostOutputReadError::Unsupported(
            RealizationTarget::LINUX_DUMMY_HCD_USB_HID
        ))
    );
    let (mut hid, io) = snapshot_session(
        Xbox360Definition,
        RealizationTarget::LINUX_UHID_USB,
        [false; 3],
    );
    let initial = hid.host_output_cursor().unwrap();
    io.lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidSetReportRequest {
            request_id: 42,
            report_id: 0,
            report_type: 1,
            bytes: vec![1],
        });
    hid.service_hid().unwrap();
    hid.service_hid().unwrap();
    let read = hid.read_host_output(initial, 2).unwrap();
    assert_eq!(read.counters.accepted_commands, 0);
    assert!(matches!(
        read.records[1].kind,
        HostOutputKind::Diagnostic(HostOutputDiagnostic::HidRejected {
            error: gr_hid::ReplyError::Unsupported,
            ..
        })
    ));
    let (recreated, _) = snapshot_session(
        Xbox360Definition,
        RealizationTarget::LINUX_UHID_USB,
        [false; 3],
    );
    assert!(matches!(
        recreated.read_host_output(initial, 1),
        Err(HostOutputReadError::EpochMismatch { .. })
    ));
    assert!(matches!(
        hid.read_host_output(initial, 17),
        Err(HostOutputReadError::InvalidBatch { maximum: 16, .. })
    ));
}

#[test]
fn uinput_completion_retry_never_publishes_an_unacknowledged_command() {
    let (mut session, io) = evdev_rig(DualSenseDefinition::default());
    let cursor = session.host_output_cursor().unwrap();
    io.lock().unwrap().fail.push_back(ProviderError::WouldBlock);
    evdev_poll(
        &mut session,
        &io,
        RawReverseEvent::ForceFeedbackUpload {
            request_id: 4,
            effect: rumble(3),
        },
    );
    assert!(
        session
            .read_host_output(cursor, 1)
            .unwrap()
            .records
            .is_empty()
    );
    session.drain(&mut |_| {}).unwrap();
    session.drain(&mut |_| {}).unwrap();
    let read = session.read_host_output(cursor, 2).unwrap();
    assert_eq!(read.counters.accepted_commands, 1);
    assert_eq!(read.records.len(), 1);
    assert_eq!(
        io.lock().unwrap().attempts,
        vec![
            ProviderFrame::ForceFeedbackUploadReply {
                request_id: 4,
                status: 0
            };
            2
        ]
    );
}

#[test]
fn terminal_failure_preserves_proven_acceptance_and_marks_uncertain_tail() {
    let (mut native, io) = evdev_rig(crate::xbox_series::XboxSeriesDefinition::default());
    let start = native.host_output_cursor().unwrap();
    {
        let mut io = io.lock().unwrap();
        io.fail.push_back(ProviderError::WouldBlock);
        io.events.push_back(RawReverseEvent::ForceFeedbackUpload {
            request_id: 4,
            effect: rumble(3),
        });
    }
    assert!(
        native
            .drain(&mut |_| panic!("failed reply cannot publish"))
            .is_err()
    );
    native.close();
    let failed = native.read_host_output(start, 1).unwrap();
    assert_eq!(failed.counters.accepted_commands, 0);
    assert_eq!(
        failed.terminal.unwrap().reason,
        StreamCloseReason::ProviderFailure
    );
    assert!(failed.terminal.unwrap().potentially_incomplete);
    assert_eq!(io.lock().unwrap().destroys, 1);

    let (mut hid, io) = hid_rig(
        DualSenseDefinition::default(),
        RealizationTarget::LINUX_UHID_USB,
        [true; 3],
    );
    let start = hid.host_output_cursor().unwrap();
    hid.service_hid().unwrap();
    {
        let mut io = io.lock().unwrap();
        io.fail.push_back(ProviderError::Write {
            reason: "synthetic uncertain send".into(),
        });
        io.events.push_back(RawReverseEvent::HidSetReportRequest {
            request_id: 4,
            report_id: 2,
            report_type: 1,
            bytes: [&[2][..], &[0; 47]].concat(),
        });
    }
    assert!(hid.service_hid().is_err());
    hid.close();
    let failed = hid.read_host_output(start, 1).unwrap();
    assert_eq!(failed.counters.accepted_commands, 1);
    assert_eq!(
        failed.terminal.unwrap().reason,
        StreamCloseReason::UncertainDelivery
    );
    assert!(failed.terminal.unwrap().potentially_incomplete);
    assert_eq!(io.lock().unwrap().destroys, 1);
}

#[test]
fn dualsense_journal_trigger_updates_match_usb_observations() {
    use crate::dualsense::{DualSenseHidOutput, decode_dualsense_hid_output};

    let (mut session, io) = hid_rig(
        DualSenseDefinition::default(),
        RealizationTarget::LINUX_UHID_USB,
        [true; 3],
    );
    session.drain(&mut |_| {}).unwrap();
    let start = session.host_output_cursor().unwrap();
    let mut cursor = session.read_host_output(start, 32).unwrap().next_cursor;
    let modes = [
        [0x05, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        [0x25, 3, 0, 7, 0, 0, 0, 0, 0, 0, 0],
        [0x21, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        [0x26, 1, 0, 0, 0, 0, 0, 0, 0, 255, 0],
        [0xfe, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1],
    ];
    for (index, right) in modes.into_iter().enumerate() {
        let left = modes[(index + 1) % modes.len()];
        for flags in [0, 4, 8, 12] {
            for (motor_flag, flag2, motors) in [
                (1, 0, [0, 0]),
                (1, 0, [255, 255]),
                (1, 0, [255, 0]),
                (0, 4, [0, 255]),
                (0, 0, [255, 255]),
            ] {
                let mut payload = vec![0; 62];
                payload[0] = flags | motor_flag;
                payload[2..4].copy_from_slice(&motors);
                payload[10..21].copy_from_slice(&right);
                payload[21..32].copy_from_slice(&left);
                payload[38] = flag2;
                io.lock()
                    .unwrap()
                    .events
                    .push_back(RawReverseEvent::HidOutput {
                        report_id: Some(2),
                        bytes: payload,
                    });
                let mut output = None;
                session
                    .drain(&mut |event| {
                        if let RawReverseEvent::HidOutput { report_id, bytes } = event {
                            output = Some(decode_dualsense_hid_output(report_id, bytes));
                        }
                    })
                    .unwrap();
                let output = output.expect("USB output observation");
                let read = session.read_host_output(cursor, 1).unwrap();
                let HostOutputKind::Accepted(HostOutputCommand::Hid { command, .. }) =
                    &read.records[0].kind
                else {
                    panic!("expected accepted DualSense output");
                };
                assert_eq!(Some(command.trigger_effects()), output.trigger_effects());
                let DualSenseHidOutput::UsbOutput {
                    right_motor,
                    left_motor,
                    ..
                } = output
                else {
                    panic!("expected decoded DualSense output");
                };
                assert_eq!(
                    (command.right_motor, command.left_motor),
                    (right_motor, left_motor)
                );
                cursor = read.next_cursor;
            }
        }
    }
}

#[test]
fn switch_journal_motor_words_match_output_observations() {
    use crate::switch_pro::{SwitchProHostCommand, SwitchProOutputEvent};

    let (mut session, io) = hid_rig(
        SwitchProDefinition::default(),
        RealizationTarget::LINUX_UHID_USB,
        [true, true, false],
    );
    session.drain(&mut |_| {}).unwrap();
    let start = session.host_output_cursor().unwrap();
    let mut cursor = session.read_host_output(start, 32).unwrap().next_cursor;
    let stop = [0, 1, 0x40, 0x40];
    let maximum = [0, 255, 0xc0, 0x7f];
    for (left, right) in [
        (stop, stop),
        (maximum, maximum),
        (maximum, stop),
        (stop, maximum),
        ([0; 4], [0; 4]),
    ] {
        let mut payload = vec![0; 63];
        payload[0] = 7;
        payload[1..5].copy_from_slice(&left);
        payload[5..9].copy_from_slice(&right);
        io.lock()
            .unwrap()
            .events
            .push_back(RawReverseEvent::HidOutput {
                report_id: Some(0x10),
                bytes: payload,
            });
        let mut output = None;
        session
            .drain(&mut |event| {
                if matches!(&event, RawReverseEvent::HidOutput { .. }) {
                    output = SwitchProOutputEvent::from(event).rumble();
                }
            })
            .unwrap();
        let read = session.read_host_output(cursor, 1).unwrap();
        let HostOutputKind::Accepted(HostOutputCommand::Hid { command, .. }) =
            &read.records[0].kind
        else {
            panic!("expected accepted Switch Pro output");
        };
        assert!(output.is_some());
        assert_eq!(command.rumble(), output);
        assert_eq!(
            command.rumble().map(|rumble| rumble.decode()),
            output.map(|rumble| rumble.decode())
        );
        cursor = read.next_cursor;
    }
    io.lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidOutput {
            report_id: Some(0x80),
            bytes: vec![1],
        });
    session.drain(&mut |_| {}).unwrap();
    let read = session.read_host_output(cursor, 1).unwrap();
    let HostOutputKind::Accepted(HostOutputCommand::Hid { command, .. }) = &read.records[0].kind
    else {
        panic!("expected accepted Switch Pro handshake");
    };
    assert!(matches!(command, SwitchProHostCommand::UsbHandshake { .. }));
    assert_eq!(command.rumble(), None);
}

#[test]
fn series_journal_already_carries_native_four_motor_decode() {
    use crate::xbox_series::{XboxSeriesBluetoothRumble, XboxSeriesDefinition};

    let (mut session, io) = hid_rig(
        XboxSeriesDefinition::default(),
        RealizationTarget::LINUX_UHID_BLUETOOTH,
        [true, true, false],
    );
    session.drain(&mut |_| {}).unwrap();
    let start = session.host_output_cursor().unwrap();
    let mut cursor = session.read_host_output(start, 16).unwrap().next_cursor;
    for (mask, motors) in [
        (15, [0; 4]),
        (15, [100; 4]),
        (8, [100, 0, 0, 0]),
        (4, [0, 100, 0, 0]),
        (2, [0, 0, 100, 0]),
        (1, [0, 0, 0, 100]),
        (0, [100; 4]),
    ] {
        let [left, right, strong, weak] = motors;
        io.lock()
            .unwrap()
            .events
            .push_back(RawReverseEvent::HidOutput {
                report_id: Some(3),
                bytes: vec![mask, left, right, strong, weak, 255, 3, 2],
            });
        let mut output = None;
        session
            .drain(&mut |event| {
                if let RawReverseEvent::HidOutput { report_id, bytes } = event {
                    output = XboxSeriesBluetoothRumble::decode(report_id, &bytes);
                }
            })
            .unwrap();
        let read = session.read_host_output(cursor, 1).unwrap();
        let HostOutputKind::Accepted(HostOutputCommand::Hid { command, report }) =
            &read.records[0].kind
        else {
            panic!("expected accepted Xbox Series output");
        };
        assert_eq!(Some(*command), output);
        assert_eq!(
            report.decode_payload(XboxSeriesBluetoothRumble::decode),
            output
        );
        cursor = read.next_cursor;
    }
}

#[test]
fn ds4_journal_preserves_both_validity_bytes_and_motor_order() {
    use crate::dualshock4::{DualShock4HidOutput, DualShock4OutputEvent};

    let (mut session, io) = hid_rig(
        DualShock4Definition::default(),
        RealizationTarget::LINUX_UHID_USB,
        [true; 3],
    );
    session.drain(&mut |_| {}).unwrap();
    let start = session.host_output_cursor().unwrap();
    let mut cursor = session.read_host_output(start, 32).unwrap().next_cursor;
    for (flags, strong, weak) in [
        (1, 0, 0),
        (1, 255, 255),
        (1, 255, 0),
        (1, 0, 255),
        (2, 255, 255),
    ] {
        let mut payload = vec![0; 31];
        payload[0] = flags;
        payload[1] = 0x12;
        payload[3] = weak;
        payload[4] = strong;
        io.lock()
            .unwrap()
            .events
            .push_back(RawReverseEvent::HidOutput {
                report_id: Some(5),
                bytes: payload,
            });
        let mut output = None;
        session
            .drain(&mut |event| {
                if let DualShock4OutputEvent::HidOutput(DualShock4HidOutput::UsbOutput {
                    raw,
                    right_motor,
                    left_motor,
                    ..
                }) = DualShock4OutputEvent::from(event)
                {
                    output = Some((raw, right_motor, left_motor));
                }
            })
            .unwrap();
        let (raw, right_motor, left_motor) = output.expect("USB output observation");
        let read = session.read_host_output(cursor, 1).unwrap();
        let HostOutputKind::Accepted(HostOutputCommand::Hid { command, report }) =
            &read.records[0].kind
        else {
            panic!("expected accepted DualShock 4 output");
        };
        assert_eq!(command.valid_flags, raw[0]);
        assert_eq!(
            command.motors,
            (flags & 1 != 0).then_some([left_motor, right_motor])
        );
        assert_eq!(
            report.decode_payload(|id, payload| Some((id, payload.to_vec()))),
            Some((Some(5), raw))
        );
        cursor = read.next_cursor;
    }
}
