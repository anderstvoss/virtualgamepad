#![deny(unsafe_code)]
//! Controller-neutral Linux UHID provider.
//!
//! The only Linux-specific protocol encoding is isolated in `linux_io`; it
//! neither loads modules nor changes host configuration.
mod transport;
use gr_realization_api::provider_support::basic_diagnostics;
use gr_realization_api::{
    EventReadiness, NativeControllerRealization, NativeHidRealization, NativeProviderFactory,
    NativeProviderSession, ProviderCapabilities, ProviderDiagnostics, ProviderError, ProviderFrame,
    ProviderOpenRequest, ProviderPreflightError, ProviderReverseEvent, ProviderReverseEventSink,
    ProviderState, RawReverseEvent, RealizationId, RealizationSessionId,
};
use std::fs::File;
pub use transport::HidTransport;

#[cfg(target_os = "linux")]
const UHID_DESTROY: u32 = 1;
#[cfg(target_os = "linux")]
const UHID_OUTPUT: u32 = 6;
#[cfg(target_os = "linux")]
const UHID_GET_REPORT: u32 = 9;
#[cfg(target_os = "linux")]
const UHID_GET_REPORT_REPLY: u32 = 10;
#[cfg(target_os = "linux")]
const UHID_CREATE2: u32 = 11;
#[cfg(target_os = "linux")]
const UHID_INPUT2: u32 = 12;
#[cfg(target_os = "linux")]
const UHID_SET_REPORT: u32 = 13;
#[cfg(target_os = "linux")]
const UHID_SET_REPORT_REPLY: u32 = 14;
#[cfg(target_os = "linux")]
const UHID_DATA_MAX: usize = 4096;
#[cfg(target_os = "linux")]
const UHID_EVENT_SIZE: usize = 4 + 280 + UHID_DATA_MAX;

/// One exact realization served by the shared UHID mechanism.
#[derive(Clone, Copy)]
pub struct LinuxUhidProvider {
    target: RealizationId,
}
/// Source-compatible USB provider value.
#[allow(non_upper_case_globals)]
pub const LinuxUhidProvider: LinuxUhidProvider = LinuxUhidProvider {
    target: RealizationId::LINUX_UHID_USB,
};
impl Default for LinuxUhidProvider {
    fn default() -> Self {
        LinuxUhidProvider
    }
}
impl NativeProviderFactory for LinuxUhidProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::for_target(self.target, true)
    }
    fn preflight(&self, request: &ProviderOpenRequest) -> Result<(), ProviderPreflightError> {
        self.validate_request(request)
            .map_err(|error| ProviderPreflightError::InvalidRequest {
                reason: error.to_string(),
            })?;
        LiveLinuxIoFactory.preflight(request)
    }
    fn open(
        &self,
        request: ProviderOpenRequest,
    ) -> Result<Box<dyn NativeProviderSession>, ProviderError> {
        self.open_with_factory(request, &LiveLinuxIoFactory)
    }
}
impl LinuxUhidProvider {
    /// Select a supported complete UHID realization; never infer a bus or fall back.
    ///
    /// # Errors
    /// Rejects realization IDs not implemented by this provider.
    pub fn for_target(target: RealizationId) -> Result<Self, ProviderError> {
        if ![
            RealizationId::LINUX_UHID_USB,
            RealizationId::LINUX_UHID_BLUETOOTH,
        ]
        .contains(&target)
        {
            return Err(ProviderError::Unsupported {
                reason: format!("unsupported UHID target {target}"),
            });
        }
        Ok(Self { target })
    }
    fn validate_request(&self, request: &ProviderOpenRequest) -> Result<(), ProviderError> {
        request
            .validate_against(self.capabilities())
            .map_err(|error| ProviderError::Unsupported {
                reason: error.to_string(),
            })?;
        let NativeControllerRealization::Uhid(spec) = &request.realization else {
            return Err(ProviderError::Unsupported {
                reason: "UHID requires HID realization".into(),
            });
        };
        let expected_bus = if self.target == RealizationId::LINUX_UHID_USB {
            0x03
        } else {
            0x05
        };
        if spec.bus_type != expected_bus {
            return Err(ProviderError::Unsupported {
                reason: format!(
                    "{} requires bus {expected_bus}, got {}",
                    self.target, spec.bus_type
                ),
            });
        }
        Ok(())
    }
    fn open_with_factory(
        &self,
        request: ProviderOpenRequest,
        factory: &dyn LinuxIoFactory,
    ) -> Result<Box<dyn NativeProviderSession>, ProviderError> {
        self.validate_request(&request)?;
        factory.preflight(&request)?;
        let NativeControllerRealization::Uhid(specification) = request.realization else {
            return Err(ProviderError::Unsupported {
                reason: "UHID requires HID realization".into(),
            });
        };
        let io = factory.open(&specification)?;
        Ok(Box::new(Session::new(io, request.session, &specification)))
    }
}

