//! Wii C5 source-only compatibility codec. Every wire table is anchored in
//! wii-c5-report-layouts / wii-c5-memory-errors / wii-c5-synthetic-fixtures.
use super::{
    RuntimeState, WiiRemoteHostOperation, WiiRemoteOutputs, WiiSpeakerDecoder, WiiSpeakerOutput,
};
use crate::host_output::{
    HostHidPartialRejection, HostHidSubmission, HostOutputDiagnostic, Journal,
};
use gr_hid::{
    Command, Delivery, Error, Lifecycle, Protocol, Reply, ReplyError, Report, ReportType,
    RequestKind,
};
use gr_realization_api::RawReverseEvent;
use std::collections::VecDeque;

// wii-c5-report-layouts: payload sizes, excluding the numbered-report byte.
pub(crate) const MODES: &[(u8, usize)] = &[
    (0x30, 2),
    (0x31, 5),
    (0x32, 10),
    (0x33, 17),
    (0x34, 21),
    (0x35, 21),
    (0x36, 21),
    (0x37, 21),
    (0x3d, 21),
    (0x3e, 21),
    (0x3f, 21),
];
pub(super) const MAX_PENDING: usize = 28; // Reserve space for a read chunk, status and data.

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reporting {
    Running,
    AwaitingMode,
}

#[derive(Clone, Default)]
struct SpeakerControl {
    enabled: bool,
    muted: bool,
    decoder: WiiSpeakerDecoder,
    operation: Option<WiiRemoteHostOperation>,
}

