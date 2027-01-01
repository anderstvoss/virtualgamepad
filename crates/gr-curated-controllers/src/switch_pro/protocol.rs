use super::{
    RawReverseEvent, RealizationSessionId, SwitchProDefinition, SwitchProIdentity, SwitchProInputs,
    SwitchProSpiImage, SwitchProStatus, common, switch_frame, switch_simple_frame,
    switch_subcommand_reply, switch_usb_reply,
};
use crate::host_output::{
    HostHidPartialRejection, HostHidSubmission, HostOutputDiagnostic, Journal,
};
use gr_hid::{
    Command, Delivery, Error, Lifecycle, Protocol, Reply, ReplyError, Report, ReportType,
    RequestKind,
};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SwitchHidTransport {
    Usb,
    Bluetooth,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ImuActivation {
    #[default]
    Disabled,
    Enabled,
}
impl ImuActivation {
    const fn is_enabled(self) -> bool {
        matches!(self, Self::Enabled)
    }
}

#[derive(Clone)]
pub(crate) struct SwitchUsbProtocol {
    identity: SwitchProIdentity,
    spi_image: SwitchProSpiImage,
    retained: crate::retained::SwitchProOutputState,
    journal: Option<Journal<super::SwitchProHostCommand>>,
    state: (SwitchProInputs, SwitchProStatus),
    pub(crate) timer: u8,
    pub(crate) stream_enabled: bool,
    imu_activation: ImuActivation,
    pending: VecDeque<Report>,
    next: Option<u64>,
    active: bool,
    valid: bool,
    transport: SwitchHidTransport,
}
impl SwitchUsbProtocol {
    fn new(identity: SwitchProIdentity, spi_image: SwitchProSpiImage, bluetooth: bool) -> Self {
        Self {
            identity,
            spi_image,
            state: <(SwitchProInputs, SwitchProStatus)>::default(),
            retained: crate::retained::SwitchProOutputState::default(),
            journal: None,
            timer: 0,
            stream_enabled: false,
            imu_activation: ImuActivation::Disabled,
            pending: VecDeque::new(),
            next: Some(0),
            active: true,
            valid: true,
            transport: if bluetooth {
                SwitchHidTransport::Bluetooth
            } else {
                SwitchHidTransport::Usb
            },
        }
    }
    fn is_bluetooth(&self) -> bool {
        self.transport == SwitchHidTransport::Bluetooth
    }
    pub(super) const fn imu_enabled(&self) -> bool {
        self.imu_activation.is_enabled()
    }
    fn process(&mut self, report: &Report, now: u64) -> Result<(), ReplyError> {
        let mut next = self.clone();
        next.process_inner(report, now)?;
        crate::retained::OutputState::apply(&mut next.retained, report)?;
        *self = next;
        Ok(())
    }
    fn process_inner(&mut self, report: &Report, now: u64) -> Result<(), ReplyError> {
        if report.kind != ReportType::Output {
            return Err(ReplyError::Unsupported);
        }
        let bytes = report.payload();
        if bytes.len() > if self.is_bluetooth() { 48 } else { 63 } {
            return Err(ReplyError::Invalid);
        }
        if self.pending.len() == 31 {
            return Err(ReplyError::Busy);
        }
        match report.id() {
            Some(0x80) if !self.is_bluetooth() && !bytes.is_empty() => {
                self.pending
                    .push_back(common::logical_input(switch_usb_reply(
                        bytes[0],
                        self.identity,
                    )));
            }
            Some(1) if bytes.len() >= 10 => {
                if self.is_bluetooth()
                    && (matches!(bytes[9], 0x20..=0x22)
                        || (bytes[9] == 0x03 && !matches!(bytes.get(10), Some(&0x30 | &0x3f))))
                {
                    // Only source-defined simple/full input mode is available.
                    // Pro-specific MCU behavior is unverified; no successful
                    // NFC/IR MCU or unsupported report-mode response is invented.
                    return Err(ReplyError::Unsupported);
                }
                let (reply, enable) = switch_subcommand_reply(
                    &self.state,
                    bytes[9],
                    &bytes[10..],
                    self.identity,
                    &self.spi_image,
                );
                if self.is_bluetooth() && bytes[9] == 0x03 && bytes.get(10) == Some(&0x3f) {
                    self.stream_enabled = false;
                } else {
                    self.stream_enabled |= enable;
                }
                if bytes[9] == 0x40 {
                    if let Some(value) = bytes.get(10) {
                        self.imu_activation = match *value {
                            0 => ImuActivation::Disabled,
                            _ => ImuActivation::Enabled,
                        };
                    }
                }
                self.pending.push_back(common::logical_input(reply));
            }
            Some(0x10) if bytes.len() >= 9 => {} // Rumble-only report; typed raw output preserved.
            Some(0x80 | 1 | 0x10) => return Err(ReplyError::Invalid),
            _ => return Err(ReplyError::Unsupported),
        }
        self.next = Some(now);
        Ok(())
    }
    fn record(
        &self,
        submission: HostHidSubmission,
        report: &Report,
        result: Result<(), ReplyError>,
    ) {
        use super::{
            SwitchProHomeLight, SwitchProHostCommand as Command,
            SwitchProHostSubcommand as Operation, SwitchProRumble,
        };

        let Some(journal) = &self.journal else { return };
        if let Err(error) = result {
            journal.hid_rejected(submission, report, error);
            return;
        }
        let bytes = report.payload();
        let (command, rejection) = if report.id() == Some(0x80) {
            (Command::UsbHandshake { command: bytes[0] }, None)
        } else {
            let rumble = SwitchProRumble {
                packet_counter: bytes[0],
                left: bytes[1..5].try_into().expect("validated motor word"),
                right: bytes[5..9].try_into().expect("validated motor word"),
            };
            if report.id() == Some(0x10) {
                (Command::Rumble(rumble), None)
            } else {
                let subcommand = bytes[9];
                let arguments = &bytes[10..];
                let operation = match (subcommand, arguments) {
                    (0x02, _) => Ok(Operation::DeviceInfo),
                    (0x03, [mode @ 0x30, ..]) => Ok(Operation::ReportMode { mode: *mode }),
                    (0x03, [mode @ 0x3f, ..]) if self.is_bluetooth() => {
                        Ok(Operation::ReportMode { mode: *mode })
                    }
                    (0x04, _) => Ok(Operation::TriggerElapsed),
                    (0x10, [a, b, c, d, length, ..]) => Ok(Operation::SpiRead {
                        address: u32::from_le_bytes([*a, *b, *c, *d]),
                        length: *length,
                    }),
                    (0x21, _) => Ok(Operation::UsbMcuConfiguration),
                    (0x30, [mask, ..]) => Ok(Operation::PlayerLights { mask: *mask }),
                    (0x38, mini_cycle) if mini_cycle.len() >= 5 => {
                        let mini_cycle: [u8; 5] =
                            mini_cycle[..5].try_into().expect("checked mini-cycle");
                        Ok(Operation::HomeLight(SwitchProHomeLight {
                            brightness: mini_cycle[1] >> 4,
                            mini_cycle,
                        }))
                    }
                    (0x40, [enabled, ..]) => Ok(Operation::Imu {
                        enabled: *enabled != 0,
                    }),
                    (0x48, [enabled @ (0 | 1), ..]) => Ok(Operation::Vibration {
                        enabled: *enabled != 0,
                    }),
                    (0x03 | 0x10 | 0x30 | 0x38 | 0x40 | 0x48, _) => Err(ReplyError::Invalid),
                    _ => Err(ReplyError::Unsupported),
                };
                match operation {
                    Ok(operation) => (Command::Subcommand { rumble, operation }, None),
                    Err(error) => (
                        Command::Rumble(rumble),
                        Some(HostHidPartialRejection::SwitchSubcommand { subcommand, error }),
                    ),
                }
            }
        };
        journal.hid_accepted(
            submission,
            report,
            command,
            Some(self.retained.revision),
            rejection,
        );
    }
    fn observation(report: &Report) -> RawReverseEvent {
        RawReverseEvent::HidOutput {
            report_id: report.id(),
            bytes: report.payload().to_vec(),
        }
    }
}
impl Protocol for SwitchUsbProtocol {
    type State = (SwitchProInputs, SwitchProStatus);
    type Output = RawReverseEvent;
    fn neutral(&self) -> Self::State {
        <(SwitchProInputs, SwitchProStatus)>::default()
    }
    fn validate(&self, _: &Self::State) -> Result<(), Error> {
        Ok(())
    }
    fn input(&mut self, state: &Self::State, now: u64) -> Result<Vec<Report>, Error> {
        if !self.valid {
            return Err(Error::Framing);
        }
        if !self.active {
            return Ok(vec![]);
        }
        self.state = state.clone();
        self.state.1.timer = self.timer;
        self.state.1.stream_enabled = self.stream_enabled;
        self.state.1.imu_enabled = self.imu_activation.is_enabled();
        let mut reports: Vec<_> = self.pending.drain(..).collect();
        reports.push(common::logical_input(
            if self.is_bluetooth() && !self.stream_enabled {
                switch_simple_frame(&self.state)
            } else {
                switch_frame(&self.state)
            },
        ));
        self.timer = self.timer.wrapping_add(1);
        self.next = self.stream_enabled.then_some(now.saturating_add(4000));
        Ok(reports)
    }
    fn deadline(&self) -> Option<u64> {
        self.next
    }
    fn request(&mut self, kind: &RequestKind, now: u64) -> (Reply, Option<Self::Output>) {
        match kind {
            RequestKind::Get { .. } => (Reply::Get(Err(ReplyError::Unsupported)), None),
            RequestKind::Set(report) => {
                let result = self.process(report, now);
                self.record(HostHidSubmission::SetReport, report, result);
                let output = result.is_ok().then(|| Self::observation(report));
                (Reply::Set(result), output)
            }
        }
    }
    fn output(&mut self, report: Report, now: u64) -> Result<Option<Self::Output>, Error> {
        let result = self.process(&report, now);
        self.record(HostHidSubmission::Output, &report, result);
        if result == Err(ReplyError::Busy) {
            return Err(Error::Transport);
        }
        Ok(Some(Self::observation(&report)))
    }
    fn lifecycle(&mut self, event: Lifecycle, now: u64) -> Option<Self::Output> {
        match event {
            Lifecycle::Start {
                numbered_input,
                numbered_output,
                numbered_feature,
            } => {
                self.valid = numbered_input && numbered_output && !numbered_feature;
                self.active = true;
                self.imu_activation = ImuActivation::Disabled;
                self.next = Some(now);
            }
            Lifecycle::Stop => {
                self.active = false;
                self.next = None;
                self.pending.clear();
            }
            Lifecycle::Open | Lifecycle::Close => {}
        }

        if let Some(journal) = &self.journal {
            journal.diagnostic(HostOutputDiagnostic::HidLifecycle(event));
        }
        Some(RawReverseEvent::HidLifecycle(event))
    }
    fn delivered(&mut self, _: &Command, _: Delivery) {}
}
impl common::HidDriver for SwitchProDefinition {
    type HostCommand = super::SwitchProHostCommand;
    const JOURNAL_LIMITS: Option<crate::host_output::FamilyJournalLimits> =
        Some(crate::host_output::FamilyJournalLimits {
            records: 128,
            bytes: 12288,
            record_bytes: 144,
            batch: 32,
            hid_wire_bytes: 64,
        });

    fn attach_journal(
        protocol: &mut Self::Hid,
        journal: crate::host_output::Journal<Self::HostCommand>,
    ) {
        protocol.journal = Some(journal);
    }

    fn transition_inputs(previous: &Self::State, next: &mut Self::State) {
        next.1 = previous.1;
        if next.0.motion != previous.0.motion {
            next.1.timer = next.1.timer.wrapping_add(1);
        }
    }
    fn neutralize_state(state: &mut Self::State) {
        state.0 = SwitchProInputs::default();
    }

    type Hid = SwitchUsbProtocol;
    fn hid_protocol(&self, _: RealizationSessionId, identity: [u8; 6]) -> Self::Hid {
        SwitchUsbProtocol::new(SwitchProIdentity(identity), self.spi_image.clone(), false)
    }
    fn hid_protocol_for_target(
        &self,
        _: RealizationSessionId,
        identity: [u8; 6],
        target: gr_realization_api::RealizationTarget,
    ) -> Self::Hid {
        SwitchUsbProtocol::new(
            SwitchProIdentity(identity),
            self.spi_image.clone(),
            target == gr_realization_api::RealizationTarget::LINUX_UHID_BLUETOOTH,
        )
    }
}

impl crate::retained::RetainedProtocol for SwitchUsbProtocol {
    type Outputs = crate::retained::SwitchProOutputState;
    fn retained(&self) -> &Self::Outputs {
        &self.retained
    }
}

#[cfg(test)]
mod bluetooth_tests {
    use super::*;
    use gr_hid::{Reply, Report, ReportType, RequestKind};

    fn identity(index: u32) -> SwitchProIdentity {
        SwitchProIdentity(common::test_address(index))
    }
    fn subcommand(id: u8, args: &[u8]) -> Report {
        let mut payload = vec![0; 10];
        payload[9] = id;
        payload.extend_from_slice(args);
        Report::new(ReportType::Output, Some(1), payload).unwrap()
    }
    #[test]
    fn neutral_simple_report_first_then_host_selected_full_and_back() {
        let mut protocol = SwitchUsbProtocol::new(identity(1), SwitchProSpiImage::default(), true);
        let neutral = protocol.input(&Default::default(), 0).unwrap();
        assert_eq!(neutral.len(), 1);
        assert_eq!(neutral[0].id(), Some(0x3f));
        assert_eq!(
            neutral[0].payload(),
            &[0, 0, 8, 0, 0x80, 0, 0x80, 0, 0x80, 0, 0x80]
        );
        assert!(!protocol.stream_enabled);
        let (ack, event) = protocol.request(&RequestKind::Set(subcommand(0x03, &[0x30])), 4);
        assert_eq!(ack, Reply::Set(Ok(())));
        assert!(event.is_some());
        let full = protocol.input(&Default::default(), 5).unwrap();
        assert_eq!(full.len(), 2);
        assert_eq!(full[0].id(), Some(0x21));
        assert_eq!((full[0].payload()[12], full[0].payload()[13]), (0x80, 0x03));
        assert_eq!(full[1].id(), Some(0x30));
        assert_eq!(full[1].payload().len(), 63);
        assert_eq!(full[1].payload()[1], 0x80); // full battery; Pro Bluetooth connection bits
        assert!(protocol.stream_enabled);
        assert_eq!(
            protocol
                .request(&RequestKind::Set(subcommand(0x03, &[0x3f])), 6)
                .0,
            Reply::Set(Ok(()))
        );
        let simple_again = protocol.input(&Default::default(), 7).unwrap();
        assert_eq!(simple_again[1].id(), Some(0x3f));
    }

    #[test]
    fn bluetooth_rejects_usb_handshake_and_unverified_mcu_without_pending_replies() {
        let mut bt = SwitchUsbProtocol::new(identity(1), SwitchProSpiImage::default(), true);
        let usb_command = Report::new(ReportType::Output, Some(0x80), vec![0x02]).unwrap();
        assert_eq!(bt.process_inner(&usb_command, 0), Err(ReplyError::Invalid));
        let mcu = subcommand(0x21, &[0x01]);
        assert_eq!(bt.process_inner(&mcu, 0), Err(ReplyError::Unsupported));
        assert_eq!(
            bt.process_inner(&subcommand(0x03, &[0x31]), 0),
            Err(ReplyError::Unsupported)
        );
        let mcu_output = Report::new(ReportType::Output, Some(0x11), vec![0; 9]).unwrap();
        assert_eq!(
            bt.process_inner(&mcu_output, 0),
            Err(ReplyError::Unsupported)
        );
        assert!(bt.pending.is_empty());
        let mut usb = SwitchUsbProtocol::new(identity(1), SwitchProSpiImage::default(), false);
        assert_eq!(usb.process_inner(&usb_command, 0), Ok(()));
        assert_eq!(usb.pending.front().unwrap().id(), Some(0x81));
    }

    #[test]
    fn bluetooth_acks_each_source_requested_subcommand_and_preserves_identity() {
        let mut a = SwitchUsbProtocol::new(identity(1), SwitchProSpiImage::default(), true);
        let mut b = SwitchUsbProtocol::new(identity(2), SwitchProSpiImage::default(), true);
        let inputs = Default::default();
        for id in [0x02, 0x10, 0x30, 0x38, 0x40, 0x48] {
            let arg = if id == 0x10 {
                vec![0x20, 0x60, 0, 0, 4]
            } else {
                vec![1]
            };
            assert_eq!(
                a.request(&RequestKind::Set(subcommand(id, &arg)), 1).0,
                Reply::Set(Ok(()))
            );
            let reply = a.input(&inputs, 2).unwrap();
            assert_eq!(reply[0].id(), Some(0x21));
            assert_eq!(reply[0].payload()[13], id);
            assert_eq!(
                reply[0].payload()[12],
                match id {
                    0x02 => 0x82,
                    0x10 => 0x90,
                    _ => 0x80,
                }
            );
            if id == 0x10 {
                assert_eq!(&reply[0].payload()[14..19], &arg);
                let (usb_reply, _) = super::switch_subcommand_reply(
                    &Default::default(),
                    0x10,
                    &arg,
                    identity(1),
                    &SwitchProSpiImage::default(),
                );
                let gr_realization_api::ProviderFrame::HidInput {
                    bytes: usb_bytes, ..
                } = usb_reply
                else {
                    unreachable!()
                };
                assert_eq!(&reply[0].payload()[19..23], &usb_bytes[19..23]);
            }
        }
        for protocol in [&mut a, &mut b] {
            protocol.request(&RequestKind::Set(subcommand(0x02, &[])), 3);
        }
        let reply_a = a.input(&inputs, 4).unwrap();
        let reply_b = b.input(&inputs, 4).unwrap();
        assert_ne!(&reply_a[0].payload()[18..24], &reply_b[0].payload()[18..24]);
        // Rumble-only 0x10 carries no subcommand ACK, but retains raw motor words.
        let rumble = Report::new(ReportType::Output, Some(0x10), vec![0; 9]).unwrap();
        assert_eq!(
            a.request(&RequestKind::Set(rumble), 5).0,
            Reply::Set(Ok(()))
        );
        assert_eq!(a.input(&inputs, 6).unwrap().len(), 1);
    }

    #[test]
    fn malformed_output_request_is_rejected_before_any_queued_reply() {
        let mut bt = SwitchUsbProtocol::new(identity(1), SwitchProSpiImage::default(), true);
        for (id, len) in [(1, 9), (0x10, 8), (0x80, 1), (0x11, 9), (1, 49)] {
            let request = Report::new(ReportType::Output, Some(id), vec![0; len]).unwrap();
            assert!(matches!(
                bt.request(&RequestKind::Set(request), 1).0,
                Reply::Set(Err(ReplyError::Invalid | ReplyError::Unsupported))
            ));
            assert!(bt.pending.is_empty());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imu_samples_are_gated_only_with_opt_in_and_host_enable() {
        let mut gated = SwitchUsbProtocol::new(
            super::super::tests::fixture_identity(),
            SwitchProSpiImage::default(),
            false,
        );
        let mut ungated = gated.clone();
        let mut inputs = SwitchProInputs::default();
        inputs.set_motion(super::super::SwitchProMotionSample {
            accelerometer: [400, -800, 1200],
            gyroscope: [1, -2, 3],
        });
        let mut state = (inputs, SwitchProStatus::default());
        state.1.imu_gating = true;

        let before = gated.input(&state, 0).unwrap();
        let before = before.last().unwrap().payload();
        assert!(before[12..48].iter().all(|value| *value == 0));

        state.1.imu_gating = false;
        let unmodified = ungated.input(&state, 0).unwrap();
        assert!(
            unmodified.last().unwrap().payload()[12..48]
                .iter()
                .any(|value| *value != 0)
        );
        state.1.imu_gating = true;

        let mut subcmd = vec![0; 11];
        subcmd[9] = 0x40;
        subcmd[10] = 1;
        let enable = Report::new(ReportType::Output, Some(1), subcmd.clone()).unwrap();
        let (reply, observation) = gated.request(&RequestKind::Set(enable), 1);
        assert_eq!(reply, Reply::Set(Ok(())));
        assert!(observation.is_some());
        assert!(gated.imu_enabled());
        let after = gated.input(&state, 2).unwrap();
        assert!(
            after.last().unwrap().payload()[12..48]
                .iter()
                .any(|value| *value != 0)
        );

        subcmd[10] = 0;
        let disable = Report::new(ReportType::Output, Some(1), subcmd).unwrap();
        assert_eq!(
            gated.request(&RequestKind::Set(disable), 3).0,
            Reply::Set(Ok(()))
        );
        assert!(!gated.imu_enabled());
        let disabled = gated.input(&state, 4).unwrap();
        assert!(
            disabled.last().unwrap().payload()[12..48]
                .iter()
                .all(|value| *value == 0)
        );
    }
}
