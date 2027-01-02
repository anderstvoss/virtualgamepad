use super::*;
use crate::retained::{RetainedProtocol, RumblePlayback};
use crate::{
    dualsense::DualSenseDefinition, dualshock4::DualShock4Definition,
    switch_pro::SwitchProDefinition, xbox360::Xbox360Definition,
};
use gr_realization_api::{
    EventReadiness, NativeProviderSession, ProviderDiagnostics, ProviderReverseEvent,
    ProviderReverseEventSink, ProviderState, RealizationSessionId, RealizationTarget,
};
use std::sync::{Arc, Mutex};
#[derive(Default)]
struct Record {
    events: VecDeque<RawReverseEvent>,
    attempts: Vec<ProviderFrame>,
    frames: Vec<ProviderFrame>,
    blocked: bool,
    closes: usize,
}
struct Fake(Arc<Mutex<Record>>);
impl NativeProviderSession for Fake {
    fn send(&mut self, frame: ProviderFrame) -> Result<(), ProviderError> {
        let mut r = self.0.lock().unwrap();
        r.attempts.push(frame.clone());
        if std::mem::take(&mut r.blocked) {
            return Err(ProviderError::WouldBlock);
        }
        r.frames.push(frame);
        Ok(())
    }
    fn drain_reverse_events(
        &mut self,
        out: &mut dyn ProviderReverseEventSink,
    ) -> Result<(), ProviderError> {
        if let Some(event) = self.0.lock().unwrap().events.pop_front() {
            out.push(ProviderReverseEvent {
                session: RealizationSessionId(7),
                sequence: 1,
                event,
            });
            Ok(())
        } else {
            Err(ProviderError::WouldBlock)
        }
    }
    fn readiness(&self) -> EventReadiness {
        EventReadiness::AlwaysPoll
    }
    fn diagnostics(&self) -> ProviderDiagnostics {
        ProviderDiagnostics {
            state: ProviderState::Open,
            frames_sent: 0,
            reverse_events_drained: 0,
            write_failures: 0,
            lifecycle_events: 0,
            dropped_writes: 0,
            last_dropped_write: None,
            last_error: None,
        }
    }
    fn close(&mut self) -> Result<(), ProviderError> {
        self.0.lock().unwrap().closes += 1;
        Ok(())
    }
}
fn hid<D: HidDriver>(driver: D, numbered: [bool; 3]) -> (ControllerSession<D>, Arc<Mutex<Record>>) {
    hid_for_target(driver, numbered, RealizationTarget::LINUX_UHID_USB)
}

