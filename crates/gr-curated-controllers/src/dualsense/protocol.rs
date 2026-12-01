//! Stateful USB personality shared by HID presentation and future USB adapters.
use super::{
    BTreeMap, DualSenseDefinition, DualSenseSessionState, NativeHidReportKey, ProviderFrame,
    RawReverseEvent, RealizationSessionId, common, dualsense_feature_responses_with_data,
    dualsense_hid_input_report,
};
use crate::host_output::{HostHidSubmission, HostOutputDiagnostic, Journal};
use gr_hid::{
    Command, Delivery, Error, Lifecycle, Protocol, Reply, ReplyError, Report, ReportType,
    RequestKind,
};

#[derive(Clone)]
#[allow(clippy::struct_excessive_bools)] // Independent session flags; transport is fixed at creation.
pub(crate) struct DualSenseUsbProtocol<
    R: crate::retained::OutputState = crate::retained::DualSenseOutputState,
> {
    retained: R,
    journal: Option<Journal<super::DualSenseHostCommand>>,
    features: BTreeMap<NativeHidReportKey, Vec<u8>>,
    sequence: u8,
    next_input: u64,
    active: bool,
    numbering_valid: bool,
    last_input: Option<Report>,
    bluetooth: bool,
    enhanced: bool,
}
impl DualSenseUsbProtocol {
    #[cfg(test)]
    pub(crate) fn new(identity: [u8; 6]) -> Self {
        Self::with_device_data(identity, None)
    }
    pub(crate) fn with_device_data(
        identity: [u8; 6],
        data: Option<super::DualSenseDeviceData>,
    ) -> Self {
        Self {
            features: dualsense_feature_responses_with_data(identity, data),
            retained: crate::retained::DualSenseOutputState::default(),
            journal: None,
            sequence: 1,
            next_input: 0,
            active: true,
            numbering_valid: true,
            last_input: None,
            bluetooth: false,
            enhanced: false,
        }
    }
    pub(crate) fn new_bluetooth(
        identity: [u8; 6],
        data: Option<super::DualSenseDeviceData>,
    ) -> Self {
        let mut protocol = Self::with_device_data(identity, data);
        protocol.bluetooth = true;
        // The feature values (including caller device data) are still the
        // same single source as USB. On the Bluetooth bus the last four bytes
        // of each feature are its CRC.
        protocol
            .features
            .retain(|key, _| matches!(key.report_id, 5 | 9 | 0x20));
        for wire in protocol.features.values_mut() {
            super::bluetooth::sign(super::bluetooth::FEATURE_SEED, wire);
        }
        protocol
    }
}
impl<R: crate::retained::OutputState> DualSenseUsbProtocol<R> {
    fn accept_output(report: &Report) -> Result<(), ReplyError> {
        if report.kind != ReportType::Output || report.id() != Some(2) {
            return Err(ReplyError::Unsupported);
        }
        // Descriptor-sized payload, or Linux's padded USB output structure.
        if !matches!(report.payload().len(), 47 | 62) {
            return Err(ReplyError::Invalid);
        }
        Ok(())
    }
    fn process_output(
        &mut self,
        submission: HostHidSubmission,
        report: &Report,
    ) -> (Result<Report, ReplyError>, bool) {
        let normalized = if self.bluetooth {
            super::bluetooth::normalized_output(report)
        } else {
            Self::accept_output(report).map(|()| report.clone())
        };
        let mut retained_failure = false;
        let result = normalized.and_then(|normalized| {
            crate::retained::OutputState::apply(&mut self.retained, &normalized)
                .inspect_err(|_| retained_failure = true)?;
            if self.bluetooth {
                self.enhanced = true;
            }
            Ok(normalized)
        });
        if let Some(journal) = &self.journal {
            match &result {
                Ok(normalized) => journal.hid_accepted(
                    submission,
                    report,
                    super::DualSenseHostCommand::decode(normalized),
                    crate::retained::OutputState::revision(&self.retained),
                    None,
                ),
                Err(error) => journal.hid_rejected(submission, report, *error),
            }
        }
        (result, retained_failure)
    }
    fn decode(report: &Report) -> RawReverseEvent {
        RawReverseEvent::HidOutput {
            report_id: report.id(),
            bytes: report.payload().to_vec(),
        }
    }
}
impl<R: crate::retained::OutputState> Protocol for DualSenseUsbProtocol<R> {
    type State = DualSenseSessionState;
    type Output = RawReverseEvent;
    fn neutral(&self) -> Self::State {
        DualSenseSessionState::default()
    }
    fn validate(&self, _: &Self::State) -> Result<(), Error> {
        Ok(())
    }
    #[allow(clippy::cast_possible_truncation)] // Device timestamp intentionally wraps at 32 bits.
    fn input(&mut self, state: &Self::State, now: u64) -> Result<Vec<Report>, Error> {
        if !self.numbering_valid {
            return Err(Error::Framing);
        }
        if !self.active {
            return Ok(Vec::new());
        }
        let mut sample = state.clone();
        sample.status.input_sequence = self.sequence;
        sample.status.sensor_timestamp = (now as u32).wrapping_mul(3);
        let report = if self.bluetooth {
            if self.enhanced {
                super::bluetooth::enhanced_input(&sample)
            } else {
                super::bluetooth::simple_input(&sample)
            }
        } else {
            let ProviderFrame::HidInput { report_id, bytes } = dualsense_hid_input_report(&sample)
            else {
                unreachable!()
            };
            Report::new(ReportType::Input, report_id, bytes)?
        };
        self.last_input = Some(report.clone());
        self.sequence = self.sequence.wrapping_add(1);
        // SDL describes an approximate 1 kHz Bluetooth sensor rate;
        // a virtual report schedule is not a measurement of physical timing.
        self.next_input = now.saturating_add(if self.bluetooth { 1000 } else { 4000 });
        Ok(vec![report])
    }
    fn deadline(&self) -> Option<u64> {
        self.active.then_some(self.next_input)
    }
    fn request(&mut self, kind: &RequestKind, _: u64) -> (Reply, Option<Self::Output>) {
        match kind {
            RequestKind::Get {
                kind: ReportType::Feature,
                id: Some(id),
            } => {
                let report = self
                    .features
                    .get(&NativeHidReportKey {
                        report_id: *id,
                        report_type: 0,
                    })
                    .and_then(|bytes| Report::from_wire(ReportType::Feature, true, bytes).ok())
                    .ok_or(ReplyError::Unsupported);
                if self.bluetooth && report.is_ok() {
                    // An enhanced Sony feature request is evidence that the
                    // host needs the full Bluetooth state layout.
                    self.enhanced = true;
                }
                (Reply::Get(report), None)
            }
            RequestKind::Get {
                kind: ReportType::Input,
                id: Some(id),
            } if *id
                == if self.bluetooth && self.enhanced {
                    0x31
                } else {
                    1
                } =>
            {
                (
                    Reply::Get(
                        self.last_input
                            .clone()
                            .filter(|report| report.id() == Some(*id))
                            .ok_or(ReplyError::Unsupported),
                    ),
                    None,
                )
            }
            RequestKind::Get { .. } => (Reply::Get(Err(ReplyError::Unsupported)), None),
            RequestKind::Set(report) => {
                match self.process_output(HostHidSubmission::SetReport, report).0 {
                    Ok(normalized) => (Reply::Set(Ok(())), Some(Self::decode(&normalized))),
                    Err(error) => (Reply::Set(Err(error)), None),
                }
            }
        }
    }
    fn output(&mut self, report: Report, _: u64) -> Result<Option<Self::Output>, Error> {
        let (result, retained_failure) = self.process_output(HostHidSubmission::Output, &report);
        match result {
            Ok(normalized) => Ok(Some(Self::decode(&normalized))),
            Err(_) if retained_failure => Err(Error::InvalidState),
            Err(_) if self.bluetooth => Ok(None),
            // Preserve the USB compatibility observation for invalid reports.
            Err(_) => Ok(Some(Self::decode(&report))),
        }
    }
    fn lifecycle(&mut self, event: Lifecycle, now: u64) -> Option<Self::Output> {
        match event {
            Lifecycle::Start {
                numbered_input,
                numbered_output,
                numbered_feature,
            } => {
                self.numbering_valid = numbered_input && numbered_output && numbered_feature;
                self.active = true;
                self.next_input = now;
            }
            Lifecycle::Stop => self.active = false,
            Lifecycle::Open | Lifecycle::Close => {}
        }

        if let Some(journal) = &self.journal {
            journal.diagnostic(HostOutputDiagnostic::HidLifecycle(event));
        }
        Some(RawReverseEvent::HidLifecycle(event))
    }
    fn delivered(&mut self, _: &Command, _: Delivery) {}
}

