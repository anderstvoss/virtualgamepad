#![forbid(unsafe_code)]

//! Controller-neutral host-realization and provider contracts.
//!
//! This crate deliberately has no controller-family, profile, descriptor, or
//! Linux-kernel implementation knowledge. Controllers prepare realization
//! data; providers validate and consume it.

use std::fmt;

use thiserror::Error;

/// Stable identifier supplied by a compiled controller package.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ControllerId(&'static str);

impl ControllerId {
    #[must_use]
    pub const fn new(value: &'static str) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for ControllerId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

/// One exact primary controller realization. Explicit creation options may add
/// controller-owned associated components; composite USB has its own ID.
/// IDs are declared by compiled controller packages;
/// preparation rejects an ID absent from that controller's manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RealizationId(&'static str);
impl RealizationId {
    pub const LINUX_UINPUT: Self = Self("linux.uinput");
    pub const LINUX_UHID_BLUETOOTH: Self = Self("linux.uhid.bluetooth");
    pub const LINUX_UHID_USB: Self = Self("linux.uhid.usb");
    pub const LINUX_DUMMY_HCD_USB_HID: Self = Self("linux.dummy_hcd.usb-hid");
    /// Stock-Linux USB/IP/VHCI composite HID and functional USB Audio.
    pub const LINUX_USBIP_USB_AUDIO: Self = Self("linux.usbip.usb-audio");
    /// Declare a compiled realization ID.
    ///
    /// # Panics
    /// Panics for an empty identifier.
    #[must_use]
    pub const fn new(value: &'static str) -> Self {
        assert!(!value.is_empty(), "realization ID must not be empty");
        Self(value)
    }
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
    const fn same(self, other: Self) -> bool {
        let a = self.0.as_bytes();
        let b = other.0.as_bytes();
        if a.len() != b.len() {
            return false;
        }
        let mut i = 0;
        while i < a.len() {
            if a[i] != b[i] {
                return false;
            }
            i += 1;
        }
        true
    }
}
/// Compatibility name for the cohesive realization ID.
pub type RealizationTarget = RealizationId;
impl fmt::Display for RealizationId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}
/// Allocation-free set declared by a compiled controller manifest.
#[derive(Debug, Clone, Copy, Default)]
pub struct RealizationTargetSet(&'static [RealizationId]);
impl PartialEq for RealizationTargetSet {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len() && self.0.iter().all(|id| other.contains(*id))
    }
}
impl Eq for RealizationTargetSet {}
impl std::hash::Hash for RealizationTargetSet {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        use std::hash::Hasher;
        let mut sum = 0_u64;
        for id in self.0 {
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            id.hash(&mut hash);
            sum = sum.wrapping_add(hash.finish());
        }
        sum.hash(state);
        self.0.len().hash(state);
    }
}
impl RealizationTargetSet {
    pub const EMPTY: Self = Self(&[]);
    /// Declare distinct paths without imposing a global target registry.
    ///
    /// # Panics
    /// Panics when the manifest contains a duplicate ID.
    #[must_use]
    pub const fn new(ids: &'static [RealizationId]) -> Self {
        let mut i = 0;
        while i < ids.len() {
            let mut j = 0;
            while j < i {
                assert!(!ids[i].same(ids[j]), "duplicate realization ID");
                j += 1;
            }
            i += 1;
        }
        Self(ids)
    }
    #[must_use]
    pub const fn contains(self, target: RealizationId) -> bool {
        let mut i = 0;
        while i < self.0.len() {
            if self.0[i].same(target) {
                return true;
            }
            i += 1;
        }
        false
    }
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0.is_empty()
    }
}

/// Immutable capabilities promised by one provider target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderCapabilities {
    pub target: RealizationTarget,
    pub provides_reverse_output: bool,
}

impl ProviderCapabilities {
    #[must_use]
    pub const fn for_target(target: RealizationTarget, provides_reverse_output: bool) -> Self {
        Self {
            target,
            provides_reverse_output,
        }
    }
}

/// Controller-declared generic provider prerequisites.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProviderRequirements {
    pub requires_reverse_output: bool,
}

/// Exact realization selection prepared at creation time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RealizationSelection {
    pub controller: ControllerId,
    pub target: RealizationTarget,
}