fn hid_for_target<D: HidDriver>(
    driver: D,
    numbered: [bool; 3],
    target: RealizationTarget,
) -> (ControllerSession<D>, Arc<Mutex<Record>>) {
    let record = Arc::new(Mutex::new(Record::default()));
    let transport = HidTransport::from_session(
        Box::new(Fake(record.clone())),
        RealizationSessionId(7),
        numbered,
    );
    let identity = super::super::test_address(2);
    let runtime = Runtime::new(
        driver.hid_protocol_for_target(RealizationSessionId(7), identity, target),
        transport,
        7,
        Limits::default(),
    )
    .unwrap();
    (
        ControllerSession::injected_hid(driver, runtime, identity, target),
        record,
    )
}
fn output<D: HidDriver>(
    session: &mut ControllerSession<D>,
    record: &Arc<Mutex<Record>>,
    id: Option<u8>,
    bytes: Vec<u8>,
) {
    record
        .lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidOutput {
            report_id: id,
            bytes,
        });
    session.service_hid().unwrap();
}
#[test]
fn dualsense_current_rule_unflagged_zero_preserves_motors_until_flagged_stop() {
    use crate::dualsense::{DualSenseHidOutput, decode_dualsense_hid_output};
    use crate::host_output::{HostHidSubmission, HostOutputCommand, HostOutputKind};

    for (target, header) in [
        (RealizationTarget::LINUX_UHID_USB, &[2][..]),
        (RealizationTarget::LINUX_UHID_BLUETOOTH, &[0x31, 0x02]),
        (RealizationTarget::LINUX_UHID_BLUETOOTH, &[0x31, 0, 0x10]),
    ] {
        let (mut session, record) =
            hid_for_target(DualSenseDefinition::default(), [true; 3], target);
        session
            .drain(&mut |_| panic!("unexpected startup output"))
            .unwrap();
        let start = session.host_output_cursor().unwrap();
        let mut cursor = session.read_host_output(start, 32).unwrap().next_cursor;
        let mut previous_revision = None;
        for (flags, motors, expected_update, expected_retained) in [
            (1, [13, 37], Some([37, 13]), [37, 13]),
            (0, [0, 0], None, [37, 13]),
            (1, [0, 0], Some([0, 0]), [0, 0]),
        ] {
            let mut common = [0; 47];
            common[0] = flags;
            common[2..4].copy_from_slice(&motors);
            let mut wire = [header, &common].concat();
            if target == RealizationTarget::LINUX_UHID_BLUETOOTH {
                wire.resize(78, 0);
                let checksum = crate::sony_crc::checksum(0xa2, &[&wire[..74]]);
                wire[74..].copy_from_slice(&checksum);
            }
            record
                .lock()
                .unwrap()
                .events
                .push_back(RawReverseEvent::HidOutput {
                    report_id: Some(wire[0]),
                    bytes: wire[1..].to_vec(),
                });
            let mut callbacks = Vec::new();
            session
                .drain(&mut |event| {
                    let RawReverseEvent::HidOutput { report_id, bytes } = event else {
                        panic!("unexpected reverse event");
                    };
                    let DualSenseHidOutput::UsbOutput {
                        left_motor,
                        right_motor,
                        ..
                    } = decode_dualsense_hid_output(report_id, bytes)
                    else {
                        panic!("expected normalized output");
                    };
                    callbacks.push((left_motor, right_motor));
                })
                .unwrap();
            let expected = (expected_update.map(|m| m[0]), expected_update.map(|m| m[1]));
            assert_eq!(callbacks, [expected]);
            let retained = session.retained_outputs().unwrap();
            assert_eq!(retained.motors, Some(expected_retained));
            let read = session.read_host_output(cursor, 2).unwrap();
            let [entry] = read.records.as_slice() else {
                panic!("expected exactly one journal entry");
            };
            let HostOutputKind::Accepted(HostOutputCommand::Hid {
                report, command, ..
            }) = &entry.kind
            else {
                panic!("expected accepted output");
            };
            assert_eq!(report.submission, HostHidSubmission::Output);
            assert_eq!(report.wire(), wire);
            assert_eq!((command.left_motor, command.right_motor), expected);
            assert_eq!(entry.retained_revision_after, Some(retained.revision));
            if flags == 0 {
                assert_eq!(previous_revision, Some(retained.revision));
            }
            previous_revision = Some(retained.revision);
            cursor = read.next_cursor;
            session
                .drain(&mut |_| panic!("idle poll replayed output"))
                .unwrap();
            assert!(
                session
                    .read_host_output(cursor, 1)
                    .unwrap()
                    .records
                    .is_empty()
            );
            assert_eq!(session.retained_outputs().unwrap(), retained);
        }
        session.close();
        session.close();
        assert_eq!(record.lock().unwrap().closes, 1);
        assert_eq!(session.retained_outputs().unwrap().motors, Some([0, 0]));
        let terminal = session.read_host_output(cursor, 1).unwrap();
        assert!(terminal.terminal.is_some());
        assert_eq!(terminal.counters.accepted_commands, 3);
    }
}