impl common::HidDriver for DualSenseDefinition {
    type HostCommand = crate::dualsense::DualSenseHostCommand;
    const JOURNAL_LIMITS: Option<crate::host_output::FamilyJournalLimits> =
        Some(crate::host_output::FamilyJournalLimits {
            records: 128,
            bytes: 16384,
            record_bytes: 160,
            batch: 32,
            hid_wire_bytes: 78,
        });

    fn attach_journal(
        protocol: &mut Self::Hid,
        journal: crate::host_output::Journal<Self::HostCommand>,
    ) {
        protocol.journal = Some(journal);
    }

    fn transition_inputs(previous: &Self::State, next: &mut Self::State) {
        next.transition_inputs(previous);
    }
    fn open_native(
        &self,
        request: gr_realization_api::ProviderOpenRequest,
        association: &mut crate::ControllerAssociation,
    ) -> Result<Box<dyn gr_realization_api::NativeProviderSession>, gr_realization_api::ProviderError>
    {
        crate::sony_evdev::open_native(request, association)
    }
    fn neutralize_state(state: &mut Self::State) {
        state.inputs = super::DualSenseInputs::default();
    }

    type Hid = DualSenseUsbProtocol;
    fn hid_identity(&self) -> Result<[u8; 6], gr_realization_api::ProviderError> {
        common::creation_identity()
    }
    fn hid_protocol(&self, _: RealizationSessionId, identity: [u8; 6]) -> Self::Hid {
        DualSenseUsbProtocol::with_device_data(identity, self.device_data)
    }
    fn hid_protocol_for_target(
        &self,
        session: RealizationSessionId,
        identity: [u8; 6],
        target: gr_realization_api::RealizationTarget,
    ) -> Self::Hid {
        if target == gr_realization_api::RealizationTarget::LINUX_UHID_BLUETOOTH {
            DualSenseUsbProtocol::new_bluetooth(identity, self.device_data)
        } else {
            self.hid_protocol(session, identity)
        }
    }
}