#[derive(Clone)]
pub(crate) struct WiiProtocol {
    pub(super) state: RuntimeState,
    pub(super) battery: super::WiiRemoteBattery,
    pub(super) outputs: WiiRemoteOutputs,
    pub(super) journal: Option<Journal<super::WiiRemoteHostCommand>>,
    mode: u8,
    reporting: Reporting,
    pub(super) memory: super::memory::Memory,
    read: Option<super::memory::Read>,
    ir_enabled: [bool; 2],
    // Accepted speaker control and decode state; no playback subsystem.
    speaker: SpeakerControl,
    pending: VecDeque<Report>,
    next: Option<u64>,
    active: bool,
    // Coalesce Start notifications outside the bounded accepted-reply queue.
    start_status: bool,
    valid: bool,
}
impl Default for WiiProtocol {
    fn default() -> Self {
        Self {
            state: RuntimeState::default(),
            battery: super::WiiRemoteBattery::default(),
            outputs: WiiRemoteOutputs::default(),
            journal: None,
            mode: 0x30,
            reporting: Reporting::Running,
            memory: super::memory::Memory::default(),
            read: None,
            ir_enabled: [false; 2],
            speaker: SpeakerControl::default(),
            pending: VecDeque::new(),
            next: None,
            active: true,
            start_status: false,
            valid: true,
        }
    }
}
fn input(id: u8, payload: Vec<u8>) -> Report {
    Report::new(ReportType::Input, Some(id), payload).expect("compiled Wii packet is bounded")
}
/// Core bits and embedded raw acceleration are source layout, not normalized axes.
/// Record: wii-c5-report-layouts (Dolphin data report/header; Linux module decoder).
pub(super) fn core(state: &RuntimeState) -> [u8; 2] {
    let b = state.inputs.buttons;
    [
        u8::from(b[0])
            | (u8::from(b[1]) << 1)
            | (u8::from(b[3]) << 2)
            | (u8::from(b[2]) << 3)
            | (u8::from(b[4]) << 4),
        u8::from(b[7])
            | (u8::from(b[6]) << 1)
            | (u8::from(b[9]) << 2)
            | (u8::from(b[8]) << 3)
            | (u8::from(b[5]) << 4)
            | (u8::from(b[10]) << 7),
    ]
}
#[allow(clippy::cast_possible_truncation)] // Source protocol packs ten-bit coordinates into bytes.
fn basic_ir(state: &RuntimeState) -> [u8; 10] {
    let mut bytes = [0xff; 10];
    for (pair, points) in state.inputs.ir.chunks_exact(2).enumerate() {
        for (slot, point) in points.iter().enumerate() {
            let (x, y) = point.map_or((1023, 1023), super::WiiIrPoint::coordinates);
            let base = pair * 5;
            let low = if slot == 0 { base } else { base + 3 };
            bytes[low] = x as u8;
            bytes[low + 1] = y as u8;
            let high = ((x >> 8) as u8) | (((y >> 8) as u8) << 2);
            if slot == 0 {
                bytes[base + 2] = (bytes[base + 2] & 0x0f) | (high << 4);
            } else {
                bytes[base + 2] = (bytes[base + 2] & 0xf0) | high;
            }
        }
    }
    bytes
}
/// Encode every legal data mode. Reserved0x38..0x3c fail explicitly. Full-IR
/// point-size/intensity have no physical evidence: only the no-point shape is
/// supported for interleaved modes; visible points are rejected instead of lost.
#[allow(clippy::cast_possible_truncation)]
pub(super) fn data(mode: u8, state: &RuntimeState, ir: bool) -> Result<Report, Error> {
    let length = MODES
        .iter()
        .find(|(id, _)| *id == mode)
        .ok_or(Error::InvalidState)?
        .1;
    if matches!(mode, 0x3e | 0x3f) && ir && state.inputs.ir.iter().any(Option::is_some) {
        return Err(Error::InvalidState);
    }
    let mut bytes = vec![0; length];
    if mode != 0x3d {
        bytes[..2].copy_from_slice(&core(state));
    }
    let [x, y, z] = state.inputs.accelerometer;
    if matches!(mode, 0x31 | 0x33 | 0x35 | 0x37) {
        bytes[0] |= ((x & 3) as u8) << 5;
        bytes[1] |= (((y >> 1) & 1) as u8) << 5 | (((z >> 1) & 1) as u8) << 6;
        bytes[2..5].copy_from_slice(&[(x >> 2) as u8, (y >> 2) as u8, (z >> 2) as u8]);
    } else if mode == 0x3e {
        bytes[0] |= (((z >> 6) & 3) as u8) << 5;
        bytes[1] |= (((z >> 8) & 3) as u8) << 5;
        bytes[2] = (x >> 2) as u8;
    } else if mode == 0x3f {
        bytes[0] |= (((z >> 2) & 3) as u8) << 5;
        bytes[1] |= (((z >> 4) & 3) as u8) << 5;
        bytes[2] = (y >> 2) as u8;
    }
    // wii-c5-camera-no-points / wii-c5-report-layouts.
    match mode {
        0x33 => {
            bytes[5..17].fill(0xff);
            // Point size is not part of the typed point-set contract. Extended
            // visible blobs are deliberately refused until a typed size exists.
            if ir && state.inputs.ir.iter().any(Option::is_some) {
                return Err(Error::InvalidState);
            }
        }
        0x36 | 0x37 => {
            let offset = if mode == 0x36 { 2 } else { 5 };
            bytes[offset..offset + 10].copy_from_slice(&if ir {
                basic_ir(state)
            } else {
                [0xff; 10]
            });
        }
        0x3e | 0x3f => bytes[3..].fill(0xff),
        _ => {}
    }
    // No extension present in the codec step. Step13c fills these windows from
    // typed accessories; absent windows use the synthetic no-accessory fixture.
    let extension = extension_window(mode);
    if let Some((offset, size)) = extension {
        bytes[offset..offset + size].fill(0xff);
    }
    Ok(input(mode, bytes))
}
fn extension_window(mode: u8) -> Option<(usize, usize)> {
    match mode {
        0x32 => Some((2, 8)),
        0x34 => Some((2, 19)),
        0x35 => Some((5, 16)),
        0x36 => Some((12, 9)),
        0x37 => Some((15, 6)),
        0x3d => Some((0, 21)),
        _ => None,
    }
}
impl WiiProtocol {
    pub(super) fn with_image(image: super::memory::WiiEepromImage) -> Self {
        Self {
            memory: super::memory::Memory::with_image(image),
            ..Self::default()
        }
    }
    pub(super) fn with_creation_options(
        image: super::WiiEepromImage,
        options: super::Compat,
    ) -> Self {
        let mut protocol = Self::with_image(image);
        protocol.memory.options = options;
        protocol
    }
    /// Native validation configuration has no HID host or reply queue.
    pub(super) fn install_attachment(
        &mut self,
        extension: super::WiiExtension,
        motion_plus: bool,
    ) -> Result<(), Error> {
        super::extensions::validate(&extension).map_err(|_| Error::InvalidState)?;
        self.state.inputs.extension = extension;
        self.state.motion_plus_attached = motion_plus;
        self.memory.reset_extension();
        Ok(())
    }
    pub(super) fn change_attachment(
        &mut self,
        extension: super::WiiExtension,
        motion_plus: bool,
        now: u64,
    ) -> Result<(), Error> {
        super::extensions::validate(&extension).map_err(|_| Error::InvalidState)?;
        // wii-kernel-status-ack-flow: resetting an already-present downstream
        // device needs both edges, including insertion/removal of MotionPlus.
        // The controller's same-kind/same-MP fast path never resets init here.
        let replacement =
            self.memory.present(&self.state) && !matches!(extension, super::WiiExtension::None);
        if !self.active {
            // Stop discarded old host work. Keep only current configuration;
            // Start will publish one current status, without an edit backlog.
            self.install_attachment(extension, motion_plus)?;
            self.reporting = Reporting::AwaitingMode;
            return Ok(());
        }
        let count = if replacement { 2 } else { 1 };
        if self.pending.len() + count > MAX_PENDING {
            return Err(Error::QueueFull);
        }
        self.install_attachment(extension, motion_plus)?;
        // wii-gap-wiibrew-status-20-resend: an attachment status pauses data,
        // not command replies. Only a valid host0x12 reselects the data mode.
        self.reporting = Reporting::AwaitingMode;
        let status = self.status();
        if replacement {
            let mut bytes = status.payload().to_vec();
            bytes[2] &= !2;
            self.pending.push_back(input(0x20, bytes));
        }
        self.pending.push_back(status);
        self.next = Some(now);
        Ok(())
    }
    pub(super) fn status(&self) -> Report {
        // wii-c5-report-layouts / wii-kernel-outputs-battery. Raw battery byte;
        // no invented conversion from an estimated charge percentage.
        let buttons = core(&self.state);
        let leds = self
            .outputs
            .leds
            .iter()
            .enumerate()
            .fold(0, |bits, (i, on)| bits | (u8::from(*on) << (i + 4)));
        // wii-gap-wiibrew-status-20-resend: status bit 0x04 retains speaker-enable intent.
        let flags = u8::from(self.battery.raw() < 0x20)
            | (u8::from(self.memory.present(&self.state)) << 1)
            | (u8::from(self.speaker.enabled) << 2)
            | (u8::from(self.ir_enabled[0]) << 3)
            | leds;
        input(
            0x20,
            vec![buttons[0], buttons[1], flags, 0, 0, self.battery.raw()],
        )
    }
    pub(super) fn ack(&self, id: u8, code: u8) -> Report {
        // wii-c5-memory-errors / wii-c5-report-layouts.
        let b = core(&self.state);
        input(0x22, vec![b[0], b[1], id, code])
    }
    fn accept(
        &mut self,
        report: &Report,
        now: u64,
    ) -> Result<Option<HostHidPartialRejection>, ReplyError> {
        // Transactional admission: malformed input cannot change retained state,
        // queue replies, change modes or increment the accepted-output revision.
        let mut next = self.clone();
        let rejection = next.accept_inner(report, now)?;
        *self = next;
        Ok(rejection)
    }
    fn accept_inner(
        &mut self,
        report: &Report,
        now: u64,
    ) -> Result<Option<HostHidPartialRejection>, ReplyError> {
        if !self.active || !self.valid {
            return Err(ReplyError::Unsupported);
        }
        if report.kind != ReportType::Output {
            return Err(ReplyError::Unsupported);
        }
        let id = report.id().ok_or(ReplyError::Unsupported)?;
        let p = report.payload();
        let size = match id {
            0x10 | 0x11 | 0x13 | 0x14 | 0x15 | 0x19 | 0x1a => 1,
            0x12 => 2,
            0x16 | 0x18 => 21,
            0x17 => 6,
            _ => return Err(ReplyError::Unsupported),
        };
        if p.len() != size {
            return Err(ReplyError::Invalid);
        }
        // 0x16 can change MotionPlus mode: reserve its ACK and status atomically.
        // Other accepted reports enqueue at most one reply.
        let deactivating = id == 0x16
            && self.memory.mp_mode.is_some()
            && matches!((p[0] >> 2) & 3, 1 | 2)
            && p[1] >> 1 == 0x52
            && p[4] == 1
            && ((p[3] == 0xf0 && p[5] == 0x55) || (p[3] == 0xfe && !matches!(p[5], 4 | 5 | 7)));
        // Compat activation from inactive, modeled by Dolphin's emulated detect pin:
        // wii-gap-mpstatus-dolphin-emulator-detect-model. Active mode switches have
        // no intrinsic pulse: wii-gap-mpstatus-dolphin-mode-and-child.
        // wii-gap-mpstatus-wiibrew-transition-bounds does not establish a universal
        // physical activation pair. No hardware record; the label remains compat.
        let activation_reattach = id == 0x16
            && self.memory.mp_mode.is_none()
            && self.memory.options.motionplus_activation_reattach_status
            && self.memory.present(&self.state)
            && {
                let mut candidate = self.memory.clone();
                candidate.write(&self.state, p);
                candidate.mp_mode.is_some() && candidate.mp_mode != self.memory.mp_mode
            };
        // wii-gap-wiibrew-motionplus-deactivation: ACK plus unplug/current-port
        // statuses must all fit before any protocol or retained state changes.
        let replies = if deactivating || activation_reattach {
            3
        } else if id == 0x16 {
            2
        } else {
            1
        };
        if self.pending.len() + replies > MAX_PENDING {
            return Err(ReplyError::Busy);
        }
        let before = self.outputs;
        let mut rejection = None;
        match id {
            // Bits 1/2 do not request an ACK for speaker data.
            0x10 | 0x18 => {}
            0x11 => self.outputs.leds = std::array::from_fn(|i| p[0] & (1 << (i + 4)) != 0),
            0x12 => {
                if !MODES.iter().any(|(mode, _)| *mode == p[1]) {
                    return Err(ReplyError::Invalid);
                }
                // Do not accept a mode that would silently drop visible points.
                data(p[1], &self.state, self.ir_enabled[0]).map_err(|_| ReplyError::Invalid)?;
                self.mode = p[1];
                self.reporting = Reporting::Running;
            }
            0x13 => self.ir_enabled[0] = p[0] & 4 != 0,
            // wii-gap-wiibrew-speaker-control-reports /
            // audio-wii-dolphin-control-and-stream-reports: retain control
            // state and acknowledge it, without claiming audio delivery.
            0x14 => self.speaker.enabled = p[0] & 4 != 0,
            0x19 => self.speaker.muted = p[0] & 4 != 0,
            0x1a => self.ir_enabled[1] = p[0] & 4 != 0,
            0x15 => {
                self.outputs.rumble = p[0] & 1 != 0;
                self.pending.push_back(self.status());
            }
            0x16 => {
                if p[4] == 0 || p[4] > 16 {
                    return Err(ReplyError::Invalid);
                }
                rejection = self.write_memory(p, deactivating || activation_reattach);
            }
            0x17 => rejection = self.schedule_memory_read(p),
            _ => unreachable!(),
        }
        // This is the cloned protocol candidate: failed admission below discards
        // both the decoder transition and the operation. Register errors must
        // not advance the decoder even though their rumble bit is accepted.
        self.speaker.operation = None;
        if rejection.is_none() && matches!(id, 0x14 | 0x16 | 0x18 | 0x19) {
            if let Some((next, output)) = self.speaker.decoder.decode(id, p) {
                self.speaker.decoder = next;
                self.speaker.operation = match output {
                    WiiSpeakerOutput::Enable(_) | WiiSpeakerOutput::Mute(_) => None,
                    WiiSpeakerOutput::Configuration { configuration, .. } => {
                        Some(WiiRemoteHostOperation::SpeakerConfiguration { configuration })
                    }
                    WiiSpeakerOutput::Data(data) => {
                        let mut samples = [0; 40];
                        samples[..data.samples.len()].copy_from_slice(&data.samples);
                        Some(WiiRemoteHostOperation::SpeakerData {
                            configuration: data.configuration,
                            disposition: data.disposition,
                            enabled: data.enabled,
                            muted: data.muted,
                            length: data.length,
                            samples,
                            sample_count: u8::try_from(data.samples.len())
                                .expect("speaker decoder is bounded to 40 samples"),
                        })
                    }
                };
            } else if id == 0x18 {
                // A decoder refusal after native admission retains only rumble.
                // Malformed wire sizes are rejected before reaching this boundary.
                rejection = Some(HostHidPartialRejection::WiiSpeakerDataInvalid);
            }
        }
        // Validate the complete candidate before accepting a host transition.
        // An ACK must never be queued behind an unencodable input frame.
        data(self.mode, &self.state, self.ir_enabled[0]).map_err(|_| ReplyError::Invalid)?;
        self.outputs.rumble = p[0] & 1 != 0;
        if self.outputs.leds != before.leds || self.outputs.rumble != before.rumble {
            self.outputs.revision = before.revision.checked_add(1).ok_or(ReplyError::Busy)?;
        }
        if matches!(id, 0x11 | 0x12 | 0x13 | 0x14 | 0x19 | 0x1a) && p[0] & 2 != 0 {
            self.pending.push_back(self.ack(id, 0));
        }
        self.next = Some(now);
        Ok(rejection)
    }
    fn write_memory(&mut self, payload: &[u8], reattach: bool) -> Option<HostHidPartialRejection> {
        let before = self.memory.mp_mode;
        let code = self.memory.write(&self.state, payload);
        self.pending.push_back(self.ack(0x16, code));
        if before != self.memory.mp_mode {
            self.reporting = Reporting::AwaitingMode;
            let status = self.status();
            if reattach {
                let mut unplugged = status.payload().to_vec();
                unplugged[2] &= !2;
                self.pending.push_back(input(0x20, unplugged));
            }
            self.pending.push_back(status);
        }
        (code != 0).then_some(HostHidPartialRejection::WiiMemoryWrite { result: code })
    }

