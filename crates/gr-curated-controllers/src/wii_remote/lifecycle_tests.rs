use super::*;
use gr_realization_api::*;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};
#[derive(Default)]
struct Record {
    opened: Vec<ProviderOpenRequest>,
    sent: Vec<ProviderFrame>,
    events: std::collections::VecDeque<RawReverseEvent>,
    closed: usize,
    drain_error: Option<ProviderError>,
    #[cfg(unix)]
    wake: Option<(
        Arc<std::os::unix::net::UnixStream>,
        std::os::unix::net::UnixStream,
    )>,
}
#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Record>>);
impl NativeProviderFactory for Fake {
    fn capabilities(&self) -> ProviderCapabilities {
        gr_provider_linux_uhid::LinuxUhidProvider::default().capabilities()
    }
    fn preflight(&self, _: &ProviderOpenRequest) -> Result<(), ProviderPreflightError> {
        Ok(())
    }
    fn open(
        &self,
        request: ProviderOpenRequest,
    ) -> Result<Box<dyn NativeProviderSession>, ProviderError> {
        self.0.lock().unwrap().opened.push(request);
        Ok(Box::new(self.clone()))
    }
}
impl NativeProviderSession for Fake {
    fn send(&mut self, frame: ProviderFrame) -> Result<(), ProviderError> {
        self.0.lock().unwrap().sent.push(frame);
        Ok(())
    }
    fn drain_reverse_events(
        &mut self,
        out: &mut dyn ProviderReverseEventSink,
    ) -> Result<(), ProviderError> {
        let mut record = self.0.lock().unwrap();
        if let Some(error) = record.drain_error.take() {
            return Err(error);
        }
        if let Some(event) = record.events.pop_front() {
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
        #[cfg(unix)]
        if let Some((reader, _)) = &self.0.lock().unwrap().wake {
            use std::os::fd::AsRawFd;
            return EventReadiness::Descriptor(reader.as_raw_fd());
        }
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
        self.0.lock().unwrap().closed += 1;
        Ok(())
    }
}
pub(super) fn ownership_controller() -> WiiRemoteController {
    create(WiiEepromImage::default()).0
}

fn create(image: WiiEepromImage) -> (WiiRemoteController, Fake) {
    create_with_options(image, Compat::default())
}
fn create_with_options(image: WiiEepromImage, options: Compat) -> (WiiRemoteController, Fake) {
    let fake = Fake::default();
    let controller = controller::create(
        crate::CreationOptions {
            target: RealizationTarget::LINUX_UHID_BLUETOOTH,
            session: RealizationSessionId(7),
        },
        WiiRemoteOptions {
            compat: options,
            ..WiiRemoteOptions::default().with_eeprom_image(image)
        },
        Some(Arc::new(fake.clone())),
        || {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            WiiRemoteIdentity::from_bytes(crate::common::test_address(
                NEXT.fetch_add(1, Ordering::Relaxed),
            ))
        },
    )
    .unwrap();
    (controller, fake)
}
#[test]
fn wii_journal_rumble_bit_and_payload_match_output_observations() {
    use crate::host_output::{HostOutputCommand, HostOutputKind};

    let (mut controller, fake) = create(WiiEepromImage::default());
    let start = controller.host_output_cursor().unwrap();
    controller.service(&mut |_| {}).unwrap();
    let mut cursor = controller.read_host_output(start, 12).unwrap().next_cursor;
    for (id, flags) in [(0x10, 0), (0x10, 1), (0x11, 0x10), (0x11, 0x11)] {
        fake.0
            .lock()
            .unwrap()
            .events
            .push_back(RawReverseEvent::HidOutput {
                report_id: Some(id),
                bytes: vec![flags],
            });
        let mut output = None;
        controller
            .service(&mut |event| {
                if let RawReverseEvent::HidOutput { report_id, bytes } = event {
                    output = Some((report_id, bytes));
                }
            })
            .unwrap();
        let read = controller.read_host_output(cursor, 1).unwrap();
        let HostOutputKind::Accepted(HostOutputCommand::Hid { command, report }) =
            &read.records[0].kind
        else {
            panic!("expected accepted Wii Remote output");
        };
        assert_eq!(command.rumble, flags & 1 != 0);
        assert_eq!(
            report.decode_payload(|id, payload| Some((id, payload.to_vec()))),
            output
        );
        assert!(output.is_some());
        cursor = read.next_cursor;
    }
}

#[cfg(not(target_os = "linux"))]
#[test]
fn public_creation_rejects_an_unsupported_platform_before_identity_generation() {
    for target in [
        RealizationTarget::LINUX_UINPUT,
        RealizationTarget::LINUX_UHID_BLUETOOTH,
    ] {
        let options = crate::CreationOptions {
            target,
            session: RealizationSessionId(7),
        };
        assert!(matches!(
            create_wii_remote(options, WiiRemoteOptions::default()),
            Err(ProviderError::Preflight(ProviderPreflightError::UnsupportedPlatform {
                target: rejected
            })) if rejected == target
        ));
    }
}

#[test]
fn wii_restores_the_typed_address_and_reports_the_actual_provider_labels() {
    let (mut first, first_io) = create(WiiEepromImage::default());
    let (mut second, second_io) = create(WiiEepromImage::default());
    let identity = first.identity();
    assert_ne!(identity, second.identity());
    assert_eq!(identity.bytes()[0] & 3, 2);

    let options = crate::CreationOptions {
        target: RealizationTarget::LINUX_UHID_BLUETOOTH,
        session: RealizationSessionId(7),
    };
    let fake = Fake::default();
    let bad =
        WiiRemoteIdentity::from_bytes(identity.bytes().map(|byte| byte | 1)).and_then(|invalid| {
            controller::create(
                options,
                WiiRemoteOptions::default().with_identity(invalid),
                Some(Arc::new(fake.clone())),
                || panic!("an explicit address must skip generation"),
            )
        });
    assert!(bad.is_err());
    assert!(fake.0.lock().unwrap().opened.is_empty());

    let restored_identity = WiiRemoteIdentity::from_bytes(identity.bytes()).unwrap();
    let mut restored = controller::create(
        options,
        WiiRemoteOptions::default().with_identity(restored_identity),
        Some(Arc::new(fake.clone())),
        || panic!("an explicit address must skip generation"),
    )
    .unwrap();
    let association = restored.association();
    assert_eq!(restored.identity(), first.identity());
    assert_eq!(
        association.requested_unique_id,
        first.association().requested_unique_id
    );
    assert_eq!(
        association.requested_unique_id.as_deref(),
        Some(crate::common::address_label(identity.bytes()).as_str())
    );
    assert_ne!(
        first.association().requested_unique_id,
        second.association().requested_unique_id
    );
    assert_ne!(
        association.requested_physical_path,
        first.association().requested_physical_path
    );
    assert!(restored.surface().restrictions().iter().any(|restriction| {
        restriction.feature == "Bluetooth radio pairing"
            && restriction.reason.contains("kernel uniq")
    }));
    let record = fake.0.lock().unwrap();
    let NativeControllerRealization::Uhid(spec) = &record.opened[0].realization else {
        panic!("Bluetooth UHID");
    };
    assert_eq!(spec.bus_type, 5);
    assert_eq!(
        spec.unique_id,
        crate::common::address_label(identity.bytes())
    );
    assert_eq!(
        association.requested_unique_id.as_deref(),
        Some(spec.unique_id.as_str())
    );
    assert_eq!(
        association.requested_physical_path.as_deref(),
        Some(spec.physical_path.as_str())
    );
    drop(record);

    first.close();
    first.close();
    assert_eq!(first_io.0.lock().unwrap().closed, 1);
    for controller in [&mut second, &mut restored] {
        controller.service(&mut |_| {}).unwrap();
        controller.close();
    }
    assert_eq!(second_io.0.lock().unwrap().closed, 1);
    assert_eq!(fake.0.lock().unwrap().closed, 1);

    let (mut fresh, fresh_io) = create(WiiEepromImage::default());
    assert_ne!(
        fresh.association().requested_unique_id,
        first.association().requested_unique_id
    );
    assert_ne!(
        fresh.association().requested_unique_id,
        second.association().requested_unique_id
    );
    fresh.close();
    assert_eq!(fresh_io.0.lock().unwrap().closed, 1);
}

fn output(fake: &Fake, id: u8, payload: &[u8]) {
    fake.0
        .lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidOutput {
            report_id: Some(id),
            bytes: payload.to_vec(),
        });
    #[cfg(unix)]
    if let Some((_, writer)) = &mut fake.0.lock().unwrap().wake {
        use std::io::Write;
        writer.write_all(&[1]).unwrap();
    }
}
fn write(slave: u8, offset: u8, bytes: &[u8]) -> Vec<u8> {
    let mut p = vec![0; 21];
    p[0] = 4;
    p[1] = slave << 1;
    p[3] = offset;
    p[4] = u8::try_from(bytes.len()).unwrap();
    p[5..5 + bytes.len()].copy_from_slice(bytes);
    p
}

