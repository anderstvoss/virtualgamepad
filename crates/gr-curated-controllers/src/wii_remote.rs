//! Wii Remote native state. Source-only scope; no physical fidelity claim.
//!
//! Evidence: `wii-kernel-report-modes`, `wii-kernel-ir-mode-policy`,
//! `wii-kernel-extension-init`, `wii-kernel-motionplus-pass-through`.

use gr_controller_contract::{ControlError, InputKind};

/// Revision boundaries are deliberately explicit. In particular, an early Plus
/// is not inferred from the original Remote's product name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum WiiRemoteRevision {
    #[default]
    Original,
    EarlyIntegratedPlus,
    Tr,
}

impl WiiRemoteRevision {
    /// Whether the pinned consumer ledger settles this revision's identity.
    #[must_use]
    pub const fn has_identity_evidence(self) -> bool {
        // wii-original-remote-consumer-revision, wii-tr-consumer-revision,
        // wii-early-plus-revision-gap. This is NOT a physical revision oracle.
        !matches!(self, Self::EarlyIntegratedPlus)
    }
}

/// Creation settings for one Wii Remote.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct WiiRemoteOptions {
    revision: WiiRemoteRevision,
    eeprom_image: WiiEepromImage,
    identity: Option<WiiRemoteIdentity>,
    compat: Compat,
}

impl WiiRemoteOptions {
    #[must_use]
    pub fn with_revision(mut self, revision: WiiRemoteRevision) -> Self {
        self.revision = revision;
        self
    }

    #[must_use]
    pub fn with_eeprom_image(mut self, image: WiiEepromImage) -> Self {
        self.eeprom_image = image;
        self
    }

    #[must_use]
    pub fn with_identity(mut self, identity: WiiRemoteIdentity) -> Self {
        self.identity = Some(identity);
        self
    }

    #[must_use]
    pub const fn revision(&self) -> WiiRemoteRevision {
        self.revision
    }

    #[must_use]
    pub const fn eeprom_image(&self) -> &WiiEepromImage {
        &self.eeprom_image
    }

    #[must_use]
    pub const fn identity(&self) -> Option<WiiRemoteIdentity> {
        self.identity
    }

    /// Mirror downstream identity at F6/F8/F9 with fixed compat F7 = 0x02.
    #[must_use]
    pub fn with_motionplus_passthrough_id_mirror(mut self, enabled: bool) -> Self {
        self.compat.motionplus_passthrough_id_mirror = enabled;
        self
    }

    #[must_use]
    pub const fn motionplus_passthrough_id_mirror(&self) -> bool {
        self.compat.motionplus_passthrough_id_mirror
    }

    /// Expose exact caller-imported downstream calibration at active offset 0x40.
    #[must_use]
    pub fn with_motionplus_passthrough_calibration_copy(mut self, enabled: bool) -> Self {
        self.compat.motionplus_passthrough_calibration_copy = enabled;
        self
    }

    #[must_use]
    pub const fn motionplus_passthrough_calibration_copy(&self) -> bool {
        self.compat.motionplus_passthrough_calibration_copy
    }

    /// Opt in to the external-style inactive identity on TR for Cemu activation.
    /// Defaults to false. Original always retains its external identity.
    #[must_use]
    pub fn with_motionplus_inactive_id_external_style(mut self, enabled: bool) -> Self {
        self.compat.motionplus_inactive_id_external_style = enabled;
        self
    }

    #[must_use]
    pub const fn motionplus_inactive_id_external_style(&self) -> bool {
        self.compat.motionplus_inactive_id_external_style
    }

    /// Send a re-attach status edge on activation when a child is present.
    /// Defaults to true. Physical activation fidelity remains unmeasured.
    #[must_use]
    pub fn with_motionplus_activation_reattach_status(mut self, enabled: bool) -> Self {
        self.compat.motionplus_activation_reattach_status = enabled;
        self
    }

    #[must_use]
    pub const fn motionplus_activation_reattach_status(&self) -> bool {
        self.compat.motionplus_activation_reattach_status
    }
}

/// Bluetooth address in display order, with the flag bits in the first byte.
/// The virtual identity policy requires a locally administered unicast address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WiiRemoteIdentity([u8; 6]);

impl WiiRemoteIdentity {
    /// # Errors
    ///
    /// Returns [`gr_realization_api::ProviderError::Open`] unless the address is a
    /// locally administered unicast address.
    pub fn from_bytes(address: [u8; 6]) -> Result<Self, gr_realization_api::ProviderError> {
        crate::common::validate_address(address, "Wii Bluetooth").map(Self)
    }

