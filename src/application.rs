//! Application lifecycle and metadata, independent of transport implementation.
use crate::RealizationId;
use gr_realization_api::{ProviderError, ProviderPreflightError};
use std::{
    fmt,
    marker::PhantomData,
    sync::atomic::{AtomicU64, Ordering},
};

/// Exact realization selection. Reusing options still creates fresh sessions.
/// Persistent identities are supplied in the family options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreationOptions {
    target: RealizationId,
    audio: crate::AudioOptions,
}
impl CreationOptions {
    #[must_use]
    pub const fn new(target: RealizationId) -> Self {
        Self {
            target,
            audio: crate::AudioOptions::new(crate::AudioExposure::Disabled),
        }
    }
    #[must_use]
    pub const fn realization(self) -> RealizationId {
        self.target
    }
    /// Select immutable audio exposure and stream ownership. Requires recreation to change.
    #[must_use]
    pub const fn with_audio(mut self, audio: crate::AudioOptions) -> Self {
        self.audio = audio;
        self
    }
    #[must_use]
    pub const fn audio(self) -> crate::AudioOptions {
        self.audio
    }
    pub(crate) fn internal(
        self,
    ) -> Result<gr_curated_controllers::CreationOptions, ControllerError> {
        self.validate()?;
        Ok(gr_curated_controllers::CreationOptions {
            target: self.target,
            session: gr_realization_api::RealizationSessionId(next_creation(&NEXT_CREATION)?),
        })
    }
    pub(crate) fn internal_without_audio(
        self,
    ) -> Result<gr_curated_controllers::CreationOptions, ControllerError> {
        if self.audio.exposure() != crate::AudioExposure::Disabled {
            return Err(ControllerError::Unsupported {
                reason: "this controller has no declared associated audio profile".into(),
            });
        }
        self.internal()
    }
    /// Validate topology before identity entropy or provider I/O.
    pub(crate) fn validate(self) -> Result<(), ControllerError> {
        if self.target == RealizationId::LINUX_USBIP_USB_AUDIO {
            if self.audio.exposure() != crate::AudioExposure::Emulated
                || !cfg!(all(target_os = "linux", feature = "audio-usbip"))
            {
                return Err(ControllerError::Unsupported { reason: "USB/IP audio requires the audio-usbip feature and an emulated audio profile".into() });
            }
            if (self.audio.playback_access() == crate::AudioAccess::NativeClient
                || self.audio.microphone_access() == crate::AudioAccess::NativeClient)
                && !cfg!(feature = "audio-pipewire")
            {
                return Err(ControllerError::Unsupported { reason: "USB native-client audio requires the audio-pipewire feature for caller-session endpoints".into() });
            }
            return Ok(());
        }
        if self.audio.exposure() != crate::AudioExposure::Disabled
            && (self.audio.exposure() != crate::AudioExposure::Emulated
                || self.target != RealizationId::LINUX_UHID_USB
                || !cfg!(all(target_os = "linux", feature = "audio-pipewire")))
        {
            return Err(ControllerError::Unsupported {
                reason: "audio requires the audio-pipewire feature, Linux UHID USB, and an implemented emulated profile; controller-matching audio is not yet enabled".into(),
            });
        }
        if self.target == RealizationId::LINUX_DUMMY_HCD_USB_HID && !cfg!(feature = "experimental")
        {
            return Err(ControllerError::Unsupported { reason: "dummy_hcd requires experimental protocol ownership (Gate G); use the experimental research API".into() });
        }
        Ok(())
    }
}
static NEXT_CREATION: AtomicU64 = AtomicU64::new(1);
fn next_creation(counter: &AtomicU64) -> Result<u64, ControllerError> {
    counter
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .map_err(|_| ControllerError::Open {
            reason: "creation identifier space exhausted".into(),
        })
}