    fn schedule_memory_read(&mut self, payload: &[u8]) -> Option<HostHidPartialRejection> {
        if self.read.is_some() {
            self.pending.push_back(self.ack(0x17, 4));
            return Some(HostHidPartialRejection::WiiMemoryRead { result: Some(4) });
        }
        self.read = super::memory::Read::new(payload);
        // Inspect the first chunk for initial rejection without consuming the
        // queued request or replacing its protocol reply.
        self.journal.as_ref()?;
        let Some(read) = self.read else {
            return Some(HostHidPartialRejection::WiiMemoryRead { result: None });
        };
        self.memory
            .read(&self.state, read, usize::from(read.remaining.min(16)))
            .err()
            .map(|result| HostHidPartialRejection::WiiMemoryRead {
                result: Some(result),
            })
    }

    fn record(
        &self,
        submission: HostHidSubmission,
        report: &Report,
        result: Result<Option<HostHidPartialRejection>, ReplyError>,
    ) {
        use super::{WiiRemoteHostCommand, WiiRemoteHostOperation as Operation};
        let Some(journal) = &self.journal else { return };
        let rejection = match result {
            Ok(rejection) => rejection,
            Err(error) => {
                journal.hid_rejected(submission, report, error);
                return;
            }
        };
        let p = report.payload();
        let operation = if rejection.is_some() {
            Operation::Rumble
        } else if let Some(operation) = self.speaker.operation {
            operation
        } else {
            match report.id().expect("accepted numbered report") {
                0x10 => Operation::Rumble,
                0x11 => Operation::PlayerLeds {
                    leds: self.outputs.leds,
                },
                0x12 => Operation::ReportMode {
                    mode: p[1],
                    continuous: p[0] & 4 != 0,
                },
                0x13 => Operation::Infrared {
                    channel: 1,
                    enabled: self.ir_enabled[0],
                },
                0x14 => Operation::SpeakerEnable {
                    enabled: self.speaker.enabled,
                },
                0x15 => Operation::RequestStatus,
                0x16 => Operation::MemoryWrite {
                    space: (p[0] >> 2) & 3,
                    slave: p[1] >> 1,
                    address: u16::from_be_bytes([p[2], p[3]]),
                    length: p[4],
                },
                0x17 => Operation::MemoryRead {
                    space: (p[0] >> 2) & 3,
                    slave: p[1] >> 1,
                    address: u16::from_be_bytes([p[2], p[3]]),
                    length: u16::from_be_bytes([p[4], p[5]]),
                },
                0x19 => Operation::SpeakerMute {
                    muted: self.speaker.muted,
                },
                0x1a => Operation::Infrared {
                    channel: 2,
                    enabled: self.ir_enabled[1],
                },
                _ => unreachable!("accepted Wii command"),
            }
        };
        journal.hid_accepted(
            submission,
            report,
            WiiRemoteHostCommand {
                rumble: self.outputs.rumble,
                operation,
            },
            Some(self.outputs.revision),
            rejection,
        );
    }
    fn observe(report: &Report) -> RawReverseEvent {
        RawReverseEvent::HidOutput {
            report_id: report.id(),
            bytes: report.payload().to_vec(),
        }
    }
}
impl Protocol for WiiProtocol {
    type State = RuntimeState;
    type Output = RawReverseEvent;
    fn neutral(&self) -> Self::State {
        RuntimeState::new(self.state.revision())
    }
    fn validate(&self, state: &Self::State) -> Result<(), Error> {
        if !self.valid
            || !state.revision().has_identity_evidence()
            || state.inputs.accelerometer.iter().any(|v| *v > 1023)
        {
            return Err(Error::InvalidState);
        }
        super::extensions::validate(state.extension()).map_err(|_| Error::InvalidState)?;
        if state.motion_plus().gyroscope.iter().any(|v| *v > 16383) {
            return Err(Error::InvalidState);
        }
        data(self.mode, state, self.ir_enabled[0]).map(|_| ())
    }
    fn input(&mut self, state: &Self::State, now: u64) -> Result<Vec<Report>, Error> {
        self.validate(state)?;
        self.state = state.clone();
        if !self.active {
            self.next = None;
            return Ok(Vec::new());
        }
        let mut reports = Vec::new();
        if std::mem::take(&mut self.start_status) {
            reports.push(self.status());
        }
        reports.extend(self.pending.drain(..));
        if let Some(mut read) = self.read.take() {
            let (bytes, done) = self.memory.read_chunk(state, &mut read);
            reports.push(input(0x21, bytes));
            if !done {
                self.read = Some(read);
            }
        }
        if self.reporting == Reporting::AwaitingMode {
            self.next = self.read.map(|_| now);
            return Ok(reports);
        }
        let mut report = data(
            self.mode,
            state,
            self.ir_enabled[0] && self.memory.ir_ready(),
        )?;
        if let Some((offset, size)) = extension_window(self.mode) {
            let present = self.memory.mp_mode.is_some() || self.memory.initialized == [true, true];
            if present {
                let packet = super::extensions::packet(state, &mut self.memory);
                let mut bytes = report.payload().to_vec();
                bytes[offset..offset + size].fill(0); // wii-c5-extension-packing: source register zero tail.
                bytes[offset..offset + 6].copy_from_slice(&packet);
                report = input(self.mode, bytes);
            }
        }
        reports.push(report);
        if self.mode == 0x3e {
            self.mode = 0x3f;
        } else if self.mode == 0x3f {
            self.mode = 0x3e;
        }
        // Cadence is not measured: no fabricated firmware interval is advertised.
        // Application edits/commits and protocol requests drive reports.
        self.next = self.read.map(|_| now);
        Ok(reports)
    }
    fn deadline(&self) -> Option<u64> {
        self.next
    }
    fn request(&mut self, kind: &RequestKind, now: u64) -> (Reply, Option<RawReverseEvent>) {
        match kind {
            RequestKind::Get { .. } => (Reply::Get(Err(ReplyError::Unsupported)), None),
            RequestKind::Set(report) => {
                let result = self.accept(report, now);
                self.record(HostHidSubmission::SetReport, report, result);
                let observation = result.is_ok().then(|| Self::observe(report));
                (Reply::Set(result.map(|_| ())), observation)
            }
        }
    }
    fn output(&mut self, report: Report, now: u64) -> Result<Option<RawReverseEvent>, Error> {
        let result = self.accept(&report, now);
        self.record(HostHidSubmission::Output, &report, result);
        match result {
            Ok(_) => Ok(Some(Self::observe(&report))),
            Err(ReplyError::Busy) => Err(Error::Transport),
            Err(ReplyError::Invalid | ReplyError::Unsupported) => Ok(None),
        }
    }
    fn lifecycle(&mut self, event: Lifecycle, now: u64) -> Option<RawReverseEvent> {
        match event {
            Lifecycle::Start {
                numbered_input,
                numbered_output,
                numbered_feature,
            } => {
                self.valid = numbered_input && numbered_output && !numbered_feature;
                self.active = true;
                self.start_status = true;
                self.next = Some(now);
            }
            Lifecycle::Stop => {
                self.active = false;
                self.start_status = false;
                self.pending.clear();
                self.read = None;
                self.next = None;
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

impl crate::common::resources::ResourceProtocol for WiiProtocol {
    type Snapshot = super::memory::WiiEepromImage;
    fn resource_dirty(&self) -> bool {
        self.memory.dirty
    }
    fn snapshot(&self) -> Self::Snapshot {
        self.memory.image.clone()
    }
}

#[cfg(test)]
mod tests;

impl crate::retained::RetainedProtocol for WiiProtocol {
    type Outputs = super::WiiRemoteOutputs;
    fn retained(&self) -> &Self::Outputs {
        &self.outputs
    }
}
impl crate::retained::OutputState for super::WiiRemoteOutputs {
    fn apply(&mut self, report: &Report) -> Result<(), ReplyError> {
        let mut protocol = WiiProtocol {
            outputs: *self,
            ..Default::default()
        };
        protocol.accept(report, 0)?;
        *self = protocol.outputs;
        Ok(())
    }
    fn from_native(playback: crate::retained::NativePlayback) -> Self {
        Self {
            revision: playback.revision,
            leds: [false; 4],
            rumble: playback
                .latest
                .is_some_and(|p| p.repetitions != 0 && (p.strong != 0 || p.weak != 0)),
        }
    }
}

#[cfg(test)]
mod part_c_tests;

#[cfg(test)]
mod speaker_tests;

#[cfg(test)]
mod calibration_tests;

#[cfg(test)]
mod plus_tests;

#[cfg(test)]
mod activation_tests;

pub(super) mod speaker_decode;