fn burst<D: HidDriver>(
    driver: D,
    numbered: [bool; 3],
    id: u8,
    bytes: impl Fn(u8) -> Vec<u8>,
    check: impl Fn(&<D::Hid as RetainedProtocol>::Outputs),
) where
    D::Hid: RetainedProtocol,
    <D::Hid as RetainedProtocol>::Outputs: PartialEq + std::fmt::Debug,
{
    let (mut session, record) = hid(driver, numbered);
    for value in 0..41 {
        output(&mut session, &record, Some(id), bytes(value));
    }
    assert!(session.dropped_observations() > 0);
    let before = session.retained_outputs().unwrap();
    check(&before);
    session.drain(&mut |_| {}).unwrap();
    assert_eq!(session.retained_outputs().unwrap(), before);
    session.close();
    session.close();
    assert_eq!(session.retained_outputs().unwrap(), before);
    assert_eq!(record.lock().unwrap().closes, 1);
}
#[test]
fn hid_latest_values_survive_bursts_eviction_polling_and_close() {
    burst(
        DualSenseDefinition::default(),
        [true; 3],
        2,
        |v| {
            let mut b = vec![0; 47];
            b[1] = 4;
            b[44] = v;
            b
        },
        |s| {
            assert_eq!(s.lightbar_rgb, Some([40, 0, 0]));
            assert_eq!(s.revision, 41);
        },
    );
    burst(
        DualShock4Definition::default(),
        [true; 3],
        5,
        |v| {
            let mut b = vec![0; 31];
            b[0] = 2;
            b[5] = v;
            b
        },
        |s| {
            assert_eq!(s.lightbar_rgb, Some([40, 0, 0]));
            assert_eq!(s.revision, 41);
        },
    );
    burst(
        SwitchProDefinition::default(),
        [true, true, false],
        0x10,
        |v| {
            let mut b = vec![0; 9];
            b[1] = v;
            b
        },
        |s| {
            assert_eq!(s.motor_words, Some([[40, 0, 0, 0], [0; 4]]));
            assert_eq!(s.revision, 41);
        },
    );
}
#[test]
fn evicted_partial_update_is_still_retained_and_sessions_are_independent() {
    let (mut one, record) = hid(DualSenseDefinition::default(), [true; 3]);
    let (two, _) = hid(DualSenseDefinition::default(), [true; 3]);
    let mut trigger = vec![0; 47];
    trigger[0] = 4;
    trigger[10..21].fill(7);
    output(&mut one, &record, Some(2), trigger);
    for v in 0..40 {
        let mut b = vec![0; 47];
        b[1] = 4;
        b[44] = v;
        output(&mut one, &record, Some(2), b);
    }
    assert_eq!(one.retained_outputs().unwrap().right_trigger, Some([7; 11]));
    assert_eq!(two.retained_outputs().unwrap().revision, 0);
    assert_eq!(one.retained_outputs().unwrap().revision, 41);
}
#[test]
fn reply_retry_uses_exact_bytes_without_advancing_revision_twice() {
    let (mut session, record) = hid(DualSenseDefinition::default(), [true; 3]);
    let mut b = vec![0; 48];
    b[0] = 2;
    b[2] = 4;
    b[45] = 9;
    record
        .lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidSetReportRequest {
            request_id: 11,
            report_id: 2,
            report_type: 1,
            bytes: b,
        });
    record.lock().unwrap().blocked = true;
    session.service_hid().unwrap();
    assert_eq!(session.retained_outputs().unwrap().revision, 1);
    session.service_hid().unwrap();
    assert_eq!(session.retained_outputs().unwrap().revision, 1);
    let r = record.lock().unwrap();
    let replies: Vec<_> = r
        .attempts
        .iter()
        .filter(|f| matches!(f, ProviderFrame::HidSetReportReply { .. }))
        .collect();
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[0], replies[1]);
    assert!(matches!(
        replies[0],
        ProviderFrame::HidSetReportReply {
            request_id: 11,
            status: 0
        }
    ));
}
fn native<D: HidDriver>(driver: D) -> (ControllerSession<D>, Arc<Mutex<Record>>) {
    native_target(driver, RealizationTarget::LINUX_UINPUT)
}
fn native_target<D: HidDriver>(
    driver: D,
    target: RealizationTarget,
) -> (ControllerSession<D>, Arc<Mutex<Record>>) {
    let record = Arc::new(Mutex::new(Record::default()));
    let prepared = gr_controller_contract::prepare_realization(&driver, target).unwrap();
    let runtime = ControllerRuntime::new(
        driver,
        ProviderSessionSink {
            session: Box::new(Fake(record.clone())),
            closed: false,
            close_error: None,
            fatal_write: false,
        },
        prepared,
    )
    .unwrap();
    let journal = ControllerSession::<D>::native_journal(RealizationTarget::LINUX_UINPUT).unwrap();
    (ControllerSession::native(runtime, journal), record)
}
fn native_retention<D: HidDriver>(
    driver: D,
    check: impl Fn(&<D::Hid as RetainedProtocol>::Outputs, u64, Option<RumblePlayback>),
) where
    D::Hid: RetainedProtocol,
    <D::Hid as RetainedProtocol>::Outputs: PartialEq + std::fmt::Debug,
{
    use gr_realization_api::{EvdevEvent, ForceFeedbackEffect, RumbleEffect};
    let (mut session, record) = native(driver);
    let effect = RumbleEffect {
        id: 1,
        strong: 500,
        weak: 100,
        length_ms: 50,
        delay_ms: 0,
        trigger_button: 0,
        trigger_interval_ms: 0,
    };
    record
        .lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::ForceFeedbackUpload {
            request_id: 1,
            effect: ForceFeedbackEffect::Rumble(effect),
        });
    record.lock().unwrap().blocked = true;
    session.drain(&mut |_| {}).unwrap();
    check(&session.retained_outputs().unwrap(), 0, None);
    session.drain(&mut |_| {}).unwrap();
    for repetitions in 1..42 {
        record
            .lock()
            .unwrap()
            .events
            .push_back(RawReverseEvent::Evdev(vec![EvdevEvent {
                event_type: 21,
                code: 1,
                value: repetitions,
            }]));
        session.drain(&mut |_| {}).unwrap();
    }
    let expected = Some(RumblePlayback {
        strong: 500,
        weak: 100,
        repetitions: 41,
    });
    check(&session.retained_outputs().unwrap(), 41, expected);
    record
        .lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::Evdev(vec![EvdevEvent {
            event_type: 21,
            code: 1,
            value: 41,
        }]));
    session.drain(&mut |_| {}).unwrap();
    check(&session.retained_outputs().unwrap(), 41, expected);
    record
        .lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::Evdev(vec![EvdevEvent {
            event_type: 21,
            code: 1,
            value: 0,
        }]));
    session.drain(&mut |_| {}).unwrap();
    check(
        &session.retained_outputs().unwrap(),
        42,
        Some(RumblePlayback {
            strong: 0,
            weak: 0,
            repetitions: 0,
        }),
    );
    let before = session.retained_outputs().unwrap();
    session.close();
    session.close();
    assert_eq!(session.retained_outputs().unwrap(), before);
    assert_eq!(record.lock().unwrap().closes, 1);
}
#[test]
fn native_rumble_is_retained_for_each_family_without_counting_upload_or_retries() {
    macro_rules! check {
        ($driver:expr) => {
            native_retention($driver, |s, r, v| {
                assert_eq!(s.revision, r);
                assert_eq!(s.evdev_rumble, v);
            })
        };
    }
    check!(DualSenseDefinition::default());
    check!(DualShock4Definition::default());
    check!(SwitchProDefinition::default());
    check!(Xbox360Definition);
}
struct Bridge<S> {
    state: std::marker::PhantomData<S>,
    outputs: Option<crate::usb_personality::outputs::WorkerOutputs>,
}
impl<S> Bridge<S> {
    fn advance(&mut self, color: u8) {
        if let Some(crate::usb_personality::outputs::WorkerOutputs::DualSense(snapshot)) =
            &mut self.outputs
        {
            snapshot.lightbar_rgb = Some([color, 0, 0]);
            snapshot.revision += 1;
        }
    }
}
impl<S: Send> WorkerBridge<S> for Bridge<S> {
    fn update(&mut self, _: &S) -> Result<(), ProviderError> {
        Ok(())
    }
    fn output(&mut self) -> Result<Option<RawReverseEvent>, ProviderError> {
        Ok(None)
    }
    fn diagnostics(&mut self) -> ProviderDiagnostics {
        Fake(Arc::default()).diagnostics()
    }
    fn dropped_output_events(&self) -> u64 {
        128
    }
    fn refresh_outputs(&mut self) -> Result<(), ProviderError> {
        self.advance(1);
        Ok(())
    }
    fn retained_outputs(&self) -> Option<crate::usb_personality::outputs::WorkerOutputs> {
        self.outputs.clone()
    }
    fn close(&mut self) -> Result<(), ProviderError> {
        self.advance(2);
        Ok(())
    }
}
#[test]
fn worker_retained_views_are_explicitly_unavailable_before_and_after_close() {
    macro_rules! check {
        ($create:ident) => {{
            let mut c = crate::$create(Box::new(Bridge {
                state: std::marker::PhantomData,
                outputs: None,
            }));
            assert!(matches!(
                c.host_outputs(),
                Err(ControlError::UnavailableInRealization {
                    selected_target: RealizationTarget::LINUX_USBIP_USB_AUDIO,
                    ..
                })
            ));
            c.close();
            assert!(matches!(
                c.host_outputs(),
                Err(ControlError::UnavailableInRealization { .. })
            ));
        }};
    }
    check!(create_dualsense_usb_worker);
    check!(create_dualshock4_usb_worker);
    check!(create_xbox360_usb_worker);
}