/// Actionable creation/service failure. Applications must handle future variants.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ControllerError {
    MissingDeviceNode {
        target: RealizationId,
        path: String,
    },
    AccessDenied {
        target: RealizationId,
        path: String,
    },
    UnsupportedPlatform {
        target: RealizationId,
    },
    InvalidRequest {
        reason: String,
    },
    Open {
        reason: String,
    },
    Write {
        reason: String,
    },
    Read {
        reason: String,
    },
    Unsupported {
        reason: String,
    },
    /// Creation failed and one or more owned resources also failed cleanup.
    Cleanup {
        cause: Box<ControllerError>,
        cleanup: Vec<String>,
    },
    Closed,
    WouldBlock,
}
impl fmt::Display for ControllerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingDeviceNode { target, path } => {
                write!(f, "{target} requires device node `{path}`")
            }
            Self::AccessDenied { target, path } => {
                write!(f, "{target} cannot access device node `{path}`")
            }
            Self::UnsupportedPlatform { target } => {
                write!(f, "{target} is unavailable on this platform")
            }
            Self::InvalidRequest { reason } => write!(f, "invalid controller request: {reason}"),
            Self::Open { reason } => write!(f, "controller creation failed: {reason}"),
            Self::Write { reason } => write!(f, "controller write failed: {reason}"),
            Self::Read { reason } => write!(f, "controller service failed: {reason}"),
            Self::Unsupported { reason } => write!(f, "unsupported controller operation: {reason}"),
            Self::Cleanup { cause, cleanup } => {
                write!(f, "{cause}; cleanup: {}", cleanup.join("; "))
            }
            Self::Closed => f.write_str("controller is closed"),
            Self::WouldBlock => f.write_str("controller would block"),
        }
    }
}
impl std::error::Error for ControllerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Cleanup { cause, .. } => Some(cause.as_ref()),
            _ => None,
        }
    }
}
pub(crate) fn controller_error(error: ProviderError) -> ControllerError {
    match error {
        ProviderError::Preflight(error) => match error {
            ProviderPreflightError::Unavailable { reason, .. } => {
                ControllerError::Unsupported { reason }
            }
            ProviderPreflightError::MissingDeviceNode { target, path } => {
                ControllerError::MissingDeviceNode { target, path }
            }
            ProviderPreflightError::AccessDenied { target, path } => {
                ControllerError::AccessDenied { target, path }
            }
            ProviderPreflightError::UnsupportedPlatform { target } => {
                ControllerError::UnsupportedPlatform { target }
            }
            other => ControllerError::InvalidRequest {
                reason: other.to_string(),
            },
        },
        ProviderError::Open { reason } => ControllerError::Open { reason },
        ProviderError::Write { reason } => ControllerError::Write { reason },
        ProviderError::Read { reason } => ControllerError::Read { reason },
        ProviderError::Unsupported { reason } => ControllerError::Unsupported { reason },
        ProviderError::Closed => ControllerError::Closed,
        ProviderError::WouldBlock => ControllerError::WouldBlock,
    }
}

/// Borrowed readiness; recompute after service or commit. Poll at the advertised
/// deadline when no descriptor is available. Closed controllers return None.
#[derive(Debug)]
#[non_exhaustive]
pub enum ServiceReadiness<'a> {
    Poll,
    Descriptor(ReadinessDescriptor<'a>),
}
/// Controller-owned descriptor. Never close it or retain its raw number beyond
/// the controller borrow.
#[derive(Debug)]
pub struct ReadinessDescriptor<'a> {
    raw: i32,
    owner: PhantomData<&'a ()>,
}
impl ReadinessDescriptor<'_> {
    #[must_use]
    pub const fn raw_fd(&self) -> i32 {
        self.raw
    }
}
pub(crate) fn readiness(value: gr_hid::Readiness) -> ServiceReadiness<'static> {
    match value {
        gr_hid::Readiness::Poll => ServiceReadiness::Poll,
        gr_hid::Readiness::Descriptor(raw) => ServiceReadiness::Descriptor(ReadinessDescriptor {
            raw,
            owner: PhantomData,
        }),
    }
}