trait LinuxIoFactory: Send + Sync {
    fn preflight(&self, request: &ProviderOpenRequest) -> Result<(), ProviderPreflightError>;
    fn open(&self, specification: &NativeHidRealization)
    -> Result<Box<dyn LinuxIo>, ProviderError>;
}
trait LinuxIo: Send {
    fn descriptor(&self) -> Option<i32> {
        None
    }
    fn input(&mut self, report_id: Option<u8>, bytes: &[u8]) -> Result<(), ProviderError>;
    fn get_reply(&mut self, id: u32, status: i16, bytes: &[u8]) -> Result<(), ProviderError>;
    fn set_reply(&mut self, id: u32, status: i16) -> Result<(), ProviderError>;
    fn read_event(&mut self) -> Result<linux_io::Event, ProviderError>;
    fn destroy(&mut self) -> Result<(), ProviderError>;
}
struct LiveLinuxIoFactory;
impl LinuxIoFactory for LiveLinuxIoFactory {
    fn preflight(&self, request: &ProviderOpenRequest) -> Result<(), ProviderPreflightError> {
        linux_io::open_node(request.selection.target).map(|_| ())
    }
    fn open(
        &self,
        specification: &NativeHidRealization,
    ) -> Result<Box<dyn LinuxIo>, ProviderError> {
        let mut file = linux_io::open_node(specification.target)?;
        linux_io::create(&mut file, specification)?;
        Ok(Box::new(LiveLinuxIo { file }))
    }
}
struct LiveLinuxIo {
    file: File,
}
impl LinuxIo for LiveLinuxIo {
    #[cfg(unix)]
    fn descriptor(&self) -> Option<i32> {
        use std::os::fd::AsRawFd;
        Some(self.file.as_raw_fd())
    }
    fn input(&mut self, report_id: Option<u8>, bytes: &[u8]) -> Result<(), ProviderError> {
        linux_io::input(&mut self.file, report_id, bytes)
    }
    fn get_reply(&mut self, id: u32, status: i16, bytes: &[u8]) -> Result<(), ProviderError> {
        linux_io::get_reply(&mut self.file, id, status, bytes)
    }
    fn set_reply(&mut self, id: u32, status: i16) -> Result<(), ProviderError> {
        linux_io::set_reply(&mut self.file, id, status)
    }
    fn read_event(&mut self) -> Result<linux_io::Event, ProviderError> {
        linux_io::read_event(&mut self.file)
    }
    fn destroy(&mut self) -> Result<(), ProviderError> {
        linux_io::destroy(&mut self.file)
    }
}

