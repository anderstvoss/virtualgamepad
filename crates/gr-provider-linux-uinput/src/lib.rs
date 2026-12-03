#![deny(unsafe_code)]
//! Generic Linux uinput realization provider.
use gr_realization_api::provider_support::{basic_diagnostics, map_device_node_error};
use gr_realization_api::{
    EvdevEvent, EventReadiness, NativeControllerRealization, NativeEvdevRealization,
    NativeProviderFactory, NativeProviderSession, ProviderCapabilities, ProviderDiagnostics,
    ProviderError, ProviderFrame, ProviderOpenRequest, ProviderPreflightError,
    ProviderReverseEventSink, ProviderState, RealizationSessionId, RealizationTarget,
};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};

#[derive(Default)]
pub struct LinuxUinputProvider;
impl NativeProviderFactory for LinuxUinputProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::for_target(RealizationTarget::LINUX_UINPUT, true)
    }
    fn preflight(&self, request: &ProviderOpenRequest) -> Result<(), ProviderPreflightError> {
        LiveLinuxIoFactory.preflight(request)
    }
    fn open(
        &self,
        request: ProviderOpenRequest,
    ) -> Result<Box<dyn NativeProviderSession>, ProviderError> {
        self.open_with_factory(request, &LiveLinuxIoFactory)
    }
}

impl LinuxUinputProvider {
    fn open_with_factory(
        &self,
        request: ProviderOpenRequest,
        factory: &dyn LinuxIoFactory,
    ) -> Result<Box<dyn NativeProviderSession>, ProviderError> {
        request
            .validate_against(self.capabilities())
            .map_err(|error| ProviderError::Unsupported {
                reason: error.to_string(),
            })?;
        factory.preflight(&request)?;
        let NativeControllerRealization::Evdev(specification) = request.realization else {
            return Err(ProviderError::Unsupported {
                reason: "uinput requires evdev realization".into(),
            });
        };
        let io = factory.open(&specification)?;
        Ok(Box::new(Session::new(io, request.session)))
    }
}

trait LinuxIoFactory: Send + Sync {
    fn preflight(&self, request: &ProviderOpenRequest) -> Result<(), ProviderPreflightError>;
    fn open(
        &self,
        specification: &NativeEvdevRealization,
    ) -> Result<Box<dyn LinuxIo>, ProviderError>;
}

trait LinuxIo: Send {
    fn host_path(&self) -> Option<String> {
        None
    }
    fn write_events(&mut self, events: &[EvdevEvent]) -> Result<(), ProviderError>;
    fn drain_event(
        &mut self,
        out: &mut dyn ProviderReverseEventSink,
        session: RealizationSessionId,
        sequence: &mut u64,
    ) -> Result<(), ProviderError>;
    fn finish_upload(&mut self, request_id: u32, status: i32) -> Result<(), ProviderError>;
    fn finish_erase(&mut self, request_id: u32, status: i32) -> Result<(), ProviderError>;
    fn discard_pending(&mut self);
    fn destroy(&mut self) -> Result<(), ProviderError>;
}

struct LiveLinuxIoFactory;
impl LinuxIoFactory for LiveLinuxIoFactory {
    fn preflight(&self, _: &ProviderOpenRequest) -> Result<(), ProviderPreflightError> {
        check_device_node(RealizationTarget::LINUX_UINPUT, "/dev/uinput")
    }
    fn open(
        &self,
        specification: &NativeEvdevRealization,
    ) -> Result<Box<dyn LinuxIo>, ProviderError> {
        Ok(Box::new(LiveLinuxIo {
            file: linux_io::open_and_create(specification)?,
            uploads: HashMap::new(),
            erases: HashMap::new(),
        }))
    }
}

// The non-Linux stub's force-feedback handles are unit structs.
#[cfg_attr(not(target_os = "linux"), allow(clippy::zero_sized_map_values))]
struct LiveLinuxIo {
    file: File,
    uploads: HashMap<u32, linux_io::FfUpload>,
    erases: HashMap<u32, linux_io::FfErase>,
}
impl LinuxIo for LiveLinuxIo {
    fn host_path(&self) -> Option<String> {
        linux_io::host_path(&self.file)
    }
    fn write_events(&mut self, events: &[EvdevEvent]) -> Result<(), ProviderError> {
        linux_io::write_events(&mut self.file, events)
    }
    fn drain_event(
        &mut self,
        out: &mut dyn ProviderReverseEventSink,
        session: RealizationSessionId,
        sequence: &mut u64,
    ) -> Result<(), ProviderError> {
        linux_io::drain_event(
            &mut self.file,
            out,
            session,
            sequence,
            &mut self.uploads,
            &mut self.erases,
        )
    }
    fn finish_upload(&mut self, request_id: u32, status: i32) -> Result<(), ProviderError> {
        let upload =
            self.uploads
                .get(&request_id)
                .copied()
                .ok_or_else(|| ProviderError::Unsupported {
                    reason: "unknown force-feedback upload request".into(),
                })?;
        linux_io::end_upload(&mut self.file, upload, status)?;
        self.uploads.remove(&request_id);
        Ok(())
    }
    fn finish_erase(&mut self, request_id: u32, status: i32) -> Result<(), ProviderError> {
        let erase =
            self.erases
                .get(&request_id)
                .copied()
                .ok_or_else(|| ProviderError::Unsupported {
                    reason: "unknown force-feedback erase request".into(),
                })?;
        linux_io::end_erase(&mut self.file, erase, status)?;
        self.erases.remove(&request_id);
        Ok(())
    }
    fn discard_pending(&mut self) {
        self.uploads.clear();
        self.erases.clear();
    }
    fn destroy(&mut self) -> Result<(), ProviderError> {
        linux_io::destroy(&mut self.file)
    }
}