/// Observed session state; closure is terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ControllerStatus {
    NotOpen,
    Open,
    Closed,
    Failed,
}
/// Read-only diagnostics retained after close. Counters describe I/O activity,
/// not successful game input or physical fidelity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControllerDiagnostics {
    status: ControllerStatus,
    frames_sent: u64,
    reverse_events_drained: u64,
    write_failures: u64,
    lifecycle_events: u64,
    dropped_writes: u64,
    dropped_output_events: u64,
    last_error: Option<String>,
}
impl ControllerDiagnostics {
    #[must_use]
    pub const fn status(&self) -> ControllerStatus {
        self.status
    }
    #[must_use]
    pub const fn frames_sent(&self) -> u64 {
        self.frames_sent
    }
    #[must_use]
    pub const fn reverse_events_drained(&self) -> u64 {
        self.reverse_events_drained
    }
    #[must_use]
    pub const fn write_failures(&self) -> u64 {
        self.write_failures
    }
    #[must_use]
    pub const fn lifecycle_events(&self) -> u64 {
        self.lifecycle_events
    }
    /// Malformed, unacknowledged host writes the provider discarded without
    /// failing the session. The count is retained after close.
    ///
    /// [`Self::dropped_output_events`] counts losses from the bounded queue of
    /// optional application observations later in the output path.
    #[must_use]
    pub const fn dropped_writes(&self) -> u64 {
        self.dropped_writes
    }
    /// Optional output observations lost from the bounded application queue.
    #[must_use]
    pub const fn dropped_output_events(&self) -> u64 {
        self.dropped_output_events
    }
    #[must_use]
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }
    pub(crate) fn with_audio_error(mut self, error: Option<&crate::AudioError>) -> Self {
        if let Some(error) = error {
            self.status = ControllerStatus::Failed;
            let audio = format!("required audio backend: {error}");
            self.last_error = Some(match self.last_error {
                Some(hid) => format!("{hid}; {audio}"),
                None => audio,
            });
        }
        self
    }
    pub(crate) fn from_provider(
        value: gr_realization_api::ProviderDiagnostics,
        dropped: u64,
    ) -> Self {
        use gr_realization_api::ProviderState;
        Self {
            status: match value.state {
                ProviderState::NotOpen => ControllerStatus::NotOpen,
                ProviderState::Open => ControllerStatus::Open,
                ProviderState::Closed => ControllerStatus::Closed,
                ProviderState::Failed => ControllerStatus::Failed,
            },
            frames_sent: value.frames_sent,
            reverse_events_drained: value.reverse_events_drained,
            write_failures: value.write_failures,
            lifecycle_events: value.lifecycle_events,
            dropped_writes: value.dropped_writes,
            dropped_output_events: dropped,
            last_error: value.last_error,
        }
    }
}

/// Kind of a required component in one logical controller creation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ComponentKind {
    Input,
    Audio,
}

/// A host component owned by the controller. Cached paths are observations, not
/// proof of continuing ownership; verify ancestry before opening any node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentAssociation {
    kind: ComponentKind,
    role: &'static str,
    surface: Option<&'static crate::ControllerSurface>,
    audio_endpoint: Option<crate::AudioEndpoint>,
    requested_physical_path: Option<String>,
    requested_unique_id: Option<String>,
    observed_host_path: Option<String>,
}
impl ComponentAssociation {
    /// Typed component classification; role labels are for display only.
    #[must_use]
    pub const fn kind(&self) -> ComponentKind {
        self.kind
    }
    #[must_use]
    pub const fn role(&self) -> &'static str {
        self.role
    }
    /// Selected exposure and restrictions for this host component.
    #[must_use]
    pub const fn surface(&self) -> Option<&'static crate::ControllerSurface> {
        self.surface
    }
    /// Audio group metadata; input components return None.
    #[must_use]
    pub fn audio_endpoint(&self) -> Option<&crate::AudioEndpoint> {
        self.audio_endpoint.as_ref()
    }
    #[must_use]
    pub fn requested_physical_path(&self) -> Option<&str> {
        self.requested_physical_path.as_deref()
    }
    #[must_use]
    pub fn requested_unique_id(&self) -> Option<&str> {
        self.requested_unique_id.as_deref()
    }
    #[must_use]
    pub fn observed_host_path(&self) -> Option<&str> {
        self.observed_host_path.as_deref()
    }
}
/// One logical controller creation, independent of player/routing slots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControllerAssociation {
    controller: crate::ControllerId,
    realization: RealizationId,
    creation: u64,
    components: Vec<ComponentAssociation>,
}
impl ControllerAssociation {
    #[must_use]
    pub const fn controller(&self) -> crate::ControllerId {
        self.controller
    }
    #[must_use]
    pub const fn realization(&self) -> RealizationId {
        self.realization
    }
    /// Process-local token, not persistent controller identity.
    #[must_use]
    pub const fn creation(&self) -> u64 {
        self.creation
    }
    #[must_use]
    pub fn components(&self) -> &[ComponentAssociation] {
        &self.components
    }
    pub(crate) fn with_audio(mut self, audio: Option<&crate::ControllerAudio>) -> Self {
        if let Some(audio) = audio {
            for endpoint in audio.endpoints() {
                self.components.push(ComponentAssociation {
                    kind: ComponentKind::Audio,
                    role: match endpoint.direction() {
                        crate::SampleDirection::HostToController => "audio-playback",
                        _ => "audio-microphone",
                    },
                    surface: None,
                    audio_endpoint: Some(endpoint.clone()),
                    requested_physical_path: None,
                    requested_unique_id: None,
                    observed_host_path: None,
                });
            }
        }
        self
    }
    /// Refresh an input-only association after an accepted attachment change.
    pub(crate) fn refresh_inputs(
        &mut self,
        association: &gr_curated_controllers::ControllerAssociation,
        surface: &'static crate::ControllerSurface,
    ) {
        *self = Self::single(
            self.controller,
            gr_curated_controllers::CreationOptions {
                target: self.realization,
                session: gr_realization_api::RealizationSessionId(self.creation),
            },
            association,
            surface,
        );
    }