#[test]
fn imported_calibration_survives_snapshot_and_cleanup_is_per_controller() {
    let (_, nunchuk, _) = calibration::synthetic_blocks();
    let image = WiiEepromImage::default().with_extension_calibration(
        WiiExtensionCalibration::default()
            .with_nunchuk(Some(nunchuk))
            .unwrap(),
    );
    let (mut first, one) = create(image.clone());
    let (mut second, two) = create(image.clone());
    for (controller, fake) in [(&mut first, &one), (&mut second, &two)] {
        controller
            .attach(WiiExtension::Nunchuk(WiiNunchukInputs::default()), false)
            .unwrap();
        for (address, value) in [(0xf0, 0x55), (0xfb, 0)] {
            output(fake, 0x16, &write(0x52, address, &[value]));
            controller.service(&mut |_| {}).unwrap();
        }
        output(fake, 0x17, &[4, 0xa4, 0, 0x20, 0, 16]);
        for _ in 0..4 {
            controller.service(&mut |_| {}).unwrap();
        }
        let record = fake.0.lock().unwrap();
        let replies: Vec<_> = record
            .sent
            .iter()
            .filter_map(|frame| match frame {
                ProviderFrame::HidInput {
                    report_id: Some(0x21),
                    bytes,
                } => Some(bytes),
                _ => None,
            })
            .collect();
        assert_eq!(
            replies.len(),
            1,
            "repeated polling must not repeat the read"
        );
        assert_eq!(&replies[0][2..5], &[0xf0, 0, 0x20]);
        assert_eq!(&replies[0][5..], &nunchuk);
        let acks: Vec<_> = record
            .sent
            .iter()
            .filter_map(|frame| match frame {
                ProviderFrame::HidInput {
                    report_id: Some(0x22),
                    bytes,
                } => Some(bytes),
                _ => None,
            })
            .collect();
        assert_eq!(acks.len(), 2);
        assert!(acks.iter().all(|bytes| bytes.as_slice() == [0, 0, 0x16, 0]));
        assert!(!controller.resource_dirty());
    }
    first.close();
    first.close();
    assert_eq!(one.0.lock().unwrap().closed, 1);
    assert_eq!(two.0.lock().unwrap().closed, 0);
    second.service(&mut |_| {}).unwrap();
    assert_eq!(
        first
            .resolve_resource(WiiResourceDisposition::KeepSnapshot)
            .unwrap(),
        Some(&image)
    );
    drop(first);
    assert_eq!(one.0.lock().unwrap().closed, 1);
    second.close();
    second.close();
    drop(second);
    assert_eq!(two.0.lock().unwrap().closed, 1);
}
#[test]
fn speaker_controls_ack_once_status_is_retained_and_cleanup_is_per_controller() {
    let (mut first, one) = create(WiiEepromImage::default());
    let (mut second, two) = create(WiiEepromImage::default());
    for id in [0x14, 0x19] {
        output(&one, id, &[7]);
        for _ in 0..3 {
            first.service(&mut |_| {}).unwrap();
        }
    }
    output(&one, 0x16, &write(0x51, 0x03, &[1, 2, 3]));
    first.service(&mut |_| {}).unwrap();
    let mut stream = [42; 21];
    stream[0] = 1;
    output(&one, 0x18, &stream);
    first.service(&mut |_| {}).unwrap();
    assert!(first.host_outputs().unwrap().rumble);
    assert!(!first.resource_dirty());
    for (c, fake, expected) in [(&mut first, &one, true), (&mut second, &two, false)] {
        for _ in 0..3 {
            output(fake, 0x15, &[u8::from(expected)]);
            c.service(&mut |_| {}).unwrap();
        }
        let record = fake.0.lock().unwrap();
        let statuses: Vec<_> = record
            .sent
            .iter()
            .filter_map(|frame| match frame {
                ProviderFrame::HidInput {
                    report_id: Some(0x20),
                    bytes,
                } => Some(bytes),
                _ => None,
            })
            .collect();
        assert_eq!(statuses.len(), 3);
        assert!(statuses.iter().all(|bytes| (bytes[2] & 4 != 0) == expected));
    }
    let record = one.0.lock().unwrap();
    let acks: Vec<_> = record
        .sent
        .iter()
        .filter_map(|frame| match frame {
            ProviderFrame::HidInput {
                report_id: Some(0x22),
                bytes,
            } => Some(bytes.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        acks,
        [
            vec![0, 0, 0x14, 0],
            vec![0, 0, 0x19, 0],
            vec![0, 0, 0x16, 0]
        ]
    );
    assert!(
        record
            .sent
            .iter()
            .all(|frame| matches!(frame, ProviderFrame::HidInput { .. }))
    );
    drop(record);
    first.close();
    first.close();
    drop(first);
    assert_eq!(one.0.lock().unwrap().closed, 1);
    assert_eq!(two.0.lock().unwrap().closed, 0);
    second.service(&mut |_| {}).unwrap();
    second.close();
    second.close();
    drop(second);
    assert_eq!(two.0.lock().unwrap().closed, 1);
}
#[test]
fn live_attachment_swap_detach_preserves_core_and_counts_only_shape_changes() {
    let (mut c, fake) = create(WiiEepromImage::default());
    c.set_button(WiiRemoteButton::A, true).unwrap();
    for (extension, mp, generation, buttons, axes) in [
        (
            WiiExtension::Nunchuk(WiiNunchukInputs::default()),
            false,
            1,
            13,
            6,
        ),
        (
            WiiExtension::Nunchuk(WiiNunchukInputs::default()),
            false,
            1,
            13,
            6,
        ),
        (
            WiiExtension::Classic(WiiClassicInputs::default()),
            false,
            2,
            26,
            5,
        ),
        (
            WiiExtension::Classic(WiiClassicInputs::default()),
            true,
            3,
            26,
            8,
        ),
        (WiiExtension::None, true, 4, 11, 6),
        (WiiExtension::None, false, 5, 11, 3),
    ] {
        c.attach(extension, mp).unwrap();
        assert_eq!(c.topology_generation(), generation);
        assert_eq!(c.current_topology().auxiliary_buttons().len(), buttons);
        assert_eq!(c.current_topology().extra_axes().len(), axes);
        assert!(c.runtime_state().pressed(WiiRemoteButton::A));
        c.commit().unwrap();
        c.service(&mut |_| {}).unwrap();
        let record = fake.0.lock().unwrap();
        let status = record
            .sent
            .iter()
            .rev()
            .find_map(|f| match f {
                ProviderFrame::HidInput {
                    report_id: Some(0x20),
                    bytes,
                } => Some(bytes),
                _ => None,
            })
            .unwrap();
        assert_eq!(status[2] & 2, u8::from(buttons > 11) * 2); // Inactive MP alone is not extension-present.
    }
    let before = c.runtime_state().clone();
    let generation = c.topology_generation();
    assert!(
        c.attach(WiiExtension::ClassicPro(WiiClassicInputs::default()), false)
            .is_err()
    );
    assert_eq!(c.runtime_state(), &before);
    assert_eq!(c.topology_generation(), generation);
    c.close();
    c.close();
    assert!(c.attach(WiiExtension::None, false).is_err());
    drop(c);
    assert_eq!(fake.0.lock().unwrap().closed, 1);
}
#[test]
fn imported_eeprom_is_read_in_chunks_and_terminal_snapshot_is_explicit_first_wins() {
    let bytes: Vec<u8> = (0..40).collect();
    let (mut c, fake) = create(WiiEepromImage::import(bytes.clone()).unwrap());
    output(&fake, 0x17, &[0, 0, 0, 0, 0, 40]);
    for _ in 0..4 {
        c.service(&mut |_| {}).unwrap();
    }
    let record = fake.0.lock().unwrap();
    let chunks: Vec<_> = record
        .sent
        .iter()
        .filter_map(|f| match f {
            ProviderFrame::HidInput {
                report_id: Some(0x21),
                bytes,
            } => Some(bytes),
            _ => None,
        })
        .collect();
    assert_eq!(chunks.len(), 3);
    assert_eq!(chunks[0][2], 0xf0);
    assert_eq!(chunks[1][3..5], [0, 16]);
    assert_eq!(chunks[2][2], 0x70);
    assert_eq!(&chunks[0][5..21], &bytes[..16]);
    assert_eq!(&chunks[2][5..13], &bytes[32..]);
    drop(record);
    assert!(!c.resource_dirty());
    assert!(
        c.resolve_resource(WiiResourceDisposition::KeepSnapshot)
            .is_err()
    );
    let mut p = write(0, 0, &[99]);
    p[0] = 0;
    output(&fake, 0x16, &p);
    c.service(&mut |_| {}).unwrap();
    assert!(c.resource_dirty());
    c.close();
    let mut expected = bytes;
    expected[0] = 99;
    assert_eq!(
        c.resolve_resource(WiiResourceDisposition::KeepSnapshot)
            .unwrap()
            .unwrap()
            .bytes(),
        expected
    );
    assert_eq!(
        c.resolve_resource(WiiResourceDisposition::Discard)
            .unwrap()
            .unwrap()
            .bytes(),
        expected
    );
    let (mut other, _) = create(WiiEepromImage::default());
    other.close();
    assert!(
        other
            .resolve_resource(WiiResourceDisposition::Discard)
            .unwrap()
            .is_none()
    );
    assert!(
        other
            .resolve_resource(WiiResourceDisposition::KeepSnapshot)
            .unwrap()
            .is_none()
    );
    assert!(WiiEepromImage::import(vec![0; 65537]).is_err());
}
#[test]
fn extension_init_identity_motionplus_activation_and_passthrough_are_source_modelled() {
    use gr_hid::{Protocol, Report, ReportType};
    let mut p = codec::WiiProtocol::default();
    for (extension, mode, id) in [
        (
            WiiExtension::Nunchuk(WiiNunchukInputs::default()),
            5,
            [0, 0, 0xa4, 0x20, 0, 0],
        ),
        (
            WiiExtension::Classic(WiiClassicInputs::default()),
            7,
            [0, 0, 0xa4, 0x20, 1, 1],
        ),
    ] {
        p.change_attachment(extension, true, 0).unwrap();
        let state = p.state.clone();
        for (offset, value) in [(0xf0, 0x55), (0xfb, 0)] {
            p.output(
                Report::new(
                    ReportType::Output,
                    Some(0x16),
                    write(0x52, offset, &[value]),
                )
                .unwrap(),
                0,
            )
            .unwrap();
        }
        p.output(
            Report::new(ReportType::Output, Some(0x17), vec![4, 0xa4, 0, 0xfa, 0, 6]).unwrap(),
            0,
        )
        .unwrap();
        let reports = p.input(&state, 0).unwrap();
        let read = reports.iter().find(|r| r.id() == Some(0x21)).unwrap();
        assert_eq!(&read.payload()[5..11], &id);
        p.output(
            Report::new(ReportType::Output, Some(0x16), write(0x53, 0xfe, &[mode])).unwrap(),
            0,
        )
        .unwrap();
        let reports = p.input(&state, 0).unwrap();
        assert!(
            reports
                .iter()
                .any(|r| r.id() == Some(0x20) && r.payload()[2] & 2 != 0)
        );
        p.output(
            Report::new(ReportType::Output, Some(0x12), vec![0, 0x37]).unwrap(),
            0,
        )
        .unwrap();
        let first = p.input(&state, 0).unwrap().pop().unwrap();
        let second = p.input(&state, 0).unwrap().pop().unwrap();
        let (gyro, ext) = if first.payload()[20] & 2 != 0 {
            (first, second)
        } else {
            (second, first)
        };
        assert_eq!(gyro.payload()[20] & 2, 2);
        assert_eq!(ext.payload()[20] & 3, 0);
        assert_eq!(ext.payload()[19] & 1, 1);
    }
    p.change_attachment(WiiExtension::None, true, 0).unwrap();
    let state = p.state.clone();
    p.output(
        Report::new(ReportType::Output, Some(0x16), write(0x53, 0xfe, &[4])).unwrap(),
        0,
    )
    .unwrap();
    assert!(
        p.input(&state, 0)
            .unwrap()
            .iter()
            .any(|r| r.id() == Some(0x20) && r.payload()[2] & 2 != 0)
    );
}
#[test]
fn neutralization_preserves_topology_and_revision_and_releases_extension_controls() {
    let mut s = RuntimeState::new(WiiRemoteRevision::Tr);
    s.inputs.extension = WiiExtension::Nunchuk(WiiNunchukInputs {
        c: true,
        z: true,
        ..Default::default()
    });
    s.set_button(WiiRemoteButton::A, true);
    s.neutralize();
    assert_eq!(s.revision(), WiiRemoteRevision::Tr);
    assert!(s.motion_plus_attached);
    assert!(!s.pressed(WiiRemoteButton::A));
    assert_eq!(
        s.extension(),
        &WiiExtension::Nunchuk(WiiNunchukInputs::default())
    );
}

#[test]
fn memory_boundaries_negative_ack_and_rejected_attachment_leave_resources_unchanged() {
    use gr_hid::{Protocol, Report, ReportType};
    let mut p = codec::WiiProtocol::with_image(WiiEepromImage::import(vec![0x5a; 17]).unwrap());
    for (payload, code) in [
        (
            {
                let mut w = write(0, 16, &[1, 2]);
                w[0] = 0;
                w
            },
            8,
        ),
        (write(0x50, 0, &[1]), 8),
        (write(0x52, 0xfb, &[0]), 7),
        (write(0x52, 0x20, &[1]), 7),
        (
            {
                let mut w = write(0, 0, &[1]);
                w[0] = 12;
                w
            },
            6,
        ),
    ] {
        p.output(
            Report::new(ReportType::Output, Some(0x16), payload).unwrap(),
            0,
        )
        .unwrap();
        let reports = p.input(&p.state.clone(), 0).unwrap();
        assert_eq!(reports[0].payload()[2..], [0x16, code]);
        assert_eq!(p.memory.image.bytes(), [0x5a; 17]);
        assert!(!p.memory.dirty);
    }
    p.output(
        Report::new(ReportType::Output, Some(0x17), vec![0, 0, 0, 16, 0, 2]).unwrap(),
        0,
    )
    .unwrap();
    let reports = p.input(&p.state.clone(), 0).unwrap();
    assert_eq!(reports[0].payload()[2], 0xf8);
    assert_eq!(&reports[0].payload()[5..], &[0; 16]);
    assert_eq!(p.deadline(), None);
    let (mut controller, _) = create(WiiEepromImage::default());
    for index in 0..codec::MAX_PENDING {
        controller
            .attach(
                if index % 2 == 0 {
                    WiiExtension::Nunchuk(WiiNunchukInputs::default())
                } else {
                    WiiExtension::None
                },
                false,
            )
            .unwrap();
    }
    let before = controller.runtime_state().clone();
    let generation = controller.topology_generation();
    assert!(
        controller
            .attach(WiiExtension::Nunchuk(WiiNunchukInputs::default()), false)
            .is_err()
    );
    assert_eq!(controller.runtime_state(), &before);
    assert_eq!(controller.topology_generation(), generation);
}

#[test]
fn replacement_notifies_consumer_of_both_edges_and_repeated_attachment_keeps_init() {
    use gr_hid::Protocol;
    let mut p = codec::WiiProtocol::default();
    p.change_attachment(WiiExtension::Nunchuk(WiiNunchukInputs::default()), false, 0)
        .unwrap();
    p.input(&p.state.clone(), 0).unwrap();
    p.change_attachment(WiiExtension::Classic(WiiClassicInputs::default()), false, 0)
        .unwrap();
    let statuses: Vec<_> = p
        .input(&p.state.clone(), 0)
        .unwrap()
        .iter()
        .filter(|r| r.id() == Some(0x20))
        .map(|r| r.payload()[2] & 2)
        .collect();
    assert_eq!(statuses, [0, 2]);
    let (mut c, fake) = create(WiiEepromImage::default());
    c.attach(WiiExtension::Nunchuk(WiiNunchukInputs::default()), false)
        .unwrap();
    c.commit().unwrap();
    for (offset, value) in [(0xf0, 0x55), (0xfb, 0)] {
        output(&fake, 0x16, &write(0x52, offset, &[value]));
        c.service(&mut |_| {}).unwrap();
    }
    assert_eq!(c.session.protocol().memory.initialized, [true, true]);
    let generation = c.topology_generation();
    c.attach(
        WiiExtension::Nunchuk(WiiNunchukInputs {
            c: true,
            ..Default::default()
        }),
        false,
    )
    .unwrap();
    c.commit().unwrap();
    assert_eq!(c.topology_generation(), generation);
    assert_eq!(c.session.protocol().memory.initialized, [true, true]);
}

#[test]
fn stopped_controller_accepts_repeated_attachments_and_restarts_without_backlog() {
    let (mut c, fake) = create(WiiEepromImage::default());
    fake.0
        .lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidLifecycle(gr_hid::Lifecycle::Stop));
    c.service(&mut |_| {}).unwrap();
    fake.0.lock().unwrap().sent.clear();
    for i in 0..100 {
        let extension = if i % 2 == 0 {
            WiiExtension::None
        } else {
            WiiExtension::Nunchuk(WiiNunchukInputs::default())
        };
        c.attach(extension, i % 3 == 0).unwrap();
    }
    c.service(&mut |_| {}).unwrap();
    assert_eq!(c.next_service_in(), None);
    assert!(fake.0.lock().unwrap().sent.is_empty());
    fake.0
        .lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidLifecycle(gr_hid::Lifecycle::Start {
            numbered_input: true,
            numbered_output: true,
            numbered_feature: false,
        }));
    for _ in 0..3 {
        c.service(&mut |_| {}).unwrap();
    }
    let record = fake.0.lock().unwrap();
    let statuses: Vec<_> = record
        .sent
        .iter()
        .filter_map(|frame| match frame {
            ProviderFrame::HidInput {
                report_id: Some(0x20),
                bytes,
            } => Some(bytes),
            _ => None,
        })
        .collect();
    assert_eq!(statuses.len(), 1);
    assert_eq!(statuses[0][2] & 2, 2);
    assert_eq!(c.next_service_in(), None);
    drop(record);
    c.close();
    c.close();
    drop(c);
    assert_eq!(fake.0.lock().unwrap().closed, 1);
}

