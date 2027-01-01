#![forbid(unsafe_code)]
#![doc = include_str!("../docs/history/alpha-1/REMOVED_IDENTITY_API.md")]
#![doc = include_str!("../docs/APPLICATION_API.md")]
#![doc = include_str!("../tests/ui/alpha_api_boundaries.md")]
#![doc = concat!("\nController-family boundaries:\n\n```compile_fail,E0308\n", include_str!("../tests/ui/dualsense_rejects_xbox_native_control.rs"), "\n```\n\n```compile_fail,E0599\n", include_str!("../tests/ui/xbox_has_no_touch_surface.rs"), "\n```\n")]

//! Standalone, controller-native virtual controllers.
//!
//! Select an exact realization, edit typed state, commit, and keep servicing even
//! when input is idle. No routing, physical capture, host setup, executor, or
//! persistence policy is installed by this library.
//!
//! ```no_run
//! use virtualgamepad::{DualSenseController, DualSenseControl, ControlError};
//! fn press(c: &mut DualSenseController) -> Result<(), ControlError> {
//!     c.set_native(DualSenseControl::Cross, true)
//! }
//! ```
//! ```compile_fail
//! use virtualgamepad::NativeProviderFactory;
//! ```
//! ```compile_fail
//! use virtualgamepad::DualSenseController;
//! fn invalid(c: &mut DualSenseController) { c.reply_get_report(1, 0, vec![]); }
//! ```
//! ```no_run
//! use virtualgamepad::{DualSenseController, DualSenseTouchContact, TouchSlot,
//!     Xbox360Controller, Xbox360Control, ControlError};
//! fn valid(sony: &mut DualSenseController, xbox: &mut Xbox360Controller,
//!          contact: DualSenseTouchContact) -> Result<(), ControlError> {
//!     sony.set_touch(TouchSlot::First, Some(contact))?;
//!     xbox.set_native(Xbox360Control::A, true)
//! }
//! ```
//! ```compile_fail
//! use virtualgamepad::{CreationOptions, RealizationId};
//! let options = CreationOptions { target: RealizationId::LINUX_UINPUT };
//! ```
//! ```compile_fail
//! use virtualgamepad::RealizationId;
//! let ambiguous = RealizationId::Uhid;
//! ```
//! ```compile_fail,E0061
//! use virtualgamepad::{create_dualsense, CreationOptions, RealizationId};
//! create_dualsense(CreationOptions::new(RealizationId::LINUX_UHID_USB));
//! ```
//! ```compile_fail
//! use virtualgamepad::DualSenseController;
//! fn invalid(c: &mut DualSenseController) { c.poll_output(&mut |_| {}); }
//! ```
//! ```compile_fail
//! use virtualgamepad::DualSenseController;
//! fn invalid(c: &mut DualSenseController) {
//!     let readiness = c.readiness();
//!     c.close();
//!     println!("{readiness:?}");
//! }
//! ```
mod application;
mod audio;
mod creation;
#[cfg(all(target_os = "linux", feature = "audio-usbip"))]
mod usb_audio;
pub use audio::{
    AudioDiagnostics, AudioDirectionAccounting, AudioEndpoint, AudioEndpointSelector, AudioRead,
    AudioSidecarAssociation, ControllerAudio,
};
mod controllers;
mod output;
pub use application::*;
pub use controllers::*;
pub use output::*;
/// Unstable implementation/research interfaces, outside the application contract.
#[cfg(feature = "experimental")]
pub mod experimental;
pub use gr_controller_contract::{
    AbsoluteAxisSurface, AuxiliaryButtonInput, ClusterPlacement, CommitError, ControlError,
    ControllerSurface, ControllerSurfaceInfo, CustomInputModule, DigitalControlSurface,
    DigitalControlUpdate, DisplayFormat, DpadCluster, DpadDirection, DpadHoldBehavior,
    DpadPresentation, ExtraAxisInput, FaceButton, FaceButtonCluster, FaceButtonInput,
    InputAxisRange, InputControlId, InputKind, InputScale, InputTopology, InputTopologyError,
    LedKind, MotionInput, MotorRole, OutputKind, OutputSurface, RealizationValidationStatus,
    SpeakerFormat, StickInput, TargetRestriction, TouchpadActuation, TouchpadInput, TriggerInput,
    TriggerInputKind, TriggerStack, TypedInput,
};
pub use gr_curated_controllers::steam_controller_2026::{
    SteamController2026Button, SteamController2026Haptic, SteamController2026HostCommand,
    SteamController2026Inputs, SteamController2026Outputs, SteamController2026Pcm,
    SteamController2026Status, SteamController2026StreamOutputs, SteamController2026StreamPacket,
    SteamMotionSample, SteamTrackpadState,
};
pub use gr_curated_controllers::wii_remote::{
    WiiClassicInputs, WiiEepromImage, WiiExtension, WiiExtensionCalibration, WiiIrPoint,
    WiiMotionPlusInputs, WiiNunchukInputs, WiiRemoteBattery, WiiRemoteButton, WiiRemoteInputs,
    WiiRemoteOutputs, WiiRemoteRevision, WiiRemoteStatus, WiiResourceDisposition,
};
pub use gr_curated_controllers::xbox_series::{
    XboxSeriesBluetoothRumble, XboxSeriesButton, XboxSeriesIdentity, XboxSeriesInputs,
    XboxSeriesOutputState, XboxSeriesStatus, XboxSeriesTrigger,
};
pub use gr_curated_controllers::{
    BatteryLevel, BatteryState, DualSenseAudioPath, DualSenseAxis, DualSenseControl,
    DualSenseDeviceData, DualSenseFeature, DualSenseHidOutput, DualSenseInputs, DualSenseMuteLed,
    DualSenseStatus, DualSenseSurface, DualSenseTouchContact, DualSenseTrigger,
    DualSenseTriggerEffect, DualSenseTriggerEffectUpdate, DualSenseTriggerZoneForces,
    DualShock4Axis, DualShock4Control, DualShock4DeviceData, DualShock4HidOutput, DualShock4Inputs,
    DualShock4MotionSample, DualShock4Status, DualShock4Surface, DualShock4TouchContact,
    DualShock4TouchSlot, DualShock4Trigger, MotionSample, SwitchProAxis, SwitchProBattery,
    SwitchProBatteryLevel, SwitchProControl, SwitchProHomeLight, SwitchProInputs,
    SwitchProMotionSample, SwitchProRumble, SwitchProRumbleBand, SwitchProRumbleDecoded,
    SwitchProRumbleSample, SwitchProRumbleSamples, SwitchProRumbleWord, SwitchProSpiImage,
    SwitchProStatus, SwitchProSurface, TouchSlot, Xbox360Axis, Xbox360Control, Xbox360Inputs,
    Xbox360Status, Xbox360Surface, Xbox360Trigger, decode_dualsense_trigger_effect,
    decode_switch_pro_rumble_word, decode_switch_pro_rumble_word_with_previous,
};
pub use gr_realization_api::{
    ControllerId, ForceFeedbackEffect, ForceFeedbackEvent, RealizationId, RealizationTargetSet,
    RumbleEffect,
};