    pub(crate) fn single(
        controller: crate::ControllerId,
        options: gr_curated_controllers::CreationOptions,
        old: &gr_curated_controllers::ControllerAssociation,
        surface: &'static crate::ControllerSurface,
    ) -> Self {
        let mut result = Self {
            controller,
            realization: options.target,
            creation: options.session.0,
            components: vec![ComponentAssociation {
                kind: ComponentKind::Input,
                role: "primary",
                surface: Some(surface),
                audio_endpoint: None,
                requested_physical_path: old.requested_physical_path.clone(),
                requested_unique_id: old.requested_unique_id.clone(),
                observed_host_path: old.observed_host_path.clone(),
            }],
        };
        result
            .components
            .extend(old.companions.iter().map(|companion| ComponentAssociation {
                kind: ComponentKind::Input,
                role: companion.role,
                surface: None, // The primary surface describes the complete logical controller.
                audio_endpoint: None,
                requested_physical_path: companion.requested_physical_path.clone(),
                requested_unique_id: companion.requested_unique_id.clone(),
                observed_host_path: None,
            }));
        result
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn unavailable_provider_is_unsupported_instead_of_invalid_application_input() {
        let error = super::controller_error(gr_realization_api::ProviderError::Preflight(
            gr_realization_api::ProviderPreflightError::Unavailable {
                target: gr_realization_api::RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
                reason: "kernel cannot represent the required request".into(),
            },
        ));
        assert!(
            matches!(error, super::ControllerError::Unsupported { reason }
            if reason == "kernel cannot represent the required request")
        );
    }
    use super::*;
    #[test]
    fn audio_terminal_diagnostics_preserve_hid_cleanup_failure() {
        let diagnostics = ControllerDiagnostics {
            status: ControllerStatus::Closed,
            frames_sent: 5,
            reverse_events_drained: 2,
            write_failures: 1,
            lifecycle_events: 3,
            dropped_writes: 0,
            dropped_output_events: 4,
            last_error: Some("HID cleanup failed".into()),
        };
        assert_eq!(diagnostics.clone().with_audio_error(None), diagnostics);
        let combined = diagnostics.with_audio_error(Some(&crate::AudioError::Backend {
            reason: "server disconnected".into(),
        }));
        assert_eq!(combined.status(), ControllerStatus::Failed);
        assert_eq!(combined.frames_sent(), 5);
        let message = combined.last_error().unwrap();
        assert!(message.contains("HID cleanup failed"));
        assert!(message.contains("server disconnected"));
    }
    #[test]
    fn creation_tokens_never_wrap_and_options_can_be_reused() {
        let counter = AtomicU64::new(u64::MAX - 1);
        assert_eq!(next_creation(&counter).unwrap(), u64::MAX - 1);
        assert!(next_creation(&counter).is_err());
        assert!(next_creation(&counter).is_err());
        let options = CreationOptions::new(RealizationId::LINUX_UINPUT);
        assert_ne!(
            options.internal().unwrap().session,
            options.internal().unwrap().session
        );
    }
    #[test]
    fn experimental_creation_rejects_before_open() {
        let result = CreationOptions::new(RealizationId::LINUX_DUMMY_HCD_USB_HID).internal();
        if cfg!(feature = "experimental") {
            assert!(result.is_ok());
        } else {
            assert!(matches!(result, Err(ControllerError::Unsupported { .. })));
        }
    }

    #[test]
    fn audio_policy_is_immutable_and_rejects_before_controller_io() {
        use crate::{AudioAccess, AudioExposure, AudioOptions};
        let plain = CreationOptions::new(RealizationId::LINUX_UHID_USB);
        assert_eq!(plain.audio().exposure(), AudioExposure::Disabled);
        for (exposure, target) in [
            (
                AudioExposure::Emulated,
                RealizationId::LINUX_DUMMY_HCD_USB_HID,
            ),
            (AudioExposure::Emulated, RealizationId::LINUX_UINPUT),
        ] {
            let options = CreationOptions::new(target).with_audio(
                AudioOptions::new(exposure)
                    .with_playback_access(AudioAccess::NativeClient)
                    .with_microphone_access(AudioAccess::Samples),
            );
            assert_eq!(options.audio().playback_access(), AudioAccess::NativeClient);
            assert_eq!(options.audio().microphone_access(), AudioAccess::Samples);
            assert_eq!(plain.audio().exposure(), AudioExposure::Disabled);
            assert!(matches!(
                options.internal(),
                Err(ControllerError::Unsupported { .. })
            ));
            assert!(matches!(
                crate::create_dualsense(options, crate::DualSenseOptions::default()),
                Err(ControllerError::Unsupported { .. })
            ));
            assert!(matches!(
                crate::create_dualshock4(options, crate::DualShock4Options::default()),
                Err(ControllerError::Unsupported { .. })
            ));
            assert!(matches!(
                crate::create_xbox360(options, crate::Xbox360Options::default()),
                Err(ControllerError::Unsupported { .. })
            ));
            assert!(matches!(
                crate::create_switch_pro(options, crate::SwitchProOptions::default()),
                Err(ControllerError::Unsupported { .. })
            ));
        }
    }

    #[test]
    fn usb_audio_preflight_requires_exact_exposure_and_native_bridge_feature() {
        use crate::{AudioAccess, AudioExposure, AudioOptions};
        let usb = RealizationId::LINUX_USBIP_USB_AUDIO;
        {
            let exposure = AudioExposure::Disabled;
            assert!(matches!(
                CreationOptions::new(usb)
                    .with_audio(AudioOptions::new(exposure))
                    .internal(),
                Err(ControllerError::Unsupported { .. })
            ));
        }
        let samples =
            CreationOptions::new(usb).with_audio(AudioOptions::new(AudioExposure::Emulated));
        assert_eq!(
            samples.internal().is_ok(),
            cfg!(all(target_os = "linux", feature = "audio-usbip"))
        );
        let native = samples.with_audio(
            samples
                .audio()
                .with_playback_access(AudioAccess::NativeClient),
        );
        assert_eq!(
            native.internal().is_ok(),
            cfg!(all(
                target_os = "linux",
                feature = "audio-usbip",
                feature = "audio-pipewire"
            ))
        );
    }

    #[test]
    fn supporting_companion_is_retained_in_root_creation_topology() {
        static SURFACE: crate::ControllerSurface =
            gr_controller_contract::construction::ControllerSurfaceSpec {
                target: RealizationId::LINUX_UINPUT,
                validation_status: crate::RealizationValidationStatus::ResearchBacked,
                digital_controls: &[],
                axes: &[],
                outputs: &[],
                output_kinds: &[],
                restrictions: &[],
                input_topology: &crate::InputTopology::EMPTY,
            }
            .build();
        let old = gr_curated_controllers::ControllerAssociation {
            requested_physical_path: Some("synthetic/gamepad".into()),
            requested_unique_id: Some("synthetic-primary".into()),
            observed_host_path: None,
            companions: vec![gr_curated_controllers::CompanionAssociation {
                role: "touch",
                requested_physical_path: Some("synthetic/touch".into()),
                requested_unique_id: Some("synthetic-companion".into()),
            }],
        };
        let association = ControllerAssociation::single(
            crate::ControllerId::new("sony.dualshock4"),
            CreationOptions::new(RealizationId::LINUX_UINPUT)
                .internal()
                .unwrap(),
            &old,
            &SURFACE,
        );
        assert_eq!(association.components().len(), 2);
        assert!(association.components()[0].surface().is_some());
        let touch = &association.components()[1];
        assert_eq!(touch.role(), "touch");
        assert_eq!(touch.requested_physical_path(), Some("synthetic/touch"));
        assert_eq!(touch.requested_unique_id(), Some("synthetic-companion"));
        assert!(touch.surface().is_none());
        assert!(touch.observed_host_path().is_none());
    }

    #[test]
    fn component_metadata_preserves_arbitrary_roles_and_exposure() {
        static SURFACE: crate::ControllerSurface =
            gr_controller_contract::construction::ControllerSurfaceSpec {
                target: RealizationId::LINUX_UINPUT,
                validation_status: crate::RealizationValidationStatus::ResearchBacked,
                digital_controls: &[],
                axes: &[],
                outputs: &[],
                output_kinds: &[],
                restrictions: &[],
                input_topology: &crate::InputTopology::EMPTY,
            }
            .build();
        let roles = ["gamepad", "touch", "motion", "display"];
        let association = ControllerAssociation {
            controller: crate::ControllerId::new("synthetic.compound"),
            realization: RealizationId::LINUX_UINPUT,
            creation: 7,
            components: roles
                .into_iter()
                .map(|role| ComponentAssociation {
                    kind: ComponentKind::Input,
                    role,
                    surface: Some(&SURFACE),
                    audio_endpoint: None,
                    requested_physical_path: Some(format!("synthetic/{role}")),
                    requested_unique_id: Some("synthetic-logical-identity".into()),
                    observed_host_path: None,
                })
                .collect(),
        };
        assert_eq!(association.components().len(), roles.len());
        for (index, component) in association.components().iter().enumerate() {
            assert_eq!(component.role(), roles[index]);
            assert_eq!(
                component.surface().unwrap().target(),
                association.realization()
            );
            assert!(component.observed_host_path().is_none());
        }
    }
}

#[cfg(test)]
mod association_refresh_tests {
    use super::*;