#[test]
fn worker_getter_reads_typed_snapshots_after_service_and_orderly_close() {
    use crate::usb_personality::outputs::WorkerOutputs;
    let mut controller = crate::create_dualsense_usb_worker(Box::new(Bridge {
        state: std::marker::PhantomData,
        outputs: Some(WorkerOutputs::DualSense(
            crate::retained::DualSenseOutputState::default(),
        )),
    }));
    assert_eq!(controller.host_outputs().unwrap().revision, 0);
    controller
        .service(&mut |_| panic!("snapshot is not an observation"))
        .unwrap();
    let active = controller.host_outputs().unwrap();
    assert_eq!(active.revision, 1);
    assert_eq!(active.lightbar_rgb, Some([1, 0, 0]));
    controller.close();
    controller.close();
    let final_snapshot = controller.host_outputs().unwrap();
    assert_eq!(final_snapshot.revision, 2);
    assert_eq!(final_snapshot.lightbar_rgb, Some([2, 0, 0]));
}

#[test]
fn incomplete_dummy_hcd_protocol_ownership_cannot_claim_retained_snapshots() {
    fn check<D: HidDriver>(driver: D)
    where
        D::Hid: RetainedProtocol,
    {
        let (mut session, record) =
            native_target(driver, RealizationTarget::LINUX_DUMMY_HCD_USB_HID);
        assert!(matches!(
            session.retained_outputs(),
            Err(ControlError::UnavailableInRealization { .. })
        ));
        session.close();
        session.close();
        assert_eq!(record.lock().unwrap().closes, 1);
    }
    check(DualSenseDefinition::default());
    check(DualShock4Definition::default());
    check(SwitchProDefinition::default());
    check(Xbox360Definition);
}