    /// # Errors
    ///
    /// Returns [`gr_realization_api::ProviderError::Open`] when OS entropy cannot be
    /// read.
    pub fn generate() -> Result<Self, gr_realization_api::ProviderError> {
        crate::common::creation_identity().map(Self)
    }

    #[must_use]
    pub const fn bytes(self) -> [u8; 6] {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // Independent owner-approved creation switches.
struct Compat {
    /// Mirror downstream identity at F6/F8/F9 with fixed compat F7 = 0x02.
    motionplus_passthrough_id_mirror: bool,
    /// Expose exact caller-imported downstream calibration at active offset 0x40.
    motionplus_passthrough_calibration_copy: bool,
    /// Plus-only compat: use external-style inactive MP identity for Cemu activation.
    /// Default false; Original always retains its external identity.
    motionplus_inactive_id_external_style: bool,
    /// Compat: re-attach status edge on activation from inactive with a child present.
    /// Default true; physical activation fidelity remains unmeasured.
    motionplus_activation_reattach_status: bool,
}
impl Default for Compat {
    fn default() -> Self {
        Self {
            motionplus_passthrough_id_mirror: true,
            motionplus_passthrough_calibration_copy: true,
            motionplus_inactive_id_external_style: false,
            motionplus_activation_reattach_status: true,
        }
    }
}

/// Core button order follows wii-kernel-evdev-base-keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum WiiRemoteButton {
    Left,
    Right,
    Up,
    Down,
    Plus,
    Minus,
    One,
    Two,
    A,
    B,
    Home,
}
impl WiiRemoteButton {
    const fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
            Self::Up => 2,
            Self::Down => 3,
            Self::Plus => 4,
            Self::Minus => 5,
            Self::One => 6,
            Self::Two => 7,
            Self::A => 8,
            Self::B => 9,
            Self::Home => 10,
        }
    }
}

/// Visible IR point in the source-backed camera coordinate domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WiiIrPoint {
    x: u16,
    y: u16,
}
impl WiiIrPoint {
    /// # Errors
    ///
    /// Returns [`ControlError::UnsupportedControl`] when `x` exceeds 1023 or `y`
    /// exceeds 767.
    pub fn new(x: u16, y: u16) -> Result<Self, ControlError> {
        // wii-kernel-evdev-ir: native coordinates represented by the consumer.
        if x > 1023 || y > 767 {
            return Err(ControlError::UnsupportedControl {
                control: "IR point outside the source-backed coordinate domain",
            });
        }
        Ok(Self { x, y })
    }
    #[must_use]
    pub const fn coordinates(self) -> (u16, u16) {
        (self.x, self.y)
    }
}

/// Nunchuk values remain native; no cross-family normalized gamepad state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WiiNunchukInputs {
    /// Raw X/Y,0..255; source coordinate midpoint128, not factory calibration.
    pub stick: [u8; 2],
    /// Raw X/Y/Z ten-bit samples,0..1023.
    pub accelerometer: [u16; 3],
    pub c: bool,
    pub z: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WiiClassicInputs {
    /// Raw left X/Y,0..63; source midpoint32.
    pub left: [u8; 2],
    /// Raw right X/Y,0..31; source midpoint16.
    pub right: [u8; 2],
    /// Raw left/right trigger values,0..31.
    pub triggers: [u8; 2],
    /// A,B,X,Y,ZL,ZR,Plus,Minus,Home,Left,Right,Up,Down,L,R.
    pub buttons: [bool; 15],
}

/// One physical downstream accessory, distinct from a `MotionPlus` bridge.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum WiiExtension {
    #[default]
    None,
    Nunchuk(WiiNunchukInputs),
    Classic(WiiClassicInputs),
    ClassicPro(WiiClassicInputs),
}

/// Caller-owned `MotionPlus` measurements; attachment presence is separate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WiiMotionPlusInputs {
    /// Raw pitch/roll/yaw,0..16383; source zero-rate center8192.
    pub gyroscope: [u16; 3],
    /// Slow-range flags in the same pitch/roll/yaw order.
    pub slow: [bool; 3],
}

/// Wii status-report battery byte, managed separately from input levels.
/// The native byte has no inferred percentage or factory calibration.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WiiRemoteBattery(u8);
impl WiiRemoteBattery {
    #[must_use]
    pub const fn new(raw: u8) -> Self {
        Self(raw)
    }
    #[must_use]
    pub const fn raw(self) -> u8 {
        self.0
    }
}