pub use gr_audio_contract::{
    AudioAccess, AudioChannel, AudioError, AudioExposure, AudioOptions, PcmFormat, SampleDirection,
};

pub use gr_curated_controllers::dualsense::DualSenseHostCommand;
pub use gr_curated_controllers::dualshock4::DualShock4HostCommand;
pub use gr_curated_controllers::host_output::{
    HostForceFeedbackCommand, HostHidPartialRejection, HostHidReport, HostHidSubmission,
    HostOutputCommand, HostOutputCursor, HostOutputDiagnostic, HostOutputEntry, HostOutputKind,
    HostOutputPosition, HostOutputRead, HostOutputReadError, JournalCounters, SequenceGap,
    StreamCloseReason, StreamEpoch, StreamTerminal,
};
pub use gr_curated_controllers::switch_pro::{SwitchProHostCommand, SwitchProHostSubcommand};
pub use gr_curated_controllers::wii_remote::{
    WiiRemoteHostCommand, WiiRemoteHostOperation, WiiSpeakerConfiguration,
    WiiSpeakerDataDisposition, WiiSpeakerFormat,
};
pub use gr_hid::{
    Lifecycle as HostHidLifecycle, ReplyError as HostHidError, ReportType as HostHidReportType,
};

pub use gr_curated_controllers::retained::{
    DualSenseOutputState, DualShock4OutputState, RumblePlayback, SwitchProOutputState,
    Xbox360OutputState,
};