/// Error caused by incompatible target/provider realization.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RealizationError {
    #[error("provider realizes {actual_target}, not requested {requested_target}")]
    TargetMismatch {
        requested_target: RealizationTarget,
        actual_target: RealizationTarget,
    },
    #[error("{target} does not provide required reverse-output delivery")]
    MissingReverseOutput { target: RealizationTarget },
}

/// Validate an exact prepared selection against a provider promise.
///
/// No fallback or alternate target selection is attempted here.
///
/// # Errors
///
/// Returns [`RealizationError`] when the selected target differs from the
/// provider promise or a declared generic provider prerequisite is absent.
pub fn validate_provider(
    selection: RealizationSelection,
    provider: ProviderCapabilities,
    requirements: ProviderRequirements,
) -> Result<(), RealizationError> {
    if selection.target != provider.target {
        return Err(RealizationError::TargetMismatch {
            requested_target: selection.target,
            actual_target: provider.target,
        });
    }
    if requirements.requires_reverse_output && !provider.provides_reverse_output {
        return Err(RealizationError::MissingReverseOutput {
            target: provider.target,
        });
    }
    Ok(())
}

/// Monotonic identifier for one provider session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RealizationSessionId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeDeviceIdentity {
    pub vendor_id: u16,
    pub product_id: u16,
    pub version: u16,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeAbsoluteAxis {
    pub code: u16,
    pub minimum: i32,
    pub maximum: i32,
    pub flat: i32,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeEvdevRealization {
    /// Prepared correlation label passed unchanged to `UI_SET_PHYS`, not a file path.
    pub physical_path: Option<String>,
    pub device_name: String,
    /// Linux input bus advertised through `UI_DEV_SETUP` (`BUS_USB` is 0x03,
    /// `BUS_BLUETOOTH` is 0x05). It matches the bus of the native driver node
    /// that the realization emulates.
    pub bus_type: u16,
    pub identity: NativeDeviceIdentity,
    pub event_codes: Vec<u16>,
    pub key_codes: Vec<u16>,
    pub absolute_axes: Vec<NativeAbsoluteAxis>,
    /// Exact relative axes for an explicitly declared pointer companion.
    pub relative_axes: Vec<u16>,
    /// Exact LED capability codes for an explicitly declared companion.
    pub led_codes: Vec<u16>,
    /// Exact switch capability codes for an explicitly declared companion.
    pub switch_codes: Vec<u16>,
    pub force_feedback_codes: Vec<u16>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeHidRealization {
    pub target: RealizationId,
    pub bus_type: u16,
    pub device_name: String,
    pub physical_path: String,
    pub unique_id: String,
    pub identity: NativeDeviceIdentity,
    pub descriptor: Vec<u8>,
    pub numbered_input_reports: bool,
    pub numbered_output_reports: bool,
    pub numbered_feature_reports: bool,
}

/// Exact HID report identity used for static feature replies.
///
/// UHID supplies the report type independently from the report ID, so using
/// the ID alone would incorrectly answer a request for a different report
/// class that happened to reuse that ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NativeHidReportKey {
    pub report_id: u8,
    pub report_type: u8,
}
/// A privileged broker creates the fixed USB gadget for this controller kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeDummyHcdRealization {
    pub controller: ControllerId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeControllerRealization {
    Evdev(NativeEvdevRealization),
    Uhid(NativeHidRealization),
    DummyHcd(NativeDummyHcdRealization),
}
impl NativeControllerRealization {
    #[must_use]
    pub const fn target(&self) -> RealizationTarget {
        match self {
            Self::Evdev(_) => RealizationTarget::LINUX_UINPUT,
            Self::Uhid(specification) => specification.target,
            Self::DummyHcd(_) => RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
        }
    }

    /// Validate the provider-neutral shape before any host I/O begins.
    ///
    /// This checks only transport-independent structure. Controller packages
    /// remain responsible for semantic report and descriptor correctness.
    ///
    /// # Errors
    ///
    /// Returns [`NativeRealizationError`] when required provider-neutral data
    /// is empty, duplicated, or structurally inconsistent.
    #[allow(clippy::too_many_lines)] // Validation intentionally mirrors realization variants.
    pub fn validate(&self) -> Result<(), NativeRealizationError> {
        match self {
            Self::Evdev(specification) => {
                if specification
                    .physical_path
                    .as_ref()
                    .is_some_and(|path| path.is_empty() || path.len() > 255 || path.contains('\0'))
                {
                    return Err(NativeRealizationError::InvalidEvdevPhysicalPath);
                }
                if specification.device_name.is_empty() {
                    return Err(NativeRealizationError::EmptyDeviceName {
                        target: RealizationTarget::LINUX_UINPUT,
                    });
                }
                if has_duplicate(&specification.event_codes) {
                    return Err(NativeRealizationError::DuplicateEvdevEventCode);
                }
                if has_duplicate(&specification.key_codes) {
                    return Err(NativeRealizationError::DuplicateEvdevKeyCode);
                }
                if has_duplicate(&specification.relative_axes) {
                    return Err(NativeRealizationError::DuplicateEvdevRelativeAxisCode);
                }
                if has_duplicate(&specification.led_codes) {
                    return Err(NativeRealizationError::DuplicateEvdevLedCode);
                }
                if has_duplicate(&specification.switch_codes) {
                    return Err(NativeRealizationError::DuplicateEvdevSwitchCode);
                }
                for (index, axis) in specification.absolute_axes.iter().enumerate() {
                    if axis.minimum > axis.maximum {
                        return Err(NativeRealizationError::InvalidEvdevAxisRange {
                            code: axis.code,
                            minimum: axis.minimum,
                            maximum: axis.maximum,
                        });
                    }
                    if specification.absolute_axes[..index]
                        .iter()
                        .any(|previous| previous.code == axis.code)
                    {
                        return Err(NativeRealizationError::DuplicateEvdevAxisCode {
                            code: axis.code,
                        });
                    }
                }
            }
            Self::Uhid(specification) => {
                if specification.device_name.is_empty() {
                    return Err(NativeRealizationError::EmptyDeviceName {
                        target: specification.target,
                    });
                }
                if specification.descriptor.is_empty() {
                    return Err(NativeRealizationError::EmptyHidDescriptor);
                }
                if specification.descriptor.len() > 4096 {
                    return Err(NativeRealizationError::HidDescriptorTooLarge);
                }
            }
            Self::DummyHcd(_) => {}
        }
        Ok(())
    }
}

fn has_duplicate(values: &[u16]) -> bool {
    values
        .iter()
        .enumerate()
        .any(|(index, value)| values[..index].contains(value))
}

/// Structural defect in prepared provider realization data.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum NativeRealizationError {
    #[error("evdev physical label must contain 1–255 bytes without NUL")]
    InvalidEvdevPhysicalPath,
    #[error("{target} realization requires a non-empty device name")]
    EmptyDeviceName { target: RealizationTarget },
    #[error("evdev event codes contain a duplicate")]
    DuplicateEvdevEventCode,
    #[error("evdev key codes contain a duplicate")]
    DuplicateEvdevKeyCode,
    #[error("evdev relative axis codes contain a duplicate")]
    DuplicateEvdevRelativeAxisCode,
    #[error("evdev LED codes contain a duplicate")]
    DuplicateEvdevLedCode,
    #[error("evdev switch codes contain a duplicate")]
    DuplicateEvdevSwitchCode,
    #[error("evdev absolute axis {code} is declared more than once")]
    DuplicateEvdevAxisCode { code: u16 },
    #[error("evdev absolute axis {code} has invalid range {minimum}..{maximum}")]
    InvalidEvdevAxisRange {
        code: u16,
        minimum: i32,
        maximum: i32,
    },
    #[error("UHID realization requires a non-empty HID descriptor")]
    EmptyHidDescriptor,
    #[error("UHID descriptor exceeds the Linux UHID report limit")]
    HidDescriptorTooLarge,
    #[error("UHID static feature response exceeds the Linux UHID report limit")]
    HidFeatureResponseTooLarge,
    #[error("an unnumbered UHID feature report must use report ID zero")]
    HidUnnumberedFeatureHasReportId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderFrame {
    Evdev(Vec<EvdevEvent>),
    HidInput {
        report_id: Option<u8>,
        bytes: Vec<u8>,
    },
    HidGetReportReply {
        request_id: u32,
        status: i16,
        bytes: Vec<u8>,
    },
    HidSetReportReply {
        request_id: u32,
        status: i16,
    },
    ForceFeedbackUploadReply {
        request_id: u32,
        status: i32,
    },
    ForceFeedbackEraseReply {
        request_id: u32,
        status: i32,
    },
    DummyHcdInput(Vec<u8>),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EvdevEvent {
    pub event_type: u16,
    pub code: u16,
    pub value: i32,
}
/// Transport-neutral Linux conventional rumble upload, with native ABI padding removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RumbleEffect {
    pub id: i16,
    pub strong: u16,
    pub weak: u16,
    pub length_ms: u16,
    pub delay_ms: u16,
    pub trigger_button: u16,
    pub trigger_interval_ms: u16,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForceFeedbackEffect {
    Rumble(RumbleEffect),
    Unsupported { id: i16, kind: u16 },
}
/// Observations of controller-owned completion, or playback commands for stored effects.
/// Playback carries replay timing; an upload alone does not start a motor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForceFeedbackEvent {
    Uploaded {
        request_id: u32,
        effect: ForceFeedbackEffect,
        status: i32,
    },
    Erased {
        request_id: u32,
        effect_id: u32,
        status: i32,
    },
    Playback {
        effect: RumbleEffect,
        repetitions: u32,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawReverseEvent {
    HidLifecycle(gr_hid::Lifecycle),
    Evdev(Vec<EvdevEvent>),
    HidOutput {
        report_id: Option<u8>,
        bytes: Vec<u8>,
    },
    HidGetReportRequest {
        request_id: u32,
        report_id: u8,
        report_type: u8,
    },
    HidSetReportRequest {
        request_id: u32,
        report_id: u8,
        report_type: u8,
        bytes: Vec<u8>,
    },
    ForceFeedback(ForceFeedbackEvent),
    ForceFeedbackUpload {
        request_id: u32,
        effect: ForceFeedbackEffect,
    },
    ForceFeedbackErase {
        request_id: u32,
        effect_id: u32,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderReverseEvent {
    pub session: RealizationSessionId,
    pub sequence: u64,
    pub event: RawReverseEvent,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderState {
    NotOpen,
    Open,
    Closed,
    Failed,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderDiagnostics {
    pub state: ProviderState,
    pub frames_sent: u64,
    pub reverse_events_drained: u64,
    pub write_failures: u64,
    /// Informational lifecycle notifications observed after opening.
    ///
    /// They never alter the session's polling contract or close a controller.
    pub lifecycle_events: u64,
    /// Malformed unacknowledged writes discarded without failing the session.
    pub dropped_writes: u64,
    /// Metadata only, without report payload or device identity.
    pub last_dropped_write: Option<DroppedWrite>,
    pub last_error: Option<String>,
}
/// Metadata for the most recently discarded provider write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DroppedWrite {
    /// Native provider event type (`UHID_OUTPUT` is 6).
    pub event_type: u32,
    pub report_id: Option<u8>,
    /// Complete wire length, including a numbered report ID.
    pub length: usize,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventReadiness {
    Descriptor(i32),
    AlwaysPoll,
    NoReverseEvents,
}
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ProviderError {
    #[error(transparent)]
    Preflight(#[from] ProviderPreflightError),
    #[error("provider open failed: {reason}")]
    Open { reason: String },
    #[error("provider write failed: {reason}")]
    Write { reason: String },
    #[error("provider read failed: {reason}")]
    Read { reason: String },
    #[error("provider is closed")]
    Closed,
    #[error("provider does not support this realization or frame: {reason}")]
    Unsupported { reason: String },
    #[error("provider would block")]
    WouldBlock,
}

/// Host prerequisite failure discovered before a provider session opens.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProviderPreflightError {
    #[error("{target} is unavailable: {reason}")]
    Unavailable {
        target: RealizationTarget,
        reason: String,
    },
    #[error("invalid provider request: {reason}")]
    InvalidRequest { reason: String },
    #[error("{target} is unavailable on this platform")]
    UnsupportedPlatform { target: RealizationTarget },
    #[error("{target} requires device node `{path}`")]
    MissingDeviceNode {
        target: RealizationTarget,
        path: String,
    },
    #[error("{target} cannot access device node `{path}`")]
    AccessDenied {
        target: RealizationTarget,
        path: String,
    },
}
/// Shared implementation helpers for Linux provider crates, not the root API.
#[doc(hidden)]
pub mod provider_support {
    use super::{ProviderDiagnostics, ProviderPreflightError, ProviderState, RealizationTarget};
    use std::io::{Error, ErrorKind};

    /// Preserve the device-node preflight error classification used by both providers.
    #[must_use]
    pub fn map_device_node_error(
        target: RealizationTarget,
        path: &str,
        error: &Error,
    ) -> ProviderPreflightError {
        match error.kind() {
            ErrorKind::NotFound => ProviderPreflightError::MissingDeviceNode {
                target,
                path: path.into(),
            },
            _ => ProviderPreflightError::AccessDenied {
                target,
                path: path.into(),
            },
        }
    }

    /// Populate common counters; each provider supplies its own lifecycle/drop metadata.
    #[must_use]
    pub const fn basic_diagnostics(
        state: ProviderState,
        frames_sent: u64,
        reverse_events_drained: u64,
        write_failures: u64,
        last_error: Option<String>,
    ) -> ProviderDiagnostics {
        ProviderDiagnostics {
            state,
            frames_sent,
            reverse_events_drained,
            write_failures,
            lifecycle_events: 0,
            dropped_writes: 0,
            last_dropped_write: None,
            last_error,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{basic_diagnostics, map_device_node_error};
        use crate::{
            ProviderDiagnostics, ProviderPreflightError, ProviderState, RealizationTarget,
        };
        use std::io::{Error, ErrorKind};

        #[test]
        fn device_node_errors_preserve_target_and_path() {
            for (target, path) in [
                (RealizationTarget::LINUX_UINPUT, "/dev/uinput"),
                (RealizationTarget::LINUX_UHID_USB, "/dev/uhid"),
                (RealizationTarget::LINUX_UHID_BLUETOOTH, "/dev/uhid"),
            ] {
                assert_eq!(
                    map_device_node_error(target, path, &Error::from(ErrorKind::NotFound)),
                    ProviderPreflightError::MissingDeviceNode {
                        target,
                        path: path.into(),
                    }
                );
                for kind in [
                    ErrorKind::PermissionDenied,
                    ErrorKind::Other,
                    ErrorKind::WouldBlock,
                ] {
                    assert_eq!(
                        map_device_node_error(target, path, &Error::from(kind)),
                        ProviderPreflightError::AccessDenied {
                            target,
                            path: path.into(),
                        }
                    );
                }
            }
        }

        #[test]
        fn basic_diagnostics_preserve_counters_and_default_optional_metadata() {
            assert_eq!(
                basic_diagnostics(ProviderState::Closed, 7, 11, 3, Some("failure".into())),
                ProviderDiagnostics {
                    state: ProviderState::Closed,
                    frames_sent: 7,
                    reverse_events_drained: 11,
                    write_failures: 3,
                    lifecycle_events: 0,
                    dropped_writes: 0,
                    last_dropped_write: None,
                    last_error: Some("failure".into()),
                }
            );
            assert_eq!(
                basic_diagnostics(ProviderState::Open, 0, 0, 0, None).last_error,
                None
            );
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderOpenRequest {
    pub session: RealizationSessionId,
    pub selection: RealizationSelection,
    /// Generic requirements declared by the selected realization manifest.
    pub requirements: ProviderRequirements,
    pub realization: NativeControllerRealization,
}
impl ProviderOpenRequest {
    /// Validate this request against the exact provider that will open it.
    ///
    /// # Errors
    ///
    /// Returns a target/capability mismatch or structural realization error
    /// before the provider performs host I/O.
    pub fn validate_against(
        &self,
        capabilities: ProviderCapabilities,
    ) -> Result<(), ProviderOpenValidationError> {
        validate_provider(self.selection, capabilities, self.requirements)?;
        self.realization.validate()?;
        if self.selection.target != self.realization.target() {
            return Err(RealizationError::TargetMismatch {
                requested_target: self.selection.target,
                actual_target: self.realization.target(),
            }
            .into());
        }
        Ok(())
    }
}

/// Error before a provider session opens.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProviderOpenValidationError {
    #[error(transparent)]
    Realization(#[from] RealizationError),
    #[error(transparent)]
    Specification(#[from] NativeRealizationError),
}
pub trait ProviderReverseEventSink {
    fn push(&mut self, event: ProviderReverseEvent);
}
impl<T: Extend<ProviderReverseEvent>> ProviderReverseEventSink for T {
    fn push(&mut self, event: ProviderReverseEvent) {
        self.extend(std::iter::once(event));
    }
}
pub trait NativeProviderSession: Send {
    /// Observed host object, when the provider can query it. Never inferred from a name.
    /// Validity is limited to this open session; callers must verify ancestry/labels.
    fn host_path(&self) -> Option<String> {
        None
    }
    /// # Errors
    ///
    /// Returns any [`ProviderError`] from the provider write: implementations report
    /// [`ProviderError::Closed`] after close, [`ProviderError::Write`] for transport
    /// failure, [`ProviderError::Unsupported`] for a frame the realization cannot
    /// carry, and [`ProviderError::WouldBlock`] for retryable backpressure.
    fn send(&mut self, frame: ProviderFrame) -> Result<(), ProviderError>;
    /// # Errors
    ///
    /// Returns any [`ProviderError`] from the provider read, including
    /// [`ProviderError::Closed`] after close, [`ProviderError::Read`] on transport
    /// failure, and [`ProviderError::WouldBlock`] when no event is ready. When
    /// delivery fails, events already pushed remain delivered.
    fn drain_reverse_events(
        &mut self,
        out: &mut dyn ProviderReverseEventSink,
    ) -> Result<(), ProviderError>;
    fn readiness(&self) -> EventReadiness;
    fn diagnostics(&self) -> ProviderDiagnostics;
    /// # Errors
    ///
    /// Returns any [`ProviderError`] from provider teardown, typically
    /// [`ProviderError::Write`] when the destroy request cannot be written. Closing
    /// an already closed session returns `Ok`.
    fn close(&mut self) -> Result<(), ProviderError>;
}
pub trait NativeProviderFactory: Send + Sync {
    fn capabilities(&self) -> ProviderCapabilities;
    /// Check host prerequisites for one complete prepared request.
    ///
    /// # Errors
    ///
    /// Returns [`ProviderPreflightError`] when the selected host facility is
    /// absent or inaccessible to the current process.
    fn preflight(&self, request: &ProviderOpenRequest) -> Result<(), ProviderPreflightError>;
    /// # Errors
    ///
    /// Returns any [`ProviderError`] from opening: [`ProviderError::Unsupported`] for
    /// a realization the provider cannot represent, [`ProviderError::Open`] for host
    /// setup failure, or [`ProviderError::Preflight`] when prerequisite validation is
    /// repeated here.
    fn open(
        &self,
        request: ProviderOpenRequest,
    ) -> Result<Box<dyn NativeProviderSession>, ProviderError>;
}

#[cfg(test)]
mod tests {
    #[test]
    fn evdev_physical_labels_reject_invalid_c_strings() {
        for label in [String::new(), "a\0b".into(), "x".repeat(256)] {
            let mut request = uinput_request();
            let NativeControllerRealization::Evdev(ref mut spec) = request.realization else {
                panic!("evdev")
            };
            spec.physical_path = Some(label);
            assert!(matches!(
                request.realization.validate(),
                Err(NativeRealizationError::InvalidEvdevPhysicalPath)
            ));
        }
    }

    #[test]
    fn realization_ids_and_sets_are_extensible_without_a_global_enum() {
        use std::hash::{Hash, Hasher};
        const FUTURE: RealizationId = RealizationId::new("test.synthetic-compound");
        let a = RealizationTargetSet::new(&[FUTURE, RealizationId::LINUX_UINPUT]);
        let b = RealizationTargetSet::new(&[RealizationId::LINUX_UINPUT, FUTURE]);
        assert_eq!(a, b);
        assert!(a.contains(FUTURE));
        assert!(!a.contains(RealizationId::LINUX_UHID_USB));
        assert_eq!(RealizationId::LINUX_UHID_USB.to_string(), "linux.uhid.usb");
        let mut ah = std::collections::hash_map::DefaultHasher::new();
        let mut bh = std::collections::hash_map::DefaultHasher::new();
        a.hash(&mut ah);
        b.hash(&mut bh);
        assert_eq!(ah.finish(), bh.finish());
    }

    use super::*;

    fn uinput_request() -> ProviderOpenRequest {
        ProviderOpenRequest {
            session: super::RealizationSessionId(1),
            selection: RealizationSelection {
                controller: ControllerId::new("test.provider"),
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
                event_codes: vec![],
                key_codes: vec![],
                absolute_axes: vec![],
                relative_axes: vec![],
                led_codes: vec![],
                switch_codes: vec![],
                force_feedback_codes: vec![],
            }),
        }
    }

    #[test]
    fn targets_are_exact_and_independent() {
        assert_ne!(
            RealizationTarget::LINUX_UINPUT,
            RealizationTarget::LINUX_UHID_USB
        );
        assert_ne!(
            RealizationTarget::LINUX_UHID_USB,
            RealizationTarget::LINUX_DUMMY_HCD_USB_HID
        );
    }

    #[test]
    fn target_sets_are_unordered_membership_sets() {
        let targets = RealizationTargetSet::new(&[
            RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
            RealizationTarget::LINUX_UINPUT,
        ]);
        assert!(targets.contains(RealizationTarget::LINUX_DUMMY_HCD_USB_HID));
        assert!(targets.contains(RealizationTarget::LINUX_UINPUT));
        assert!(!targets.contains(RealizationTarget::LINUX_UHID_USB));
    }

    #[test]
    fn provider_validation_rejects_target_mismatch_without_fallback() {
        let selection = RealizationSelection {
            controller: ControllerId::new("test.hardware-only"),
            target: RealizationTarget::LINUX_UINPUT,
        };
        let error = validate_provider(
            selection,
            ProviderCapabilities::for_target(RealizationTarget::LINUX_UHID_USB, true),
            ProviderRequirements::default(),
        )
        .expect_err("providers cannot substitute targets");
        assert!(matches!(error, RealizationError::TargetMismatch { .. }));
    }

    #[test]
    fn provider_validation_checks_reverse_output_separately() {
        let selection = RealizationSelection {
            controller: ControllerId::new("test.identity"),
            target: RealizationTarget::LINUX_UHID_USB,
        };
        let error = validate_provider(
            selection,
            ProviderCapabilities::for_target(RealizationTarget::LINUX_UHID_USB, false),
            ProviderRequirements {
                requires_reverse_output: true,
            },
        )
        .expect_err("reverse output is required");
        assert!(matches!(
            error,
            RealizationError::MissingReverseOutput { .. }
        ));
    }

    #[test]
    fn open_validation_uses_the_actual_provider_capabilities() {
        uinput_request()
            .validate_against(ProviderCapabilities::for_target(
                RealizationTarget::LINUX_UINPUT,
                false,
            ))
            .expect("no reverse output is required");

        let mut request = uinput_request();
        request.requirements.requires_reverse_output = true;
        let error = request
            .validate_against(ProviderCapabilities::for_target(
                RealizationTarget::LINUX_UINPUT,
                false,
            ))
            .expect_err("provider cannot satisfy reverse output");
        assert!(matches!(
            error,
            ProviderOpenValidationError::Realization(RealizationError::MissingReverseOutput { .. })
        ));
    }

    #[test]
    fn malformed_realization_is_rejected_before_open() {
        let mut request = uinput_request();
        let NativeControllerRealization::Evdev(specification) = &mut request.realization else {
            unreachable!("test creates evdev realization");
        };
        specification.device_name.clear();
        let error = request
            .validate_against(ProviderCapabilities::for_target(
                RealizationTarget::LINUX_UINPUT,
                false,
            ))
            .expect_err("empty name is invalid");
        assert!(matches!(
            error,
            ProviderOpenValidationError::Specification(NativeRealizationError::EmptyDeviceName {
                target: RealizationTarget::LINUX_UINPUT
            })
        ));
    }
}