/// Caller-owned native levels. Revision, attachment presence and battery are separate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WiiRemoteInputs {
    buttons: [bool; 11],
    accelerometer: [u16; 3],
    ir: [Option<WiiIrPoint>; 4],
    extension: WiiExtension,
    motion_plus: WiiMotionPlusInputs,
}
impl Default for WiiRemoteInputs {
    fn default() -> Self {
        Self {
            buttons: [false; 11],
            accelerometer: [0; 3],
            ir: [None; 4],
            extension: WiiExtension::None,
            motion_plus: WiiMotionPlusInputs::default(),
        }
    }
}
impl WiiRemoteInputs {
    /// Clear levels while preserving the extension payload kind.
    /// After attach, clone `WiiRemoteController::inputs()` and neutralize that
    /// snapshot, or call the handle's `neutralize()`. `Self::default()` has no
    /// extension and cannot replace inputs while an extension is attached.
    pub fn neutralize(&mut self) {
        self.buttons = [false; 11];
        self.accelerometer = [0; 3];
        self.ir = [None; 4];
        self.extension = match self.extension {
            WiiExtension::None => WiiExtension::None,
            WiiExtension::Nunchuk(_) => WiiExtension::Nunchuk(WiiNunchukInputs::default()),
            WiiExtension::Classic(_) => WiiExtension::Classic(WiiClassicInputs::default()),
            WiiExtension::ClassicPro(_) => WiiExtension::ClassicPro(WiiClassicInputs::default()),
        };
        self.motion_plus.gyroscope = [8192; 3];
        self.motion_plus.slow = [false; 3];
    }
    /// Project a detached editor's topology using explicit attachment context.
    /// For a live handle use `WiiRemoteController::current_topology()` instead;
    /// it reads accepted attachment metadata without a caller-supplied boolean.
    #[must_use]
    pub fn projected_input_topology(
        &self,
        motion_plus_attached: bool,
    ) -> &'static gr_controller_contract::InputTopology {
        topology::current(self.extension(), motion_plus_attached)
    }
    #[must_use]
    pub const fn pressed(&self, button: WiiRemoteButton) -> bool {
        self.buttons[button.index()]
    }
    pub fn set_button(&mut self, button: WiiRemoteButton, pressed: bool) {
        self.buttons[button.index()] = pressed;
    }
    #[must_use]
    pub const fn accelerometer(&self) -> [u16; 3] {
        self.accelerometer
    }
    /// # Errors
    ///
    /// Returns [`ControlError::UnsupportedControl`] when any value exceeds 1023.
    pub fn set_accelerometer(&mut self, values: [u16; 3]) -> Result<(), ControlError> {
        if values.iter().any(|value| *value > 1023) {
            return Err(ControlError::UnsupportedControl {
                control: "Wii accelerometer requires ten-bit raw values",
            });
        }
        self.accelerometer = values;
        Ok(())
    }
    #[must_use]
    pub const fn ir(&self) -> &[Option<WiiIrPoint>; 4] {
        &self.ir
    }
    pub fn set_ir(&mut self, points: [Option<WiiIrPoint>; 4]) {
        self.ir = points;
    }
    #[must_use]
    pub const fn extension(&self) -> &WiiExtension {
        &self.extension
    }
    /// # Errors
    ///
    /// Returns [`ControlError::UnsupportedControl`] when the extension values or
    /// revision lack a source-backed representation.
    pub fn set_extension_values(&mut self, value: WiiExtension) -> Result<(), ControlError> {
        extensions::validate(&value)?;
        self.extension = value;
        Ok(())
    }
    /// # Errors
    ///
    /// Returns [`ControlError::UnsupportedControl`] when any gyroscope value exceeds
    /// 16383.
    pub fn set_motion_plus_values(
        &mut self,
        gyroscope: [u16; 3],
        slow: [bool; 3],
    ) -> Result<(), ControlError> {
        if gyroscope.iter().any(|v| *v > 16383) {
            return Err(ControlError::UnsupportedControl {
                control: "MotionPlus raw value outside fourteen bits",
            });
        }
        self.motion_plus.gyroscope = gyroscope;
        self.motion_plus.slow = slow;
        Ok(())
    }
    #[must_use]
    pub const fn motion_plus(&self) -> &WiiMotionPlusInputs {
        &self.motion_plus
    }
}
/// Copyable controller-owned metadata. Live attachment changes use `attach()`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WiiRemoteStatus {
    revision: WiiRemoteRevision,
    motion_plus_attached: bool,
    battery: WiiRemoteBattery,
    topology_generation: u64,
}
impl WiiRemoteStatus {
    #[must_use]
    pub const fn revision(self) -> WiiRemoteRevision {
        self.revision
    }
    #[must_use]
    pub const fn motion_plus_attached(self) -> bool {
        self.motion_plus_attached
    }
    #[must_use]
    pub const fn battery(self) -> WiiRemoteBattery {
        self.battery
    }
    #[must_use]
    pub const fn topology_generation(self) -> u64 {
        self.topology_generation
    }
}