struct Session {
    io: Box<dyn LinuxIo>,
    id: RealizationSessionId,
    state: ProviderState,
    sent: u64,
    reverse: u64,
    failures: u64,
    dropped_writes: u64,
    last_dropped_write: Option<gr_realization_api::DroppedWrite>,
    lifecycle_events: u64,
    last_error: Option<String>,
    numbered_input_reports: bool,
    numbered_output_reports: bool,
    pending_request: Option<(u32, bool)>,
}
impl Session {
    fn new(
        io: Box<dyn LinuxIo>,
        id: RealizationSessionId,
        specification: &NativeHidRealization,
    ) -> Self {
        Self {
            io,
            id,
            state: ProviderState::Open,
            sent: 0,
            reverse: 0,
            failures: 0,
            dropped_writes: 0,
            last_dropped_write: None,
            lifecycle_events: 0,
            last_error: None,
            numbered_input_reports: specification.numbered_input_reports,
            numbered_output_reports: specification.numbered_output_reports,
            pending_request: None,
        }
    }
}
impl Session {
    fn check_reply(&self, id: u32, get: bool) -> Result<(), ProviderError> {
        if self.pending_request != Some((id, get)) {
            return Err(ProviderError::Unsupported {
                reason: "unknown, duplicate, or wrong-kind HID reply".into(),
            });
        }
        Ok(())
    }
}
impl NativeProviderSession for Session {
    fn send(&mut self, frame: ProviderFrame) -> Result<(), ProviderError> {
        if self.state != ProviderState::Open {
            return Err(ProviderError::Closed);
        }
        let result = match frame {
            ProviderFrame::HidInput { report_id, bytes } => {
                if self.numbered_input_reports == report_id.is_some() {
                    self.io.input(report_id, &bytes)
                } else {
                    Err(ProviderError::Unsupported {
                        reason: "HID input report ID does not match realization numbering".into(),
                    })
                }
            }
            ProviderFrame::HidGetReportReply {
                request_id,
                status,
                bytes,
            } => {
                self.check_reply(request_id, true)?;
                let result = self.io.get_reply(request_id, status, &bytes);
                if result.is_ok() {
                    self.pending_request = None;
                }
                result
            }
            ProviderFrame::HidSetReportReply { request_id, status } => {
                self.check_reply(request_id, false)?;
                let result = self.io.set_reply(request_id, status);
                if result.is_ok() {
                    self.pending_request = None;
                }
                result
            }
            _ => Err(ProviderError::Unsupported {
                reason: "UHID accepts HID input and feature replies only".into(),
            }),
        };
        match result {
            Ok(()) => {
                self.sent += 1;
                Ok(())
            }
            Err(error) => {
                self.failures += 1;
                self.last_error = Some(error.to_string());
                Err(error)
            }
        }
    }
    fn drain_reverse_events(
        &mut self,
        out: &mut dyn ProviderReverseEventSink,
    ) -> Result<(), ProviderError> {
        if self.state != ProviderState::Open {
            return Err(ProviderError::Closed);
        }
        if self.pending_request.is_some() {
            return Err(ProviderError::WouldBlock);
        }
        let event = self.io.read_event()?;
        let raw = match event {
            linux_io::Event::Output { bytes } => {
                let (report_id, bytes) = if self.numbered_output_reports {
                    let Some((&report_id, bytes)) = bytes
                        .split_first()
                        .filter(|(report_id, _)| **report_id != 0)
                    else {
                        // UHID_OUTPUT has no reply. Retain metadata and keep polling.
                        self.dropped_writes += 1;
                        self.last_dropped_write = Some(gr_realization_api::DroppedWrite {
                            event_type: 6,
                            report_id: bytes.first().copied(),
                            length: bytes.len(),
                        });
                        return Ok(());
                    };
                    (Some(report_id), bytes.to_vec())
                } else {
                    (None, bytes)
                };
                RawReverseEvent::HidOutput { report_id, bytes }
            }
            linux_io::Event::Get {
                id,
                report_id,
                report_type,
            } => {
                self.pending_request = Some((id, true));
                RawReverseEvent::HidGetReportRequest {
                    request_id: id,
                    report_id,
                    report_type,
                }
            }

            linux_io::Event::Set {
                id,
                report_id,
                report_type,
                bytes,
            } => {
                self.pending_request = Some((id, false));
                RawReverseEvent::HidSetReportRequest {
                    request_id: id,
                    report_id,
                    report_type,
                    bytes,
                }
            }
            linux_io::Event::Lifecycle(event) => {
                self.lifecycle_events += 1;
                if let gr_hid::Lifecycle::Start {
                    numbered_input,
                    numbered_output,
                    ..
                } = event
                {
                    self.numbered_input_reports = numbered_input;
                    self.numbered_output_reports = numbered_output;
                }
                RawReverseEvent::HidLifecycle(event)
            }
        };
        self.reverse += 1;
        out.push(ProviderReverseEvent {
            session: self.id,
            sequence: self.reverse,
            event: raw,
        });
        Ok(())
    }
    fn readiness(&self) -> EventReadiness {
        self.io
            .descriptor()
            .map_or(EventReadiness::AlwaysPoll, EventReadiness::Descriptor)
    }
    fn diagnostics(&self) -> ProviderDiagnostics {
        ProviderDiagnostics {
            lifecycle_events: self.lifecycle_events,
            dropped_writes: self.dropped_writes,
            last_dropped_write: self.last_dropped_write.clone(),
            ..basic_diagnostics(
                self.state,
                self.sent,
                self.reverse,
                self.failures,
                self.last_error.clone(),
            )
        }
    }
    fn close(&mut self) -> Result<(), ProviderError> {
        if self.state == ProviderState::Closed {
            return Ok(());
        }
        self.state = ProviderState::Closed;
        self.pending_request = None;
        let result = self.io.destroy();
        if let Err(error) = &result {
            self.failures += 1;
            self.last_error = Some(error.to_string());
        }
        result
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

#[cfg(target_os = "linux")]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
mod linux_io {
    use super::{
        UHID_CREATE2, UHID_DATA_MAX, UHID_DESTROY, UHID_EVENT_SIZE, UHID_GET_REPORT,
        UHID_GET_REPORT_REPLY, UHID_INPUT2, UHID_OUTPUT, UHID_SET_REPORT, UHID_SET_REPORT_REPLY,
    };
    use gr_realization_api::provider_support::map_device_node_error;
    use gr_realization_api::{
        NativeHidRealization, ProviderError, ProviderPreflightError, RealizationTarget,
    };
    use std::fs::{File, OpenOptions};
    use std::io::{ErrorKind, Read, Write};
    use std::os::unix::fs::OpenOptionsExt;
    pub enum Event {
        Output {
            bytes: Vec<u8>,
        },
        Get {
            id: u32,
            report_id: u8,
            report_type: u8,
        },
        Set {
            id: u32,
            report_id: u8,
            report_type: u8,
            bytes: Vec<u8>,
        },
        Lifecycle(gr_hid::Lifecycle),
    }
    pub fn open_node(target: RealizationTarget) -> Result<File, ProviderPreflightError> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open("/dev/uhid")
            .map_err(|error| map_device_node_error(target, "/dev/uhid", &error))
    }
    fn put_u16(out: &mut [u8], offset: usize, value: u16) {
        out[offset..offset + 2].copy_from_slice(&value.to_ne_bytes());
    }
    fn put_u32(out: &mut [u8], offset: usize, value: u32) {
        out[offset..offset + 4].copy_from_slice(&value.to_ne_bytes());
    }
    fn get_u16(bytes: &[u8], offset: usize) -> u16 {
        u16::from_ne_bytes([bytes[offset], bytes[offset + 1]])
    }
    fn get_u32(bytes: &[u8], offset: usize) -> u32 {
        u32::from_ne_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ])
    }
    fn write_event(io: &mut impl Write, event: &[u8]) -> Result<(), ProviderError> {
        // One kernel write is one UHID event. Never send a short-write suffix as
        // another event or classify a partially submitted event as retryable.
        match io.write(event) {
            Ok(n) if n == event.len() => Ok(()),
            Ok(_) => Err(ProviderError::Write {
                reason: "short UHID event write; delivery uncertain".into(),
            }),
            Err(error) if error.kind() == ErrorKind::WouldBlock => Err(ProviderError::WouldBlock),
            Err(error) => Err(ProviderError::Write {
                reason: error.to_string(),
            }),
        }
    }
    fn copy_text(out: &mut [u8], text: &str) -> Result<(), ProviderError> {
        if text.len() >= out.len() || text.as_bytes().contains(&0) {
            return Err(ProviderError::Open {
                reason: "UHID identity must fit its NUL-terminated field without truncation".into(),
            });
        }
        out[..text.len()].copy_from_slice(text.as_bytes());
        Ok(())
    }

    #[test]
    fn identity_encoding_rejects_truncation_and_embedded_nul_before_copy() {
        let mut field = [0_u8; 64];
        copy_text(&mut field, &"a".repeat(63)).unwrap();
        assert_eq!(field[63], 0);
        for invalid in ["b".repeat(64), "é".repeat(32), "prefix\0suffix".into()] {
            let mut untouched = [0_u8; 64];
            assert!(copy_text(&mut untouched, &invalid).is_err());
            assert_eq!(untouched, [0_u8; 64]);
        }
    }
    pub fn create(io: &mut impl Write, spec: &NativeHidRealization) -> Result<(), ProviderError> {
        if spec.descriptor.len() > UHID_DATA_MAX {
            return Err(ProviderError::Open {
                reason: "HID descriptor exceeds UHID maximum".into(),
            });
        }
        let mut event = vec![0_u8; UHID_EVENT_SIZE];
        put_u32(&mut event, 0, UHID_CREATE2);
        copy_text(&mut event[4..132], &spec.device_name)?;
        copy_text(&mut event[132..196], &spec.physical_path)?;
        copy_text(&mut event[196..260], &spec.unique_id)?;
        put_u16(&mut event, 260, spec.descriptor.len() as u16);
        put_u16(&mut event, 262, spec.bus_type);
        put_u32(&mut event, 264, u32::from(spec.identity.vendor_id));
        put_u32(&mut event, 268, u32::from(spec.identity.product_id));
        put_u32(&mut event, 272, u32::from(spec.identity.version));
        event[280..280 + spec.descriptor.len()].copy_from_slice(&spec.descriptor);
        write_event(io, &event)
    }
    pub fn input(io: &mut File, report_id: Option<u8>, bytes: &[u8]) -> Result<(), ProviderError> {
        let mut data = Vec::with_capacity(bytes.len() + usize::from(report_id.is_some()));
        if let Some(id) = report_id {
            data.push(id);
        }
        data.extend_from_slice(bytes);
        if data.len() > UHID_DATA_MAX {
            return Err(ProviderError::Write {
                reason: "HID input report exceeds UHID maximum".into(),
            });
        }
        let mut event = vec![0_u8; 6 + data.len()];
        put_u32(&mut event, 0, UHID_INPUT2);
        put_u16(&mut event, 4, data.len() as u16);
        event[6..].copy_from_slice(&data);
        write_event(io, &event)
    }
    pub fn get_reply(
        io: &mut File,
        id: u32,
        status: i16,
        bytes: &[u8],
    ) -> Result<(), ProviderError> {
        if bytes.len() > UHID_DATA_MAX {
            return Err(ProviderError::Write {
                reason: "feature reply exceeds UHID maximum".into(),
            });
        }
        let mut event = vec![0_u8; 12 + bytes.len()];
        put_u32(&mut event, 0, UHID_GET_REPORT_REPLY);
        put_u32(&mut event, 4, id);
        put_u16(&mut event, 8, status as u16);
        put_u16(&mut event, 10, bytes.len() as u16);
        event[12..].copy_from_slice(bytes);
        write_event(io, &event)
    }
    pub fn set_reply(io: &mut File, id: u32, status: i16) -> Result<(), ProviderError> {
        let mut event = [0_u8; 10];
        put_u32(&mut event, 0, UHID_SET_REPORT_REPLY);
        put_u32(&mut event, 4, id);
        put_u16(&mut event, 8, status as u16);
        write_event(io, &event)
    }
    pub fn destroy(io: &mut File) -> Result<(), ProviderError> {
        let mut event = [0_u8; 4];
        put_u32(&mut event, 0, UHID_DESTROY);
        write_event(io, &event)
    }
    pub fn read_event(io: &mut File) -> Result<Event, ProviderError> {
        let mut event = vec![0_u8; UHID_EVENT_SIZE];
        let count = io.read(&mut event).map_err(|error| {
            if error.kind() == ErrorKind::WouldBlock {
                ProviderError::WouldBlock
            } else {
                ProviderError::Read {
                    reason: error.to_string(),
                }
            }
        })?;
        if count < 4 {
            return Err(ProviderError::Read {
                reason: "truncated UHID event".into(),
            });
        }
        parse_event(&event[..count])
    }
    fn parse_event(event: &[u8]) -> Result<Event, ProviderError> {
        if event.len() < 4 {
            return Err(ProviderError::Read {
                reason: "truncated UHID event".into(),
            });
        }
        match get_u32(event, 0) {
            UHID_OUTPUT if event.len() >= 4103 => {
                let size = usize::from(get_u16(event, 4100));
                if size > UHID_DATA_MAX || event.len() < 4103 {
                    return Err(ProviderError::Read {
                        reason: "malformed UHID output".into(),
                    });
                }
                Ok(Event::Output {
                    bytes: event[4..4 + size].to_vec(),
                })
            }
            UHID_GET_REPORT if event.len() >= 10 => Ok(Event::Get {
                id: get_u32(event, 4),
                report_id: event[8],
                report_type: event[9],
            }),
            UHID_SET_REPORT if event.len() >= 12 => {
                let size = usize::from(get_u16(event, 10));
                if size > UHID_DATA_MAX || event.len() < 12 + size {
                    return Err(ProviderError::Read {
                        reason: "malformed UHID set-report".into(),
                    });
                }
                Ok(Event::Set {
                    id: get_u32(event, 4),
                    report_id: event[8],
                    report_type: event[9],
                    bytes: event[12..12 + size].to_vec(),
                })
            }
            UHID_OUTPUT | UHID_GET_REPORT | UHID_SET_REPORT => Err(ProviderError::Read {
                reason: "truncated UHID event".into(),
            }),
            2 if event.len() >= 12 => {
                let flags =
                    u64::from_ne_bytes(event[4..12].try_into().expect("checked START size"));
                Ok(Event::Lifecycle(gr_hid::Lifecycle::Start {
                    numbered_feature: flags & 1 != 0,
                    numbered_output: flags & 2 != 0,
                    numbered_input: flags & 4 != 0,
                }))
            }
            3 => Ok(Event::Lifecycle(gr_hid::Lifecycle::Stop)),
            4 => Ok(Event::Lifecycle(gr_hid::Lifecycle::Open)),
            5 => Ok(Event::Lifecycle(gr_hid::Lifecycle::Close)),
            _ => Err(ProviderError::Read {
                reason: "unknown or truncated UHID lifecycle event".into(),
            }),
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn writes_are_single_events_and_only_would_block_is_retryable() {
            struct Writer {
                result: u8,
                calls: usize,
            }
            impl std::io::Write for Writer {
                fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                    self.calls += 1;
                    match self.result {
                        0 => Ok(bytes.len()),
                        1 => Ok(bytes.len() - 1),
                        _ => Err(std::io::ErrorKind::WouldBlock.into()),
                    }
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    Ok(())
                }
            }
            for mode in 0..3 {
                let mut writer = Writer {
                    result: mode,
                    calls: 0,
                };
                let result = super::write_event(&mut writer, &[1, 2, 3, 4]);
                match mode {
                    0 => assert!(result.is_ok()),
                    1 => assert!(matches!(result, Err(ProviderError::Write { .. }))),
                    _ => assert_eq!(result, Err(ProviderError::WouldBlock)),
                }
                assert_eq!(writer.calls, 1);
            }
        }
        #[test]
        fn start_preserves_every_numbering_flag_and_lifecycle_edge() {
            for flags in 0_u64..8 {
                let mut bytes = 2_u32.to_ne_bytes().to_vec();
                bytes.extend(flags.to_ne_bytes());
                assert!(
                    matches!(super::parse_event(&bytes).unwrap(), super::Event::Lifecycle(gr_hid::Lifecycle::Start {
                    numbered_input, numbered_output, numbered_feature
                }) if numbered_input == (flags & 4 != 0) && numbered_output == (flags & 2 != 0) && numbered_feature == (flags & 1 != 0))
                );
                assert!(super::parse_event(&bytes[..11]).is_err());
            }
            for (id, expected) in [
                (3_u32, gr_hid::Lifecycle::Stop),
                (4, gr_hid::Lifecycle::Open),
                (5, gr_hid::Lifecycle::Close),
            ] {
                assert!(
                    matches!(super::parse_event(&id.to_ne_bytes()).unwrap(), super::Event::Lifecycle(actual) if actual == expected)
                );
            }
        }

        use super::{
            Event, UHID_EVENT_SIZE, UHID_GET_REPORT, UHID_SET_REPORT, parse_event, put_u16, put_u32,
        };
        use gr_realization_api::ProviderError;

        #[test]
        fn uhid_event_size_matches_the_documented_maximum_layout() {
            assert_eq!(UHID_EVENT_SIZE, 4380);
        }

        #[test]
        fn parses_dynamic_get_and_set_report_requests() {
            let mut get = [0_u8; 10];
            put_u32(&mut get, 0, UHID_GET_REPORT);
            put_u32(&mut get, 4, 42);
            get[8] = 7;
            get[9] = 3;
            assert!(matches!(
                parse_event(&get),
                Ok(Event::Get {
                    id: 42,
                    report_id: 7,
                    report_type: 3
                })
            ));

            let mut set = [0_u8; 14];
            put_u32(&mut set, 0, UHID_SET_REPORT);
            put_u32(&mut set, 4, 99);
            set[8] = 4;
            set[9] = 2;
            put_u16(&mut set, 10, 2);
            set[12..].copy_from_slice(&[0xaa, 0xbb]);
            assert!(matches!(
                parse_event(&set),
                Ok(Event::Set {
                    id: 99,
                    report_id: 4,
                    report_type: 2,
                    bytes
                }) if bytes == [0xaa, 0xbb]
            ));
        }

        #[test]
        fn rejects_truncated_set_report_payloads() {
            let mut set = [0_u8; 12];
            put_u32(&mut set, 0, UHID_SET_REPORT);
            put_u16(&mut set, 10, 1);
            assert!(matches!(parse_event(&set), Err(ProviderError::Read { .. })));
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod integration_tests {
    use super::LinuxUhidProvider;
    use gr_realization_api::{
        ControllerId, NativeControllerRealization, NativeDeviceIdentity, NativeHidRealization,
        NativeProviderFactory, ProviderFrame, ProviderOpenRequest, ProviderRequirements,
        RealizationSelection, RealizationSessionId, RealizationTarget,
    };

    #[test]
    #[ignore = "requires pre-provisioned /dev/uhid access"]
    fn creates_and_destroys_a_process_owned_hid_device() {
        let request = ProviderOpenRequest {
            session: RealizationSessionId(1),
            selection: RealizationSelection {
                controller: ControllerId::new("test.uhid.integration"),
                target: RealizationTarget::LINUX_UHID_USB,
            },
            requirements: ProviderRequirements::default(),
            realization: NativeControllerRealization::Uhid(NativeHidRealization {
                target: RealizationTarget::LINUX_UHID_USB,
                bus_type: 0x03,
                device_name: "virtualgamepad integration test".into(),
                physical_path: String::new(),
                unique_id: String::new(),
                identity: NativeDeviceIdentity {
                    vendor_id: 0xffff,
                    product_id: 2,
                    version: 1,
                },
                descriptor: vec![0x05, 0x01, 0x09, 0x05, 0xa1, 0x01, 0xc0],
                numbered_input_reports: false,
                numbered_output_reports: false,
                numbered_feature_reports: false,
            }),
        };
        let mut session = LinuxUhidProvider
            .open(request)
            .expect("pre-provisioned UHID");
        session
            .send(ProviderFrame::HidInput {
                report_id: None,
                bytes: vec![0],
            })
            .expect("write minimal HID input report");
        session.close().expect("destroy process-owned device");
    }
}

#[cfg(test)]
mod seam_tests {
    #[cfg(target_os = "linux")]
    use super::UHID_EVENT_SIZE;
    use super::{HidTransport, LinuxIo, LinuxIoFactory, LinuxUhidProvider, Session, linux_io};
    use gr_realization_api::{
        ControllerId, NativeControllerRealization, NativeDeviceIdentity, NativeHidRealization,
        NativeProviderFactory, NativeProviderSession, ProviderError, ProviderFrame,
        ProviderOpenRequest, ProviderPreflightError, ProviderRequirements, ProviderState,
        RawReverseEvent, RealizationId, RealizationSelection, RealizationSessionId,
        RealizationTarget,
    };
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Record {
        inputs: Vec<(Option<u8>, Vec<u8>)>,
        get_replies: Vec<(u32, i16, Vec<u8>)>,
        set_replies: Vec<(u32, i16)>,
        destroys: usize,
    }
    struct FakeIo {
        events: VecDeque<Result<linux_io::Event, ProviderError>>,
        input_results: VecDeque<Result<(), ProviderError>>,
        record: Arc<Mutex<Record>>,
    }
    impl LinuxIo for FakeIo {
        fn input(&mut self, id: Option<u8>, bytes: &[u8]) -> Result<(), ProviderError> {
            self.record
                .lock()
                .expect("record")
                .inputs
                .push((id, bytes.to_vec()));
            self.input_results.pop_front().unwrap_or(Ok(()))
        }
        fn get_reply(&mut self, id: u32, status: i16, bytes: &[u8]) -> Result<(), ProviderError> {
            self.record
                .lock()
                .expect("record")
                .get_replies
                .push((id, status, bytes.to_vec()));
            Ok(())
        }
        fn set_reply(&mut self, id: u32, status: i16) -> Result<(), ProviderError> {
            self.record
                .lock()
                .expect("record")
                .set_replies
                .push((id, status));
            Ok(())
        }
        fn read_event(&mut self) -> Result<linux_io::Event, ProviderError> {
            self.events
                .pop_front()
                .unwrap_or(Err(ProviderError::WouldBlock))
        }
        fn destroy(&mut self) -> Result<(), ProviderError> {
            self.record.lock().expect("record").destroys += 1;
            Ok(())
        }
    }
    struct FailingFactory;
    impl LinuxIoFactory for FailingFactory {
        fn preflight(&self, _: &ProviderOpenRequest) -> Result<(), ProviderPreflightError> {
            Ok(())
        }
        fn open(&self, _: &NativeHidRealization) -> Result<Box<dyn LinuxIo>, ProviderError> {
            Err(ProviderError::Open {
                reason: "scripted create failure".into(),
            })
        }
    }
    fn specification() -> NativeHidRealization {
        NativeHidRealization {
            target: RealizationTarget::LINUX_UHID_USB,
            bus_type: 3,
            device_name: "test".into(),
            physical_path: String::new(),
            unique_id: String::new(),
            identity: NativeDeviceIdentity {
                vendor_id: 1,
                product_id: 2,
                version: 3,
            },
            descriptor: vec![1],
            numbered_input_reports: true,
            numbered_output_reports: true,
            numbered_feature_reports: true,
        }
    }
    fn request() -> ProviderOpenRequest {
        ProviderOpenRequest {
            session: RealizationSessionId(8),
            selection: RealizationSelection {
                controller: ControllerId::new("test.uhid"),
                target: RealizationTarget::LINUX_UHID_USB,
            },
            requirements: ProviderRequirements::default(),
            realization: NativeControllerRealization::Uhid(specification()),
        }
    }

    #[derive(Default)]
    struct RecordingFactory {
        preflights: Mutex<usize>,
        specs: Mutex<Vec<NativeHidRealization>>,
        record: Arc<Mutex<Record>>,
    }
    impl LinuxIoFactory for RecordingFactory {
        fn preflight(&self, _: &ProviderOpenRequest) -> Result<(), ProviderPreflightError> {
            *self.preflights.lock().unwrap() += 1;
            Ok(())
        }
        fn open(&self, spec: &NativeHidRealization) -> Result<Box<dyn LinuxIo>, ProviderError> {
            self.specs.lock().unwrap().push(spec.clone());
            Ok(Box::new(FakeIo {
                events: VecDeque::new(),
                input_results: VecDeque::new(),
                record: self.record.clone(),
            }))
        }
    }
    fn targeted(target: RealizationId, bus: u16) -> ProviderOpenRequest {
        let mut request = request();
        request.selection.target = target;
        let NativeControllerRealization::Uhid(spec) = &mut request.realization else {
            unreachable!()
        };
        spec.target = target;
        spec.bus_type = bus;
        request
    }
    #[test]
    fn exact_usb_and_bluetooth_selection_rejects_mismatch_before_any_io() {
        let usb = RealizationId::LINUX_UHID_USB;
        let bt = RealizationId::LINUX_UHID_BLUETOOTH;
        let unknown = RealizationId::new("test.unknown-uhid");
        assert!(LinuxUhidProvider::for_target(unknown).is_err());
        for provider_target in [usb, bt] {
            let provider = LinuxUhidProvider::for_target(provider_target).unwrap();
            for (target, bus) in [(usb, 3), (bt, 5), (unknown, 3), (usb, 5), (bt, 3)] {
                let factory = RecordingFactory::default();
                let request = targeted(target, bus);
                assert_eq!(request.realization.target(), target);
                let result = provider.open_with_factory(request.clone(), &factory);
                let valid = target == provider_target
                    && ((target == usb && bus == 3) || (target == bt && bus == 5));
                assert_eq!(result.is_ok(), valid);
                assert_eq!(*factory.preflights.lock().unwrap(), usize::from(valid));
                assert_eq!(factory.specs.lock().unwrap().len(), usize::from(valid));
                if !valid {
                    assert!(matches!(
                        provider.preflight(&request),
                        Err(ProviderPreflightError::InvalidRequest { .. })
                    ));
                }
                drop(result);
                assert_eq!(factory.record.lock().unwrap().destroys, usize::from(valid));
            }
        }
        let factory = RecordingFactory::default();
        let mut mismatch = targeted(bt, 5);
        mismatch.selection.target = usb;
        assert!(
            LinuxUhidProvider
                .open_with_factory(mismatch, &factory)
                .is_err()
        );
        assert_eq!(*factory.preflights.lock().unwrap(), 0);
    }
    #[test]
    fn concurrent_usb_and_bluetooth_sessions_close_independently() {
        let usb_factory = RecordingFactory::default();
        let bt_factory = RecordingFactory::default();
        let mut usb = LinuxUhidProvider
            .open_with_factory(targeted(RealizationId::LINUX_UHID_USB, 3), &usb_factory)
            .unwrap();
        let mut bt = LinuxUhidProvider::for_target(RealizationId::LINUX_UHID_BLUETOOTH)
            .unwrap()
            .open_with_factory(
                targeted(RealizationId::LINUX_UHID_BLUETOOTH, 5),
                &bt_factory,
            )
            .unwrap();
        usb.close().unwrap();
        usb.close().unwrap();
        assert_eq!(usb_factory.record.lock().unwrap().destroys, 1);
        assert_eq!(bt_factory.record.lock().unwrap().destroys, 0);
        let frame = ProviderFrame::HidInput {
            report_id: Some(1),
            bytes: vec![7],
        };
        assert!(usb.send(frame.clone()).is_err());
        bt.send(frame).unwrap();
        assert_eq!(
            bt_factory.record.lock().unwrap().inputs,
            vec![(Some(1), vec![7])]
        );
        drop(usb);
        drop(bt);
        assert_eq!(usb_factory.record.lock().unwrap().destroys, 1);
        assert_eq!(bt_factory.record.lock().unwrap().destroys, 1);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn create2_encodes_exact_controller_owned_metadata_for_both_buses() {
        for (target, bus) in [
            (RealizationId::LINUX_UHID_USB, 3_u16),
            (RealizationId::LINUX_UHID_BLUETOOTH, 5),
        ] {
            let request = targeted(target, bus);
            let NativeControllerRealization::Uhid(spec) = request.realization else {
                unreachable!()
            };
            let mut actual = Vec::new();
            linux_io::create(&mut actual, &spec).unwrap();
            let mut expected = vec![0; UHID_EVENT_SIZE];
            expected[0..4].copy_from_slice(&11_u32.to_ne_bytes());
            expected[4..8].copy_from_slice(b"test");
            expected[260..262].copy_from_slice(&1_u16.to_ne_bytes());
            expected[262..264].copy_from_slice(&bus.to_ne_bytes());
            expected[264..268].copy_from_slice(&1_u32.to_ne_bytes());
            expected[268..272].copy_from_slice(&2_u32.to_ne_bytes());
            expected[272..276].copy_from_slice(&3_u32.to_ne_bytes());
            expected[280] = 1;
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn failed_creation_returns_no_session() {
        assert!(matches!(
            LinuxUhidProvider.open_with_factory(request(), &FailingFactory),
            Err(ProviderError::Open { .. })
        ));
    }

    #[test]
    #[allow(clippy::too_many_lines)] // One ordered request/reply lifecycle regression.
    fn fake_io_covers_numbering_owned_replies_and_terminal_close() {
        let record = Arc::new(Mutex::new(Record::default()));
        let io = FakeIo {
            events: VecDeque::from([
                Ok(linux_io::Event::Get {
                    id: 77,
                    report_id: 4,
                    report_type: 3,
                }),
                Ok(linux_io::Event::Get {
                    id: 78,
                    report_id: 99,
                    report_type: 3,
                }),
                Ok(linux_io::Event::Set {
                    id: 79,
                    report_id: 2,
                    report_type: 2,
                    bytes: vec![1, 2, 3],
                }),
                Ok(linux_io::Event::Output {
                    bytes: vec![6, 1, 2],
                }),
            ]),
            input_results: VecDeque::from([
                Err(ProviderError::Write {
                    reason: "short write".into(),
                }),
                Ok(()),
            ]),
            record: Arc::clone(&record),
        };
        let mut session = Session::new(Box::new(io), RealizationSessionId(8), &specification());
        assert!(
            session
                .send(ProviderFrame::HidInput {
                    report_id: Some(3),
                    bytes: vec![5]
                })
                .is_err()
        );
        session
            .send(ProviderFrame::HidInput {
                report_id: Some(3),
                bytes: vec![5],
            })
            .expect("retry input");
        let mut events = Vec::new();
        session
            .drain_reverse_events(&mut events)
            .expect("GET request");
        assert!(matches!(
            events[0].event,
            RawReverseEvent::HidGetReportRequest { request_id: 77, .. }
        ));
        assert!(record.lock().unwrap().get_replies.is_empty());
        session
            .send(ProviderFrame::HidGetReportReply {
                request_id: 77,
                status: 0,
                bytes: vec![9],
            })
            .unwrap();
        session
            .drain_reverse_events(&mut events)
            .expect("unsupported GET request");
        session
            .send(ProviderFrame::HidGetReportReply {
                request_id: 78,
                status: -95,
                bytes: vec![],
            })
            .unwrap();
        session
            .drain_reverse_events(&mut events)
            .expect("set-report acknowledgement");
        assert!(matches!(
            events[2].event,
            RawReverseEvent::HidSetReportRequest {
                request_id: 79,
                report_id: 2,
                report_type: 2,
                ref bytes,
            } if bytes == &[1, 2, 3]
        ));
        assert!(record.lock().unwrap().set_replies.is_empty());
        session
            .send(ProviderFrame::HidSetReportReply {
                request_id: 79,
                status: 0,
            })
            .unwrap();
        assert!(
            session
                .send(ProviderFrame::HidSetReportReply {
                    request_id: 79,
                    status: 0
                })
                .is_err()
        );
        session.drain_reverse_events(&mut events).expect("output");
        assert!(
            matches!(events[3].event, RawReverseEvent::HidOutput { report_id: Some(6), ref bytes } if bytes == &[1, 2])
        );
        let observed = record.lock().expect("record");
        assert_eq!(
            observed.inputs,
            vec![(Some(3), vec![5]), (Some(3), vec![5])]
        );
        assert_eq!(
            observed.get_replies,
            vec![(77, 0, vec![9]), (78, -95, vec![])]
        );
        assert_eq!(observed.set_replies, vec![(79, 0)]);
        drop(observed);
        session.close().expect("close");
        assert!(matches!(
            session.send(ProviderFrame::HidInput {
                report_id: None,
                bytes: vec![]
            }),
            Err(ProviderError::Closed)
        ));
        session.close().expect("repeat close");
        assert_eq!(record.lock().expect("record").destroys, 1);
    }
    #[test]
    fn malformed_numbered_output_does_not_interrupt_input_or_request_replies() {
        use gr_hid::{
            Command, Delivery, HostEvent, Lifecycle, Reply, Report, ReportType, Transport,
        };

        let record = Arc::new(Mutex::new(Record::default()));
        let start = Lifecycle::Start {
            numbered_input: true,
            numbered_output: true,
            numbered_feature: false,
        };
        let rumble = Report::new(ReportType::Output, Some(3), vec![1; 8]).unwrap();
        let io = FakeIo {
            record: Arc::clone(&record),
            input_results: VecDeque::new(),
            events: VecDeque::from([
                Ok(linux_io::Event::Lifecycle(start)),
                Ok(linux_io::Event::Output { bytes: vec![0; 8] }),
                Ok(linux_io::Event::Output { bytes: Vec::new() }),
                Ok(linux_io::Event::Set {
                    id: 42,
                    report_id: 3,
                    report_type: 1,
                    bytes: rumble.wire(),
                }),
                Ok(linux_io::Event::Output {
                    bytes: rumble.wire(),
                }),
            ]),
        };
        let id = RealizationSessionId(8);
        let session = Session::new(Box::new(io), id, &specification());
        let mut transport = HidTransport::from_session(Box::new(session), id, [true; 3]);
        assert_eq!(transport.event(), Ok(Some(HostEvent::Lifecycle(start))));

        let input = Command::Input(Report::new(ReportType::Input, Some(1), vec![5]).unwrap());
        for (index, (report_id, length)) in [(Some(0), 8), (None, 0)].into_iter().enumerate() {
            assert_eq!(transport.event(), Ok(None));
            let diagnostics = transport.diagnostics();
            assert_eq!(diagnostics.dropped_writes, index as u64 + 1);
            assert_eq!(
                diagnostics.last_dropped_write,
                Some(gr_realization_api::DroppedWrite {
                    event_type: 6,
                    report_id,
                    length
                })
            );
            assert_eq!(diagnostics.state, ProviderState::Open);
            assert_eq!(diagnostics.frames_sent, index as u64);
            assert_eq!(diagnostics.reverse_events_drained, 1);
            assert_eq!(diagnostics.lifecycle_events, 1);
            assert_eq!(diagnostics.write_failures, 0);
            assert_eq!(diagnostics.last_error, None);
            assert_eq!(transport.submit(&input), Delivery::Submitted);
        }
        assert!(record.lock().unwrap().set_replies.is_empty());
        let Some(HostEvent::Request(request)) = transport.event().unwrap() else {
            panic!("expected the next numbered SET_REPORT");
        };
        assert_eq!(request.kind, gr_hid::RequestKind::Set(rumble.clone()));
        assert_eq!(
            transport.submit(&Command::Reply {
                token: request.token,
                reply: Reply::Set(Ok(())),
            }),
            Delivery::Submitted
        );
        assert_eq!(transport.event(), Ok(Some(HostEvent::Output(rumble))));
        assert_eq!(transport.event(), Ok(None));
        transport.close().unwrap();
        transport.close().unwrap();
        drop(transport);

        let observed = record.lock().unwrap();
        assert_eq!(observed.inputs, vec![(Some(1), vec![5]); 2]);
        assert_eq!(observed.set_replies, [(42, 0)]);
        assert!(observed.get_replies.is_empty());
        assert_eq!(observed.destroys, 1);
    }
    #[test]
    fn start_flags_override_descriptor_hints_and_drop_closes_once() {
        let record = Arc::new(Mutex::new(Record::default()));
        let io = FakeIo {
            record: record.clone(),
            input_results: VecDeque::new(),
            events: VecDeque::from([
                Ok(linux_io::Event::Lifecycle(gr_hid::Lifecycle::Start {
                    numbered_input: false,
                    numbered_output: false,
                    numbered_feature: false,
                })),
                Ok(linux_io::Event::Output { bytes: vec![0, 1] }),
            ]),
        };
        let mut session = Session::new(Box::new(io), RealizationSessionId(8), &specification());
        let mut events = Vec::new();
        session.drain_reverse_events(&mut events).unwrap();
        assert!(matches!(
            events[0].event,
            RawReverseEvent::HidLifecycle(gr_hid::Lifecycle::Start {
                numbered_input: false,
                ..
            })
        ));
        session
            .send(ProviderFrame::HidInput {
                report_id: None,
                bytes: vec![1],
            })
            .unwrap();
        assert!(
            session
                .send(ProviderFrame::HidInput {
                    report_id: Some(1),
                    bytes: vec![1]
                })
                .is_err()
        );
        session.drain_reverse_events(&mut events).unwrap();
        assert!(matches!(
            events[1].event,
            RawReverseEvent::HidOutput { report_id: None, ref bytes } if bytes == &[0, 1]
        ));
        session.close().unwrap();
        assert_eq!(
            session.drain_reverse_events(&mut events),
            Err(ProviderError::Closed)
        );
        drop(session);
        assert_eq!(record.lock().unwrap().destroys, 1);
    }
}
#[cfg(not(target_os = "linux"))]
mod linux_io {
    use gr_realization_api::{
        NativeHidRealization, ProviderError, ProviderPreflightError, RealizationTarget,
    };
    use std::fs::File;
    // Keep the reverse-event shape available to the platform-neutral session
    // dispatcher. `open_node` still rejects this provider outside Linux, so no
    // non-Linux backend is implied by these declarations.
    #[allow(dead_code)]
    pub enum Event {
        Output {
            bytes: Vec<u8>,
        },
        Get {
            id: u32,
            report_id: u8,
            report_type: u8,
        },
        Set {
            id: u32,
            report_id: u8,
            report_type: u8,
            bytes: Vec<u8>,
        },
        Lifecycle(gr_hid::Lifecycle),
    }
    pub fn open_node(target: RealizationTarget) -> Result<File, ProviderPreflightError> {
        Err(ProviderPreflightError::UnsupportedPlatform { target })
    }
    pub fn create(_: &mut File, _: &NativeHidRealization) -> Result<(), ProviderError> {
        Err(ProviderError::Open {
            reason: "unsupported platform".into(),
        })
    }
    pub fn input(_: &mut File, _: Option<u8>, _: &[u8]) -> Result<(), ProviderError> {
        unreachable!()
    }
    pub fn get_reply(_: &mut File, _: u32, _: i16, _: &[u8]) -> Result<(), ProviderError> {
        unreachable!()
    }
    pub fn set_reply(_: &mut File, _: u32, _: i16) -> Result<(), ProviderError> {
        unreachable!()
    }
    #[allow(clippy::unnecessary_wraps)] // matches the Linux signature
    pub fn destroy(_: &mut File) -> Result<(), ProviderError> {
        Ok(())
    }
    pub fn read_event(_: &mut File) -> Result<Event, ProviderError> {
        unreachable!()
    }
}
