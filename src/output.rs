//! Controller-native observations. Required protocol requests never belong to callers.
mod rumble;
pub use rumble::{DualShock4Rumble, WiiRemoteRumble, Xbox360Rumble, XboxSeriesRumble};

use crate::{
    ControllerError, DualSenseHidOutput, DualShock4HidOutput, ForceFeedbackEvent,
    SwitchProHomeLight, SwitchProRumble,
};

/// Host lifecycle observation, not controller destruction or automatic reopening.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum HostLifecycle {
    Started,
    Stopped,
    Opened,
    Closed,
}
fn lifecycle(event: gr_hid::Lifecycle) -> HostLifecycle {
    match event {
        gr_hid::Lifecycle::Start { .. } => HostLifecycle::Started,
        gr_hid::Lifecycle::Stop => HostLifecycle::Stopped,
        gr_hid::Lifecycle::Open => HostLifecycle::Opened,
        gr_hid::Lifecycle::Close => HostLifecycle::Closed,
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DualSenseOutputEvent {
    HostLifecycle(HostLifecycle),
    ForceFeedback(ForceFeedbackEvent),
    HidOutput(DualSenseHidOutput),
}
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DualShock4OutputEvent {
    HostLifecycle(HostLifecycle),
    ForceFeedback(ForceFeedbackEvent),
    HidOutput(DualShock4HidOutput),
}
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Xbox360OutputEvent {
    HostLifecycle(HostLifecycle),
    ForceFeedback(ForceFeedbackEvent),
    /// Native output payload retained without claiming an XUSB interpretation.
    HidOutput {
        report_id: Option<u8>,
        bytes: Vec<u8>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SwitchProOutputEvent {
    HostLifecycle(HostLifecycle),
    ForceFeedback(ForceFeedbackEvent),
    /// Source-only HOME button light request, not a player indicator.
    HomeLight(SwitchProHomeLight),
    /// Native payload retains modes/subcommands beyond the compressed motor words.
    Output {
        report_id: Option<u8>,
        bytes: Vec<u8>,
    },
}
impl SwitchProOutputEvent {
    /// Extract original motor words; use `SwitchProRumble::decode` for source-supported intent.
    #[must_use]
    pub fn rumble(&self) -> Option<SwitchProRumble> {
        let Self::Output { report_id, bytes } = self else {
            return None;
        };
        gr_curated_controllers::SwitchProOutputEvent::Output {
            report_id: *report_id,
            bytes: bytes.clone(),
        }
        .rumble()
    }
}
fn request_leaked() -> ControllerError {
    ControllerError::InvalidRequest {
        reason: "required protocol request escaped controller ownership; session closed".into(),
    }
}
pub(crate) fn dualsense(
    event: gr_curated_controllers::DualSenseOutputEvent,
) -> Result<Option<DualSenseOutputEvent>, ControllerError> {
    use gr_curated_controllers::DualSenseOutputEvent as E;
    Ok(match event {
        E::HidLifecycle(e) => Some(DualSenseOutputEvent::HostLifecycle(lifecycle(e))),
        E::ForceFeedback(e) => Some(DualSenseOutputEvent::ForceFeedback(e)),
        E::HidOutput(e) => Some(DualSenseOutputEvent::HidOutput(e)),
        E::HidGetReportRequest { .. } | E::HidSetReportRequest { .. } => {
            return Err(request_leaked());
        }
        E::Other | E::ProviderEvent(_) => None,
    })
}
pub(crate) fn dualshock4(
    event: gr_curated_controllers::DualShock4OutputEvent,
) -> Result<Option<DualShock4OutputEvent>, ControllerError> {
    use gr_curated_controllers::DualShock4OutputEvent as E;
    Ok(match event {
        E::HidLifecycle(e) => Some(DualShock4OutputEvent::HostLifecycle(lifecycle(e))),
        E::ForceFeedback(e) => Some(DualShock4OutputEvent::ForceFeedback(e)),
        E::HidOutput(e) => Some(DualShock4OutputEvent::HidOutput(e)),
        E::HostRequest { .. } => return Err(request_leaked()),
        E::Other | E::ProviderEvent(_) => None,
    })
}
pub(crate) fn switch_pro(
    event: gr_curated_controllers::SwitchProOutputEvent,
) -> Result<Option<SwitchProOutputEvent>, ControllerError> {
    use gr_curated_controllers::SwitchProOutputEvent as E;
    Ok(match event {
        E::HidLifecycle(e) => Some(SwitchProOutputEvent::HostLifecycle(lifecycle(e))),
        E::ForceFeedback(e) => Some(SwitchProOutputEvent::ForceFeedback(e)),
        E::HomeLight(light) => Some(SwitchProOutputEvent::HomeLight(light)),
        E::Output { report_id, bytes } => Some(SwitchProOutputEvent::Output { report_id, bytes }),
        E::HostRequest { .. } => return Err(request_leaked()),
        E::Other | E::ProviderEvent(_) => None,
    })
}
pub(crate) fn xbox360(
    event: gr_curated_controllers::Xbox360OutputEvent,
) -> Result<Option<Xbox360OutputEvent>, ControllerError> {
    use gr_curated_controllers::Xbox360OutputEvent as E;
    Ok(match event {
        E::HidLifecycle(e) => Some(Xbox360OutputEvent::HostLifecycle(lifecycle(e))),
        E::ForceFeedback(e) => Some(Xbox360OutputEvent::ForceFeedback(e)),
        E::HidOutput { report_id, bytes } => {
            Some(Xbox360OutputEvent::HidOutput { report_id, bytes })
        }
        E::HidGetReportRequest { .. } | E::HidSetReportRequest { .. } => {
            return Err(request_leaked());
        }
        E::Other | E::ProviderEvent(_) => None,
    })
}

/// Host feedback for the selected Xbox Series realization.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum XboxSeriesOutputEvent {
    ForceFeedback(ForceFeedbackEvent),
    HostLifecycle(HostLifecycle),
    /// Native Bluetooth HID output after protocol handling.
    HidOutput {
        report_id: Option<u8>,
        bytes: Vec<u8>,
    },
}

#[allow(clippy::needless_pass_by_value)] // Family adapters consume each observation.
pub(crate) fn xbox_series(
    event: gr_realization_api::RawReverseEvent,
) -> Result<Option<XboxSeriesOutputEvent>, ControllerError> {
    use gr_realization_api::RawReverseEvent as E;
    match event {
        E::ForceFeedback(event) => Ok(Some(XboxSeriesOutputEvent::ForceFeedback(event))),
        E::ForceFeedbackUpload { .. }
        | E::ForceFeedbackErase { .. }
        | E::HidGetReportRequest { .. }
        | E::HidSetReportRequest { .. } => Err(request_leaked()),
        E::HidLifecycle(event) => Ok(Some(XboxSeriesOutputEvent::HostLifecycle(lifecycle(event)))),
        E::HidOutput { report_id, bytes } => {
            Ok(Some(XboxSeriesOutputEvent::HidOutput { report_id, bytes }))
        }
        E::Evdev(_) => Ok(None),
    }
}

macro_rules! native_family_output {
    ($(#[$doc:meta])* $event:ident, $convert:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        #[non_exhaustive]
        pub enum $event {
            HostLifecycle(HostLifecycle),
            ForceFeedback(ForceFeedbackEvent),
            /// The exact native payload observed after protocol handling.
            HidOutput { report_id: Option<u8>, bytes: Vec<u8> },
        }

        pub(crate) fn $convert(
            event: gr_realization_api::RawReverseEvent,
        ) -> Result<Option<$event>, ControllerError> {
            use gr_realization_api::RawReverseEvent as E;
            Ok(match event {
                E::HidLifecycle(event) => Some($event::HostLifecycle(lifecycle(event))),
                E::ForceFeedback(event) => Some($event::ForceFeedback(event)),
                E::HidOutput { report_id, bytes } => Some($event::HidOutput { report_id, bytes }),
                E::HidGetReportRequest { .. } | E::HidSetReportRequest { .. }
                | E::ForceFeedbackUpload { .. } | E::ForceFeedbackErase { .. } => {
                    return Err(request_leaked());
                }
                E::Evdev(_) => None,
            })
        }
    };
}
native_family_output!(
    /// Optional native Wii Remote observations.
    WiiRemoteOutputEvent, wii_remote
);
native_family_output!(
    /// Optional native Steam Controller 2026 observations, including existing PCM payloads.
    SteamController2026OutputEvent, steam_controller_2026
);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sony_native_output_is_preserved_without_provider_requests() {
        let output = DualSenseHidOutput::UsbOutput {
            raw: vec![7; 47],
            valid_flag0: 1,
            valid_flag1: 0x14,
            valid_flag2: 4,
            right_motor: Some(9),
            left_motor: None,
            right_trigger_effect: [11; 11],
            left_trigger_effect: [22; 11],
            mute_button_led: Some(crate::DualSenseMuteLed::On),
            microphone_muted: None,
            audio_path: Some(crate::DualSenseAudioPath::HeadphonesStereo),
            speaker_volume: Some(0x64),
            microphone_volume: None,
            speaker_preamp: None,
            led_brightness: 0,
            lightbar_setup: None,
            release_leds: None,
            player_leds: Some(3),
            player_led_instant: Some(false),
            lightbar_rgb: Some([1, 2, 3]),
        };
        assert_eq!(
            dualsense(gr_curated_controllers::DualSenseOutputEvent::HidOutput(
                output.clone()
            ))
            .unwrap(),
            Some(DualSenseOutputEvent::HidOutput(output))
        );
        let output = DualShock4HidOutput::UsbOutput {
            raw: vec![1, 2, 3],
            right_motor: 17,
            left_motor: 42,
            lightbar_rgb: None,
            blink: None,
        };
        assert_eq!(
            dualshock4(gr_curated_controllers::DualShock4OutputEvent::HidOutput(
                output.clone()
            ))
            .unwrap(),
            Some(DualShock4OutputEvent::HidOutput(output))
        );
    }
    #[test]
    fn switch_home_request_remains_typed_at_application_boundary() {
        let home = gr_curated_controllers::SwitchProHomeLight {
            brightness: 7,
            mini_cycle: [1, 0x70, 0x77, 0x11, 0x11],
        };
        assert_eq!(
            switch_pro(gr_curated_controllers::SwitchProOutputEvent::HomeLight(
                home
            ))
            .unwrap(),
            Some(SwitchProOutputEvent::HomeLight(home))
        );
    }

    #[test]
    fn switch_rumble_and_unknown_native_payloads_survive_conversion() {
        for id in [None, Some(1), Some(0x10), Some(0xff)] {
            for length in [0, 8, 9, 10, 63, 64] {
                let original = gr_curated_controllers::SwitchProOutputEvent::Output {
                    report_id: id,
                    bytes: vec![3; length],
                };
                let rumble = original.rumble();
                let converted = switch_pro(original).unwrap().unwrap();
                assert_eq!(converted.rumble(), rumble);
                assert_eq!(
                    converted,
                    SwitchProOutputEvent::Output {
                        report_id: id,
                        bytes: vec![3; length]
                    }
                );
            }
        }
    }
    #[test]
    fn neither_get_nor_set_request_becomes_optional_application_work() {
        use gr_curated_controllers::{DualSenseOutputEvent as D, Xbox360OutputEvent as X};
        for event in [
            D::HidGetReportRequest {
                request_id: 1,
                report_id: 2,
                report_type: 0,
            },
            D::HidSetReportRequest {
                request_id: 1,
                report_id: 2,
                report_type: 0,
                bytes: vec![],
            },
        ] {
            assert!(dualsense(event).is_err());
        }
        for event in [
            X::HidGetReportRequest {
                request_id: 1,
                report_id: 2,
                report_type: 0,
            },
            X::HidSetReportRequest {
                request_id: 1,
                report_id: 2,
                report_type: 0,
                bytes: vec![],
            },
        ] {
            assert!(xbox360(event).is_err());
        }
        assert!(
            dualshock4(gr_curated_controllers::DualShock4OutputEvent::HostRequest {
                request_id: 1,
                report_id: 2,
                report_type: 0
            })
            .is_err()
        );
        assert!(
            switch_pro(gr_curated_controllers::SwitchProOutputEvent::HostRequest {
                request_id: 1,
                report_id: 2,
                report_type: 0
            })
            .is_err()
        );
    }
}

#[cfg(test)]
mod promoted_family_tests {
    use super::*;
    use gr_realization_api::RawReverseEvent;

    #[test]
    fn wii_and_steam_keep_native_observations_and_reject_leaked_requests() {
        let native = RawReverseEvent::HidOutput {
            report_id: Some(7),
            bytes: vec![4, 5, 6],
        };
        assert_eq!(
            wii_remote(native.clone()).unwrap(),
            Some(WiiRemoteOutputEvent::HidOutput {
                report_id: Some(7),
                bytes: vec![4, 5, 6],
            })
        );
        assert_eq!(
            steam_controller_2026(native).unwrap(),
            Some(SteamController2026OutputEvent::HidOutput {
                report_id: Some(7),
                bytes: vec![4, 5, 6],
            })
        );
        let opened = RawReverseEvent::HidLifecycle(gr_hid::Lifecycle::Open);
        assert_eq!(
            steam_controller_2026(opened).unwrap(),
            Some(SteamController2026OutputEvent::HostLifecycle(
                HostLifecycle::Opened
            ))
        );
        let request = RawReverseEvent::HidGetReportRequest {
            request_id: 3,
            report_id: 7,
            report_type: 0,
        };
        assert!(matches!(
            wii_remote(request.clone()),
            Err(ControllerError::InvalidRequest { .. })
        ));
        assert!(matches!(
            steam_controller_2026(request),
            Err(ControllerError::InvalidRequest { .. })
        ));
    }
}