#[test]
#[cfg(unix)]
fn idle_host_output_wakes_the_exposed_readiness_descriptor() {
    use std::{
        io::Read,
        os::{fd::AsRawFd, unix::net::UnixStream},
        time::Duration,
    };
    let (mut c, fake) = create(WiiEepromImage::default());
    let (reader, writer) = UnixStream::pair().unwrap();
    reader
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let reader = Arc::new(reader);
    fake.0.lock().unwrap().wake = Some((reader.clone(), writer));
    assert_eq!(
        c.readiness(),
        Some(gr_hid::Readiness::Descriptor(reader.as_raw_fd()))
    );
    assert!(!c.wants_write());
    let host = std::thread::spawn(move || output(&fake, 0x11, &[0x11]));
    // Block on the exact provider descriptor; do not call service to discover idle output.
    let mut byte = [0];
    (&*reader).read_exact(&mut byte).unwrap();
    host.join().unwrap();
    assert_eq!(byte, [1]);
    assert!(!c.host_outputs().unwrap().rumble);
    c.service(&mut |_| {}).unwrap();
    assert!(c.host_outputs().unwrap().rumble);
    assert_eq!(c.host_outputs().unwrap().leds, [true, false, false, false]);
    assert_eq!(c.dropped_output_events(), 0);
    c.close();
    assert_eq!(c.readiness(), None);
    assert!(!c.wants_write());
}