fn check_device_node(target: RealizationTarget, path: &str) -> Result<(), ProviderPreflightError> {
    if !cfg!(target_os = "linux") {
        return Err(ProviderPreflightError::UnsupportedPlatform { target });
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map(|_| ())
        .map_err(|error| map_device_node_error(target, path, &error))
}
struct Session {
    io: Box<dyn LinuxIo>,
    id: RealizationSessionId,
    state: ProviderState,
    sent: u64,
    reverse: u64,
    failures: u64,
    last_error: Option<String>,
}
impl Session {
    fn new(io: Box<dyn LinuxIo>, id: RealizationSessionId) -> Self {
        Self {
            io,
            id,
            state: ProviderState::Open,
            sent: 0,
            reverse: 0,
            failures: 0,
            last_error: None,
        }
    }
}
impl NativeProviderSession for Session {
    fn host_path(&self) -> Option<String> {
        (self.state == ProviderState::Open)
            .then(|| self.io.host_path())
            .flatten()
    }
    fn send(&mut self, frame: ProviderFrame) -> Result<(), ProviderError> {
        if self.state != ProviderState::Open {
            self.failures += 1;
            return Err(ProviderError::Closed);
        }
        let result = match frame {
            ProviderFrame::Evdev(events) => self.io.write_events(&events),
            ProviderFrame::ForceFeedbackUploadReply { request_id, status } => {
                self.io.finish_upload(request_id, status)
            }
            ProviderFrame::ForceFeedbackEraseReply { request_id, status } => {
                self.io.finish_erase(request_id, status)
            }
            _ => Err(ProviderError::Unsupported {
                reason: "uinput accepts evdev frames and force-feedback replies only".into(),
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
        let result = self.io.drain_event(out, self.id, &mut self.reverse);
        if let Err(error) = &result {
            if !matches!(error, ProviderError::WouldBlock) {
                self.failures += 1;
                self.last_error = Some(error.to_string());
            }
        }
        result
    }
    fn readiness(&self) -> EventReadiness {
        EventReadiness::AlwaysPoll
    }
    fn diagnostics(&self) -> ProviderDiagnostics {
        basic_diagnostics(
            self.state,
            self.sent,
            self.reverse,
            self.failures,
            self.last_error.clone(),
        )
    }
    fn close(&mut self) -> Result<(), ProviderError> {
        if self.state == ProviderState::Closed {
            return Ok(());
        }
        self.state = ProviderState::Closed;
        self.io.discard_pending();
        let result = self.io.destroy();
        if let Err(error) = &result {
            self.failures += 1;
            self.last_error = Some(error.to_string());
        }
        result
    }
}

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
#[allow(
    clippy::borrow_as_ptr,
    clippy::cast_sign_loss,
    clippy::ref_as_ptr,
    clippy::unnecessary_cast
)]
mod linux_io {
    use gr_realization_api::{
        EvdevEvent, ForceFeedbackEffect, NativeEvdevRealization, ProviderError,
        ProviderReverseEvent, ProviderReverseEventSink, RawReverseEvent, RealizationSessionId,
        RumbleEffect,
    };
    use std::collections::HashMap;
    use std::fs::{File, OpenOptions};
    use std::io::ErrorKind;
    use std::io::Write;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;

    const EV_UINPUT: u16 = 0x0101;
    const UI_FF_UPLOAD: u16 = 1;
    const UI_FF_ERASE: u16 = 2;
    const EV_SYN: u16 = 0;
    const SYN_REPORT: u16 = 0;
    const UINPUT_MAX_NAME_SIZE: usize = 80;
    const IOC_NRBITS: u64 = 8;
    const IOC_TYPEBITS: u64 = 8;
    const IOC_SIZEBITS: u64 = 14;
    const IOC_NRSHIFT: u64 = 0;
    const IOC_TYPESHIFT: u64 = IOC_NRSHIFT + IOC_NRBITS;
    const IOC_SIZESHIFT: u64 = IOC_TYPESHIFT + IOC_TYPEBITS;
    const IOC_DIRSHIFT: u64 = IOC_SIZESHIFT + IOC_SIZEBITS;
    const IOC_WRITE: u64 = 1;
    const IOC_READ: u64 = 2;
    const IOC_READ_WRITE: u64 = 3;
    const IOC_NONE: u64 = 0;
    const fn ioctl_code(direction: u64, number: u64, size: usize) -> libc::c_ulong {
        ((direction << IOC_DIRSHIFT)
            | ((b'U' as u64) << IOC_TYPESHIFT)
            | (number << IOC_NRSHIFT)
            | ((size as u64) << IOC_SIZESHIFT)) as libc::c_ulong
    }
    #[repr(C)]
    struct InputId {
        bustype: u16,
        vendor: u16,
        product: u16,
        version: u16,
    }
    #[repr(C)]
    struct UinputSetup {
        id: InputId,
        name: [u8; UINPUT_MAX_NAME_SIZE],
        ff_effects_max: u32,
    }
    #[repr(C)]
    struct InputAbsinfo {
        value: i32,
        minimum: i32,
        maximum: i32,
        fuzz: i32,
        flat: i32,
        resolution: i32,
    }
    #[repr(C)]
    struct UinputAbsSetup {
        code: u16,
        _pad: u16,
        absinfo: InputAbsinfo,
    }
    #[repr(C)]
    struct InputEvent {
        time: libc::timeval,
        event_type: u16,
        code: u16,
        value: i32,
    }
    pub type FfUpload = libc::uinput_ff_upload;
    pub type FfErase = libc::uinput_ff_erase;
    fn ioctl(
        fd: i32,
        request: libc::c_ulong,
        pointer: *mut libc::c_void,
    ) -> Result<(), ProviderError> {
        // SAFETY: callers pass a live uinput descriptor and a pointer to a buffer
        // whose type and size match `request`; the kernel only accesses that buffer.
        let result = unsafe { libc::ioctl(fd, request, pointer) };
        if result == -1 {
            Err(ProviderError::Open {
                reason: std::io::Error::last_os_error().to_string(),
            })
        } else {
            Ok(())
        }
    }
    fn set_bit(fd: i32, number: u64, value: u16) -> Result<(), ProviderError> {
        let request = ioctl_code(IOC_WRITE, number, std::mem::size_of::<i32>());
        // SAFETY: set-bit requests take an integer argument, not a pointer, so no
        // memory is accessed through it; `fd` is a live uinput descriptor.
        let result = unsafe { libc::ioctl(fd, request, libc::c_ulong::from(value)) };
        if result == -1 {
            Err(ProviderError::Open {
                reason: std::io::Error::last_os_error().to_string(),
            })
        } else {
            Ok(())
        }
    }
    pub fn host_path(file: &File) -> Option<String> {
        let mut name = [0_u8; 80];
        ioctl(
            file.as_raw_fd(),
            ioctl_code(IOC_READ, 44, name.len()),
            name.as_mut_ptr().cast(),
        )
        .ok()?;
        let end = name.iter().position(|b| *b == 0)?;
        let name = std::str::from_utf8(&name[..end]).ok()?;
        let index = name.strip_prefix("input")?;
        if index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some(format!("/sys/devices/virtual/input/{name}"))
    }

    pub fn open_and_create(spec: &NativeEvdevRealization) -> Result<File, ProviderError> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open("/dev/uinput")
            .map_err(|error| ProviderError::Open {
                reason: error.to_string(),
            })?;
        let fd = file.as_raw_fd();
        if let Some(path) = &spec.physical_path {
            let path =
                std::ffi::CString::new(path.as_bytes()).map_err(|_| ProviderError::Open {
                    reason: "invalid prepared physical label".into(),
                })?;
            ioctl(
                fd,
                ioctl_code(IOC_WRITE, 108, std::mem::size_of::<*const libc::c_char>()),
                path.as_ptr().cast_mut().cast(),
            )
            .map_err(|error| context(error, "UI_SET_PHYS", 0))?;
        }
        for event in &spec.event_codes {
            set_bit(fd, 100, *event).map_err(|error| context(error, "UI_SET_EVBIT", *event))?;
        }
        for key in &spec.key_codes {
            set_bit(fd, 101, *key).map_err(|error| context(error, "UI_SET_KEYBIT", *key))?;
        }
        for axis in &spec.relative_axes {
            set_bit(fd, 102, *axis).map_err(|error| context(error, "UI_SET_RELBIT", *axis))?;
        }
        for axis in &spec.absolute_axes {
            set_bit(fd, 103, axis.code)
                .map_err(|error| context(error, "UI_SET_ABSBIT", axis.code))?;
            let mut setup = UinputAbsSetup {
                code: axis.code,
                _pad: 0,
                absinfo: InputAbsinfo {
                    value: 0,
                    minimum: axis.minimum,
                    maximum: axis.maximum,
                    fuzz: 0,
                    flat: axis.flat,
                    resolution: 0,
                },
            };
            ioctl(
                fd,
                ioctl_code(IOC_WRITE, 4, std::mem::size_of::<UinputAbsSetup>()),
                (&mut setup as *mut UinputAbsSetup).cast(),
            )
            .map_err(|error| context(error, "UI_ABS_SETUP", axis.code))?;
        }
        for effect in &spec.force_feedback_codes {
            set_bit(fd, 107, *effect).map_err(|error| context(error, "UI_SET_FFBIT", *effect))?;
        }
        for led in &spec.led_codes {
            set_bit(fd, 105, *led).map_err(|error| context(error, "UI_SET_LEDBIT", *led))?;
        }
        for switch in &spec.switch_codes {
            set_bit(fd, 109, *switch).map_err(|error| context(error, "UI_SET_SWBIT", *switch))?;
        }
        let mut setup = UinputSetup {
            id: InputId {
                bustype: spec.bus_type,
                vendor: spec.identity.vendor_id,
                product: spec.identity.product_id,
                version: spec.identity.version,
            },
            name: [0; UINPUT_MAX_NAME_SIZE],
            ff_effects_max: u32::from(!spec.force_feedback_codes.is_empty()) * 64,
        };
        let length = spec.device_name.len().min(UINPUT_MAX_NAME_SIZE - 1);
        setup.name[..length].copy_from_slice(&spec.device_name.as_bytes()[..length]);
        ioctl(
            fd,
            ioctl_code(IOC_WRITE, 3, std::mem::size_of::<UinputSetup>()),
            (&mut setup as *mut UinputSetup).cast(),
        )
        .map_err(|error| context(error, "UI_DEV_SETUP", 0))?;
        ioctl(fd, ioctl_code(IOC_NONE, 1, 0), std::ptr::null_mut())
            .map_err(|error| context(error, "UI_DEV_CREATE", 0))?;
        Ok(file)
    }
    fn context(error: ProviderError, operation: &str, value: u16) -> ProviderError {
        let suffix = if value == 0 {
            String::new()
        } else {
            format!(" ({value})")
        };
        match error {
            ProviderError::Open { reason } => ProviderError::Open {
                reason: format!("{operation}{suffix}: {reason}"),
            },
            other => other,
        }
    }
    pub fn write_events(io: &mut File, events: &[EvdevEvent]) -> Result<(), ProviderError> {
        validate_frame(events)?;
        for event in events {
            let raw = InputEvent {
                time: libc::timeval {
                    tv_sec: 0,
                    tv_usec: 0,
                },
                event_type: event.event_type,
                code: event.code,
                value: event.value,
            };
            // SAFETY: `raw` is a fully initialized `#[repr(C)]` value that outlives the
            // slice; viewing its bytes for exactly `size_of::<InputEvent>()` is in bounds.
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    (&raw as *const InputEvent).cast(),
                    std::mem::size_of::<InputEvent>(),
                )
            };
            io.write_all(bytes).map_err(|error| ProviderError::Write {
                reason: error.to_string(),
            })?;
        }
        Ok(())
    }
    fn validate_frame(events: &[EvdevEvent]) -> Result<(), ProviderError> {
        if events
            .last()
            .is_none_or(|event| event.event_type != EV_SYN || event.code != SYN_REPORT)
        {
            return Err(ProviderError::Write {
                reason: "evdev frame must end with SYN_REPORT".into(),
            });
        }
        Ok(())
    }
    // Decode ABI fields only; the controller decides acceptance. libc supplies
    // native union alignment and ioctl sizes instead of a fixed 48-byte layout.
    pub(super) fn decode_effect(effect: &libc::ff_effect) -> ForceFeedbackEffect {
        if effect.type_ != 0x50 {
            return ForceFeedbackEffect::Unsupported {
                id: effect.id,
                kind: effect.type_,
            };
        }
        let bytes = effect.u[0].to_ne_bytes();
        ForceFeedbackEffect::Rumble(RumbleEffect {
            id: effect.id,
            strong: u16::from_ne_bytes([bytes[0], bytes[1]]),
            weak: u16::from_ne_bytes([bytes[2], bytes[3]]),
            length_ms: effect.replay.length,
            delay_ms: effect.replay.delay,
            trigger_button: effect.trigger.button,
            trigger_interval_ms: effect.trigger.interval,
        })
    }

    pub fn drain_event(
        io: &mut File,
        out: &mut dyn ProviderReverseEventSink,
        session: RealizationSessionId,
        sequence: &mut u64,
        uploads: &mut HashMap<u32, FfUpload>,
        erases: &mut HashMap<u32, FfErase>,
    ) -> Result<(), ProviderError> {
        let mut raw = std::mem::MaybeUninit::<InputEvent>::zeroed();
        // SAFETY: the destination is a live, writable buffer of exactly
        // `size_of::<InputEvent>()` bytes and the descriptor is owned by `io`.
        let read = unsafe {
            libc::read(
                io.as_raw_fd(),
                raw.as_mut_ptr().cast(),
                std::mem::size_of::<InputEvent>(),
            )
        };
        if read == -1 {
            let error = std::io::Error::last_os_error();
            return Err(if error.kind() == ErrorKind::WouldBlock {
                ProviderError::WouldBlock
            } else {
                ProviderError::Read {
                    reason: error.to_string(),
                }
            });
        }
        if read as usize != std::mem::size_of::<InputEvent>() {
            return Err(ProviderError::Read {
                reason: "truncated uinput event".into(),
            });
        }
        // SAFETY: the buffer was zero-initialized and the full-size read above
        // succeeded; `InputEvent` consists of integer fields valid for any bytes.
        let event = unsafe { raw.assume_init() };
        *sequence += 1;
        let event = if event.event_type == EV_UINPUT && event.code == UI_FF_UPLOAD {
            let request_id = u32::try_from(event.value).map_err(|_| ProviderError::Read {
                reason: "negative force-feedback request id".into(),
            })?;
            let upload = begin_upload(io, request_id)?;
            let effect = decode_effect(&upload.effect);
            uploads.insert(request_id, upload);
            RawReverseEvent::ForceFeedbackUpload { request_id, effect }
        } else if event.event_type == EV_UINPUT && event.code == UI_FF_ERASE {
            let request_id = u32::try_from(event.value).map_err(|_| ProviderError::Read {
                reason: "negative force-feedback request id".into(),
            })?;
            let erase = begin_erase(io, request_id)?;
            let effect_id = erase.effect_id;
            erases.insert(request_id, erase);
            RawReverseEvent::ForceFeedbackErase {
                request_id,
                effect_id,
            }
        } else {
            RawReverseEvent::Evdev(vec![EvdevEvent {
                event_type: event.event_type,
                code: event.code,
                value: event.value,
            }])
        };
        out.push(ProviderReverseEvent {
            session,
            sequence: *sequence,
            event,
        });
        Ok(())
    }
    fn begin_upload(io: &mut File, request_id: u32) -> Result<FfUpload, ProviderError> {
        // The libc upload consists solely of integer fields and an integer
        // representation of the native union; all-zero is a valid ioctl buffer.
        // SAFETY: see above; all-zero is a valid value for this integer-only type.
        let mut upload: FfUpload = unsafe { std::mem::zeroed() };
        upload.request_id = request_id;
        ioctl(
            io.as_raw_fd(),
            ioctl_code(IOC_READ_WRITE, 200, std::mem::size_of::<FfUpload>()),
            (&mut upload as *mut FfUpload).cast(),
        )?;
        Ok(upload)
    }
    pub fn end_upload(
        io: &mut File,
        mut upload: FfUpload,
        status: i32,
    ) -> Result<(), ProviderError> {
        upload.retval = status;
        ioctl(
            io.as_raw_fd(),
            ioctl_code(IOC_WRITE, 201, std::mem::size_of::<FfUpload>()),
            (&mut upload as *mut FfUpload).cast(),
        )
    }
    fn begin_erase(io: &mut File, request_id: u32) -> Result<FfErase, ProviderError> {
        let mut erase = FfErase {
            request_id,
            retval: 0,
            effect_id: 0,
        };
        ioctl(
            io.as_raw_fd(),
            ioctl_code(IOC_READ_WRITE, 202, std::mem::size_of::<FfErase>()),
            (&mut erase as *mut FfErase).cast(),
        )?;
        Ok(erase)
    }
    pub fn end_erase(io: &mut File, mut erase: FfErase, status: i32) -> Result<(), ProviderError> {
        erase.retval = status;
        ioctl(
            io.as_raw_fd(),
            ioctl_code(IOC_WRITE, 203, std::mem::size_of::<FfErase>()),
            (&mut erase as *mut FfErase).cast(),
        )
    }
    pub fn destroy(io: &mut File) -> Result<(), ProviderError> {
        ioctl(
            io.as_raw_fd(),
            ioctl_code(IOC_NONE, 2, 0),
            std::ptr::null_mut(),
        )
    }

    #[cfg(test)]
    mod tests {
        use super::{
            EV_SYN, FfErase, FfUpload, InputAbsinfo, InputEvent, InputId, SYN_REPORT,
            UinputAbsSetup, UinputSetup, validate_frame,
        };
        use gr_realization_api::{EvdevEvent, ProviderError};

        #[test]
        fn linux_uapi_layouts_match_the_supported_abi() {
            assert_eq!(std::mem::size_of::<FfUpload>(), 104);
            assert_eq!(std::mem::size_of::<FfErase>(), 12);
            assert_eq!(std::mem::size_of::<UinputSetup>(), 92);
            assert_eq!(std::mem::size_of::<UinputAbsSetup>(), 28);
            assert_eq!(std::mem::size_of::<InputId>(), 8);
            assert_eq!(std::mem::size_of::<InputAbsinfo>(), 24);
            #[cfg(target_pointer_width = "64")]
            assert_eq!(std::mem::size_of::<InputEvent>(), 24);
            #[cfg(target_pointer_width = "32")]
            assert_eq!(std::mem::size_of::<InputEvent>(), 16);
        }

        #[test]
        fn evdev_frame_requires_a_final_synchronization_event() {
            assert!(
                validate_frame(&[EvdevEvent {
                    event_type: EV_SYN,
                    code: SYN_REPORT,
                    value: 0,
                }])
                .is_ok()
            );
            assert!(matches!(
                validate_frame(&[EvdevEvent {
                    event_type: 1,
                    code: 304,
                    value: 1,
                }]),
                Err(ProviderError::Write { .. })
            ));
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod integration_tests {
    use super::LinuxUinputProvider;
    use gr_realization_api::{
        ControllerId, EvdevEvent, NativeControllerRealization, NativeDeviceIdentity,
        NativeEvdevRealization, NativeProviderFactory, ProviderFrame, ProviderOpenRequest,
        ProviderRequirements, RealizationSelection, RealizationSessionId, RealizationTarget,
    };

    #[test]
    #[ignore = "requires pre-provisioned /dev/uinput access"]
    fn creates_and_destroys_a_process_owned_device() {
        let physical = format!("virtualgamepad/test/p{}", std::process::id());
        let request = ProviderOpenRequest {
            session: RealizationSessionId(1),
            selection: RealizationSelection {
                controller: ControllerId::new("test.uinput.integration"),
                target: RealizationTarget::LINUX_UINPUT,
            },
            requirements: ProviderRequirements::default(),
            realization: NativeControllerRealization::Evdev(NativeEvdevRealization {
                bus_type: 0x03,
                physical_path: Some(physical.clone()),
                device_name: "virtualgamepad integration test".into(),
                identity: NativeDeviceIdentity {
                    vendor_id: 0xffff,
                    product_id: 1,
                    version: 1,
                },
                event_codes: vec![1],
                key_codes: vec![304],
                absolute_axes: vec![],
                relative_axes: vec![],
                led_codes: vec![],
                switch_codes: vec![],
                force_feedback_codes: vec![],
            }),
        };
        let mut session = LinuxUinputProvider
            .open(request)
            .expect("pre-provisioned uinput");
        let host = session.host_path().expect("kernel-observed uinput sysname");
        assert_eq!(
            std::fs::read_to_string(format!("{host}/phys"))
                .unwrap()
                .trim(),
            physical
        );
        session
            .send(ProviderFrame::Evdev(vec![
                EvdevEvent {
                    event_type: 1,
                    code: 304,
                    value: 1,
                },
                EvdevEvent {
                    event_type: 0,
                    code: 0,
                    value: 0,
                },
            ]))
            .expect("write synchronized event frame");
        session.close().expect("destroy process-owned device");
        session.close().expect("idempotent close");
        assert!(session.host_path().is_none());
        assert!(!std::path::Path::new(&host).exists());
    }
}

#[cfg(test)]
mod seam_tests {
    #[cfg(target_os = "linux")]
    use super::linux_io;
    use super::{LinuxIo, LinuxIoFactory, LinuxUinputProvider, Session};
    #[cfg(target_os = "linux")]
    use gr_realization_api::RumbleEffect;
    use gr_realization_api::{
        ControllerId, EvdevEvent, ForceFeedbackEffect, NativeControllerRealization,
        NativeDeviceIdentity, NativeEvdevRealization, NativeProviderSession, ProviderError,
        ProviderFrame, ProviderOpenRequest, ProviderPreflightError, ProviderRequirements,
        ProviderReverseEvent, ProviderReverseEventSink, RawReverseEvent, RealizationSelection,
        RealizationSessionId, RealizationTarget,
    };
    use std::collections::{HashSet, VecDeque};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Record {
        writes: usize,
        uploads: Vec<(u32, i32)>,
        destroys: usize,
    }
    struct FakeIo {
        writes: VecDeque<Result<(), ProviderError>>,
        events: VecDeque<Result<RawReverseEvent, ProviderError>>,
        upload_results: VecDeque<Result<(), ProviderError>>,
        pending_uploads: HashSet<u32>,
        record: Arc<Mutex<Record>>,
    }
    impl LinuxIo for FakeIo {
        fn write_events(&mut self, _: &[EvdevEvent]) -> Result<(), ProviderError> {
            self.record.lock().expect("record").writes += 1;
            self.writes.pop_front().unwrap_or(Ok(()))
        }
        fn drain_event(
            &mut self,
            out: &mut dyn ProviderReverseEventSink,
            session: RealizationSessionId,
            sequence: &mut u64,
        ) -> Result<(), ProviderError> {
            match self
                .events
                .pop_front()
                .unwrap_or(Err(ProviderError::WouldBlock))?
            {
                event @ RawReverseEvent::ForceFeedbackUpload { request_id, .. } => {
                    self.pending_uploads.insert(request_id);
                    *sequence += 1;
                    out.push(ProviderReverseEvent {
                        session,
                        sequence: *sequence,
                        event,
                    });
                    Ok(())
                }
                event
                @ (RawReverseEvent::ForceFeedbackErase { .. } | RawReverseEvent::Evdev(_)) => {
                    *sequence += 1;
                    out.push(ProviderReverseEvent {
                        session,
                        sequence: *sequence,
                        event,
                    });
                    Ok(())
                }
                _ => unreachable!("fake only queues uinput events"),
            }
        }
        fn finish_upload(&mut self, request_id: u32, status: i32) -> Result<(), ProviderError> {
            if !self.pending_uploads.contains(&request_id) {
                return Err(ProviderError::Unsupported {
                    reason: "unknown force-feedback upload request".into(),
                });
            }
            self.record
                .lock()
                .expect("record")
                .uploads
                .push((request_id, status));
            let result = self.upload_results.pop_front().unwrap_or(Ok(()));
            if result.is_ok() {
                self.pending_uploads.remove(&request_id);
            }
            result
        }
        fn finish_erase(&mut self, _: u32, _: i32) -> Result<(), ProviderError> {
            Ok(())
        }
        fn discard_pending(&mut self) {}
        fn destroy(&mut self) -> Result<(), ProviderError> {
            self.record.lock().expect("record").destroys += 1;
            Ok(())
        }
    }
    struct FailingFactory {
        preflight: Option<ProviderPreflightError>,
        open: Option<ProviderError>,
    }
    impl LinuxIoFactory for FailingFactory {
        fn preflight(&self, _: &ProviderOpenRequest) -> Result<(), ProviderPreflightError> {
            self.preflight.clone().map_or(Ok(()), Err)
        }
        fn open(&self, _: &NativeEvdevRealization) -> Result<Box<dyn LinuxIo>, ProviderError> {
            Err(self.open.clone().unwrap_or(ProviderError::Open {
                reason: "scripted open".into(),
            }))
        }
    }
    fn request() -> ProviderOpenRequest {
        ProviderOpenRequest {
            session: RealizationSessionId(7),
            selection: RealizationSelection {
                controller: ControllerId::new("test.uinput"),
                target: RealizationTarget::LINUX_UINPUT,
            },
            requirements: ProviderRequirements::default(),
            realization: NativeControllerRealization::Evdev(NativeEvdevRealization {
                bus_type: 0x03,
                physical_path: None,
                device_name: "test".into(),
                identity: NativeDeviceIdentity {
                    vendor_id: 1,
                    product_id: 2,
                    version: 3,
                },
                event_codes: vec![1],
                key_codes: vec![304],
                absolute_axes: vec![],
                relative_axes: vec![],
                led_codes: vec![],
                switch_codes: vec![],
                force_feedback_codes: vec![],
            }),
        }
    }
    fn frame() -> ProviderFrame {
        ProviderFrame::Evdev(vec![EvdevEvent {
            event_type: 0,
            code: 0,
            value: 0,
        }])
    }

    #[test]
    fn factory_failures_never_return_a_session() {
        let provider = LinuxUinputProvider;
        let denied = FailingFactory {
            preflight: Some(ProviderPreflightError::AccessDenied {
                target: RealizationTarget::LINUX_UINPUT,
                path: "/dev/uinput".into(),
            }),
            open: None,
        };
        assert!(matches!(
            provider.open_with_factory(request(), &denied),
            Err(ProviderError::Preflight(_))
        ));
        let open = FailingFactory {
            preflight: None,
            open: Some(ProviderError::Open {
                reason: "create failed".into(),
            }),
        };
        assert!(matches!(
            provider.open_with_factory(request(), &open),
            Err(ProviderError::Open { .. })
        ));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn rumble_abi_fields_are_decoded_without_padding_or_pointer_data() {
        let mut effect = libc::ff_effect {
            type_: 0x50,
            id: 3,
            direction: 0,
            trigger: libc::ff_trigger {
                button: 4,
                interval: 5,
            },
            replay: libc::ff_replay {
                length: 321,
                delay: 17,
            },
            u: Default::default(),
        };
        let mut bytes = effect.u[0].to_ne_bytes();
        bytes[..2].copy_from_slice(&1234_u16.to_ne_bytes());
        bytes[2..4].copy_from_slice(&5678_u16.to_ne_bytes());
        #[cfg(target_pointer_width = "64")]
        {
            effect.u[0] = u64::from_ne_bytes(bytes);
        }
        #[cfg(target_pointer_width = "32")]
        {
            effect.u[0] = u32::from_ne_bytes(bytes);
        }
        assert_eq!(
            linux_io::decode_effect(&effect),
            ForceFeedbackEffect::Rumble(RumbleEffect {
                id: 3,
                strong: 1234,
                weak: 5678,
                length_ms: 321,
                delay_ms: 17,
                trigger_button: 4,
                trigger_interval_ms: 5,
            })
        );
        effect.type_ = 0x51;
        assert_eq!(
            linux_io::decode_effect(&effect),
            ForceFeedbackEffect::Unsupported { id: 3, kind: 0x51 }
        );
    }

    #[test]
    fn retryable_failures_and_reverse_ids_preserve_session_state() {
        let record = Arc::new(Mutex::new(Record::default()));
        let io = FakeIo {
            writes: VecDeque::from([
                Err(ProviderError::Write {
                    reason: "short write".into(),
                }),
                Ok(()),
            ]),
            events: VecDeque::from([Ok(RawReverseEvent::ForceFeedbackUpload {
                request_id: 41,
                effect: ForceFeedbackEffect::Unsupported { id: 0, kind: 1 },
            })]),
            upload_results: VecDeque::from([
                Err(ProviderError::Write {
                    reason: "end failed".into(),
                }),
                Ok(()),
            ]),
            pending_uploads: HashSet::new(),
            record: Arc::clone(&record),
        };
        let mut session = Session::new(Box::new(io), RealizationSessionId(7));
        assert!(session.send(frame()).is_err());
        session.send(frame()).expect("retry send");
        let mut events = Vec::new();
        session
            .drain_reverse_events(&mut events)
            .expect("reverse event");
        assert!(matches!(
            events[0].event,
            RawReverseEvent::ForceFeedbackUpload { request_id: 41, .. }
        ));
        assert!(
            session
                .send(ProviderFrame::ForceFeedbackUploadReply {
                    request_id: 41,
                    status: 0
                })
                .is_err()
        );
        session
            .send(ProviderFrame::ForceFeedbackUploadReply {
                request_id: 41,
                status: 0,
            })
            .expect("retry acknowledgement");
        assert_eq!(
            record.lock().expect("record").uploads,
            vec![(41, 0), (41, 0)]
        );
        assert!(matches!(
            session.send(ProviderFrame::ForceFeedbackUploadReply {
                request_id: 41,
                status: 0
            }),
            Err(ProviderError::Unsupported { .. })
        ));
        let diagnostics = session.diagnostics();
        assert_eq!(diagnostics.state, gr_realization_api::ProviderState::Open);
        assert_eq!(diagnostics.frames_sent, 2);
        assert_eq!(diagnostics.reverse_events_drained, 1);
        assert_eq!(diagnostics.write_failures, 3);
        assert_eq!(diagnostics.lifecycle_events, 0);
        assert_eq!(diagnostics.dropped_writes, 0);
        assert_eq!(diagnostics.last_dropped_write, None);
        assert_eq!(
            diagnostics.last_error,
            Some(
                ProviderError::Unsupported {
                    reason: "unknown force-feedback upload request".into(),
                }
                .to_string()
            )
        );
        session.close().expect("close");
        assert_eq!(record.lock().expect("record").destroys, 1);
        assert!(matches!(
            session.drain_reverse_events(&mut Vec::new()),
            Err(ProviderError::Closed)
        ));
        assert!(matches!(session.send(frame()), Err(ProviderError::Closed)));
        session.close().expect("repeated close");
        assert_eq!(record.lock().expect("record").destroys, 1);
    }
}
#[cfg(not(target_os = "linux"))]
#[allow(clippy::zero_sized_map_values)]
mod linux_io {
    use gr_realization_api::{
        EvdevEvent, NativeEvdevRealization, ProviderError, ProviderReverseEventSink,
        RealizationSessionId,
    };
    use std::collections::HashMap;
    use std::fs::File;
    #[derive(Clone, Copy)]
    pub struct FfUpload;
    #[derive(Clone, Copy)]
    pub struct FfErase;
    pub fn host_path(_: &File) -> Option<String> {
        None
    }
    pub fn open_and_create(_: &NativeEvdevRealization) -> Result<File, ProviderError> {
        Err(ProviderError::Open {
            reason: "unsupported platform".into(),
        })
    }
    pub fn write_events(_: &mut File, _: &[EvdevEvent]) -> Result<(), ProviderError> {
        unreachable!()
    }
    pub fn drain_event(
        _: &mut File,
        _: &mut dyn ProviderReverseEventSink,
        _: RealizationSessionId,
        _: &mut u64,
        _: &mut HashMap<u32, FfUpload>,
        _: &mut HashMap<u32, FfErase>,
    ) -> Result<(), ProviderError> {
        unreachable!()
    }
    pub fn end_upload(_: &mut File, _: FfUpload, _: i32) -> Result<(), ProviderError> {
        unreachable!()
    }
    pub fn end_erase(_: &mut File, _: FfErase, _: i32) -> Result<(), ProviderError> {
        unreachable!()
    }
    #[allow(clippy::unnecessary_wraps)] // matches the Linux signature
    pub fn destroy(_: &mut File) -> Result<(), ProviderError> {
        Ok(())
    }
}