// Private runtime representation: native levels and live identity/presence.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RuntimeState {
    inputs: WiiRemoteInputs,
    revision: WiiRemoteRevision,
    motion_plus_attached: bool,
}
impl RuntimeState {
    fn new(revision: WiiRemoteRevision) -> Self {
        Self {
            inputs: WiiRemoteInputs::default(),
            revision,
            motion_plus_attached: matches!(
                revision,
                WiiRemoteRevision::Tr | WiiRemoteRevision::EarlyIntegratedPlus
            ),
        }
    }
    fn revision(&self) -> WiiRemoteRevision {
        self.revision
    }
    fn motion_plus_attached(&self) -> bool {
        self.motion_plus_attached
    }
    #[cfg(test)]
    fn pressed(&self, button: WiiRemoteButton) -> bool {
        self.inputs.pressed(button)
    }
    #[cfg(test)]
    fn set_button(&mut self, button: WiiRemoteButton, pressed: bool) {
        self.inputs.set_button(button, pressed);
    }
    fn accelerometer(&self) -> [u16; 3] {
        self.inputs.accelerometer()
    }
    #[cfg(test)]
    fn set_accelerometer(&mut self, values: [u16; 3]) -> Result<(), ControlError> {
        self.inputs.set_accelerometer(values)
    }
    fn ir(&self) -> &[Option<WiiIrPoint>; 4] {
        self.inputs.ir()
    }
    #[cfg(test)]
    fn set_ir(&mut self, points: [Option<WiiIrPoint>; 4]) {
        self.inputs.set_ir(points);
    }
    fn extension(&self) -> &WiiExtension {
        self.inputs.extension()
    }
    fn motion_plus(&self) -> &WiiMotionPlusInputs {
        self.inputs.motion_plus()
    }
    #[cfg(test)]
    fn set_extension_values(&mut self, value: WiiExtension) -> Result<(), ControlError> {
        if std::mem::discriminant(&value) != std::mem::discriminant(self.extension()) {
            return Err(ControlError::UnsupportedControl {
                control: "extension kind requires attachment transition",
            });
        }
        self.inputs.set_extension_values(value)
    }
    #[cfg(test)]
    fn set_motion_plus_values(
        &mut self,
        gyroscope: [u16; 3],
        slow: [bool; 3],
    ) -> Result<(), ControlError> {
        if !self.motion_plus_attached || gyroscope.iter().any(|v| *v > 16383) {
            return Err(ControlError::UnsupportedControl {
                control: "MotionPlus absent or outside fourteen bits",
            });
        }
        self.inputs.set_motion_plus_values(gyroscope, slow)
    }
    fn project_attachment(
        &mut self,
        extension: WiiExtension,
        motion_plus: bool,
    ) -> Result<(), ControlError> {
        extensions::validate(&extension)?;
        if std::mem::discriminant(&extension) != std::mem::discriminant(self.extension())
            || motion_plus != self.motion_plus_attached
        {
            self.inputs.motion_plus = WiiMotionPlusInputs::default();
        }
        self.inputs.extension = extension;
        self.motion_plus_attached = motion_plus;
        Ok(())
    }
    fn neutralize(&mut self) {
        self.inputs.neutralize();
    }
}

/// Retained host intent is never reconstructed from optional observation events.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WiiRemoteOutputs {
    pub revision: u64,
    pub leds: [bool; 4],
    pub rumble: bool,
}