#[test]
fn detached_attachment_projection_matches_live_state_and_rejects_atomically() {
    let (mut c, _) = create(WiiEepromImage::default());
    let mut projected = c.runtime_state().clone();
    for (extension, mp) in [
        (WiiExtension::Nunchuk(WiiNunchukInputs::default()), true),
        (WiiExtension::Nunchuk(WiiNunchukInputs::default()), true),
        (WiiExtension::Classic(WiiClassicInputs::default()), false),
        (WiiExtension::None, false),
    ] {
        projected.project_attachment(extension.clone(), mp).unwrap();
        c.attach(extension, mp).unwrap();
        assert_eq!(&projected, c.runtime_state());
        if mp {
            projected
                .set_motion_plus_values([1, 2, 3], [true; 3])
                .unwrap();
            c.set_motion_plus([1, 2, 3], [true; 3]).unwrap();
        }
    }
    let before = projected.clone();
    assert!(
        projected
            .project_attachment(WiiExtension::ClassicPro(WiiClassicInputs::default()), true)
            .is_err()
    );
    assert_eq!(projected, before);
}

#[test]
fn compat_creation_options_are_per_controller_and_replies_cleanup_once() {
    let off = Compat {
        motionplus_passthrough_id_mirror: false,
        motionplus_passthrough_calibration_copy: false,
        motionplus_inactive_id_external_style: false,
        motionplus_activation_reattach_status: false,
    };
    let (mut first, one) = create_with_options(WiiEepromImage::default(), off);
    let (mut second, two) = create_with_options(WiiEepromImage::default(), Compat::default());
    for (controller, fake, enabled) in [(&mut first, &one, false), (&mut second, &two, true)] {
        controller
            .attach(WiiExtension::Nunchuk(WiiNunchukInputs::default()), true)
            .unwrap();
        for (slave, addr, value) in [(0x52, 0xf0, 0x55), (0x52, 0xfb, 0), (0x53, 0xfe, 5)] {
            output(fake, 0x16, &write(slave, addr, &[value]));
            controller.service(&mut |_| {}).unwrap();
        }
        output(fake, 0x17, &[4, 0xa4, 0, 0xf6, 0, 4]);
        for _ in 0..4 {
            controller.service(&mut |_| {}).unwrap();
        }
        let record = fake.0.lock().unwrap();
        let replies: Vec<_> = record
            .sent
            .iter()
            .filter_map(|f| match f {
                ProviderFrame::HidInput {
                    report_id: Some(0x21),
                    bytes,
                } => Some(bytes),
                _ => None,
            })
            .collect();
        assert_eq!(replies.len(), 1);
        let mut expected = vec![0; 21];
        expected[2..5].copy_from_slice(&[if enabled { 0x30 } else { 0xf7 }, 0, 0xf6]);
        if enabled {
            expected[5..9].copy_from_slice(&[0, 2, 0, 0]);
        }
        assert_eq!(replies[0], &expected);
    }
    first.close();
    first.close();
    assert_eq!(one.0.lock().unwrap().closed, 1);
    assert_eq!(two.0.lock().unwrap().closed, 0);
    second.service(&mut |_| {}).unwrap();
    second.close();
    second.close();
    drop(first);
    drop(second);
    assert_eq!(one.0.lock().unwrap().closed, 1);
    assert_eq!(two.0.lock().unwrap().closed, 1);
}