    #[test]
    fn wii_association_replaces_companions_while_retaining_its_creation() {
        use gr_curated_controllers::{CompanionAssociation, wii_remote::UINPUT};

        let target = RealizationId::LINUX_UINPUT;
        let id = crate::ControllerId::new("virtualgamepad.wii-remote");
        let mut curated = gr_curated_controllers::ControllerAssociation {
            requested_physical_path: Some("synthetic-core".into()),
            ..Default::default()
        };
        let mut association = ControllerAssociation::single(
            id,
            gr_curated_controllers::CreationOptions {
                target,
                session: gr_curated_controllers::RealizationSessionId(9),
            },
            &curated,
            &UINPUT,
        );
        curated.companions.push(CompanionAssociation {
            role: "synthetic-companion",
            requested_physical_path: Some("synthetic-companion-path".into()),
            requested_unique_id: None,
        });
        association.refresh_inputs(&curated, &UINPUT);
        assert_eq!(association.components().len(), 2);
        assert_eq!(
            association.components()[1].requested_physical_path(),
            Some("synthetic-companion-path")
        );

        curated.companions.clear();
        association.refresh_inputs(&curated, &UINPUT);
        assert_eq!(association.components().len(), 1);
        assert_eq!(
            association.components()[0].requested_physical_path(),
            Some("synthetic-core")
        );
        assert_eq!(association.controller(), id);
        assert_eq!(association.realization(), target);
        assert_eq!(association.creation(), 9);
    }
}