/// IR is a point set on the native surface, including invisible slots.
#[must_use]
pub const fn ir_kind() -> InputKind {
    use gr_controller_contract::InputAxisRange;
    InputKind::PointSet {
        points: 4,
        x: InputAxisRange {
            minimum: 0,
            maximum: 1023,
            neutral: 0,
        },
        y: InputAxisRange {
            minimum: 0,
            maximum: 767,
            neutral: 0,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn revisions_remain_distinct_and_unknown_identity_is_not_promoted() {
        assert!(WiiRemoteRevision::Original.has_identity_evidence());
        assert!(WiiRemoteRevision::Tr.has_identity_evidence());
        assert!(!WiiRemoteRevision::EarlyIntegratedPlus.has_identity_evidence());
        assert!(!RuntimeState::default().motion_plus_attached());
        assert!(RuntimeState::new(WiiRemoteRevision::Tr).motion_plus_attached());
        assert_ne!(
            RuntimeState::new(WiiRemoteRevision::EarlyIntegratedPlus),
            RuntimeState::new(WiiRemoteRevision::Tr)
        );
    }
    #[test]
    fn ir_is_a_typed_point_set_with_independent_invisible_slots() {
        assert!(matches!(ir_kind(), InputKind::PointSet { points: 4, .. }));
        for x in [0, 1, 511, 1023] {
            for y in [0, 1, 383, 767] {
                assert_eq!(WiiIrPoint::new(x, y).unwrap().coordinates(), (x, y));
            }
        }
        assert!(WiiIrPoint::new(1024, 0).is_err());
        assert!(WiiIrPoint::new(0, 768).is_err());
        let mut state = RuntimeState::default();
        let point = WiiIrPoint::new(1023, 767).unwrap();
        state.set_ir([None, Some(point), None, Some(point)]);
        assert_eq!(state.ir(), &[None, Some(point), None, Some(point)]);
    }
    #[test]
    fn rejected_sensor_edit_preserves_state_and_buttons_are_independent() {
        let mut state = RuntimeState::default();
        state.set_accelerometer([0, 511, 1023]).unwrap();
        let before = state.clone();
        assert!(state.set_accelerometer([0, 1024, 0]).is_err());
        assert_eq!(state, before);
        state.set_button(WiiRemoteButton::A, true);
        assert!(state.pressed(WiiRemoteButton::A));
        assert!(!state.pressed(WiiRemoteButton::B));
    }
}

/// Native Wii Remote operation committed from an output report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct WiiRemoteHostCommand {
    pub rumble: bool,
    pub operation: WiiRemoteHostOperation,
}

/// Accepted part of a Wii Remote report alongside its shared rumble bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WiiRemoteHostOperation {
    Rumble,
    PlayerLeds {
        leds: [bool; 4],
    },
    ReportMode {
        mode: u8,
        continuous: bool,
    },
    Infrared {
        channel: u8,
        enabled: bool,
    },
    SpeakerEnable {
        enabled: bool,
    },
    SpeakerMute {
        muted: bool,
    },
    /// Accepted write to the speaker configuration registers.
    SpeakerConfiguration {
        configuration: WiiSpeakerConfiguration,
    },
    /// Source-model decode; only the first `sample_count` samples are meaningful.
    /// The original native bytes are retained by the HID journal envelope.
    SpeakerData {
        configuration: WiiSpeakerConfiguration,
        disposition: WiiSpeakerDataDisposition,
        enabled: bool,
        muted: bool,
        length: u8,
        samples: [i16; 40],
        sample_count: u8,
    },
    RequestStatus,
    MemoryWrite {
        space: u8,
        slave: u8,
        address: u16,
        length: u8,
    },
    MemoryRead {
        space: u8,
        slave: u8,
        address: u16,
        length: u16,
    },
}

mod definition;
pub use definition::{BLUETOOTH, TOPOLOGY, UINPUT, WiiRemoteDefinition};

mod controller;
pub use controller::{WiiRemoteController, create_wii_remote};

mod codec;
pub use codec::speaker_decode::{
    WiiSpeakerConfiguration, WiiSpeakerControl, WiiSpeakerData, WiiSpeakerDataDisposition,
    WiiSpeakerDecoder, WiiSpeakerFormat, WiiSpeakerOutput,
};

mod extensions;
mod memory;
pub use memory::{WiiEepromImage, WiiResourceDisposition};

mod calibration;
pub use calibration::WiiExtensionCalibration;

mod topology;

// Source coordinate midpoints, not factory calibration values.
impl Default for WiiNunchukInputs {
    fn default() -> Self {
        Self {
            stick: [128; 2],
            accelerometer: [0; 3],
            c: false,
            z: false,
        }
    }
}
impl Default for WiiClassicInputs {
    fn default() -> Self {
        Self {
            left: [32; 2],
            right: [16; 2],
            triggers: [0; 2],
            buttons: [false; 15],
        }
    }
}
#[cfg(test)]
mod lifecycle_tests;

mod native;
mod realizations;

#[cfg(test)]
mod native_tests;

#[cfg(all(test, target_os = "linux"))]
mod live_tests;

impl Default for WiiMotionPlusInputs {
    fn default() -> Self {
        // wii-kernel-motionplus-pass-through: nonrotating raw center is8192,
        // independent of physical calibration or fast/slow selection.
        Self {
            gyroscope: [8192; 3],
            slow: [false; 3],
        }
    }
}

#[cfg(test)]
mod input_ownership_tests;