#[test]
fn complete_terminal_resource_round_trip_preserves_optional_blocks_and_failed_export_retry() {
    let (mp, n, classic) = calibration::synthetic_blocks();
    for flags in 0..8 {
        let calibration = WiiExtensionCalibration::default()
            .with_motion_plus((flags & 1 != 0).then_some(mp))
            .and_then(|calibration| calibration.with_nunchuk((flags & 2 != 0).then_some(n)))
            .and_then(|calibration| calibration.with_classic((flags & 4 != 0).then_some(classic)))
            .unwrap();
        let original = WiiEepromImage::import((0..=255).collect())
            .unwrap()
            .with_extension_calibration(calibration);
        let (mut c, fake) = create(original.clone());
        assert!(
            c.resolve_resource(WiiResourceDisposition::KeepSnapshot)
                .is_err()
        );
        let mut request = write(0, 37, &[0xe7, 0x3d]);
        request[0] = 0; // EEPROM, not peripheral registers.
        output(&fake, 0x16, &request);
        for _ in 0..3 {
            c.service(&mut |_| {}).unwrap();
        }
        assert!(c.resource_dirty());
        c.close();
        c.close();
        let kept = c
            .resolve_resource(WiiResourceDisposition::KeepSnapshot)
            .unwrap()
            .unwrap()
            .clone();
        let mut expected = original.bytes().to_vec();
        expected[37..39].copy_from_slice(&[0xe7, 0x3d]);
        assert_eq!(kept.bytes(), expected);
        let mut attempts = 0;
        let mut export = |snapshot: &WiiEepromImage| {
            assert_eq!(snapshot, &kept);
            attempts += 1;
            if attempts == 1 {
                Err("synthetic caller failure")
            } else {
                Ok(())
            }
        };
        assert!(
            export(
                c.resolve_resource(WiiResourceDisposition::KeepSnapshot)
                    .unwrap()
                    .unwrap()
            )
            .is_err()
        );
        let retry = c
            .resolve_resource(WiiResourceDisposition::Discard)
            .unwrap()
            .unwrap();
        assert_eq!(retry, &kept);
        assert!(export(retry).is_ok());
        let blocks = retry.extension_calibration();
        let restored = WiiEepromImage::import(retry.bytes().to_vec())
            .unwrap()
            .with_extension_calibration(
                WiiExtensionCalibration::default()
                    .with_motion_plus(blocks.motion_plus())
                    .and_then(|calibration| calibration.with_nunchuk(blocks.nunchuk()))
                    .and_then(|calibration| calibration.with_classic(blocks.classic()))
                    .unwrap(),
            );
        assert_eq!(restored, kept);
        assert_eq!(
            restored.extension_calibration(),
            original.extension_calibration()
        );
        let (mut reopened, other) = create(restored.clone());
        reopened.close();
        assert_eq!(
            reopened
                .resolve_resource(WiiResourceDisposition::KeepSnapshot)
                .unwrap(),
            Some(&restored)
        );
        assert_eq!(other.0.lock().unwrap().closed, 1);
        drop(c);
        assert_eq!(fake.0.lock().unwrap().closed, 1);
    }
}

#[test]
fn dropping_an_unresolved_wii_closes_once_and_recreation_uses_only_explicit_import() {
    let (mut c, fake) = create(WiiEepromImage::import(vec![0x42; 64]).unwrap());
    let mut request = write(0, 4, &[0x71]);
    request[0] = 0;
    output(&fake, 0x16, &request);
    c.service(&mut |_| {}).unwrap();
    assert!(c.resource_dirty());
    drop(c);
    assert_eq!(fake.0.lock().unwrap().closed, 1);
    let (mut fresh, _) = create(WiiEepromImage::default());
    fresh.close();
    assert!(
        fresh
            .resolve_resource(WiiResourceDisposition::KeepSnapshot)
            .unwrap()
            .unwrap()
            .bytes()
            .is_empty()
    );
}

