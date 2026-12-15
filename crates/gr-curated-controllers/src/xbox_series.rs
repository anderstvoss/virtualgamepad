//! Native controls for the standard Xbox Series controller.

mod bluetooth;
mod controller;
mod definition;
mod evdev;
pub use bluetooth::XboxSeriesBluetoothRumble;
pub use controller::{XboxSeriesController, XboxSeriesOutputState, create_xbox_series};

pub(crate) use definition::XboxSeriesDefinition;
use gr_controller_contract::{ControlError, DigitalControlUpdate, DpadDirection, FaceButton};

/// Locally generated, restorable synthetic Xbox Series Bluetooth identity.
///
/// Store only caller-owned values outside public repositories. This identity
/// is not a radio pairing operation and is not presented by evdev/uinput.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct XboxSeriesIdentity([u8; 6]);

impl XboxSeriesIdentity {
    /// Generate a fresh synthetic identity using OS entropy, without opening a provider.
    ///
    /// # Errors
    ///
    /// Returns [`gr_realization_api::ProviderError::Open`] when OS entropy cannot be
    /// read.
    pub fn generate() -> Result<Self, gr_realization_api::ProviderError> {
        crate::common::creation_identity().map(Self)
    }

    /// Restore a locally administered unicast identity from caller storage.
    ///
    /// # Errors
    ///
    /// Returns [`gr_realization_api::ProviderError::Open`] unless the address is a
    /// locally administered unicast address.
    pub fn from_bytes(bytes: [u8; 6]) -> Result<Self, gr_realization_api::ProviderError> {
        crate::common::validate_address(bytes, "Xbox Series").map(Self)
    }

    #[must_use]
    pub const fn bytes(self) -> [u8; 6] {
        self.0
    }
}

/// Creation options for the Xbox Series family.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct XboxSeriesOptions {
    identity: Option<XboxSeriesIdentity>,
}

impl XboxSeriesOptions {
    /// Supply a caller-owned identity to restore on Bluetooth UHID.
    /// On uinput the identity remains on the handle but is not emitted.
    #[must_use]
    pub const fn with_identity(mut self, identity: XboxSeriesIdentity) -> Self {
        self.identity = Some(identity);
        self
    }

    #[must_use]
    pub const fn identity(self) -> Option<XboxSeriesIdentity> {
        self.identity
    }
}

/// A digital control of the standard Xbox Series pad.
/// See research records `xbox-series-xpad-identity-share` and
/// `xbox-series-published-evdev-shape`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum XboxSeriesButton {
    A,
    B,
    X,
    Y,
    LeftShoulder,
    RightShoulder,
    View,
    Menu,
    Guide,
    Share,
    LeftStickPress,
    RightStickPress,
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
}

/// An Xbox Series trigger position in its native 10-bit domain.
/// See research record `xbox-series-xpad-axis-domains`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct XboxSeriesTrigger(u16);

impl XboxSeriesTrigger {
    pub(crate) const MAXIMUM: u16 = 1023;

    /// # Errors
    ///
    /// Returns [`ControlError::ValueOutOfRange`] when `raw` exceeds 1023.
    pub fn new(raw: u16) -> Result<Self, ControlError> {
        if raw > Self::MAXIMUM {
            return Err(ControlError::ValueOutOfRange {
                control: "Xbox Series trigger",
                value: u32::from(raw),
                maximum: u32::from(Self::MAXIMUM),
            });
        }
        Ok(Self(raw))
    }

    #[must_use]
    pub const fn raw(self) -> u16 {
        self.0
    }
}

/// Read-only selected realization metadata. This family models no battery
/// telemetry or caller-visible input clock; those values are not fabricated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XboxSeriesStatus {
    target: gr_realization_api::RealizationTarget,
}
impl XboxSeriesStatus {
    #[must_use]
    pub const fn target(self) -> gr_realization_api::RealizationTarget {
        self.target
    }
}