impl<R: crate::retained::OutputState> crate::retained::RetainedProtocol
    for DualSenseUsbProtocol<R>
{
    type Outputs = R;
    fn retained(&self) -> &Self::Outputs {
        &self.retained
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BatteryLevel;
    use crate::common::HidDriver;
    #[test]
    fn bluetooth_initial_neutral_then_required_feature_replies_enable_full_mode() {
        use crate::dualsense::{DualSenseIdentity, bluetooth};
        let identity = DualSenseIdentity::generate().expect("OS entropy for test instance");
        let mut protocol = DualSenseUsbProtocol::new_bluetooth(identity.bytes(), None);
        let initial = protocol.input(&protocol.neutral(), 0).unwrap().remove(0);
        assert_eq!(initial.id(), Some(1));
        assert_eq!(initial.wire().len(), 10);
        assert_eq!(protocol.deadline(), Some(1000));
        for (id, len) in [(5, 41), (9, 20), (0x20, 64)] {
            let (reply, event) = protocol.request(
                &RequestKind::Get {
                    kind: ReportType::Feature,
                    id: Some(id),
                },
                0,
            );
            assert!(event.is_none());
            let Reply::Get(Ok(report)) = reply else {
                panic!("required Bluetooth feature was refused");
            };
            assert_eq!(report.wire().len(), len);
            assert!(bluetooth::valid(bluetooth::FEATURE_SEED, &report.wire()));
            assert_eq!(report.id(), Some(id));
        }
        let full = protocol.input(&protocol.neutral(), 1000).unwrap().remove(0);
        assert_eq!(full.id(), Some(0x31));
        assert_eq!(full.wire().len(), 78);
        assert!(bluetooth::valid(bluetooth::INPUT_SEED, &full.wire()));
        assert_eq!(
            protocol
                .request(
                    &RequestKind::Get {
                        kind: ReportType::Input,
                        id: Some(0x31)
                    },
                    1000,
                )
                .0,
            Reply::Get(Ok(full))
        );
        assert_eq!(
            protocol
                .request(
                    &RequestKind::Get {
                        kind: ReportType::Feature,
                        id: Some(0x03)
                    },
                    0,
                )
                .0,
            Reply::Get(Err(ReplyError::Unsupported))
        );
    }

    #[test]
    fn bluetooth_output_crc_rejects_bad_host_writes_and_retains_leds_and_trigger_data() {
        use crate::dualsense::{DualSenseIdentity, bluetooth};
        let identity = DualSenseIdentity::generate().unwrap();
        let mut protocol = DualSenseUsbProtocol::new_bluetooth(identity.bytes(), None);
        let mut wire = vec![0u8; 78];
        wire[0] = 0x31;
        wire[2] = 0x10; // kernel's fixed tag
        let common = 3;
        wire[common] = 0x0d; // compatible rumble + two trigger slots
        wire[common + 1] = 0x14; // player/RGB valid
        wire[common + 2] = 33;
        wire[common + 3] = 44;
        wire[common + 10..common + 21].copy_from_slice(&[7; 11]);
        wire[common + 21..common + 32].copy_from_slice(&[9; 11]);
        wire[common + 43] = 0x12;
        wire[common + 44..common + 47].copy_from_slice(&[10, 20, 30]);
        bluetooth::sign(bluetooth::OUTPUT_SEED, &mut wire);
        let report = Report::from_wire(ReportType::Output, true, &wire).unwrap();
        let (ok, emitted) = protocol.request(&RequestKind::Set(report), 0);
        assert_eq!(ok, Reply::Set(Ok(())));
        let RawReverseEvent::HidOutput {
            report_id: Some(2),
            bytes,
        } = emitted.unwrap()
        else {
            panic!("Bluetooth host output must decode through common typed output");
        };
        assert_eq!(&bytes[44..47], &[10, 20, 30]);
        assert_eq!(protocol.retained.motors, Some([44, 33]));
        assert_eq!(protocol.retained.left_trigger, Some([9; 11]));
        assert_eq!(protocol.retained.right_trigger, Some([7; 11]));
        assert_eq!(protocol.retained.player_leds, Some(0x12));
        assert_eq!(protocol.retained.lightbar_rgb, Some([10, 20, 30]));
        let accepted = protocol.retained.clone();
        let mut bad = wire;
        bad[common + 43] ^= 1;
        let bad = Report::from_wire(ReportType::Output, true, &bad).unwrap();
        assert_eq!(
            protocol.request(&RequestKind::Set(bad.clone()), 1).0,
            Reply::Set(Err(ReplyError::Invalid))
        );
        assert_eq!(protocol.retained, accepted);
        assert!(protocol.output(bad, 2).unwrap().is_none());
        assert_eq!(protocol.retained, accepted);
    }

    fn typed_output(event: Option<RawReverseEvent>) -> crate::dualsense::DualSenseHidOutput {
        let Some(RawReverseEvent::HidOutput {
            report_id: Some(2),
            bytes,
        }) = event
        else {
            panic!("expected normalized report 2");
        };
        // Same decoder used by DualSenseController::service for HID output.
        crate::dualsense::decode_dualsense_hid_output(Some(2), bytes)
    }

    fn assert_typed_motor_and_led_fields(
        output: &crate::dualsense::DualSenseHidOutput,
        common: &[u8; 47],
    ) {
        use crate::dualsense::{DualSenseHidOutput, DualSenseMuteLed};

        let DualSenseHidOutput::UsbOutput {
            raw,
            right_motor,
            left_motor,
            mute_button_led,
            led_brightness,
            lightbar_setup,
            release_leds,
            player_leds,
            player_led_instant,
            lightbar_rgb,
            ..
        } = output
        else {
            panic!("expected typed common output");
        };
        let (flag0, flag1, flag2) = (common[0], common[1], common[38]);
        let vibration = flag0 & 0x01 != 0 || flag2 & 0x04 != 0;
        assert_eq!(raw.as_slice(), common.as_slice());
        assert_eq!(*right_motor, vibration.then_some(0x33));
        assert_eq!(*left_motor, vibration.then_some(0x44));
        assert_eq!(
            *mute_button_led,
            (flag1 & 1 != 0).then_some(DualSenseMuteLed::Pulse)
        );
        assert_eq!(*led_brightness, 0xa5);
        assert_eq!(*lightbar_setup, (flag2 & 2 != 0).then_some(2));
        assert_eq!(*release_leds, (flag1 & 8 != 0).then_some(true));
        assert_eq!(*player_leds, (flag1 & 0x10 != 0).then_some(0x15));
        assert_eq!(*player_led_instant, (flag1 & 0x10 != 0).then_some(true));
        assert_eq!(*lightbar_rgb, (flag1 & 4 != 0).then_some([10, 20, 30]));
    }

    fn assert_bluetooth_typed_output_matches_usb(header: &[u8]) {
        use crate::dualsense::{DualSenseTriggerEffect, DualSenseTriggerEffectUpdate, bluetooth};

        let identity = [0x02, 1, 2, 3, 4, 5];
        let mut bt = DualSenseUsbProtocol::new_bluetooth(identity, None);
        let mut usb = DualSenseUsbProtocol::new(identity);
        let right_raw = [0x25, 0x03, 0, 7, 0, 0, 0, 0, 0, 0, 0];
        let left_raw = [0x06, 15, 63, 128, 0, 0, 0, 0, 0, 0, 0];

        // Both sides independently valid or absent, legacy and v2 vibration,
        // and nonzero motor/LED bytes even when their validity bits are clear.
        for (flag0, flag1, flag2) in [
            (0x0d, 0x1d, 0x02),
            (0x04, 0, 0x04),
            (0x08, 0x1d, 0),
            (0, 0, 0),
        ] {
            let mut common = [0; 47];
            common[..4].copy_from_slice(&[flag0, flag1, 0x33, 0x44]);
            common[8] = 2;
            common[10..21].copy_from_slice(&right_raw);
            common[21..32].copy_from_slice(&left_raw);
            common[38] = flag2;
            common[41..47].copy_from_slice(&[2, 0xa5, 0x35, 10, 20, 30]);

            let usb_report = Report::new(ReportType::Output, Some(2), common.to_vec()).unwrap();
            let mut wire = [0; bluetooth::ENHANCED_LENGTH];
            wire[..header.len()].copy_from_slice(header);
            wire[header.len()..header.len() + common.len()].copy_from_slice(&common);
            bluetooth::sign(bluetooth::OUTPUT_SEED, &mut wire);
            let bt_report = Report::from_wire(ReportType::Output, true, &wire).unwrap();

            let expected = typed_output(usb.output(usb_report.clone(), 0).unwrap());
            let actual = typed_output(bt.output(bt_report.clone(), 0).unwrap());
            assert_eq!(actual, expected);
            assert_eq!(bt.retained, usb.retained);

            let right_valid = flag0 & 0x04 != 0;
            let left_valid = flag0 & 0x08 != 0;
            assert_eq!(
                actual.trigger_effects(),
                Some((
                    DualSenseTriggerEffectUpdate {
                        valid: right_valid,
                        raw: right_raw,
                        effect: right_valid.then_some(DualSenseTriggerEffect::Weapon {
                            start_zone: 0,
                            end_zone: 1,
                            strength: 8,
                        }),
                    },
                    DualSenseTriggerEffectUpdate {
                        valid: left_valid,
                        raw: left_raw,
                        effect: left_valid.then_some(DualSenseTriggerEffect::Unknown {
                            mode: 0x06,
                            raw: left_raw,
                        }),
                    },
                ))
            );
            assert_typed_motor_and_led_fields(&actual, &common);

            let (usb_reply, usb_event) = usb.request(&RequestKind::Set(usb_report), 1);
            let (bt_reply, bt_event) = bt.request(&RequestKind::Set(bt_report), 1);
            assert_eq!(usb_reply, Reply::Set(Ok(())));
            assert_eq!(bt_reply, usb_reply);
            assert_eq!(typed_output(usb_event), actual);
            assert_eq!(typed_output(bt_event), actual);
            assert_eq!(bt.retained, usb.retained);

            let accepted = bt.retained.clone();
            wire[header.len() + 44] ^= 1; // Change RGB without re-signing.
            let bad = Report::from_wire(ReportType::Output, true, &wire).unwrap();
            assert!(bt.output(bad.clone(), 2).unwrap().is_none());
            assert_eq!(bt.retained, accepted);
            let (reply, event) = bt.request(&RequestKind::Set(bad), 3);
            assert_eq!(reply, Reply::Set(Err(ReplyError::Invalid)));
            assert!(event.is_none());
            assert_eq!(bt.retained, accepted);
        }
    }

    #[test]
    fn bluetooth_linux_typed_output_matches_usb() {
        assert_bluetooth_typed_output_matches_usb(&[0x31, 0x00, 0x10]);
    }

    #[test]
    fn bluetooth_sdl_typed_output_matches_usb() {
        assert_bluetooth_typed_output_matches_usb(&[0x31, 0x02]);
    }

    #[test]
    fn bluetooth_two_instances_have_independent_creation_owned_feature_identity() {
        use crate::dualsense::{DualSenseIdentity, bluetooth};
        let first = DualSenseIdentity::generate().unwrap();
        let second = DualSenseIdentity::generate().unwrap();
        assert_ne!(first, second);
        assert_ne!(first.unique_id(), second.unique_id());
        let mut a = DualSenseUsbProtocol::new_bluetooth(first.bytes(), None);
        let mut b = DualSenseUsbProtocol::new_bluetooth(second.bytes(), None);
        let get = RequestKind::Get {
            kind: ReportType::Feature,
            id: Some(9),
        };
        let first_reply = a.request(&get, 0).0;
        assert_ne!(first_reply, b.request(&get, 0).0);
        assert_eq!(first_reply, a.request(&get, 1).0);
        let Reply::Get(Ok(ref report)) = first_reply else {
            unreachable!()
        };
        assert!(bluetooth::valid(bluetooth::FEATURE_SEED, &report.wire()));

        // The original USB personality remains independent of BT CRC/framing.
        let mut usb = DualSenseUsbProtocol::new(first.bytes());
        let Reply::Get(Ok(usb_feature)) = usb.request(&get, 0).0 else {
            unreachable!()
        };
        assert_eq!(usb_feature.wire().len(), 20);
        assert_ne!(usb_feature.wire(), report.wire());
        assert_eq!(usb.input(&usb.neutral(), 0).unwrap()[0].id(), Some(1));
    }

    #[test]
    fn pairing_identity_is_creation_owned_and_stable_across_requests() {
        let get = RequestKind::Get {
            kind: ReportType::Feature,
            id: Some(9),
        };
        for session in [7, 7 + (1 << 16)] {
            let driver = DualSenseDefinition::default();
            let mut first = driver.hid_protocol(RealizationSessionId(session), [2, 1, 2, 3, 4, 5]);
            let mut second = driver.hid_protocol(RealizationSessionId(session), [2, 1, 2, 3, 4, 6]);
            let reply = first.request(&get, 0).0;
            assert_ne!(reply, second.request(&get, 0).0);
            for now in [1, 100, 10000] {
                assert_eq!(first.request(&get, now).0, reply);
            }
        }
    }

    fn fixture(text: &str) -> Vec<u8> {
        text.trim()
            .as_bytes()
            .chunks_exact(2)
            .map(|b| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap())
            .collect()
    }
    #[test]
    fn independent_corpus_neutral_and_cross_match_both_adapter_wire_boundaries() {
        for (cross, bytes) in [
            (
                false,
                include_str!("../../../../tests/fixtures/protocol-research/ds-neutral.hex"),
            ),
            (
                true,
                include_str!("../../../../tests/fixtures/protocol-research/ds-cross.hex"),
            ),
        ] {
            let mut p = DualSenseUsbProtocol::new([2, 1, 2, 3, 4, 5]);
            p.sequence = 0;
            let mut state = p.neutral();
            state.inputs.face[0] = cross;
            state.status.battery.set_exposed(true);
            state
                .status
                .battery
                .set_level(BatteryLevel::new(0).unwrap());
            let logical = p.input(&state, 0).unwrap().remove(0);
            let expected = fixture(bytes);
            assert_eq!(logical.wire(), expected);
            // UHID INPUT2 data and USB interrupt data both contain the logical ID once.
            let uhid_data = Report::from_wire(ReportType::Input, true, &expected).unwrap();
            assert_eq!(uhid_data, logical);
            assert_eq!(logical.id(), Some(1));
            assert_eq!(logical.payload(), &expected[1..]);
        }
    }
    #[test]
    fn report_classes_and_declared_features_have_exact_success_or_error() {
        let mut p = DualSenseUsbProtocol::new([2, 1, 2, 3, 4, 5]);
        for id in [
            5, 8, 9, 10, 32, 33, 34, 128, 129, 130, 131, 132, 133, 160, 224, 240, 241, 242, 244,
            245,
        ] {
            for kind in [ReportType::Input, ReportType::Output, ReportType::Feature] {
                let (reply, output) = p.request(&RequestKind::Get { kind, id: Some(id) }, 0);
                let expected = if kind == ReportType::Feature {
                    p.features
                        .get(&NativeHidReportKey {
                            report_id: id,
                            report_type: 0,
                        })
                        .map(|b| Report::from_wire(kind, true, b).unwrap())
                        .ok_or(ReplyError::Unsupported)
                } else {
                    Err(ReplyError::Unsupported)
                };
                assert_eq!(reply, Reply::Get(expected));
                assert!(output.is_none());
                let (reply, output) = p.request(
                    &RequestKind::Set(Report::new(kind, Some(id), vec![]).unwrap()),
                    0,
                );
                assert_eq!(reply, Reply::Set(Err(ReplyError::Unsupported)));
                assert!(output.is_none());
            }
        }
        for len in [0, 46, 47, 48, 62, 63] {
            let (reply, output) = p.request(
                &RequestKind::Set(Report::new(ReportType::Output, Some(2), vec![0; len]).unwrap()),
                0,
            );
            let valid = matches!(len, 47 | 62);
            assert_eq!(
                reply,
                Reply::Set(if valid {
                    Ok(())
                } else {
                    Err(ReplyError::Invalid)
                })
            );
            assert_eq!(output.is_some(), valid);
        }
    }
    #[test]
    fn autonomous_timestamp_wrap_stop_start_and_reopen() {
        let mut p = DualSenseUsbProtocol::new([2, 1, 2, 3, 4, 5]);
        let state = p.neutral();
        p.sequence = 255;
        let a = p.input(&state, u64::from(u32::MAX)).unwrap().remove(0);
        assert_eq!(a.payload()[6], 255);
        let b = p
            .input(&state, u64::from(u32::MAX) + 4000)
            .unwrap()
            .remove(0);
        assert_eq!(b.payload()[6], 0);
        assert_eq!(
            u32::from_le_bytes(b.payload()[27..31].try_into().unwrap()),
            11997
        );
        p.lifecycle(Lifecycle::Close, 0);
        p.lifecycle(Lifecycle::Open, 0);
        assert!(p.deadline().is_some());
        p.lifecycle(Lifecycle::Stop, 0);
        assert!(p.input(&state, 0).unwrap().is_empty());
        assert_eq!(p.deadline(), None);
        p.lifecycle(
            Lifecycle::Start {
                numbered_input: true,
                numbered_output: true,
                numbered_feature: true,
            },
            7,
        );
        assert_eq!(p.deadline(), Some(7));
    }
}