#[test]
fn hid_input_transactions_preserve_live_attachment_and_resources() {
    use crate::common::session_tests::check_input_transactions;
    let (mut controller, fake) = create(WiiEepromImage::default());
    let generation = controller.topology_generation();
    let resource_dirty = controller.resource_dirty();
    check_input_transactions!(
        controller,
        |state: &mut super::WiiRemoteInputs| {
            state.set_button(WiiRemoteButton::A, true);
            state.set_accelerometer([500, 600, 700])
        },
        |state: &mut super::WiiRemoteInputs| {
            state.set_extension_values(WiiExtension::Nunchuk(WiiNunchukInputs::default()))
        },
        fake.0.lock().unwrap().sent.len()
    );
    assert_eq!(controller.topology_generation(), generation);
    assert_eq!(controller.resource_dirty(), resource_dirty);
}

#[test]
fn battery_metadata_survives_inputs_attachment_neutralization_and_resource_resolution() {
    let image = WiiEepromImage::import(vec![0x5a; 16]).unwrap();
    let (mut controller, fake) = create(image.clone());
    output(&fake, 0x11, &[0x11]);
    controller.service(&mut |_| {}).unwrap();
    controller.commit().unwrap();
    let outputs = controller.host_outputs().unwrap();
    let resource_dirty = controller.resource_dirty();
    let initial_inputs = controller.runtime_state().clone();
    let battery = WiiRemoteBattery::new(123);
    let frames = fake.0.lock().unwrap().sent.len();
    controller.set_battery(battery).unwrap();
    assert_eq!(controller.runtime_state(), &initial_inputs);
    assert_eq!(controller.battery(), battery);
    assert_eq!(
        controller.session.protocol().status().payload()[5],
        battery.raw()
    );
    assert_eq!(fake.0.lock().unwrap().sent.len(), frames);
    controller
        .set_inputs(RuntimeState::default().inputs)
        .unwrap();
    assert_eq!(controller.battery(), battery);
    controller
        .attach(WiiExtension::Nunchuk(WiiNunchukInputs::default()), true)
        .unwrap();
    controller.set_button(WiiRemoteButton::A, true).unwrap();
    controller.neutralize().unwrap();
    assert_eq!(controller.battery(), battery);
    assert!(matches!(
        controller.runtime_state().extension(),
        WiiExtension::Nunchuk(_)
    ));
    assert!(controller.runtime_state().motion_plus_attached());
    let state = controller.runtime_state().clone();
    let dirty = controller.is_dirty();
    let topology = controller.topology_generation();
    assert!(
        controller
            .set_inputs(RuntimeState::default().inputs)
            .is_err()
    );
    assert_eq!(controller.runtime_state(), &state);
    assert_eq!(controller.is_dirty(), dirty);
    assert_eq!(controller.battery(), battery);
    assert_eq!(controller.topology_generation(), topology);
    assert_eq!(controller.resource_dirty(), resource_dirty);
    assert_eq!(controller.host_outputs().unwrap(), outputs);
    controller.commit().unwrap();
    controller.set_battery(battery).unwrap();
    assert!(!controller.is_dirty());
    controller.close();
    controller.close();
    assert_eq!(
        controller.set_battery(WiiRemoteBattery::default()),
        Err(ControlError::Closed)
    );
    assert_eq!(controller.battery(), battery);
    assert_eq!(
        controller
            .resolve_resource(WiiResourceDisposition::KeepSnapshot)
            .unwrap(),
        Some(&image)
    );
    assert_eq!(fake.0.lock().unwrap().closed, 1);
}

#[test]
fn close_drain_replies_to_hotplug_and_battery_commands_before_destroy() {
    use crate::common::uhid_drain::State;
    use std::{cell::Cell, time::Duration};

    let (mut controller, fake) = create(WiiEepromImage::default());
    controller
        .attach(WiiExtension::Nunchuk(WiiNunchukInputs::default()), true)
        .unwrap();
    let now = Cell::new(Duration::ZERO);
    let mut next = 0;
    let mut commands = [
        (0, 0x15, vec![0]),
        (20, 0x16, write(0x52, 0xf0, &[0x55])),
        (40, 0x16, write(0x52, 0xfb, &[0])),
        (60, 0x16, write(0x53, 0xf0, &[0x55])),
        (80, 0x16, write(0x53, 0xfb, &[0])),
        (100, 0x17, vec![4, 0xa6, 0, 0xfa, 0, 6]),
        (120, 0x17, vec![4, 0xa4, 0, 0xfa, 0, 6]),
        (210, 0x15, vec![0]),
    ]
    .into_iter()
    .peekable();
    controller.drain_commands(
        || State::Quiet,
        || now.get(),
        |wait| {
            now.set(now.get() + wait);
            if commands
                .peek()
                .is_some_and(|(ms, ..)| Duration::from_millis(*ms) <= now.get())
            {
                let (_, id, bytes) = commands.next().unwrap();
                next += 1;
                output(&fake, id, &bytes);
            }
        },
    );
    assert_eq!(next, 8);
    assert_eq!(now.get(), Duration::from_millis(310));
    let record = fake.0.lock().unwrap();
    assert_eq!(record.closed, 0);
    assert!(record.events.is_empty());
    let acks: Vec<_> = record
        .sent
        .iter()
        .filter_map(|frame| match frame {
            ProviderFrame::HidInput {
                report_id: Some(0x22),
                bytes,
            } => Some(&bytes[2..]),
            _ => None,
        })
        .collect();
    assert_eq!(acks, [[0x16, 0]; 4]);
    let reads: Vec<_> = record
        .sent
        .iter()
        .filter_map(|frame| match frame {
            ProviderFrame::HidInput {
                report_id: Some(0x21),
                bytes,
            } => Some(&bytes[2..5]),
            _ => None,
        })
        .collect();
    assert_eq!(reads, [[0x50, 0, 0xfa], [0x50, 0, 0xfa]]);
    let statuses = record
        .sent
        .iter()
        .filter(|frame| matches!(frame, ProviderFrame::HidInput { report_id: Some(0x20), bytes } if bytes[2] & 2 != 0))
        .count();
    assert!(statuses >= 2);
    drop(record);

    controller.close();
    controller.close();
    assert!(controller.diagnostics().last_error.is_none());
    drop(controller);
    assert_eq!(fake.0.lock().unwrap().closed, 1);
}