/// Caller-owned native input levels for the Xbox Series controller.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XboxSeriesInputs {
    buttons: [bool; XboxSeriesButton::DpadRight as usize + 1],
    /// Left and right sticks, in signed xpad evdev units with positive Y down.
    /// See `xbox-series-xpad-axis-domains` and `xbox-series-xpad-evdev-shape`.
    pub sticks: [[i16; 2]; 2],
    triggers: [XboxSeriesTrigger; 2],
}

impl XboxSeriesInputs {
    #[must_use]
    pub const fn pressed(&self, button: XboxSeriesButton) -> bool {
        self.buttons[button as usize]
    }

    pub fn set_button(&mut self, button: XboxSeriesButton, pressed: bool) {
        self.buttons[button as usize] = pressed;
    }

    /// Apply a face or directional button edit in its spatial position.
    pub fn set_digital(&mut self, update: DigitalControlUpdate) {
        use XboxSeriesButton as Button;
        let (button, pressed) = match update {
            DigitalControlUpdate::FaceButton { button, pressed } => (
                match button {
                    FaceButton::South => Button::A,
                    FaceButton::East => Button::B,
                    FaceButton::West => Button::X,
                    FaceButton::North => Button::Y,
                },
                pressed,
            ),
            DigitalControlUpdate::Dpad { direction, pressed } => (
                match direction {
                    DpadDirection::Up => Button::DpadUp,
                    DpadDirection::Down => Button::DpadDown,
                    DpadDirection::Left => Button::DpadLeft,
                    DpadDirection::Right => Button::DpadRight,
                },
                pressed,
            ),
        };
        self.set_button(button, pressed);
    }

    /// Left and right trigger positions in native units.
    #[must_use]
    pub const fn triggers(&self) -> [XboxSeriesTrigger; 2] {
        self.triggers
    }

    /// Update both trigger positions atomically after validating both values.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError::ValueOutOfRange`] when either trigger exceeds 1023.
    /// Neither value is installed when validation fails.
    pub fn set_triggers(&mut self, left: u16, right: u16) -> Result<(), ControlError> {
        self.triggers = [
            XboxSeriesTrigger::new(left)?,
            XboxSeriesTrigger::new(right)?,
        ];
        Ok(())
    }

    pub fn neutralize(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_state_keeps_guide_share_and_dpad_independent() {
        let mut state = XboxSeriesInputs::default();
        assert_eq!(state.sticks, [[0; 2]; 2]);
        assert_eq!(state.triggers().map(XboxSeriesTrigger::raw), [0; 2]);

        state.set_button(XboxSeriesButton::Guide, true);
        assert!(!state.pressed(XboxSeriesButton::Share));
        state.set_button(XboxSeriesButton::Share, true);
        state.set_button(XboxSeriesButton::Guide, false);
        state.set_button(XboxSeriesButton::DpadUp, true);
        state.set_button(XboxSeriesButton::DpadRight, true);
        assert!(!state.pressed(XboxSeriesButton::Guide));
        assert!(state.pressed(XboxSeriesButton::Share));
        assert!(state.pressed(XboxSeriesButton::DpadUp));
        assert!(state.pressed(XboxSeriesButton::DpadRight));

        state.sticks = [[i16::MIN, i16::MAX], [i16::MAX, i16::MIN]];
        state.set_triggers(0, 1023).unwrap();
        state.neutralize();
        assert_eq!(state, XboxSeriesInputs::default());
    }

    #[test]
    fn invalid_trigger_edit_preserves_both_accepted_values() {
        let mut state = XboxSeriesInputs::default();
        state.set_triggers(0, 1023).unwrap();
        let before = state.clone();
        for (left, right, invalid) in [(1024, 0, 1024), (0, u16::MAX, u16::MAX)] {
            assert!(matches!(
                state.set_triggers(left, right),
                Err(ControlError::ValueOutOfRange { value, maximum: 1023, .. })
                    if value == u32::from(invalid)
            ));
            assert_eq!(state, before);
        }
    }
}

#[cfg(test)]
mod realization_tests;