#[test]
fn close_drain_quiet_or_terminal_device_completes_without_pending_io() {
    use crate::common::uhid_drain::State;
    use std::{cell::Cell, time::Duration};

    for (state, expected) in [
        (State::Quiet, Duration::from_millis(100)),
        (State::Complete, Duration::ZERO),
    ] {
        let (mut controller, fake) = create(WiiEepromImage::default());
        let now = Cell::new(Duration::ZERO);
        controller.drain_commands(|| state, || now.get(), |wait| now.set(now.get() + wait));
        assert_eq!(now.get(), expected);
        assert!(controller.diagnostics().last_error.is_none());
        drop(controller);
        assert_eq!(fake.0.lock().unwrap().closed, 1);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn close_drain_answers_status_after_transient_generic_probe() {
    use crate::common::uhid_drain::Device;
    use std::{cell::Cell, fs, os::unix::fs::symlink, time::Duration};

    let (mut controller, fake) = create(WiiEepromImage::default());
    let root = std::env::temp_dir().join(format!("vg-wii-reprobe-test-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let driver = root.join("driver");
    symlink("../hid-generic", &driver).unwrap();

    let now = Cell::new(Duration::ZERO);
    controller.drain_commands(
        || controller::wii_state(Device::Visible(&root)),
        || now.get(),
        |wait| {
            now.set(now.get() + wait);
            if now.get() == Duration::from_millis(2) {
                fs::remove_file(&driver).unwrap();
                symlink("../wiimote", &driver).unwrap();
                output(&fake, 0x15, &[0]);
            }
        },
    );
    fs::remove_dir_all(root).unwrap();
    assert_eq!(now.get(), Duration::from_millis(102));
    controller.close();
    controller.close();
    assert!(controller.diagnostics().last_error.is_none());
    drop(controller);
    let record = fake.0.lock().unwrap();
    assert_eq!(record.closed, 1);
    assert!(record.events.is_empty());
    assert!(record.sent.iter().any(|frame| matches!(
        frame,
        ProviderFrame::HidInput {
            report_id: Some(0x20),
            ..
        }
    )));
}

#[test]
fn close_drain_retains_timeout_or_service_failure_and_destroys_once() {
    use crate::common::uhid_drain::{LIMIT, State};
    use std::{cell::Cell, time::Duration};

    for fail in [false, true] {
        let (mut controller, fake) = create(WiiEepromImage::default());
        if fail {
            fake.0.lock().unwrap().drain_error = Some(ProviderError::Closed);
        }
        let now = Cell::new(Duration::ZERO);
        controller.drain_commands(
            || State::Quiet,
            || now.get(),
            |wait| {
                now.set(now.get() + wait);
                output(&fake, 0x15, &[0]);
            },
        );
        controller.close();
        controller.close();
        let diagnostics = controller.diagnostics();
        let error = diagnostics.last_error.as_deref().unwrap();
        if fail {
            assert_eq!(now.get(), Duration::ZERO);
            assert!(error.contains("Wii UHID command drain failed"));
        } else {
            assert_eq!(now.get(), LIMIT);
            assert_eq!(error, "Wii UHID command drain timed out before destroy");
        }
        drop(controller);
        assert_eq!(fake.0.lock().unwrap().closed, 1);
    }
}

#[test]
fn wii_hid_journal_preserves_mixed_packets_and_terminal_history() {
    use crate::host_output::{
        HostHidPartialRejection, HostOutputCommand, HostOutputDiagnostic, HostOutputKind,
        HostOutputReadError, StreamCloseReason,
    };
    let (mut controller, fake) = create(WiiEepromImage::default());
    let initial = controller.host_output_cursor().unwrap();
    let mut memory_write = vec![0; 22];
    memory_write[..7].copy_from_slice(&[0x16, 1, 0, 0xff, 0xff, 1, 0x42]);
    let speaker = [&[0x18, 1][..], &[0x42; 20]].concat();
    for (id, wire) in [
        (0x16, memory_write.clone()),
        (0x18, speaker.clone()),
        (0x11, vec![0x11]),
    ] {
        fake.0
            .lock()
            .unwrap()
            .events
            .push_back(RawReverseEvent::HidSetReportRequest {
                request_id: u32::from(id),
                report_id: id,
                report_type: 1,
                bytes: wire,
            });
        controller.service(&mut |_| {}).unwrap();
    }
    controller.service(&mut |_| {}).unwrap();
    let read = controller.read_host_output(initial, 5).unwrap();
    assert_eq!(read.counters.accepted_commands, 2);
    assert_eq!(read.records.len(), 4);
    assert_eq!(
        read.records[1].position.sequence,
        read.records[0].position.sequence + 1
    );
    assert!(matches!(&read.records[0].kind,
        HostOutputKind::Accepted(HostOutputCommand::Hid { command: WiiRemoteHostCommand { rumble: true, operation: WiiRemoteHostOperation::Rumble }, report })
        if report.wire() == memory_write));
    assert!(matches!(&read.records[1].kind,
        HostOutputKind::Diagnostic(HostOutputDiagnostic::HidPartRejected { report, rejection })
        if report.wire() == memory_write && *rejection == HostHidPartialRejection::WiiMemoryWrite { result: 8 }));
    assert!(matches!(
        &read.records[2].kind,
        HostOutputKind::Accepted(HostOutputCommand::Hid {
            command: WiiRemoteHostCommand {
                rumble: true,
                operation: WiiRemoteHostOperation::SpeakerData {
                    disposition: WiiSpeakerDataDisposition::Empty,
                    sample_count: 0,
                    ..
                },
            },
            report,
        }) if report.wire() == speaker
    ));
    assert!(matches!(
        read.records[3].kind,
        HostOutputKind::Diagnostic(HostOutputDiagnostic::HidRejected { .. })
    ));
    {
        let record = fake.0.lock().unwrap();
        for (id, status) in [(0x16, 0), (0x18, 0), (0x11, -22)] {
            assert!(record.sent.contains(&ProviderFrame::HidSetReportReply {
                request_id: id,
                status
            }));
        }
        assert!(record.sent.iter().any(|frame| matches!(frame, ProviderFrame::HidInput { report_id: Some(0x22), bytes } if bytes[2..] == [0x16, 8])));
    }
    for _ in 0..256 {
        fake.0
            .lock()
            .unwrap()
            .events
            .push_back(RawReverseEvent::HidOutput {
                report_id: Some(0x18),
                bytes: vec![1; 21],
            });
        controller.service(&mut |_| {}).unwrap();
    }
    let gap = controller.read_host_output(read.next_cursor, 1).unwrap();
    assert_eq!(gap.counters.accepted_commands, 258);
    assert_eq!(gap.counters.unstored_positions, 0);
    let lost = gap.gap.unwrap();
    assert_eq!(lost.first_missing, read.next_cursor.next_sequence);
    assert_eq!(lost.first_available, gap.oldest_available);
    assert_eq!(gap.counters.evicted_records, gap.oldest_available - 1);
    controller.close();
    controller.close();
    let replay = controller.read_host_output(gap.next_cursor, 1).unwrap();
    assert_eq!(replay.records[0].position.sequence, lost.first_available);
    assert_eq!(
        replay.terminal.unwrap().reason,
        StreamCloseReason::OrderlyClose
    );
    assert_eq!(fake.0.lock().unwrap().closed, 1);
    let (new_controller, _) = create(WiiEepromImage::default());
    assert!(matches!(
        new_controller.read_host_output(initial, 1),
        Err(HostOutputReadError::EpochMismatch { .. })
    ));
}

#[test]
fn speaker_journal_matches_decoder_at_acceptance_boundary() {
    use crate::host_output::{HostOutputCommand, HostOutputDiagnostic, HostOutputKind};
    use WiiRemoteHostOperation as Operation;

    let (mut controller, fake) = create(WiiEepromImage::default());
    let mut cursor = controller.host_output_cursor().unwrap();
    let mut decoder = WiiSpeakerDecoder::default();
    let mut packet = [0x07; 21];
    packet[0] = (20 << 3) | 1;
    let mut configure = write(0x51, 1, &[0, 0, 0xd0, 7, 0x40, 0, 0]);
    configure[0] |= 1;
    let mut reconfigure = write(0x51, 3, &[0x00, 0x0c]);
    reconfigure[0] |= 1;
    let invalid = write(0x51, 9, &[1, 2]);

    // Include a rejected register write between consecutive ADPCM packets and
    // a fully rejected wire shape. Both must leave the reference state intact.
    let reports = [
        (
            0x18,
            packet.as_slice(),
            Some(WiiSpeakerDataDisposition::Unconfigured),
        ),
        (0x14, &[5][..], None),
        (0x16, configure.as_slice(), None),
        (
            0x18,
            packet.as_slice(),
            Some(WiiSpeakerDataDisposition::Decoded),
        ),
        (0x16, invalid.as_slice(), None),
        (0x18, &packet[..20], None),
        (
            0x18,
            packet.as_slice(),
            Some(WiiSpeakerDataDisposition::Decoded),
        ),
        (0x19, &[5][..], None),
        (
            0x18,
            packet.as_slice(),
            Some(WiiSpeakerDataDisposition::Muted),
        ),
        (0x19, &[1][..], None),
        (0x14, &[1][..], None),
        (
            0x18,
            packet.as_slice(),
            Some(WiiSpeakerDataDisposition::DecodedWhileDisabled),
        ),
        (0x16, reconfigure.as_slice(), None),
        (
            0x18,
            packet.as_slice(),
            Some(WiiSpeakerDataDisposition::DecodedWhileDisabled),
        ),
    ];
    for (id, payload, disposition) in reports {
        let expected = decoder.decode(id, payload);
        output(&fake, id, payload);
        controller.service(&mut |_| {}).unwrap();
        let replay = controller.read_host_output(cursor, 2).unwrap();
        assert!(replay.gap.is_none());
        assert_eq!(replay.counters.unstored_positions, 0);
        assert_eq!(replay.records[0].position.sequence, cursor.next_sequence);
        cursor = replay.next_cursor;

        if let Some((next, decoded)) = expected {
            decoder = next;
            assert_eq!(replay.records.len(), 1);
            let HostOutputKind::Accepted(HostOutputCommand::Hid { command, report }) =
                &replay.records[0].kind
            else {
                panic!("accepted speaker operation expected");
            };
            assert_eq!(command.rumble, payload[0] & 1 != 0);
            assert_eq!(report.wire()[0], id);
            assert_eq!(&report.wire()[1..], payload);
            assert_speaker_operation(command, decoded, disposition);
        } else if id == 0x16 {
            assert_eq!(replay.records.len(), 2);
            assert!(matches!(
                &replay.records[0].kind,
                HostOutputKind::Accepted(HostOutputCommand::Hid {
                    command: WiiRemoteHostCommand {
                        operation: Operation::Rumble,
                        ..
                    },
                    ..
                })
            ));
            assert!(matches!(
                &replay.records[1].kind,
                HostOutputKind::Diagnostic(HostOutputDiagnostic::HidPartRejected { .. })
            ));
        } else {
            assert_eq!(replay.records.len(), 1);
            assert!(matches!(
                &replay.records[0].kind,
                HostOutputKind::Diagnostic(HostOutputDiagnostic::HidRejected { .. })
            ));
        }
    }

    controller.close();
    assert_fresh_speaker_journal(&packet, &configure);
}

fn assert_speaker_operation(
    command: &WiiRemoteHostCommand,
    decoded: WiiSpeakerOutput,
    disposition: Option<WiiSpeakerDataDisposition>,
) {
    use WiiRemoteHostOperation as Operation;

    match decoded {
        WiiSpeakerOutput::Enable(control) => assert_eq!(
            command.operation,
            Operation::SpeakerEnable {
                enabled: control.enabled
            }
        ),
        WiiSpeakerOutput::Mute(control) => assert_eq!(
            command.operation,
            Operation::SpeakerMute {
                muted: control.muted
            }
        ),
        WiiSpeakerOutput::Configuration { configuration, .. } => assert_eq!(
            command.operation,
            Operation::SpeakerConfiguration { configuration }
        ),
        WiiSpeakerOutput::Data(data) => {
            let Operation::SpeakerData {
                configuration,
                disposition: actual,
                enabled,
                muted,
                length,
                samples,
                sample_count,
            } = command.operation
            else {
                panic!("speaker data expected");
            };
            assert_eq!(Some(actual), disposition);
            assert_eq!(actual, data.disposition);
            assert_eq!(configuration, data.configuration);
            assert_eq!(
                (enabled, muted, length),
                (data.enabled, data.muted, data.length)
            );
            assert_eq!(usize::from(sample_count), data.samples.len());
            assert_eq!(
                &samples[..usize::from(sample_count)],
                data.samples.as_slice()
            );
            assert!(samples[usize::from(sample_count)..].iter().all(|&s| s == 0));
        }
    }
}

fn assert_fresh_speaker_journal(packet: &[u8], configure: &[u8]) {
    use crate::host_output::{HostOutputCommand, HostOutputKind};
    use WiiRemoteHostOperation as Operation;

    let (mut recreated, other) = create(WiiEepromImage::default());
    let fresh = recreated.host_output_cursor().unwrap();
    output(&other, 0x18, packet);
    recreated.service(&mut |_| {}).unwrap();
    let replay = recreated.read_host_output(fresh, 1).unwrap();
    assert!(matches!(
        &replay.records[0].kind,
        HostOutputKind::Accepted(HostOutputCommand::Hid {
            command: WiiRemoteHostCommand {
                operation: Operation::SpeakerData {
                    enabled: false,
                    muted: false,
                    disposition: WiiSpeakerDataDisposition::Unconfigured,
                    sample_count: 0,
                    ..
                },
                ..
            },
            ..
        })
    ));

    // Configure again and compare the first decoded samples against a fresh
    // predictor, not just the initially unconfigured disposition.
    let mut reference = WiiSpeakerDecoder::default();
    for (id, payload) in [(0x14, &[5][..]), (0x16, configure)] {
        reference = reference.decode(id, payload).unwrap().0;
        output(&other, id, payload);
        recreated.service(&mut |_| {}).unwrap();
    }
    let cursor = recreated
        .read_host_output(replay.next_cursor, 2)
        .unwrap()
        .next_cursor;
    output(&other, 0x18, packet);
    recreated.service(&mut |_| {}).unwrap();
    let read = recreated.read_host_output(cursor, 1).unwrap();
    let HostOutputKind::Accepted(HostOutputCommand::Hid { command, .. }) = &read.records[0].kind
    else {
        panic!("accepted speaker data expected");
    };
    assert_speaker_operation(
        command,
        reference.decode(0x18, packet).unwrap().1,
        Some(WiiSpeakerDataDisposition::Decoded),
    );
}
