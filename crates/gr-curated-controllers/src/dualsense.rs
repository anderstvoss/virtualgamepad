//! `DualSense` controller with native input, touch, motion, and output types.

mod bluetooth;
#[cfg(all(test, target_os = "linux"))]
mod host_probe;
mod protocol;
pub(crate) use protocol::DualSenseUsbProtocol;
mod worker_state;

use crate::{BatteryLevel, BatteryState, CreationOptions, common};
use gr_controller_contract::{
    AbsoluteAxisSurface, AuxiliaryButtonInput, ClusterPlacement, CommitError, ControlError,
    ControllerSurface, ControllerSurfaceInfo, DigitalControlSurface, DigitalControlUpdate,
    DpadCluster, DpadHoldBehavior, DpadPresentation, FaceButton, FaceButtonCluster,
    FaceButtonInput, InputAxisRange, InputControlId, InputScale, InputTopology, LedKind,
    MotionInput, MotorRole, OutputKind, OutputSurface, RealizationControllerDefinition,
    RealizationManifest, RealizationManifestEntry, RealizationValidationStatus, StickInput,
    TargetAwareControllerDriver, TargetRestriction, TouchpadActuation, TouchpadInput, TriggerInput,
    TriggerInputKind, TriggerStack,
};
use gr_controller_wire::dualsense::USB_DESCRIPTOR;
use gr_realization_api::{
    ControllerId, EvdevEvent, NativeAbsoluteAxis, NativeControllerRealization,
    NativeDeviceIdentity, NativeDummyHcdRealization, NativeEvdevRealization, NativeHidRealization,
    NativeHidReportKey, ProviderError, ProviderFrame, ProviderRequirements, RawReverseEvent,
    RealizationSelection, RealizationSessionId, RealizationTarget, RealizationTargetSet,
};
use std::collections::BTreeMap;

/// `DualSense` stick-axis value (`0..=255`, neutral `128`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualSenseAxis(u8);
impl DualSenseAxis {
    #[must_use]
    pub const fn raw(self) -> u8 {
        self.0
    }
    #[must_use]
    pub const fn new(raw: u8) -> Self {
        Self(raw)
    }
    #[must_use]
    pub const fn neutral() -> Self {
        Self(128)
    }
}
/// `DualSense` trigger value (`0..=255`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualSenseTrigger(u8);
impl DualSenseTrigger {
    #[must_use]
    pub const fn raw(self) -> u8 {
        self.0
    }
    #[must_use]
    pub const fn new(raw: u8) -> Self {
        Self(raw)
    }
}
/// One native `DualSense` touch contact. Coordinates use the touch-surface report domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualSenseTouchContact {
    id: u8,
    x: u16,
    y: u16,
}
impl DualSenseTouchContact {
    pub fn new(id: u8, x: u16, y: u16) -> Result<Self, ControlError> {
        if x > 1919 {
            return Err(ControlError::ValueOutOfRange {
                control: "dualsense touch x",
                value: u32::from(x),
                maximum: 1919,
            });
        }
        if y > 941 {
            return Err(ControlError::ValueOutOfRange {
                control: "dualsense touch y",
                value: u32::from(y),
                maximum: 941,
            });
        }
        Ok(Self { id, x, y })
    }
    #[must_use]
    pub const fn id(self) -> u8 {
        self.id
    }
    #[must_use]
    pub const fn x(self) -> u16 {
        self.x
    }
    #[must_use]
    pub const fn y(self) -> u16 {
        self.y
    }
}
/// A controller-native physical touch slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchSlot {
    First,
    Second,
}
impl TouchSlot {
    const fn index(self) -> usize {
        match self {
            Self::First => 0,
            Self::Second => 1,
        }
    }
}
/// Raw `DualSense` IMU sample. The evdev target currently does not claim a
/// faithful IMU presentation, so updates return `UnavailableInRealization`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MotionSample {
    pub accelerometer: [i16; 3],
    pub gyroscope: [i16; 3],
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DualSenseFeature {
    Touch,
    Motion,
    Lightbar,
    PlayerIndicators,
    MicrophoneLed,
    AdaptiveTriggers,
    Audio,
}

/// Endpoints expected from the operator-provisioned `DualSense` USB gadget.
///
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DualSenseControl {
    Cross,
    Circle,
    Square,
    Triangle,
    L1,
    R1,
    Create,
    Options,
    PlayStation,
    TouchpadClick,
    MicrophoneMute,
    LeftStickPress,
    RightStickPress,
}

/// Caller-owned native input levels. Battery and protocol clocks are separate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DualSenseInputs {
    face: [bool; 4],
    dpad: [bool; 4],
    left: (DualSenseAxis, DualSenseAxis),
    right: (DualSenseAxis, DualSenseAxis),
    triggers: (DualSenseTrigger, DualSenseTrigger),
    buttons: [bool; 9],
    touches: [Option<DualSenseTouchContact>; 2],
    motion: MotionSample,
}
impl Default for DualSenseInputs {
    fn default() -> Self {
        Self {
            face: [false; 4],
            dpad: [false; 4],
            left: (DualSenseAxis::neutral(), DualSenseAxis::neutral()),
            right: (DualSenseAxis::neutral(), DualSenseAxis::neutral()),
            triggers: (DualSenseTrigger(0), DualSenseTrigger(0)),
            buttons: [false; 9],
            touches: [None, None],
            motion: MotionSample {
                // The provider deliberately makes no orientation assumption.
                // Applications that model gravity may publish it explicitly.
                accelerometer: [0; 3],
                gyroscope: [0; 3],
            },
        }
    }
}
impl DualSenseInputs {
    #[must_use]
    pub const fn left_stick(&self) -> (DualSenseAxis, DualSenseAxis) {
        self.left
    }
    #[must_use]
    pub const fn right_stick(&self) -> (DualSenseAxis, DualSenseAxis) {
        self.right
    }
    #[must_use]
    pub const fn triggers(&self) -> (DualSenseTrigger, DualSenseTrigger) {
        self.triggers
    }
    #[must_use]
    pub const fn touch(&self, slot: TouchSlot) -> Option<DualSenseTouchContact> {
        self.touches[slot.index()]
    }
    #[must_use]
    pub const fn motion(&self) -> MotionSample {
        self.motion
    }
    #[must_use]
    pub const fn face_pressed(&self, button: FaceButton) -> bool {
        self.face[common::face_index(button)]
    }
    /// Current accepted value of a controller-native button.
    #[must_use]
    pub const fn native_pressed(&self, control: DualSenseControl) -> bool {
        match control {
            DualSenseControl::Cross => self.face[0],
            DualSenseControl::Circle => self.face[1],
            DualSenseControl::Square => self.face[2],
            DualSenseControl::Triangle => self.face[3],
            DualSenseControl::L1 => self.buttons[0],
            DualSenseControl::R1 => self.buttons[1],
            DualSenseControl::Create => self.buttons[2],
            DualSenseControl::Options => self.buttons[3],
            DualSenseControl::PlayStation => self.buttons[4],
            DualSenseControl::TouchpadClick => self.buttons[5],
            DualSenseControl::MicrophoneMute => self.buttons[8],
            DualSenseControl::LeftStickPress => self.buttons[6],
            DualSenseControl::RightStickPress => self.buttons[7],
        }
    }
    /// Current accepted D-pad direction, before realization-specific encoding.
    #[must_use]
    pub const fn dpad_pressed(&self, direction: gr_controller_contract::DpadDirection) -> bool {
        self.dpad[common::dpad_index(direction)]
    }
    /// Set both sticks in the family's native units.
    pub fn set_sticks(
        &mut self,
        left: (DualSenseAxis, DualSenseAxis),
        right: (DualSenseAxis, DualSenseAxis),
    ) {
        self.left = left;
        self.right = right;
    }
    /// Set both triggers in the family's native units.
    pub fn set_triggers(&mut self, left: DualSenseTrigger, right: DualSenseTrigger) {
        self.triggers = (left, right);
    }
    /// Set or clear an independent touch slot.
    pub fn set_touch(&mut self, slot: TouchSlot, contact: Option<DualSenseTouchContact>) {
        self.touches[slot.index()] = contact;
    }
    /// Set the motion sample in native units.
    pub fn set_motion(&mut self, motion: MotionSample) {
        self.motion = motion;
    }
    /// Set a face button or D-pad direction by spatial position.
    pub fn set_digital(&mut self, update: DigitalControlUpdate) {
        match update {
            DigitalControlUpdate::FaceButton { button, pressed } => {
                self.face[common::face_index(button)] = pressed;
            }
            DigitalControlUpdate::Dpad { direction, pressed } => {
                self.dpad[common::dpad_index(direction)] = pressed;
            }
        }
    }
    /// Set the level of a controller-native button.
    pub fn set_native(&mut self, control: DualSenseControl, pressed: bool) {
        match control {
            DualSenseControl::Cross => self.face[0] = pressed,
            DualSenseControl::Circle => self.face[1] = pressed,
            DualSenseControl::Square => self.face[2] = pressed,
            DualSenseControl::Triangle => self.face[3] = pressed,
            DualSenseControl::L1 => self.buttons[0] = pressed,
            DualSenseControl::R1 => self.buttons[1] = pressed,
            DualSenseControl::Create => self.buttons[2] = pressed,
            DualSenseControl::Options => self.buttons[3] = pressed,
            DualSenseControl::PlayStation => self.buttons[4] = pressed,
            DualSenseControl::TouchpadClick => self.buttons[5] = pressed,
            DualSenseControl::MicrophoneMute => self.buttons[8] = pressed,
            DualSenseControl::LeftStickPress => self.buttons[6] = pressed,
            DualSenseControl::RightStickPress => self.buttons[7] = pressed,
        }
    }
}

/// Accepted controller-owned battery metadata and motion clock positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualSenseStatus {
    battery: BatteryState,
    input_sequence: u8,
    sensor_timestamp: u32,
}
impl Default for DualSenseStatus {
    fn default() -> Self {
        Self {
            battery: BatteryState::default(),
            input_sequence: 1,
            sensor_timestamp: 0,
        }
    }
}
impl DualSenseStatus {
    #[must_use]
    pub const fn battery(self) -> BatteryState {
        self.battery
    }
    /// Accepted motion sequence; transport cadence may maintain its own sequence.
    #[must_use]
    pub const fn input_sequence(self) -> u8 {
        self.input_sequence
    }
    /// Accepted motion timestamp in native one-third-microsecond units.
    #[must_use]
    pub const fn sensor_timestamp(self) -> u32 {
        self.sensor_timestamp
    }
}

/// Supporting runtime/worker state. Applications edit `DualSenseInputs`.
#[doc(hidden)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DualSenseSessionState {
    inputs: DualSenseInputs,
    status: DualSenseStatus,
}
impl DualSenseSessionState {
    #[must_use]
    pub const fn inputs(&self) -> &DualSenseInputs {
        &self.inputs
    }
    #[must_use]
    pub const fn status(&self) -> DualSenseStatus {
        self.status
    }

    fn transition_inputs(&mut self, previous: &Self) {
        self.status = previous.status;
        if self.inputs.motion != previous.inputs.motion {
            advance_sensor_timestamp(self);
        }
    }
}

fn advance_sensor_timestamp(state: &mut DualSenseSessionState) {
    // DualSense reports timestamps in 0.33 µs units. A monotonically
    // advancing 4 ms timestamp matches its advertised 250 Hz USB sensor rate.
    state.status.sensor_timestamp = state.status.sensor_timestamp.wrapping_add(12_000);
    state.status.input_sequence = state.status.input_sequence.wrapping_add(1);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualSenseSurface {
    common: ControllerSurface,
}
impl ControllerSurfaceInfo for DualSenseSurface {
    fn common_surface(&self) -> &ControllerSurface {
        &self.common
    }
}
impl DualSenseSurface {
    #[must_use]
    pub const fn common(&self) -> &ControllerSurface {
        &self.common
    }
}
static DIGITAL: [DigitalControlSurface; 16] = [
    DigitalControlSurface {
        control: "l2-button",
        event_code: 312,
    },
    DigitalControlSurface {
        control: "r2-button",
        event_code: 313,
    },
    DigitalControlSurface {
        control: "cross",
        event_code: 304,
    },
    DigitalControlSurface {
        control: "circle",
        event_code: 305,
    },
    DigitalControlSurface {
        control: "square",
        event_code: 308,
    },
    DigitalControlSurface {
        control: "triangle",
        event_code: 307,
    },
    DigitalControlSurface {
        control: "l1",
        event_code: 310,
    },
    DigitalControlSurface {
        control: "r1",
        event_code: 311,
    },
    DigitalControlSurface {
        control: "create",
        event_code: 314,
    },
    DigitalControlSurface {
        control: "options",
        event_code: 315,
    },
    DigitalControlSurface {
        control: "playstation",
        event_code: 316,
    },
    DigitalControlSurface {
        control: "touchpad-click",
        event_code: 704,
    },
    DigitalControlSurface {
        control: "left-stick-press",
        event_code: 317,
    },
    DigitalControlSurface {
        control: "right-stick-press",
        event_code: 318,
    },
    DigitalControlSurface {
        control: "touch-active",
        event_code: 330,
    },
    DigitalControlSurface {
        control: "touch-finger",
        event_code: 325,
    },
];
static AXES: [AbsoluteAxisSurface; 12] = [
    AbsoluteAxisSurface {
        control: "left-stick-x",
        event_code: 0,
        minimum: 0,
        maximum: 255,
        neutral: 128,
        flat: 0,
    },
    AbsoluteAxisSurface {
        control: "left-stick-y",
        event_code: 1,
        minimum: 0,
        maximum: 255,
        neutral: 128,
        flat: 0,
    },
    AbsoluteAxisSurface {
        control: "left-trigger",
        event_code: 2,
        minimum: 0,
        maximum: 255,
        neutral: 0,
        flat: 0,
    },
    AbsoluteAxisSurface {
        control: "right-stick-x",
        event_code: 3,
        minimum: 0,
        maximum: 255,
        neutral: 128,
        flat: 0,
    },
    AbsoluteAxisSurface {
        control: "right-stick-y",
        event_code: 4,
        minimum: 0,
        maximum: 255,
        neutral: 128,
        flat: 0,
    },
    AbsoluteAxisSurface {
        control: "right-trigger",
        event_code: 5,
        minimum: 0,
        maximum: 255,
        neutral: 0,
        flat: 0,
    },
    AbsoluteAxisSurface {
        control: "dpad-x",
        event_code: 16,
        minimum: -1,
        maximum: 1,
        neutral: 0,
        flat: 0,
    },
    AbsoluteAxisSurface {
        control: "dpad-y",
        event_code: 17,
        minimum: -1,
        maximum: 1,
        neutral: 0,
        flat: 0,
    },
    AbsoluteAxisSurface {
        control: "touch-slot",
        event_code: 47,
        minimum: 0,
        maximum: 1,
        neutral: 0,
        flat: 0,
    },
    AbsoluteAxisSurface {
        control: "touch-x",
        event_code: 53,
        minimum: 0,
        maximum: 1919,
        neutral: 0,
        flat: 0,
    },
    AbsoluteAxisSurface {
        control: "touch-y",
        event_code: 54,
        minimum: 0,
        maximum: 941,
        neutral: 0,
        flat: 0,
    },
    AbsoluteAxisSurface {
        control: "touch-tracking-id",
        event_code: 57,
        minimum: 0,
        maximum: 255,
        neutral: -1,
        flat: 0,
    },
];
static NATIVE_OUTPUT_KINDS: &[OutputKind] = &[
    OutputKind::Rumble {
        motors: &[MotorRole::Left, MotorRole::Right],
    },
    OutputKind::Led { kind: LedKind::Rgb },
    OutputKind::Led {
        kind: LedKind::Mono,
    },
    OutputKind::PlayerIndicator { count: 5 },
    OutputKind::AdaptiveTrigger,
];
static EVDEV_OUTPUT_KINDS: &[OutputKind] = &[OutputKind::Rumble {
    motors: &[MotorRole::Strong, MotorRole::Weak],
}];
static OUTPUTS: [OutputSurface; 1] = [OutputSurface {
    name: "conventional-rumble",
    event_type: 21,
    event_code: 80,
}];
static RESTRICTIONS: [TargetRestriction; 9] = [
    TargetRestriction {
        feature: "touch companion",
        reason: "evdev exposes associated touch contacts separately so udev classifies the primary device as a gamepad; SDL gamepad touch APIs do not consume this companion",
    },
    common::FEEDBACK_RESTRICTION,
    TargetRestriction {
        feature: "motion",
        reason: "evdev has no evidenced faithful DualSense IMU presentation",
    },
    TargetRestriction {
        feature: "RGB lightbar",
        reason: "generic evdev LEDs cannot faithfully express DualSense lightbar reports",
    },
    TargetRestriction {
        feature: "player indicators",
        reason: "linux.uinput exposes conventional rumble but no native DualSense player-indicator output reports",
    },
    TargetRestriction {
        feature: "microphone LED",
        reason: "linux.uinput exposes conventional rumble but no native DualSense microphone LED output reports",
    },
    TargetRestriction {
        feature: "adaptive triggers",
        reason: "generic force-feedback effects cannot faithfully express adaptive-trigger reports",
    },
    TargetRestriction {
        feature: "audio",
        reason: "controller reports do not create audio streams; an audio sidecar is required",
    },
    TargetRestriction {
        feature: "microphone mute button",
        reason: "the evdev gamepad does not expose the controller's native microphone mute button",
    },
];
static HID_RESTRICTIONS: [TargetRestriction; 2] = [
    TargetRestriction {
        feature: "controller audio",
        reason: "UHID creates no USB-audio interface; an audio sidecar is required",
    },
    TargetRestriction {
        feature: "physical-device fidelity",
        reason: "the USB HID report contract is research-backed until reference-device comparison",
    },
];
static BLUETOOTH_RESTRICTIONS: [TargetRestriction; 4] = [
    TargetRestriction {
        feature: "Bluetooth radio and pairing",
        reason: "Bluetooth-bus UHID exposes a local HID node but cannot discover, pair or reconnect over a radio; actual Bluetooth is deferred to #164",
    },
    TargetRestriction {
        feature: "Bluetooth controller audio",
        reason: "Bluetooth-bus UHID has no PCM/audio transport and this realization does not create an audio sidecar",
    },
    TargetRestriction {
        feature: "Bluetooth retail descriptor fidelity",
        reason: "the synthetic Bluetooth HID report descriptor is source-compatible; no physical reference descriptor is available for byte-level comparison",
    },
    TargetRestriction {
        feature: "Bluetooth adaptive-trigger actuator fidelity",
        reason: "output effect bytes are retained and decoded, but no physical actuation or advanced haptics transport has been validated",
    },
];
const BYTE_AXIS: InputAxisRange = InputAxisRange {
    minimum: 0,
    maximum: 255,
    neutral: 128,
};
const TRIGGER_AXIS: InputAxisRange = InputAxisRange {
    minimum: 0,
    maximum: 255,
    neutral: 0,
};
const MOTION_AXIS: InputAxisRange = InputAxisRange {
    minimum: i16::MIN as i32,
    maximum: i16::MAX as i32,
    neutral: 0,
};
static INPUT_AUXILIARY: [AuxiliaryButtonInput; 4] = [
    AuxiliaryButtonInput {
        id: InputControlId::new("create"),
        label: "Create",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("options"),
        label: "Options",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("playstation"),
        label: "PlayStation",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("microphone-mute"),
        label: "Microphone mute",
    },
];
static INPUT_FACE_BUTTONS: [FaceButtonInput; 4] = [
    FaceButtonInput {
        button: FaceButton::South,
        label: "Cross",
        placement: ClusterPlacement::SOUTH,
    },
    FaceButtonInput {
        button: FaceButton::East,
        label: "Circle",
        placement: ClusterPlacement::EAST,
    },
    FaceButtonInput {
        button: FaceButton::West,
        label: "Square",
        placement: ClusterPlacement::WEST,
    },
    FaceButtonInput {
        button: FaceButton::North,
        label: "Triangle",
        placement: ClusterPlacement::NORTH,
    },
];
static INPUT_FACE_CLUSTERS: [FaceButtonCluster; 1] = [
    gr_controller_contract::construction::FaceButtonClusterSpec {
        id: InputControlId::new("face"),
        title: "Face buttons",

        buttons: &INPUT_FACE_BUTTONS,
    }
    .build(),
];
static INPUT_DPADS: [DpadCluster; 1] = [gr_controller_contract::construction::DpadClusterSpec {
    id: InputControlId::new("dpad"),
    title: "D-pad",
    presentation: DpadPresentation::IndependentButtons,
    hold_behavior: DpadHoldBehavior::AdjacentPair,
}
.build()];
static INPUT_STICKS: [StickInput; 2] = [
    gr_controller_contract::construction::StickInputSpec {
        id: InputControlId::new("left-stick"),
        title: "Left stick",
        x: BYTE_AXIS,
        y: BYTE_AXIS,
        press: Some(AuxiliaryButtonInput {
            id: InputControlId::new("left-stick-press"),
            label: "Stick press",
        }),
        capacitive: None,
    }
    .build(),
    gr_controller_contract::construction::StickInputSpec {
        id: InputControlId::new("right-stick"),
        title: "Right stick",
        x: BYTE_AXIS,
        y: BYTE_AXIS,
        press: Some(AuxiliaryButtonInput {
            id: InputControlId::new("right-stick-press"),
            label: "Stick press",
        }),
        capacitive: None,
    }
    .build(),
];
static LEFT_TRIGGER_CONTROLS: [TriggerInput; 2] = [
    TriggerInput {
        label: "L1",
        kind: TriggerInputKind::Button {
            id: InputControlId::new("l1"),
        },
    },
    TriggerInput {
        label: "L2",
        kind: TriggerInputKind::Axis {
            id: InputControlId::new("l2"),
            range: TRIGGER_AXIS,
        },
    },
];
static RIGHT_TRIGGER_CONTROLS: [TriggerInput; 2] = [
    TriggerInput {
        label: "R1",
        kind: TriggerInputKind::Button {
            id: InputControlId::new("r1"),
        },
    },
    TriggerInput {
        label: "R2",
        kind: TriggerInputKind::Axis {
            id: InputControlId::new("r2"),
            range: TRIGGER_AXIS,
        },
    },
];
static INPUT_TRIGGER_STACKS: [TriggerStack; 2] = [
    gr_controller_contract::construction::TriggerStackSpec {
        id: InputControlId::new("left-trigger-stack"),
        title: "Left trigger stack",
        controls: &LEFT_TRIGGER_CONTROLS,
    }
    .build(),
    gr_controller_contract::construction::TriggerStackSpec {
        id: InputControlId::new("right-trigger-stack"),
        title: "Right trigger stack",
        controls: &RIGHT_TRIGGER_CONTROLS,
    }
    .build(),
];
static INPUT_TOUCHPADS: [TouchpadInput; 1] =
    [gr_controller_contract::construction::TouchpadInputSpec {
        id: InputControlId::new("touchpad"),
        title: "Touchpad",
        width: 1920,
        height: 942,
        contacts: 2,
        actuation: TouchpadActuation::Button(AuxiliaryButtonInput {
            id: InputControlId::new("touchpad-click"),
            label: "Touchpad click",
        }),
    }
    .build()];
static INPUT_MOTION: [MotionInput; 1] = [gr_controller_contract::construction::MotionInputSpec {
    id: InputControlId::new("motion"),
    title: "Motion",
    range: MOTION_AXIS,
    gyroscope_scale: [InputScale::IDENTITY; 3],
    accelerometer_scale: [InputScale::IDENTITY; 3],
}
.build()];
static INPUT_TOPOLOGY: InputTopology = gr_controller_contract::construction::InputTopologySpec {
    auxiliary_buttons: &INPUT_AUXILIARY,
    face_button_clusters: &INPUT_FACE_CLUSTERS,
    dpads: &INPUT_DPADS,
    sticks: &INPUT_STICKS,
    trigger_stacks: &INPUT_TRIGGER_STACKS,
    touchpads: &INPUT_TOUCHPADS,
    motion: &[],
    extra_axes: &[],
    custom_modules: &[],
    typed_inputs: &[],
}
.build();
static INPUT_TOPOLOGY_WITH_MOTION: InputTopology =
    gr_controller_contract::construction::InputTopologySpec {
        motion: &INPUT_MOTION,
        ..gr_controller_contract::construction::InputTopologySpec::from_descriptor(INPUT_TOPOLOGY)
    }
    .build();
static SURFACE: DualSenseSurface = DualSenseSurface {
    common: gr_controller_contract::construction::ControllerSurfaceSpec {
        target: RealizationTarget::LINUX_UINPUT,
        validation_status: RealizationValidationStatus::HostValidated,
        digital_controls: &DIGITAL,
        axes: &AXES,
        outputs: &OUTPUTS,
        output_kinds: EVDEV_OUTPUT_KINDS,
        restrictions: &RESTRICTIONS,
        input_topology: &INPUT_TOPOLOGY,
    }
    .build(),
};
static HID_SURFACE: DualSenseSurface = DualSenseSurface {
    common: gr_controller_contract::construction::ControllerSurfaceSpec {
        target: RealizationTarget::LINUX_UHID_USB,
        validation_status: RealizationValidationStatus::ResearchBacked,
        digital_controls: &DIGITAL,
        axes: &AXES,
        outputs: &OUTPUTS,
        output_kinds: NATIVE_OUTPUT_KINDS,
        restrictions: &HID_RESTRICTIONS,
        input_topology: &INPUT_TOPOLOGY_WITH_MOTION,
    }
    .build(),
};
static BLUETOOTH_SURFACE: DualSenseSurface = DualSenseSurface {
    common: gr_controller_contract::construction::ControllerSurfaceSpec {
        target: RealizationTarget::LINUX_UHID_BLUETOOTH,
        validation_status: RealizationValidationStatus::ResearchBacked,
        digital_controls: &DIGITAL,
        axes: &AXES,
        outputs: &OUTPUTS,
        output_kinds: NATIVE_OUTPUT_KINDS,
        restrictions: &BLUETOOTH_RESTRICTIONS,
        input_topology: &INPUT_TOPOLOGY_WITH_MOTION,
    }
    .build(),
};
static USB_RESTRICTIONS: [TargetRestriction; 2] = [
    TargetRestriction {
        feature: "controller audio routing",
        reason: "the pre-provisioned audio endpoints require a caller-provided backend-neutral audio bridge",
    },
    TargetRestriction {
        feature: "physical-device fidelity",
        reason: "the USB composite protocol is research-backed until external PC acceptance testing",
    },
];
static USBIP_RESTRICTIONS: [TargetRestriction; 2] = [
    TargetRestriction {
        feature: "controller-matching audio",
        reason: "functional UAC2 emulation is not the reference DualSense UAC1 topology; physical comparison remains pending",
    },
    common::USBIP_JOURNAL_RESTRICTION,
];
static RETAINED_DUMMY: [TargetRestriction; 4] = [
    USB_RESTRICTIONS[0],
    USB_RESTRICTIONS[1],
    crate::retained::DUMMY_RESTRICTION,
    common::DUMMY_JOURNAL_RESTRICTION,
];
static USB_SURFACE: DualSenseSurface = DualSenseSurface {
    common: gr_controller_contract::construction::ControllerSurfaceSpec {
        target: RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
        validation_status: RealizationValidationStatus::ResearchBacked,
        digital_controls: &DIGITAL,
        axes: &AXES,
        outputs: &OUTPUTS,
        output_kinds: NATIVE_OUTPUT_KINDS,
        restrictions: &RETAINED_DUMMY,
        input_topology: &INPUT_TOPOLOGY_WITH_MOTION,
    }
    .build(),
};
static USBIP_SURFACE: DualSenseSurface = DualSenseSurface {
    common: gr_controller_contract::construction::ControllerSurfaceSpec {
        target: RealizationTarget::LINUX_USBIP_USB_AUDIO,
        validation_status: RealizationValidationStatus::ResearchBacked,
        digital_controls: &DIGITAL,
        axes: &AXES,
        outputs: &OUTPUTS,
        output_kinds: NATIVE_OUTPUT_KINDS,
        restrictions: &USBIP_RESTRICTIONS,
        input_topology: &INPUT_TOPOLOGY_WITH_MOTION,
    }
    .build(),
};

const fn motion_targets() -> RealizationTargetSet {
    RealizationTargetSet::new(&[
        RealizationTarget::LINUX_UHID_USB,
        RealizationTarget::LINUX_UHID_BLUETOOTH,
        RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
        RealizationTarget::LINUX_USBIP_USB_AUDIO,
    ])
}

const fn supports_motion(target: RealizationTarget) -> bool {
    motion_targets().contains(target)
}

#[derive(Clone, Default)]
pub struct DualSenseDefinition {
    device_data: Option<DualSenseDeviceData>,
}
impl RealizationControllerDefinition for DualSenseDefinition {
    fn controller_id(&self) -> ControllerId {
        ControllerId::new("virtualgamepad.dualsense")
    }
    fn realization_manifest(&self) -> RealizationManifest {
        static ENTRIES: [RealizationManifestEntry; 5] = [
            RealizationManifestEntry {
                target: RealizationTarget::LINUX_UINPUT,
                provider_requirements: ProviderRequirements {
                    requires_reverse_output: true,
                },
                audio_sidecar: None,
            },
            RealizationManifestEntry {
                target: RealizationTarget::LINUX_UHID_USB,
                provider_requirements: ProviderRequirements {
                    requires_reverse_output: true,
                },
                audio_sidecar: None,
            },
            RealizationManifestEntry {
                target: RealizationTarget::LINUX_UHID_BLUETOOTH,
                provider_requirements: ProviderRequirements {
                    requires_reverse_output: true,
                },
                audio_sidecar: None,
            },
            RealizationManifestEntry {
                target: RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
                provider_requirements: ProviderRequirements {
                    requires_reverse_output: true,
                },
                audio_sidecar: None,
            },
            RealizationManifestEntry {
                target: RealizationTarget::LINUX_USBIP_USB_AUDIO,
                provider_requirements: ProviderRequirements {
                    requires_reverse_output: true,
                },
                audio_sidecar: None,
            },
        ];
        RealizationManifest::new(&ENTRIES)
    }
}
impl TargetAwareControllerDriver for DualSenseDefinition {
    type State = DualSenseSessionState;
    type Frame = ProviderFrame;
    fn neutral_state(&self) -> Self::State {
        DualSenseSessionState::default()
    }
    fn apply_digital(
        &self,
        state: &mut Self::State,
        update: DigitalControlUpdate,
    ) -> Result<(), ControlError> {
        state.inputs.set_digital(update);
        Ok(())
    }
    fn validate_state(
        &self,
        selection: RealizationSelection,
        state: &Self::State,
    ) -> Result<(), ControlError> {
        if !matches!(
            selection.target,
            RealizationTarget::LINUX_UINPUT
                | RealizationTarget::LINUX_UHID_USB
                | RealizationTarget::LINUX_UHID_BLUETOOTH
                | RealizationTarget::LINUX_DUMMY_HCD_USB_HID
                | RealizationTarget::LINUX_USBIP_USB_AUDIO
        ) {
            return Err(common::unavailable(selection.target));
        }
        common::validate_hat(state.inputs.dpad)?;
        let target = selection.target;
        if target != RealizationTarget::LINUX_UINPUT {
            common::validate_touch_ids(
                state
                    .inputs
                    .touches
                    .into_iter()
                    .flatten()
                    .map(DualSenseTouchContact::id),
            )?;
        }
        if state.inputs.motion != DualSenseInputs::default().motion
            || state
                .inputs
                .native_pressed(DualSenseControl::MicrophoneMute)
        {
            common::require_input_target(target, motion_targets())?;
        }
        Ok(())
    }
    fn encode(
        &self,
        selection: RealizationSelection,
        state: &Self::State,
    ) -> Result<Self::Frame, ControlError> {
        if selection.target == RealizationTarget::LINUX_UHID_USB {
            return Ok(dualsense_hid_input_report(state));
        }
        if selection.target == RealizationTarget::LINUX_UHID_BLUETOOTH {
            return Ok(ProviderFrame::HidInput {
                report_id: Some(bluetooth::ENHANCED_ID),
                bytes: bluetooth::enhanced_input(state).payload().to_vec(),
            });
        }
        if selection.target == RealizationTarget::LINUX_DUMMY_HCD_USB_HID {
            let ProviderFrame::HidInput {
                report_id: Some(report_id),
                mut bytes,
            } = dualsense_hid_input_report(state)
            else {
                unreachable!("DualSense USB input report is numbered")
            };
            bytes.insert(0, report_id);
            return Ok(ProviderFrame::DummyHcdInput(bytes));
        }
        let mut events = Vec::new();
        for (code, pressed) in [304, 305, 308, 307].into_iter().zip(state.inputs.face) {
            events.push(EvdevEvent {
                event_type: common::EV_KEY,
                code,
                value: i32::from(pressed),
            });
        }
        for (code, pressed) in [310, 311, 314, 315, 316, 704, 317, 318]
            .into_iter()
            .zip(state.inputs.buttons)
        {
            events.push(EvdevEvent {
                event_type: common::EV_KEY,
                code,
                value: i32::from(pressed),
            });
        }
        for (code, value) in [
            (312, state.inputs.triggers.0.raw()),
            (313, state.inputs.triggers.1.raw()),
        ] {
            events.push(EvdevEvent {
                event_type: common::EV_KEY,
                code,
                value: i32::from(value != 0),
            });
        }
        events.extend([
            EvdevEvent {
                event_type: common::EV_ABS,
                code: 0,
                value: i32::from(state.inputs.left.0.raw()),
            },
            EvdevEvent {
                event_type: common::EV_ABS,
                code: 1,
                value: i32::from(state.inputs.left.1.raw()),
            },
            EvdevEvent {
                event_type: common::EV_ABS,
                code: 2,
                value: i32::from(state.inputs.triggers.0.raw()),
            },
            EvdevEvent {
                event_type: common::EV_ABS,
                code: 3,
                value: i32::from(state.inputs.right.0.raw()),
            },
            EvdevEvent {
                event_type: common::EV_ABS,
                code: 4,
                value: i32::from(state.inputs.right.1.raw()),
            },
            EvdevEvent {
                event_type: common::EV_ABS,
                code: 5,
                value: i32::from(state.inputs.triggers.1.raw()),
            },
            EvdevEvent {
                event_type: common::EV_ABS,
                code: 16,
                value: i32::from(state.inputs.dpad[3]) - i32::from(state.inputs.dpad[2]),
            },
            EvdevEvent {
                event_type: common::EV_ABS,
                code: 17,
                value: i32::from(state.inputs.dpad[1]) - i32::from(state.inputs.dpad[0]),
            },
        ]);
        encode_touches(&mut events, state.inputs.touches);
        events.push(EvdevEvent {
            event_type: common::EV_SYN,
            code: common::SYN_REPORT,
            value: 0,
        });
        Ok(ProviderFrame::Evdev(events))
    }
}

/// USB-format `DualSense` input report (report ID `0x01`). The byte layout is
/// taken from the Linux HID `PlayStation` driver's USB report structure.
fn dualsense_hid_input_report(state: &DualSenseSessionState) -> ProviderFrame {
    let mut bytes = vec![0_u8; 63];
    bytes[0..6].copy_from_slice(&[
        state.inputs.left.0.raw(),
        state.inputs.left.1.raw(),
        state.inputs.right.0.raw(),
        state.inputs.right.1.raw(),
        state.inputs.triggers.0.raw(),
        state.inputs.triggers.1.raw(),
    ]);
    bytes[6] = state.status.input_sequence;
    bytes[7] = dualsense_hat(state.inputs.dpad)
        | (u8::from(state.inputs.face[2]) << 4)
        | (u8::from(state.inputs.face[0]) << 5)
        | (u8::from(state.inputs.face[1]) << 6)
        | (u8::from(state.inputs.face[3]) << 7);
    bytes[8] = u8::from(state.inputs.buttons[0])
        | (u8::from(state.inputs.buttons[1]) << 1)
        | (u8::from(state.inputs.triggers.0.raw() != 0) << 2)
        | (u8::from(state.inputs.triggers.1.raw() != 0) << 3)
        | (u8::from(state.inputs.buttons[2]) << 4)
        | (u8::from(state.inputs.buttons[3]) << 5)
        | (u8::from(state.inputs.buttons[6]) << 6)
        | (u8::from(state.inputs.buttons[7]) << 7);
    bytes[9] = u8::from(state.inputs.buttons[4])
        | (u8::from(state.inputs.buttons[5]) << 1)
        | (u8::from(state.inputs.buttons[8]) << 2);
    // OpenPuck's DualSense USB personality follows the Linux hid-playstation
    // wire frame: the physical sensor axes are emitted as X, Z, -Y.  Keeping
    // this conversion at the encoder boundary makes MotionSample an explicit
    // application coordinate system and prevents a GUI orientation default
    // from leaking into the HID protocol.
    for (offset, value) in [
        state.inputs.motion.gyroscope[0],
        state.inputs.motion.gyroscope[2],
        state.inputs.motion.gyroscope[1].wrapping_neg(),
    ]
    .into_iter()
    .enumerate()
    {
        bytes[15 + offset * 2..17 + offset * 2].copy_from_slice(&value.to_le_bytes());
    }
    for (offset, value) in state.inputs.motion.accelerometer.into_iter().enumerate() {
        bytes[21 + offset * 2..23 + offset * 2].copy_from_slice(&value.to_le_bytes());
    }
    bytes[27..31].copy_from_slice(&state.status.sensor_timestamp.to_le_bytes());
    encode_hid_touches(&mut bytes[32..40], state.inputs.touches);
    // hid-playstation consumes status[0] at report byte 52. Keeping battery
    // exposure disabled represents an externally powered, fully charged
    // controller; enabling it reports the caller-supplied 10% wire bucket.
    bytes[52] = dualsense_battery_status(state.status.battery);
    ProviderFrame::HidInput {
        report_id: Some(0x01),
        bytes,
    }
}

fn dualsense_battery_status(battery: BatteryState) -> u8 {
    if !battery.is_exposed() {
        return 0x20; // Fully charged / externally powered.
    }
    // The wire format has ten-percent buckets. Round up so a non-zero caller
    // value never gets presented to the host as an empty battery.
    let level = battery.level().percent();
    level.saturating_add(9).div_euclid(10).min(10)
}

fn dualsense_hat(dpad: [bool; 4]) -> u8 {
    match (dpad[0], dpad[1], dpad[2], dpad[3]) {
        (true, false, false, false) => 0,
        (true, false, false, true) => 1,
        (false, false, false, true) => 2,
        (false, true, false, true) => 3,
        (false, true, false, false) => 4,
        (false, true, true, false) => 5,
        (false, false, true, false) => 6,
        (true, false, true, false) => 7,
        _ => 8,
    }
}

fn encode_hid_touches(bytes: &mut [u8], touches: [Option<DualSenseTouchContact>; 2]) {
    for (slot, contact) in touches.into_iter().enumerate() {
        let offset = slot * 4;
        match contact {
            Some(contact) => {
                let [x_lo, x_hi] = contact.x().to_le_bytes();
                let [y_lo, y_hi] = contact.y().to_le_bytes();
                bytes[offset] = contact.id() & 0x7f;
                bytes[offset + 1] = x_lo;
                bytes[offset + 2] = (x_hi & 0x0f) | ((y_lo & 0x0f) << 4);
                bytes[offset + 3] = (y_hi << 4) | (y_lo >> 4);
            }
            None => bytes[offset] = 0x80,
        }
    }
}

fn encode_touches(events: &mut Vec<EvdevEvent>, touches: [Option<DualSenseTouchContact>; 2]) {
    let active = touches.iter().any(Option::is_some);
    events.extend([
        EvdevEvent {
            event_type: common::EV_KEY,
            code: 330,
            value: i32::from(active),
        },
        EvdevEvent {
            event_type: common::EV_KEY,
            code: 325,
            value: i32::from(active),
        },
    ]);
    for (slot, contact) in [(0_i32, touches[0]), (1_i32, touches[1])] {
        events.push(EvdevEvent {
            event_type: common::EV_ABS,
            code: 47,
            value: slot,
        });
        match contact {
            Some(contact) => events.extend([
                EvdevEvent {
                    event_type: common::EV_ABS,
                    code: 57,
                    value: i32::from(contact.id()),
                },
                EvdevEvent {
                    event_type: common::EV_ABS,
                    code: 53,
                    value: i32::from(contact.x()),
                },
                EvdevEvent {
                    event_type: common::EV_ABS,
                    code: 54,
                    value: i32::from(contact.y()),
                },
            ]),
            None => events.push(EvdevEvent {
                event_type: common::EV_ABS,
                code: 57,
                value: -1,
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DualSenseOutputEvent {
    Other,
    HidLifecycle(gr_hid::Lifecycle),
    ForceFeedback(gr_realization_api::ForceFeedbackEvent),
    ProviderEvent(Vec<EvdevEvent>),
    HidOutput(DualSenseHidOutput),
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
}

/// Source-supported microphone LED mode (`ds-cgap-mute-led-pulse-source-mapping`).
/// Unknown values remain lossless and are not interpreted as on/off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DualSenseMuteLed {
    Off,
    On,
    Pulse,
    Unknown(u8),
}

/// Reverse HID output preserved in its native report form.
///
/// `UsbOutput` exposes the fields whose positions are documented by the Linux
/// HID `PlayStation` driver while retaining the complete raw payload for
/// adaptive-trigger and advanced-haptic effects that SDL does not model with a
/// portable semantic API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DualSenseAudioPath {
    HeadphonesStereo,
    HeadphonesDualMono,
    HeadphonesLeftSpeakerRight,
    SpeakerRightOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DualSenseHidOutput {
    UsbOutput {
        raw: Vec<u8>,
        valid_flag0: u8,
        valid_flag1: u8,
        valid_flag2: u8,
        /// Present only when the host enables compatible vibration.
        right_motor: Option<u8>,
        /// Present only when the host enables compatible vibration.
        left_motor: Option<u8>,
        right_trigger_effect: [u8; 11],
        left_trigger_effect: [u8; 11],
        /// Present only when the host set the mic-mute LED valid bit.
        mute_button_led: Option<DualSenseMuteLed>,
        /// Native microphone mute request, present only when power-save control
        /// is valid. Independent of the LED; observation does not alter PCM.
        microphone_muted: Option<bool>,
        /// USB HID audio route requested by the host. Observation does not
        /// modify PCM or establish that the physical destination responded.
        audio_path: Option<DualSenseAudioPath>,
        /// Controller-native speaker volume, validity-gated and not applied to PCM.
        speaker_volume: Option<u8>,
        /// Controller-native microphone volume, validity-gated and not applied to PCM.
        microphone_volume: Option<u8>,
        /// Controller-native speaker preamp field, validity-gated and not applied to PCM.
        speaker_preamp: Option<u8>,
        /// Raw brightness byte, without interpreting disputed encoding.
        /// See `ds-cgap-led-brightness-encoding-disagreement`.
        led_brightness: u8,
        /// Raw lightbar setup byte, only when `valid_flag2` bit 1 is set.
        lightbar_setup: Option<u8>,
        /// Release/reset LEDs command; present only when `valid_flag1` bit 3 is set.
        release_leds: Option<bool>,
        /// Five indicator bits (0..4), only when `valid_flag1` bit 4 is set.
        player_leds: Option<u8>,
        /// Instant (true) versus fade (false), bit 5 of the player LED byte.
        /// Source-only mapping: `ds-cgap-player-led-instant-source-mapping`.
        player_led_instant: Option<bool>,
        /// Present only when the host set the lightbar valid bit.
        lightbar_rgb: Option<[u8; 3]>,
    },
    Unknown {
        report_id: Option<u8>,
        raw: Vec<u8>,
    },
}

/// Source-derived 3-bit force levels per active trigger zone (1..=8).
///
/// The zone boundaries are inclusive indices in 0..=9, not physical travel.
/// Claim: ds-l0-device-adaptive-trigger-mode-parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualSenseTriggerZoneForces {
    pub active_zones: u16,
    pub start_zone: u8,
    pub end_zone: u8,
    pub strengths: [Option<u8>; 10],
}

/// Source-supported interpretation of one 11-byte `DualSense` effect block.
///
/// These are compatibility encoder parameters, not measured force/actuation.
/// Unsupported mode bytes or noncanonical parameter layouts preserve all bytes.
/// Claims: ds-l0-device-adaptive-trigger-mode-block,
/// ds-l0-device-adaptive-trigger-mode-parameters,
/// ds-l0-sdl-trigger-demo-modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DualSenseTriggerEffect {
    Off,
    Feedback {
        zones: DualSenseTriggerZoneForces,
    },
    Weapon {
        start_zone: u8,
        end_zone: u8,
        strength: u8,
    },
    Vibration {
        zones: DualSenseTriggerZoneForces,
        frequency_code: u8,
    },
    Unknown {
        mode: u8,
        raw: [u8; 11],
    },
}

/// One trigger's effect bytes and whether this report actually updates it.
/// `effect` is absent if the host did not set that side's validity bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualSenseTriggerEffectUpdate {
    pub valid: bool,
    pub raw: [u8; 11],
    pub effect: Option<DualSenseTriggerEffect>,
}

/// Decode the source-pinned 0x05 / 0x21 / 0x25 / 0x26 effect layouts.
///
/// Force levels are 1..=8, zone indices 0..=9. Vibration frequency is
/// an *unscaled native code*, not verified hertz. SDL demo modes 0x01/0x06
/// intentionally remain Unknown (ds-l0-sdl-trigger-demo-modes).
#[must_use]
pub fn decode_dualsense_trigger_effect(raw: [u8; 11]) -> DualSenseTriggerEffect {
    let unknown = || DualSenseTriggerEffect::Unknown { mode: raw[0], raw };
    match raw[0] {
        0x05 if raw[1..].iter().all(|byte| *byte == 0) => DualSenseTriggerEffect::Off,
        0x25 => {
            let zone_mask = u16::from_le_bytes([raw[1], raw[2]]);
            if zone_mask & !0x03ff != 0
                || zone_mask.count_ones() != 2
                || raw[3] > 7
                || raw[4..].iter().any(|byte| *byte != 0)
            {
                return unknown();
            }
            DualSenseTriggerEffect::Weapon {
                start_zone: u8::try_from(zone_mask.trailing_zeros()).unwrap_or_default(),
                end_zone: u8::try_from(zone_mask.ilog2()).unwrap_or_default(),
                strength: raw[3] + 1,
            }
        }
        0x21 | 0x26 => {
            let zone_mask = u16::from_le_bytes([raw[1], raw[2]]);
            let strength_bits = u32::from_le_bytes([raw[3], raw[4], raw[5], raw[6]]);
            if zone_mask == 0
                || zone_mask & !0x03ff != 0
                || strength_bits >> 30 != 0
                || raw[7] != 0
                || raw[8] != 0
                || raw[10] != 0
                || (raw[0] == 0x21 && raw[9] != 0)
            {
                return unknown();
            }
            let mut strengths = [None; 10];
            for (zone, strength) in strengths.iter_mut().enumerate() {
                let encoded = ((strength_bits >> (zone * 3)) & 7) as u8;
                if zone_mask & (1 << zone) != 0 {
                    *strength = Some(encoded + 1);
                } else if encoded != 0 {
                    return unknown();
                }
            }
            let zones = DualSenseTriggerZoneForces {
                active_zones: zone_mask,
                start_zone: u8::try_from(zone_mask.trailing_zeros()).unwrap_or_default(),
                end_zone: u8::try_from(zone_mask.ilog2()).unwrap_or_default(),
                strengths,
            };
            if raw[0] == 0x21 {
                DualSenseTriggerEffect::Feedback { zones }
            } else {
                DualSenseTriggerEffect::Vibration {
                    zones,
                    frequency_code: raw[9],
                }
            }
        }
        _ => unknown(),
    }
}

impl DualSenseHidOutput {
    /// Return (right, left) trigger updates from a USB report; None for
    /// unrecognized reports. Raw bytes are retained even when validity is
    /// unset. Validity bits are 0x04 (right) and 0x08 (left) of flag0.
    /// Claims: ds-l0-sdl-trigger-demo-modes, ds-l0-device-adaptive-trigger-mode-block.
    #[must_use]
    pub fn trigger_effects(
        &self,
    ) -> Option<(DualSenseTriggerEffectUpdate, DualSenseTriggerEffectUpdate)> {
        let Self::UsbOutput {
            valid_flag0,
            right_trigger_effect,
            left_trigger_effect,
            ..
        } = self
        else {
            return None;
        };
        Some(decode_trigger_updates(
            *valid_flag0,
            *right_trigger_effect,
            *left_trigger_effect,
        ))
    }
}

fn decode_trigger_updates(
    valid_flag0: u8,
    right: [u8; 11],
    left: [u8; 11],
) -> (DualSenseTriggerEffectUpdate, DualSenseTriggerEffectUpdate) {
    let update = |raw: [u8; 11], valid: bool| DualSenseTriggerEffectUpdate {
        valid,
        raw,
        effect: valid.then(|| decode_dualsense_trigger_effect(raw)),
    };
    (
        update(right, valid_flag0 & 0x04 != 0),
        update(left, valid_flag0 & 0x08 != 0),
    )
}

#[cfg(test)]
mod dualsense_trigger_effect_tests {
    use super::*;

    // Source claims: ds-l0-device-adaptive-trigger-mode-block,
    // ds-l0-device-adaptive-trigger-mode-parameters.
    #[test]
    fn off_reset_and_unpinned_sdl_demo_modes_keep_raw() {
        let reset = [0x05, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            decode_dualsense_trigger_effect(reset),
            DualSenseTriggerEffect::Off
        );
        let mut nonzero_reset = reset;
        nonzero_reset[10] = 1;
        assert_eq!(
            decode_dualsense_trigger_effect(nonzero_reset),
            DualSenseTriggerEffect::Unknown {
                mode: 0x05,
                raw: nonzero_reset
            }
        );
        // ds-l0-sdl-trigger-demo-modes: SDL sends 0x01 and 0x06, but
        // the demonstration does not pin general parameter semantics.
        for (mode, p1, p2, p3) in [(0x01, 0, 110, 0), (0x06, 15, 63, 128)] {
            let mut raw = [0; 11];
            raw[0..4].copy_from_slice(&[mode, p1, p2, p3]);
            assert_eq!(
                decode_dualsense_trigger_effect(raw),
                DualSenseTriggerEffect::Unknown { mode, raw }
            );
        }
        let mut unknown = [0; 11];
        unknown[0] = 0xfe;
        unknown[10] = 0xa5;
        assert_eq!(
            decode_dualsense_trigger_effect(unknown),
            DualSenseTriggerEffect::Unknown {
                mode: 0xfe,
                raw: unknown
            }
        );
    }

    // ds-l0-device-adaptive-trigger-mode-parameters: 10 zone bits,
    // two Weapon boundary positions and one-based force levels.
    #[test]
    fn weapon_minimum_maximum_and_invalid_masks() {
        let mut lowest = [0; 11];
        lowest[0..3].copy_from_slice(&[0x25, 0x03, 0]);
        assert_eq!(
            decode_dualsense_trigger_effect(lowest),
            DualSenseTriggerEffect::Weapon {
                start_zone: 0,
                end_zone: 1,
                strength: 1
            }
        );
        let mut highest = [0; 11];
        highest[0..4].copy_from_slice(&[0x25, 0, 0x03, 7]);
        assert_eq!(
            decode_dualsense_trigger_effect(highest),
            DualSenseTriggerEffect::Weapon {
                start_zone: 8,
                end_zone: 9,
                strength: 8
            }
        );
        for (slot, value) in [(1, 0_u8), (2, 0x80), (3, 8), (10, 1)] {
            let mut malformed = lowest;
            malformed[slot] = value;
            assert!(matches!(
                decode_dualsense_trigger_effect(malformed),
                DualSenseTriggerEffect::Unknown { raw, .. } if raw == malformed
            ));
        }
    }

    // ds-l0-device-adaptive-trigger-mode-parameters:
    // LE16 active-zone mask; LE32 three bits per zone (1..=8 exposed).
    #[test]
    fn feedback_minimum_maximum_and_unpinned_parameters() {
        let mut min = [0; 11];
        min[0..3].copy_from_slice(&[0x21, 1, 0]);
        let mut min_levels = [None; 10];
        min_levels[0] = Some(1);
        assert_eq!(
            decode_dualsense_trigger_effect(min),
            DualSenseTriggerEffect::Feedback {
                zones: DualSenseTriggerZoneForces {
                    active_zones: 1,
                    start_zone: 0,
                    end_zone: 0,
                    strengths: min_levels
                }
            }
        );
        let mut max = [0; 11];
        max[0..7].copy_from_slice(&[0x21, 0xff, 0x03, 0xff, 0xff, 0xff, 0x3f]);
        assert_eq!(
            decode_dualsense_trigger_effect(max),
            DualSenseTriggerEffect::Feedback {
                zones: DualSenseTriggerZoneForces {
                    active_zones: 0x03ff,
                    start_zone: 0,
                    end_zone: 9,
                    strengths: [Some(8); 10]
                }
            }
        );
        for (slot, value) in [(1, 0), (2, 0x80), (6, 0x80), (7, 1), (9, 1)] {
            let mut malformed = min;
            malformed[slot] = value;
            assert!(matches!(
                decode_dualsense_trigger_effect(malformed),
                DualSenseTriggerEffect::Unknown { raw, .. } if raw == malformed
            ));
        }
        let mut inactive_force = min;
        inactive_force[3] = 0x08; // Only zone 0 is marked active.
        assert!(matches!(
            decode_dualsense_trigger_effect(inactive_force),
            DualSenseTriggerEffect::Unknown { .. }
        ));
    }

    // ds-l0-device-adaptive-trigger-mode-parameters:
    // Frequency is a native code, not a verified Hz conversion.
    #[test]
    fn vibration_minimum_maximum_and_frequency_code() {
        let mut min = [0; 11];
        min[0..3].copy_from_slice(&[0x26, 1, 0]);
        let mut levels = [None; 10];
        levels[0] = Some(1);
        assert_eq!(
            decode_dualsense_trigger_effect(min),
            DualSenseTriggerEffect::Vibration {
                zones: DualSenseTriggerZoneForces {
                    active_zones: 1,
                    start_zone: 0,
                    end_zone: 0,
                    strengths: levels
                },
                frequency_code: 0
            }
        );
        let mut max = [0; 11];
        max[0..7].copy_from_slice(&[0x26, 0xff, 0x03, 0xff, 0xff, 0xff, 0x3f]);
        max[9] = u8::MAX;
        assert_eq!(
            decode_dualsense_trigger_effect(max),
            DualSenseTriggerEffect::Vibration {
                zones: DualSenseTriggerZoneForces {
                    active_zones: 0x03ff,
                    start_zone: 0,
                    end_zone: 9,
                    strengths: [Some(8); 10]
                },
                frequency_code: u8::MAX
            }
        );
    }

    // ds-l0-sdl-trigger-demo-modes pins right=0x04 and left=0x08.
    // A report without valid bits is not a command to turn effects off.
    #[test]
    fn usb_side_validity_and_native_byte_agreement() {
        let mut right_raw = [0; 11];
        right_raw[0..4].copy_from_slice(&[0x25, 0x03, 0, 7]);
        let mut left_raw = [0; 11];
        left_raw[0..3].copy_from_slice(&[0x21, 1, 0]);
        for length in [47, 62] {
            for flags in [0, 0x04, 0x08, 0x0c] {
                let mut raw = vec![0; length];
                raw[0] = flags;
                raw[10..21].copy_from_slice(&right_raw);
                raw[21..32].copy_from_slice(&left_raw);
                let output = decode_dualsense_hid_output(Some(0x02), raw.clone());
                let (right, left) = output.trigger_effects().expect("valid USB frame");
                assert_eq!(right.raw, right_raw);
                assert_eq!(left.raw, left_raw);
                assert_eq!(right.valid, flags & 0x04 != 0);
                assert_eq!(left.valid, flags & 0x08 != 0);
                assert_eq!(
                    right.effect,
                    (flags & 0x04 != 0).then(|| decode_dualsense_trigger_effect(right_raw))
                );
                assert_eq!(
                    left.effect,
                    (flags & 0x08 != 0).then(|| decode_dualsense_trigger_effect(left_raw))
                );
                let DualSenseHidOutput::UsbOutput { raw: retained, .. } = output else {
                    panic!("expected USB report");
                };
                assert_eq!(retained, raw);
            }
        }
        assert!(
            decode_dualsense_hid_output(Some(0x31), vec![0; 77])
                .trigger_effects()
                .is_none(),
            "Bluetooth output is not parsed by this USB-only path"
        );
    }
}

pub(crate) fn decode_dualsense_hid_output(
    report_id: Option<u8>,
    raw: Vec<u8>,
) -> DualSenseHidOutput {
    if report_id == Some(0x02) && raw.len() >= 47 {
        let mut right_trigger_effect = [0_u8; 11];
        right_trigger_effect.copy_from_slice(&raw[10..21]);
        let mut left_trigger_effect = [0_u8; 11];
        left_trigger_effect.copy_from_slice(&raw[21..32]);
        let valid_flag2 = raw[38];
        let vibration_enabled = raw[0] & 0x01 != 0 || valid_flag2 & 0x04 != 0;
        return DualSenseHidOutput::UsbOutput {
            valid_flag0: raw[0],
            valid_flag1: raw[1],
            valid_flag2,
            right_motor: vibration_enabled.then_some(raw[2]),
            left_motor: vibration_enabled.then_some(raw[3]),
            right_trigger_effect,
            left_trigger_effect,
            mute_button_led: (raw[1] & 0x01 != 0).then(|| match raw[8] {
                0 => DualSenseMuteLed::Off,
                1 => DualSenseMuteLed::On,
                2 => DualSenseMuteLed::Pulse,
                value => DualSenseMuteLed::Unknown(value),
            }),
            // Linux hid-playstation: power-save validity bit 1, mic-mute bit 4.
            microphone_muted: (raw[1] & 0x02 != 0).then_some(raw[9] & 0x10 != 0),
            audio_path: (raw[0] & 0x80 != 0).then(|| match (raw[7] >> 4) & 0x03 {
                0 => DualSenseAudioPath::HeadphonesStereo,
                1 => DualSenseAudioPath::HeadphonesDualMono,
                2 => DualSenseAudioPath::HeadphonesLeftSpeakerRight,
                _ => DualSenseAudioPath::SpeakerRightOnly,
            }),
            speaker_volume: (raw[0] & 0x20 != 0).then_some(raw[5]),
            microphone_volume: (raw[0] & 0x40 != 0).then_some(raw[6]),
            speaker_preamp: (raw[1] & 0x80 != 0).then_some(raw[37] & 0x07),
            led_brightness: raw[42],
            lightbar_setup: (raw[38] & 0x02 != 0).then_some(raw[41]),
            release_leds: (raw[1] & 0x08 != 0).then_some(true),
            player_leds: (raw[1] & 0x10 != 0).then_some(raw[43] & 0x1f),
            player_led_instant: (raw[1] & 0x10 != 0).then_some(raw[43] & 0x20 != 0),
            lightbar_rgb: (raw[1] & 0x04 != 0).then_some([raw[44], raw[45], raw[46]]),
            raw,
        };
    }
    DualSenseHidOutput::Unknown { report_id, raw }
}
/// Validated common effects from a USB or Bluetooth `DualSense` output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DualSenseHostCommand {
    pub valid_flag0: u8,
    pub valid_flag1: u8,
    pub valid_flag2: u8,
    pub right_motor: Option<u8>,
    pub left_motor: Option<u8>,
    pub right_trigger_effect: [u8; 11],
    pub left_trigger_effect: [u8; 11],
    pub mute_button_led: Option<DualSenseMuteLed>,
    pub microphone_muted: Option<bool>,
    pub audio_path: Option<DualSenseAudioPath>,
    pub speaker_volume: Option<u8>,
    pub microphone_volume: Option<u8>,
    pub speaker_preamp: Option<u8>,
    pub led_brightness: u8,
    pub lightbar_setup: Option<u8>,
    pub release_leds: Option<bool>,
    pub player_leds: Option<u8>,
    pub player_led_instant: Option<bool>,
    pub lightbar_rgb: Option<[u8; 3]>,
}
impl DualSenseHostCommand {
    /// Decode the (right, left) trigger updates of this accepted command.
    /// An unset validity bit preserves the raw block but means no update, not Off.
    #[must_use]
    pub fn trigger_effects(&self) -> (DualSenseTriggerEffectUpdate, DualSenseTriggerEffectUpdate) {
        decode_trigger_updates(
            self.valid_flag0,
            self.right_trigger_effect,
            self.left_trigger_effect,
        )
    }

    fn decode(report: &gr_hid::Report) -> Self {
        let DualSenseHidOutput::UsbOutput {
            valid_flag0,
            valid_flag1,
            valid_flag2,
            right_motor,
            left_motor,
            right_trigger_effect,
            left_trigger_effect,
            mute_button_led,
            microphone_muted,
            audio_path,
            speaker_volume,
            microphone_volume,
            speaker_preamp,
            led_brightness,
            lightbar_setup,
            release_leds,
            player_leds,
            player_led_instant,
            lightbar_rgb,
            ..
        } = decode_dualsense_hid_output(report.id(), report.payload().to_vec())
        else {
            unreachable!("accepted DualSense common output")
        };
        Self {
            valid_flag0,
            valid_flag1,
            valid_flag2,
            right_motor,
            left_motor,
            right_trigger_effect,
            left_trigger_effect,
            mute_button_led,
            microphone_muted,
            audio_path,
            speaker_volume,
            microphone_volume,
            speaker_preamp,
            led_brightness,
            lightbar_setup,
            release_leds,
            player_leds,
            player_led_instant,
            lightbar_rgb,
        }
    }
}

pub struct DualSenseController(
    common::ControllerSession<DualSenseDefinition>,
    DualSenseDeviceData,
);
impl DualSenseController {
    /// The validated device data used for this instance, including after close.
    #[must_use]
    pub const fn device_data(&self) -> &DualSenseDeviceData {
        &self.1
    }
    /// Pairing identity of a local USB/UHID session, if available.
    #[must_use]
    pub fn identity(&self) -> Option<DualSenseIdentity> {
        self.0.hid_identity().map(DualSenseIdentity)
    }

    /// Latest accepted host values and revision, retained after close.
    /// USB worker snapshots refresh during service and orderly close.
    pub fn host_outputs(&self) -> Result<crate::retained::DualSenseOutputState, ControlError> {
        self.0.retained_outputs()
    }

    crate::host_output::journal_reads!(0, DualSenseHostCommand);

    /// Whether the HID readiness descriptor should also be watched for writability.
    #[must_use]
    pub fn wants_write(&self) -> bool {
        self.0.wants_write()
    }

    /// Service on this readiness source and at `next_service_in`, including idle state.
    #[must_use]
    pub fn readiness(&self) -> Option<gr_hid::Readiness> {
        self.0.readiness()
    }
    #[must_use]
    pub fn next_service_in(&self) -> Option<std::time::Duration> {
        self.0.next_service_in()
    }
    /// Count of bounded optional output notifications evicted by slow consumption.
    #[must_use]
    pub fn dropped_output_events(&self) -> u64 {
        self.0.dropped_observations()
    }

    #[must_use]
    pub const fn inputs(&self) -> &DualSenseInputs {
        &self.0.state().inputs
    }
    /// Accepted battery metadata and controller-owned motion clocks.
    #[must_use]
    pub const fn status(&self) -> DualSenseStatus {
        self.0.state().status
    }
    #[must_use]
    pub fn surface(&self) -> &'static DualSenseSurface {
        match self.0.selection().target {
            RealizationTarget::LINUX_UHID_USB => &HID_SURFACE,
            RealizationTarget::LINUX_UHID_BLUETOOTH => &BLUETOOTH_SURFACE,
            RealizationTarget::LINUX_DUMMY_HCD_USB_HID => &USB_SURFACE,
            RealizationTarget::LINUX_USBIP_USB_AUDIO => &USBIP_SURFACE,
            _ => &SURFACE,
        }
    }
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.0.is_dirty()
    }
    /// Requested component labels and the cached creation-time host observation.
    #[must_use]
    pub fn association(&self) -> &crate::ControllerAssociation {
        self.0.association()
    }

    pub fn provider_diagnostics(&mut self) -> gr_realization_api::ProviderDiagnostics {
        self.0.diagnostics()
    }
    /// Edit an isolated native input candidate as one transaction.
    /// Only the final candidate is validated. Rejection preserves accepted input,
    /// clocks, dirty work and queued reports. An unchanged edit adds no dirty work.
    /// Keep external side effects outside the closure. Call `commit()` to deliver.
    ///
    /// # Errors
    /// Returns the closure's error, a validation error, or `ControlError::Closed`.
    pub fn edit_inputs(
        &mut self,
        edit: impl FnOnce(&mut DualSenseInputs) -> Result<(), ControlError>,
    ) -> Result<(), ControlError> {
        self.0.edit_inputs(|state| edit(&mut state.inputs))
    }
    /// Replace the complete native input state as one validated edit.
    /// Call `commit()` to deliver it. Protocol counters are session-owned.
    ///
    /// # Errors
    /// Returns a control error if the session is closed or the snapshot cannot
    /// be represented by the selected realization.
    pub fn set_inputs(&mut self, state: DualSenseInputs) -> Result<(), ControlError> {
        self.edit_inputs(|current| {
            *current = state;
            Ok(())
        })
    }
    pub fn set_digital(&mut self, update: DigitalControlUpdate) -> Result<(), ControlError> {
        self.0.apply_digital(update)
    }
    pub fn set_native(
        &mut self,
        control: DualSenseControl,
        pressed: bool,
    ) -> Result<(), ControlError> {
        self.edit_inputs(|state| {
            state.set_native(control, pressed);
            Ok(())
        })
    }
    pub fn set_left_stick(
        &mut self,
        x: DualSenseAxis,
        y: DualSenseAxis,
    ) -> Result<(), ControlError> {
        self.edit_inputs(|state| {
            state.left = (x, y);
            Ok(())
        })
    }
    pub fn set_right_stick(
        &mut self,
        x: DualSenseAxis,
        y: DualSenseAxis,
    ) -> Result<(), ControlError> {
        self.edit_inputs(|state| {
            state.right = (x, y);
            Ok(())
        })
    }
    pub fn set_triggers(
        &mut self,
        left: DualSenseTrigger,
        right: DualSenseTrigger,
    ) -> Result<(), ControlError> {
        self.edit_inputs(|state| {
            state.set_triggers(left, right);
            Ok(())
        })
    }
    pub fn set_touch(
        &mut self,
        slot: TouchSlot,
        contact: Option<DualSenseTouchContact>,
    ) -> Result<(), ControlError> {
        self.edit_inputs(|state| {
            state.set_touch(slot, contact);
            Ok(())
        })
    }
    pub fn set_motion(&mut self, motion: MotionSample) -> Result<(), ControlError> {
        let target = self.0.selection().target;
        self.edit_inputs(|state| {
            common::require_input_target(target, motion_targets())?;
            state.set_motion(motion);
            Ok(())
        })
    }
    /// Enable or hide the emulated battery without recreating the controller.
    pub fn set_battery_exposed(&mut self, exposed: bool) -> Result<(), ControlError> {
        self.0.update_state(|state| {
            state.status.battery.set_exposed(exposed);
            Ok(())
        })
    }
    /// Update the emulated battery percentage without recreating the controller.
    pub fn set_battery_level(&mut self, level: BatteryLevel) -> Result<(), ControlError> {
        self.0.update_state(|state| {
            state.status.battery.set_level(level);
            Ok(())
        })
    }
    pub fn feature_available(&self, feature: DualSenseFeature) -> Result<(), ControlError> {
        match feature {
            DualSenseFeature::Touch => Ok(()),
            DualSenseFeature::Motion if supports_motion(self.0.selection().target) => Ok(()),
            DualSenseFeature::Lightbar
            | DualSenseFeature::PlayerIndicators
            | DualSenseFeature::MicrophoneLed
            | DualSenseFeature::AdaptiveTriggers
            | DualSenseFeature::Audio => Err(common::unavailable(self.0.selection().target)),
            DualSenseFeature::Motion => Err(ControlError::UnavailableInRealization {
                selected_target: self.0.selection().target,
                available_in: motion_targets(),
            }),
        }
    }
    /// Release inputs as one accepted edit; call `commit()` to deliver it.
    /// Preserves identity, battery metadata and host outputs. Changed inputs advance clocks.
    pub fn neutralize(&mut self) -> Result<(), ControlError> {
        self.0.neutralize()
    }
    /// Advance the motion sample clock and commit the current input levels.
    /// Retry a failed delivery with `commit()` to retain this sample's clock.
    ///
    /// # Errors
    /// Returns a commit error for an unavailable motion target, closed session,
    /// or delivery failure.
    pub fn refresh_motion(&mut self) -> Result<(), CommitError> {
        let target = self.0.selection().target;
        self.0
            .update_state(|state| {
                common::require_input_target(target, motion_targets())?;
                advance_sensor_timestamp(state);
                Ok(())
            })
            .map_err(|error| CommitError::Backend {
                reason: error.to_string(),
            })?;
        self.0.commit()
    }
    pub fn commit(&mut self) -> Result<(), CommitError> {
        self.0.commit()
    }
    pub fn close(&mut self) {
        self.0.close();
    }
    /// Compatibility alias for [`Self::service`]; this performs required protocol work.
    pub fn poll_output(
        &mut self,
        callback: &mut dyn FnMut(DualSenseOutputEvent),
    ) -> Result<(), ProviderError> {
        self.service(callback)
    }

    /// Service protocol I/O, including while input state is unchanged.
    ///
    /// Call on [`Self::readiness`] and at [`Self::next_service_in`], watching
    /// writability when [`Self::wants_write`] is true. Recompute interest after
    /// each call. `commit` does not replace idle servicing.
    /// Required curated HID/evdev replies are processed before optional output
    /// callbacks. Callbacks must return promptly to permit the next service cycle.
    /// See the crate-level scheduling contract. No thread or executor is started.
    pub fn service(
        &mut self,
        callback: &mut dyn FnMut(DualSenseOutputEvent),
    ) -> Result<(), ProviderError> {
        self.0.with_sink(|sink| {
            sink.drain(&mut |event| {
                let output = match event {
                    RawReverseEvent::HidLifecycle(event) => {
                        DualSenseOutputEvent::HidLifecycle(event)
                    }
                    RawReverseEvent::ForceFeedbackUpload { .. }
                    | RawReverseEvent::ForceFeedbackErase { .. } => DualSenseOutputEvent::Other,
                    RawReverseEvent::ForceFeedback(event) => {
                        DualSenseOutputEvent::ForceFeedback(event)
                    }
                    RawReverseEvent::Evdev(events) => DualSenseOutputEvent::ProviderEvent(events),
                    RawReverseEvent::HidOutput { report_id, bytes } => {
                        DualSenseOutputEvent::HidOutput(decode_dualsense_hid_output(
                            report_id, bytes,
                        ))
                    }
                    RawReverseEvent::HidGetReportRequest {
                        request_id,
                        report_id,
                        report_type,
                    } => DualSenseOutputEvent::HidGetReportRequest {
                        request_id,
                        report_id,
                        report_type,
                    },
                    RawReverseEvent::HidSetReportRequest {
                        request_id,
                        report_id,
                        report_type,
                        bytes,
                    } => DualSenseOutputEvent::HidSetReportRequest {
                        request_id,
                        report_id,
                        report_type,
                        bytes,
                    },
                };
                callback(output);
            })
        })
    }
    pub fn reply_get_report(
        &mut self,
        request_id: u32,
        status: i16,
        bytes: Vec<u8>,
    ) -> Result<(), ProviderError> {
        self.0.with_sink(|sink| {
            sink.reply(ProviderFrame::HidGetReportReply {
                request_id,
                status,
                bytes,
            })
        })
    }
    pub fn reply_set_report(&mut self, request_id: u32, status: i16) -> Result<(), ProviderError> {
        self.0
            .with_sink(|sink| sink.reply(ProviderFrame::HidSetReportReply { request_id, status }))
    }
}
pub(crate) fn realization() -> NativeControllerRealization {
    NativeControllerRealization::Evdev(NativeEvdevRealization {
        bus_type: 0x03,
        physical_path: None,
        device_name: "DualSense Wireless Controller".into(),
        identity: NativeDeviceIdentity {
            vendor_id: 0x054c,
            product_id: 0x0ce6,
            // Native Linux gamepad mapping revision recognized by SDL; not firmware evidence.
            version: 0x8111,
        },
        event_codes: vec![common::EV_KEY, common::EV_ABS, common::EV_FF],
        key_codes: DIGITAL.iter().map(|control| control.event_code).collect(),
        absolute_axes: AXES
            .iter()
            .map(|axis| NativeAbsoluteAxis {
                code: axis.event_code,
                minimum: axis.minimum,
                maximum: axis.maximum,
                flat: axis.flat,
            })
            .collect(),
        relative_axes: vec![],
        led_codes: vec![],
        switch_codes: vec![],
        force_feedback_codes: vec![0x50],
    })
}
#[cfg(test)]
fn dualsense_feature_responses(identity: [u8; 6]) -> BTreeMap<NativeHidReportKey, Vec<u8>> {
    dualsense_feature_responses_with_data(identity, None)
}
fn dualsense_feature_responses_with_data(
    identity: [u8; 6],
    data: Option<DualSenseDeviceData>,
) -> BTreeMap<NativeHidReportKey, Vec<u8>> {
    // `uhid_report_type`: feature=0, output=1, input=2. This is distinct
    // from the HID class-request values and is the value Linux sends in a
    // `UHID_GET_REPORT` event.
    const FEATURE: u8 = 0;
    // OpenPuck answers SDL's raw capability probe even though it is not used
    // by hid-playstation. The response advertises sensors, lightbar, and
    // vibration to Steam's user-space DualSense path.
    let mut capabilities = vec![0_u8; 48];
    capabilities[0] = 0x03;
    capabilities[2..6].copy_from_slice(&[0x28, 0x01, 0x00, 0x0e]);
    let data = data.unwrap_or_default();
    let calibration = data.calibration.to_vec();
    let mut pairing = vec![0_u8; 20];
    pairing[0] = 0x09;
    // `hid-playstation` de-duplicates DualSense connections by this address.
    // Creation supplies an ephemeral locally-administered unicast address
    // from OS entropy. Keep it unchanged for this personality, independently
    // of caller session IDs. This is not a captured physical address.
    pairing[1..7].copy_from_slice(&identity);
    let firmware = data.firmware.to_vec();
    [
        (0x03, capabilities),
        (0x05, calibration),
        (0x09, pairing),
        (0x20, firmware),
    ]
    .into_iter()
    .map(|(report_id, bytes)| {
        (
            NativeHidReportKey {
                report_id,
                report_type: FEATURE,
            },
            bytes,
        )
    })
    .collect()
}

fn hid_realization(_session: RealizationSessionId) -> NativeControllerRealization {
    // USB HID report structure is based on public research and the Linux
    // DualSense driver; physical comparison remains required for promotion.
    NativeControllerRealization::Uhid(NativeHidRealization {
        target: RealizationTarget::LINUX_UHID_USB,
        bus_type: 0x03,
        device_name: "DualSense Wireless Controller".into(),
        physical_path: "virtualgamepad/uhid/dualsense".into(),
        unique_id: "virtualgamepad-dualsense".into(),
        identity: NativeDeviceIdentity {
            vendor_id: 0x054c,
            product_id: 0x0ce6,
            // hid-playstation adds 0x8000. SDL's USB evdev mapping keys on 0x8111.
            version: 0x0111,
        },
        descriptor: USB_DESCRIPTOR.to_vec(),
        numbered_input_reports: true,
        numbered_output_reports: true,
        numbered_feature_reports: true,
    })
}
fn bluetooth_realization(_session: RealizationSessionId) -> NativeControllerRealization {
    // Source-backed consumer report lengths; not a captured retail descriptor.
    NativeControllerRealization::Uhid(NativeHidRealization {
        target: RealizationTarget::LINUX_UHID_BLUETOOTH,
        bus_type: 5,
        device_name: "DualSense Wireless Controller".into(),
        physical_path: "virtualgamepad/uhid/dualsense-bluetooth".into(),
        unique_id: "virtualgamepad-dualsense".into(),
        identity: NativeDeviceIdentity {
            vendor_id: 0x054c,
            product_id: 0x0ce6,
            // hid-playstation adds 0x8000. SDL's Bluetooth evdev mapping keys on 0x8100.
            version: 0x0100,
        },
        descriptor: bluetooth::DESCRIPTOR.to_vec(),
        numbered_input_reports: true,
        numbered_output_reports: true,
        numbered_feature_reports: true,
    })
}

/// Validated USB calibration and firmware feature reports, without pairing identity.
///
/// Caller bytes are accepted only for the two device-data reports. Pairing
/// feature replies always come from the separate, validated creation identity.
/// All default values are deterministic synthetic calibration and firmware,
/// not captured physical-device data. Bluetooth report framing is not accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualSenseDeviceData {
    calibration: [u8; 41],
    firmware: [u8; 64],
}
impl Default for DualSenseDeviceData {
    fn default() -> Self {
        let mut calibration = [0; 41];
        calibration[0] = 0x05;
        for offset in [7, 11, 15] {
            calibration[offset..offset + 2].copy_from_slice(&32_000_i16.to_le_bytes());
        }
        for offset in [9, 13, 17] {
            calibration[offset..offset + 2].copy_from_slice(&(-32_000_i16).to_le_bytes());
        }
        calibration[19..21].copy_from_slice(&2_000_i16.to_le_bytes());
        calibration[21..23].copy_from_slice(&2_000_i16.to_le_bytes());
        for offset in [23, 27, 31] {
            calibration[offset..offset + 2].copy_from_slice(&8_192_i16.to_le_bytes());
        }
        for offset in [25, 29, 33] {
            calibration[offset..offset + 2].copy_from_slice(&(-8_192_i16).to_le_bytes());
        }
        let mut firmware = [0; 64];
        firmware[0] = 0x20;
        firmware[24] = 1;
        firmware[28] = 1;
        firmware[44..46].copy_from_slice(&0x0224_u16.to_le_bytes());
        Self {
            calibration,
            firmware,
        }
    }
}
impl DualSenseDeviceData {
    /// Atomically validate the two numbered USB feature reports.
    pub fn from_feature_reports(calibration: &[u8], firmware: &[u8]) -> std::io::Result<Self> {
        Self::default()
            .with_feature_report(0x05, calibration)?
            .with_feature_report(0x20, firmware)
    }
    /// Validate a single supported USB report; on error the original value survives.
    ///
    /// Address-bearing pairing reports are never accepted here, even if they
    /// contain a locally valid identity: identity belongs in `DualSenseIdentity`.
    pub fn with_feature_report(mut self, id: u8, bytes: &[u8]) -> std::io::Result<Self> {
        match id {
            0x05 => {
                let data = crate::sony_device_data::validate::<41>(id, bytes, 0x05)?;
                crate::sony_device_data::validate_motion(&data)?;
                self.calibration = data;
            }
            0x20 => self.firmware = crate::sony_device_data::validate::<64>(id, bytes, 0x20)?,
            _ => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "unsupported DualSense device-data feature report",
                ));
            }
        }
        Ok(self)
    }
    /// Return an exact, numbered validated feature report, excluding pairing.
    #[must_use]
    pub fn feature_report(&self, id: u8) -> Option<&[u8]> {
        match id {
            0x05 => Some(&self.calibration),
            0x20 => Some(&self.firmware),
            _ => None,
        }
    }
    /// Import validated reports from a caller-selected UTF-8 file, never a repo fixture.
    pub fn load_file(path: impl AsRef<std::path::Path>) -> std::io::Result<Self> {
        let (cal, fw) = crate::sony_device_data::load(path, 0x05, 0x20, 41, 64)?;
        Self::from_feature_reports(&cal, &fw)
    }
    /// Save only calibration and firmware; pairing identity is excluded.
    pub fn save_file(&self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        crate::sony_device_data::save(path, &self.calibration, &self.firmware)
    }
}

/// Controller-owned identity material for explicit USB/UHID recreation.
///
/// Store `bytes()` in application-owned storage and restore with `from_bytes`.
/// Bytes use the pairing feature's wire order. Only locally administered unicast
/// identities generated by this API are supported; physical identity cloning is
/// not the contract. This stores no device handles, timers, or protocol queues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DualSenseIdentity([u8; 6]);
impl DualSenseIdentity {
    /// Generate identity from OS entropy. No provider is opened.
    pub fn generate() -> Result<Self, ProviderError> {
        common::creation_identity().map(Self)
    }
    /// Derive a synthetic identity stable for the same key across runs and vg versions.
    ///
    /// Use an app-scoped key such as `"com.example.app/player-1"`. Two live
    /// controllers of this family must not share a key: vg does not arbitrate
    /// duplicate identities, and host drivers or consumers may reject or
    /// conflate them. Hash collisions are also possible.
    /// See [#511](https://github.com/anderstvoss/virtualgamepad/issues/511)
    /// for the Steam workaround.
    #[must_use]
    pub fn derive(key: impl AsRef<[u8]>) -> Self {
        Self(
            common::ControllerSession::<DualSenseDefinition>::derived_identity(
                "dualsense",
                key.as_ref(),
            ),
        )
    }
    /// Restore pairing-feature bytes with locally administered unicast flags.
    pub fn from_bytes(bytes: [u8; 6]) -> Result<Self, ProviderError> {
        common::validate_address(bytes, "DualSense").map(Self)
    }
    #[must_use]
    pub const fn bytes(self) -> [u8; 6] {
        self.0
    }
    fn unique_id(self) -> String {
        let bytes = self.0;
        format!(
            "virtualgamepad-dualsense-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]
        )
    }
}

/// Bind a pre-opened, unprivileged USB worker to the typed controller contract.
#[must_use]
pub fn create_dualsense_usb_worker(
    bridge: Box<dyn common::WorkerBridge<DualSenseSessionState>>,
) -> DualSenseController {
    let definition = DualSenseDefinition::default();
    let selection = RealizationSelection {
        controller: ControllerId::new("virtualgamepad.dualsense"),
        target: RealizationTarget::LINUX_USBIP_USB_AUDIO,
    };
    DualSenseController(
        common::ControllerSession::worker(definition, selection, bridge),
        DualSenseDeviceData::default(),
    )
}

/// Family options for a new `DualSense` session.
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct DualSenseOptions {
    identity: Option<DualSenseIdentity>,
    device_data: Option<DualSenseDeviceData>,
}

impl DualSenseOptions {
    /// Use a validated calibration/firmware pair for this session.
    #[must_use]
    pub const fn with_device_data(mut self, device_data: DualSenseDeviceData) -> Self {
        self.device_data = Some(device_data);
        self
    }
    /// Explicit caller data, or None for the byte-stable synthetic baseline.
    #[must_use]
    pub const fn device_data(self) -> Option<DualSenseDeviceData> {
        self.device_data
    }

    /// Restore a caller-owned controller identity. Restoration is supported on USB/UHID. Pairing bytes and the UHID
    /// unique ID remain stable, and the physical path and session state are fresh.
    #[must_use]
    pub const fn with_identity(mut self, identity: DualSenseIdentity) -> Self {
        self.identity = Some(identity);
        self
    }

    /// An explicitly supplied identity, if any.
    #[must_use]
    pub const fn identity(self) -> Option<DualSenseIdentity> {
        self.identity
    }
}

/// Create an exact realization with fresh session state.
pub fn create_dualsense(
    options: CreationOptions,
    family: DualSenseOptions,
) -> Result<DualSenseController, ProviderError> {
    let identity = if options.target == RealizationTarget::LINUX_UHID_BLUETOOTH {
        // The Bluetooth uniq and feature identity must be derived from the
        // same creation-owned value, including for fresh concurrent sessions.
        Some(match family.identity() {
            Some(identity) => identity,
            None => DualSenseIdentity::generate()?,
        })
    } else {
        family.identity()
    };
    let device_data = family.device_data().unwrap_or_default();
    let mut realization = match options.target {
        RealizationTarget::LINUX_UINPUT => realization(),
        RealizationTarget::LINUX_UHID_USB => hid_realization(options.session),
        RealizationTarget::LINUX_UHID_BLUETOOTH => bluetooth_realization(options.session),
        RealizationTarget::LINUX_DUMMY_HCD_USB_HID => {
            NativeControllerRealization::DummyHcd(NativeDummyHcdRealization {
                controller: gr_controller_wire::registry::ids::DUALSENSE,
            })
        }
        _ => {
            return Err(ProviderError::Unsupported {
                reason: "unknown deployment target".into(),
            });
        }
    };
    if matches!(
        options.target,
        RealizationTarget::LINUX_UHID_USB | RealizationTarget::LINUX_UHID_BLUETOOTH
    ) {
        common::require_linux_platform(options.target)?;
    }
    if let (Some(identity), NativeControllerRealization::Uhid(spec)) = (identity, &mut realization)
    {
        spec.unique_id = identity.unique_id();
    }
    let mut controller = common::create_restored(
        DualSenseDefinition {
            device_data: family.device_data(),
        },
        realization,
        options,
        identity.map(DualSenseIdentity::bytes),
    )?;
    // SDL/Steam only waits briefly for the first full USB report while it
    // decides whether a DualSense supports enhanced input (including gyro).
    // Flush neutral state before returning so callers cannot accidentally
    // defer that report until a later UI/event-loop commit.
    controller.commit().map_err(|error| ProviderError::Open {
        reason: format!("send initial DualSense input report: {error}"),
    })?;
    Ok(DualSenseController(controller, device_data))
}

/// Workspace test seam. Never opens a real provider or accepts runtime profiles.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub fn test_controller(
    session: Box<dyn gr_realization_api::NativeProviderSession>,
) -> Result<DualSenseController, ProviderError> {
    common::injected(DualSenseDefinition::default(), session)
        .map(|session| DualSenseController(session, DualSenseDeviceData::default()))
}

impl crate::registry::ControllerFamily for DualSenseDefinition {
    const SPEC: &'static crate::registry::FamilySpec = &gr_controller_wire::registry::DUALSENSE;
    const OUTPUT_KINDS: &'static [OutputKind] = NATIVE_OUTPUT_KINDS;
    const SUBSYSTEMS: &'static [crate::registry::FamilyOperation] =
        crate::registry::AUDIO_SUBSYSTEMS;
    const REFUSED_OPERATIONS: &'static [crate::registry::FamilyOperation] = &[
        crate::registry::refusal(RESTRICTIONS[0], &[RealizationTarget::LINUX_UINPUT]),
        crate::registry::refusal(RESTRICTIONS[1], &[RealizationTarget::LINUX_UINPUT]),
        crate::registry::refusal(RESTRICTIONS[2], &[RealizationTarget::LINUX_UINPUT]),
        crate::registry::refusal(RESTRICTIONS[3], &[RealizationTarget::LINUX_UINPUT]),
        crate::registry::refusal(RESTRICTIONS[4], &[RealizationTarget::LINUX_UINPUT]),
        crate::registry::refusal(RESTRICTIONS[5], &[RealizationTarget::LINUX_UINPUT]),
        crate::registry::refusal(RESTRICTIONS[6], &[RealizationTarget::LINUX_UINPUT]),
        crate::registry::refusal(RESTRICTIONS[7], &[RealizationTarget::LINUX_UINPUT]),
        crate::registry::refusal(RESTRICTIONS[8], &[RealizationTarget::LINUX_UINPUT]),
        crate::registry::refusal(HID_RESTRICTIONS[0], &[RealizationTarget::LINUX_UHID_USB]),
        crate::registry::refusal(
            BLUETOOTH_RESTRICTIONS[0],
            &[RealizationTarget::LINUX_UHID_BLUETOOTH],
        ),
        crate::registry::refusal(
            BLUETOOTH_RESTRICTIONS[1],
            &[RealizationTarget::LINUX_UHID_BLUETOOTH],
        ),
        crate::registry::refusal(
            BLUETOOTH_RESTRICTIONS[2],
            &[RealizationTarget::LINUX_UHID_BLUETOOTH],
        ),
        crate::registry::refusal(
            BLUETOOTH_RESTRICTIONS[3],
            &[RealizationTarget::LINUX_UHID_BLUETOOTH],
        ),
        crate::registry::FamilyOperation {
            name: "UHID physical-device fidelity",
            ..crate::registry::refusal(HID_RESTRICTIONS[1], &[RealizationTarget::LINUX_UHID_USB])
        },
        crate::registry::refusal(
            RETAINED_DUMMY[0],
            &[RealizationTarget::LINUX_DUMMY_HCD_USB_HID],
        ),
        crate::registry::FamilyOperation {
            name: "dummy_hcd physical-device fidelity",
            ..crate::registry::refusal(
                RETAINED_DUMMY[1],
                &[RealizationTarget::LINUX_DUMMY_HCD_USB_HID],
            )
        },
        crate::registry::FamilyOperation {
            name: "dummy_hcd retained host outputs",
            ..crate::registry::refusal(
                RETAINED_DUMMY[2],
                &[RealizationTarget::LINUX_DUMMY_HCD_USB_HID],
            )
        },
        crate::registry::refusal(
            USBIP_RESTRICTIONS[0],
            &[RealizationTarget::LINUX_USBIP_USB_AUDIO],
        ),
        crate::registry::FamilyOperation {
            name: "dummy_hcd host output journal",
            ..crate::registry::refusal(
                common::DUMMY_JOURNAL_RESTRICTION,
                &[RealizationTarget::LINUX_DUMMY_HCD_USB_HID],
            )
        },
        crate::registry::FamilyOperation {
            name: "USB/IP host output journal",
            ..crate::registry::refusal(
                common::USBIP_JOURNAL_RESTRICTION,
                &[RealizationTarget::LINUX_USBIP_USB_AUDIO],
            )
        },
    ];
    fn topology() -> &'static InputTopology {
        &INPUT_TOPOLOGY_WITH_MOTION
    }
    fn manifest() -> RealizationManifest {
        Self::default().realization_manifest()
    }
    fn realizations() -> &'static [crate::registry::FamilyRealization] {
        static REALIZATIONS: &[crate::registry::FamilyRealization] = &[
            crate::registry::FamilyRealization::new(
                &SURFACE.common,
                crate::registry::RealizationTier::Generic,
                crate::registry::PermissionClass::Uinput,
            ),
            crate::registry::FamilyRealization::new(
                &HID_SURFACE.common,
                crate::registry::RealizationTier::NativeHid,
                crate::registry::PermissionClass::Uhid,
            ),
            crate::registry::FamilyRealization::new(
                &BLUETOOTH_SURFACE.common,
                crate::registry::RealizationTier::NativeHid,
                crate::registry::PermissionClass::Uhid,
            ),
            crate::registry::FamilyRealization::new(
                &USB_SURFACE.common,
                crate::registry::RealizationTier::RealUsb,
                crate::registry::PermissionClass::RootBroker,
            ),
            crate::registry::FamilyRealization::new(
                &USBIP_SURFACE.common,
                crate::registry::RealizationTier::RealUsb,
                crate::registry::PermissionClass::RootBroker,
            ),
        ];
        REALIZATIONS
    }
}

#[cfg(test)]
impl crate::common::session_tests::InputFixture for DualSenseSessionState {
    type Inputs = DualSenseInputs;
    fn test_inputs(&self) -> &Self::Inputs {
        &self.inputs
    }
    fn test_inputs_mut(&mut self) -> &mut Self::Inputs {
        &mut self.inputs
    }
    fn test_into_inputs(self) -> Self::Inputs {
        self.inputs
    }
}
#[cfg(test)]
impl crate::common::session_tests::ControllerFixture for DualSenseController {
    type State = DualSenseSessionState;
    fn test_state(&self) -> &Self::State {
        self.0.state()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::session_tests::{ControllerFixture as _, InputFixture as _};

    #[test]
    fn bluetooth_typed_output_reaches_service_callback() {
        use crate::common::session_tests::snapshot_session;

        fn service_output(controller: &mut DualSenseController) -> Vec<DualSenseHidOutput> {
            let mut outputs = Vec::new();
            controller
                .service(&mut |event| {
                    if let DualSenseOutputEvent::HidOutput(output) = event {
                        outputs.push(output);
                    }
                })
                .unwrap();
            outputs
        }

        let mut common = [0; 47];
        common[..4].copy_from_slice(&[0x0d, 0x14, 0x33, 0x44]);
        common[10..14].copy_from_slice(&[0x25, 3, 0, 7]);
        common[21] = 0x06;
        common[43..].copy_from_slice(&[0x35, 10, 20, 30]);

        let (session, usb_io) = snapshot_session(
            DualSenseDefinition::default(),
            RealizationTarget::LINUX_UHID_USB,
            [true; 3],
        );
        let mut usb = DualSenseController(session, DualSenseDeviceData::default());
        assert!(service_output(&mut usb).is_empty());
        usb_io
            .lock()
            .unwrap()
            .events
            .push_back(RawReverseEvent::HidOutput {
                report_id: Some(2),
                bytes: common.to_vec(),
            });
        let expected = service_output(&mut usb);
        assert!(matches!(
            expected.as_slice(),
            [DualSenseHidOutput::UsbOutput {
                right_motor: Some(0x33),
                left_motor: Some(0x44),
                lightbar_rgb: Some([10, 20, 30]),
                player_leds: Some(0x15),
                ..
            }]
        ));
        let retained = usb.host_outputs().unwrap();
        usb.close();
        assert_eq!(usb_io.lock().unwrap().destroys, 1);

        for header in [&[0x31, 0, 0x10][..], &[0x31, 0x02]] {
            let (session, io) = snapshot_session(
                DualSenseDefinition::default(),
                RealizationTarget::LINUX_UHID_BLUETOOTH,
                [true; 3],
            );
            let mut controller = DualSenseController(session, DualSenseDeviceData::default());
            assert!(service_output(&mut controller).is_empty());
            let mut wire = [0; bluetooth::ENHANCED_LENGTH];
            wire[..header.len()].copy_from_slice(header);
            wire[header.len()..header.len() + common.len()].copy_from_slice(&common);
            bluetooth::sign(bluetooth::OUTPUT_SEED, &mut wire);

            io.lock()
                .unwrap()
                .events
                .push_back(RawReverseEvent::HidOutput {
                    report_id: Some(bluetooth::ENHANCED_ID),
                    bytes: wire[1..].to_vec(),
                });
            assert_eq!(service_output(&mut controller), expected);
            assert_eq!(controller.host_outputs().unwrap(), retained);

            wire[header.len() + 44] ^= 1;
            io.lock()
                .unwrap()
                .events
                .push_back(RawReverseEvent::HidOutput {
                    report_id: Some(bluetooth::ENHANCED_ID),
                    bytes: wire[1..].to_vec(),
                });
            assert!(service_output(&mut controller).is_empty());
            assert!(service_output(&mut controller).is_empty());
            assert_eq!(controller.host_outputs().unwrap(), retained);

            controller.close();
            controller.close();
            assert_eq!(io.lock().unwrap().destroys, 1);
        }
    }

    #[test]
    fn led_fields_are_validity_gated_and_keep_the_original_report() {
        let mut raw = vec![0_u8; 47];
        raw[1] = 0x1d; // Mute, lightbar, release, player indicators.
        raw[38] = 0x02; // Lightbar setup.
        raw[8] = 2;
        raw[41] = 0x02;
        raw[42] = 0xa5;
        raw[43] = 0x35; // Five bits 0x15, instant bit 0x20.
        raw[44..47].copy_from_slice(&[1, 2, 3]);
        let DualSenseHidOutput::UsbOutput {
            raw: retained,
            mute_button_led,
            led_brightness,
            lightbar_setup,
            release_leds,
            player_leds,
            player_led_instant,
            lightbar_rgb,
            ..
        } = decode_dualsense_hid_output(Some(2), raw.clone())
        else {
            panic!("known USB report");
        };
        assert_eq!(retained, raw);
        assert_eq!(mute_button_led, Some(DualSenseMuteLed::Pulse));
        assert_eq!(led_brightness, 0xa5);
        assert_eq!(lightbar_setup, Some(2));
        assert_eq!(release_leds, Some(true));
        assert_eq!(player_leds, Some(0x15));
        assert_eq!(player_led_instant, Some(true));
        assert_eq!(lightbar_rgb, Some([1, 2, 3]));

        raw[1] = 0;
        raw[38] = 0;
        let DualSenseHidOutput::UsbOutput {
            raw: retained,
            mute_button_led,
            led_brightness,
            lightbar_setup,
            release_leds,
            player_leds,
            player_led_instant,
            lightbar_rgb,
            ..
        } = decode_dualsense_hid_output(Some(2), raw.clone())
        else {
            panic!("known USB report");
        };
        assert_eq!(retained, raw);
        assert_eq!(led_brightness, 0xa5);
        assert_eq!(mute_button_led, None);
        assert_eq!(lightbar_setup, None);
        assert_eq!(release_leds, None);
        assert_eq!(player_leds, None);
        assert_eq!(player_led_instant, None);
        assert_eq!(lightbar_rgb, None);
    }

    #[test]
    fn mute_led_modes_are_lossless_including_unknown_bytes() {
        for (value, expected) in [
            (0, DualSenseMuteLed::Off),
            (1, DualSenseMuteLed::On),
            (2, DualSenseMuteLed::Pulse),
            (0xfe, DualSenseMuteLed::Unknown(0xfe)),
        ] {
            let mut raw = vec![0_u8; 47];
            raw[1] = 1;
            raw[8] = value;
            let DualSenseHidOutput::UsbOutput {
                raw: retained,
                mute_button_led,
                ..
            } = decode_dualsense_hid_output(Some(2), raw.clone())
            else {
                panic!("known USB report");
            };
            assert_eq!(mute_button_led, Some(expected));
            assert_eq!(retained, raw);
        }
    }

    #[test]
    fn uinput_has_explicit_separate_led_output_restrictions() {
        for feature in ["RGB lightbar", "player indicators", "microphone LED"] {
            assert!(RESTRICTIONS.iter().any(|r| r.feature == feature));
        }
        assert!(
            EVDEV_OUTPUT_KINDS
                .iter()
                .all(|kind| matches!(kind, OutputKind::Rumble { .. }))
        );
    }

    #[test]
    fn input_values_are_independent_of_battery_and_controller_clocks() {
        use common::session_tests::input_validation_session;
        let neutral = DualSenseInputs::default();
        assert_eq!(neutral, neutral.clone());
        assert_eq!(
            neutral.left_stick(),
            (DualSenseAxis::neutral(), DualSenseAxis::neutral())
        );
        assert_eq!(
            neutral.motion(),
            MotionSample {
                accelerometer: [0; 3],
                gyroscope: [0; 3]
            }
        );
        for target in [
            RealizationTarget::LINUX_UINPUT,
            RealizationTarget::LINUX_UHID_USB,
            RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
            RealizationTarget::LINUX_USBIP_USB_AUDIO,
        ] {
            let session =
                input_validation_session(DualSenseDefinition::default(), target, [true; 3]);
            let mut controller = DualSenseController(session, DualSenseDeviceData::default());
            controller.service(&mut |_| {}).unwrap();
            controller.set_battery_exposed(true).unwrap();
            controller
                .set_battery_level(BatteryLevel::new(37).unwrap())
                .unwrap();
            let status = controller.status();
            let outputs = controller.host_outputs();
            let mut inputs = neutral.clone();
            inputs.set_native(DualSenseControl::Cross, true);
            inputs.set_digital(DigitalControlUpdate::Dpad {
                direction: gr_controller_contract::DpadDirection::Up,
                pressed: true,
            });
            let motion = target != RealizationTarget::LINUX_UINPUT;
            if motion {
                inputs.set_motion(MotionSample {
                    accelerometer: [1, 2, 3],
                    gyroscope: [4, 5, 6],
                });
            }
            controller.set_inputs(inputs.clone()).unwrap();
            assert_eq!(controller.inputs(), &inputs);
            assert_eq!(controller.status().battery(), status.battery());
            let expected_ticks = if motion { 12_000 } else { 0 };
            assert_eq!(
                controller.status().sensor_timestamp(),
                status.sensor_timestamp().wrapping_add(expected_ticks)
            );
            assert_eq!(
                controller.status().input_sequence(),
                status.input_sequence().wrapping_add(u8::from(motion))
            );
            controller.commit().unwrap();
            let accepted_status = controller.status();
            controller.edit_inputs(|_| Ok(())).unwrap();
            controller.set_inputs(inputs.clone()).unwrap();
            assert!(!controller.is_dirty());
            assert_eq!(controller.status(), accepted_status);
            assert!(
                controller
                    .edit_inputs(|candidate| {
                        candidate
                            .set_triggers(DualSenseTrigger::new(19), DualSenseTrigger::new(23));
                        candidate.set_digital(DigitalControlUpdate::Dpad {
                            direction: gr_controller_contract::DpadDirection::Down,
                            pressed: true,
                        });
                        Ok(())
                    })
                    .is_err()
            );
            assert_eq!(controller.inputs(), &inputs);
            assert_eq!(controller.status(), accepted_status);
            assert!(!controller.is_dirty());
            controller.neutralize().unwrap();
            assert_eq!(controller.inputs(), &neutral);
            assert_eq!(controller.status().battery(), status.battery());
            assert_eq!(
                controller.status().sensor_timestamp(),
                status.sensor_timestamp().wrapping_add(expected_ticks * 2)
            );
            assert_eq!(controller.host_outputs(), outputs);
            let final_status = controller.status();
            controller.close();
            controller.close();
            assert_eq!(controller.status(), final_status);
            assert_eq!(
                controller.set_inputs(neutral.clone()),
                Err(ControlError::Closed)
            );
        }
    }

    #[test]
    fn explicit_motion_refresh_advances_and_retries_unchanged_samples() {
        use common::session_tests::{check_motion_refresh, snapshot_session};
        for target in [
            RealizationTarget::LINUX_UINPUT,
            RealizationTarget::LINUX_UHID_USB,
            RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
        ] {
            let (session, io) = snapshot_session(DualSenseDefinition::default(), target, [true; 3]);
            let mut controller = DualSenseController(session, DualSenseDeviceData::default());
            controller.service(&mut |_| {}).unwrap();
            controller.commit().unwrap();
            if target == RealizationTarget::LINUX_UINPUT {
                for dirty in [false, true] {
                    if dirty {
                        controller
                            .set_digital(DigitalControlUpdate::FaceButton {
                                button: FaceButton::South,
                                pressed: true,
                            })
                            .unwrap();
                    }
                    let before = controller.test_state().clone();
                    let sent = io.lock().unwrap().sent.len();
                    assert!(controller.refresh_motion().is_err());
                    assert_eq!(controller.test_state(), &before);
                    assert_eq!(controller.is_dirty(), dirty);
                    assert_eq!(io.lock().unwrap().sent.len(), sent);
                }
                controller.close();
                controller.close();
                continue;
            }
            controller
                .set_motion(MotionSample {
                    accelerometer: [10, 20, 30],
                    gyroscope: [40, 50, 60],
                })
                .unwrap();
            controller
                .set_native(DualSenseControl::Cross, true)
                .unwrap();
            controller
                .set_battery_level(BatteryLevel::new(37).unwrap())
                .unwrap();
            controller
                .0
                .update_state(|state| {
                    state.status.sensor_timestamp = u32::MAX - 12_000;
                    state.status.input_sequence = u8::MAX;
                    Ok(())
                })
                .unwrap();
            check_motion_refresh!(
                controller,
                io,
                expected,
                |state: &mut DualSenseSessionState| {
                    state.status.sensor_timestamp =
                        state.status.sensor_timestamp.wrapping_add(12_000);
                    state.status.input_sequence = state.status.input_sequence.wrapping_add(1);
                },
                DualSenseDefinition::default()
                    .encode(controller.0.selection(), &expected)
                    .unwrap(),
                if target == RealizationTarget::LINUX_UHID_USB {
                    &[(6, 255), (27, 255), (28, 255), (29, 255), (30, 255)]
                } else {
                    &[]
                }
            );
        }
    }

    #[test]
    fn native_input_edits_are_transactional_and_unchanged_edits_stay_clean() {
        use common::session_tests::{check_input_transactions, snapshot_session};
        for target in [
            RealizationTarget::LINUX_UINPUT,
            RealizationTarget::LINUX_UHID_USB,
            RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
        ] {
            let (session, io) = snapshot_session(DualSenseDefinition::default(), target, [true; 3]);
            let mut controller = DualSenseController(session, DualSenseDeviceData::default());
            controller.service(&mut |_| {}).unwrap();
            controller
                .edit_inputs(|state| {
                    for (direction, pressed) in [
                        (gr_controller_contract::DpadDirection::Up, true),
                        (gr_controller_contract::DpadDirection::Down, true),
                        (gr_controller_contract::DpadDirection::Up, false),
                    ] {
                        state.set_digital(DigitalControlUpdate::Dpad { direction, pressed });
                    }
                    Ok(())
                })
                .unwrap();
            assert!(
                controller
                    .test_state()
                    .inputs
                    .dpad_pressed(gr_controller_contract::DpadDirection::Down)
            );
            controller.neutralize().unwrap();
            check_input_transactions!(
                controller,
                |state: &mut DualSenseInputs| {
                    state.set_native(DualSenseControl::Cross, true);
                    state.set_digital(DigitalControlUpdate::Dpad {
                        direction: gr_controller_contract::DpadDirection::Up,
                        pressed: true,
                    });
                    Ok(())
                },
                |state: &mut DualSenseInputs| {
                    state.set_digital(DigitalControlUpdate::Dpad {
                        direction: gr_controller_contract::DpadDirection::Down,
                        pressed: true,
                    });
                    Ok(())
                },
                io.lock().unwrap().sent.len()
            );
        }
    }

    fn check_motion_edit_paths(
        controller: &mut DualSenseController,
        is_uinput: bool,
        unavailable: ControlError,
    ) {
        use common::session_tests::assert_input_rejected;
        let motion = MotionSample {
            accelerometer: [10, 20, 30],
            gyroscope: [40, 50, 60],
        };
        let mut candidate = controller.test_state().clone();
        candidate.inputs.set_motion(motion);
        if is_uinput {
            assert_input_rejected!(
                controller,
                candidate,
                controller.set_motion(motion),
                unavailable.clone()
            );
            assert_eq!(
                controller.set_motion(controller.test_state().inputs.motion()),
                Err(unavailable)
            );
            controller
                .set_inputs(controller.test_state().clone().test_into_inputs())
                .unwrap();
        } else {
            let timestamp = controller.test_state().status.sensor_timestamp;
            let sequence = controller.test_state().status.input_sequence;
            controller.set_motion(motion).unwrap();
            let changed = controller.test_state().clone();
            assert_eq!(
                changed.status.sensor_timestamp,
                timestamp.wrapping_add(12_000)
            );
            assert_eq!(changed.status.input_sequence, sequence.wrapping_add(1));
            controller.set_motion(motion).unwrap();
            controller.set_inputs(candidate.test_into_inputs()).unwrap();
            assert_eq!(controller.test_state(), &changed);
            controller.neutralize().unwrap();
            assert_eq!(
                controller.test_state().status.sensor_timestamp,
                timestamp.wrapping_add(24_000)
            );
            assert_eq!(
                controller.test_state().status.input_sequence,
                sequence.wrapping_add(2)
            );
        }
    }

    #[test]
    fn field_edits_and_snapshots_share_validation_and_transitions() {
        use common::session_tests::assert_input_rejected;
        use common::session_tests::{check_opposing_dpad, input_validation_session};
        for target in [
            RealizationTarget::LINUX_UINPUT,
            RealizationTarget::LINUX_UHID_USB,
            RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
            RealizationTarget::LINUX_USBIP_USB_AUDIO,
        ] {
            let is_uinput = target == RealizationTarget::LINUX_UINPUT;
            let session =
                input_validation_session(DualSenseDefinition::default(), target, [true; 3]);
            let mut controller = DualSenseController(session, DualSenseDeviceData::default());
            controller.service(&mut |_| {}).unwrap();
            check_opposing_dpad!(controller, true);
            controller.neutralize().unwrap();
            controller.commit().unwrap();
            let unavailable = ControlError::UnavailableInRealization {
                selected_target: target,
                available_in: motion_targets(),
            };

            let mut muted = controller.test_state().clone();
            muted
                .inputs
                .set_native(DualSenseControl::MicrophoneMute, true);
            if is_uinput {
                assert_input_rejected!(
                    controller,
                    muted,
                    controller.set_native(DualSenseControl::MicrophoneMute, true),
                    unavailable.clone()
                );
            } else {
                controller
                    .set_native(DualSenseControl::MicrophoneMute, true)
                    .unwrap();
                assert_eq!(controller.test_state(), &muted);
                controller.set_inputs(muted.test_into_inputs()).unwrap();
            }

            let contact = Some(DualSenseTouchContact::new(128, 0, 0).unwrap());
            let mut touched = controller.test_state().clone();
            touched.inputs.set_touch(TouchSlot::Second, contact);
            if is_uinput {
                controller.set_touch(TouchSlot::Second, contact).unwrap();
                assert_eq!(controller.test_state(), &touched);
                controller.set_inputs(touched.test_into_inputs()).unwrap();
            } else {
                assert_input_rejected!(
                    controller,
                    touched,
                    controller.set_touch(TouchSlot::Second, contact),
                    ControlError::ValueOutOfRange {
                        control: "touch contact ID",
                        value: 128,
                        maximum: 127,
                    }
                );
            }

            check_motion_edit_paths(&mut controller, is_uinput, unavailable);
            controller.close();
            controller.close();
            let accepted = controller.test_state().clone();
            assert_eq!(controller.neutralize(), Err(ControlError::Closed));
            assert_eq!(controller.test_state(), &accepted);
        }
    }

    fn populated_inputs(is_uinput: bool) -> (DualSenseInputs, MotionSample) {
        let axis = DualSenseAxis::new;
        let mut snapshot = DualSenseInputs {
            face: [true; 4],
            dpad: [true, false, false, true],
            left: (axis(0), axis(255)),
            right: (axis(255), axis(0)),
            buttons: [true; 9],
            triggers: (DualSenseTrigger::new(255), DualSenseTrigger::new(23)),
            ..Default::default()
        };
        if is_uinput {
            snapshot.set_native(DualSenseControl::MicrophoneMute, false);
        }
        let first_id = if is_uinput { 255 } else { 127 };
        let first = DualSenseTouchContact::new(first_id, 1919, 941).unwrap();
        let second = DualSenseTouchContact::new(7, 0, 0).unwrap();
        snapshot.set_touch(TouchSlot::First, Some(first));
        snapshot.set_touch(TouchSlot::Second, Some(second));
        assert_eq!(snapshot.touch(TouchSlot::First), Some(first));
        assert_eq!(snapshot.touch(TouchSlot::Second), Some(second));
        let motion = MotionSample {
            accelerometer: [i16::MIN, 24, i16::MAX],
            gyroscope: [50, -60, 70],
        };
        if !is_uinput {
            snapshot.set_motion(motion);
        }
        (snapshot, motion)
    }

    #[test]
    fn whole_state_through_each_report_encoder() {
        use common::session_tests::{check_snapshot_session, snapshot_session};
        for target in [
            RealizationTarget::LINUX_UINPUT,
            RealizationTarget::LINUX_UHID_USB,
            RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
        ] {
            let is_uinput = target == RealizationTarget::LINUX_UINPUT;
            let (session, io) =
                snapshot_session(DualSenseDefinition::default(), target, [true, true, true]);
            let mut controller = DualSenseController(session, DualSenseDeviceData::default());
            controller
                .0
                .update_state(|current| {
                    current.status.battery.set_exposed(true);
                    current
                        .status
                        .battery
                        .set_level(crate::BatteryLevel::new(37).unwrap());
                    current.status.input_sequence = 17;
                    current.status.sensor_timestamp = 17;
                    Ok(())
                })
                .unwrap();
            let identity = controller.identity();
            let (inputs, motion) = populated_inputs(is_uinput);
            let snapshot = DualSenseSessionState {
                inputs,
                status: DualSenseStatus::default(),
            };
            let current = controller.test_state();
            let motion_changed = snapshot.inputs.motion != current.inputs.motion;
            let expected = DualSenseSessionState {
                inputs: snapshot.inputs.clone(),
                status: DualSenseStatus {
                    battery: current.status.battery,
                    input_sequence: current
                        .status
                        .input_sequence
                        .wrapping_add(u8::from(motion_changed)),
                    sensor_timestamp: current
                        .status
                        .sensor_timestamp
                        .wrapping_add(u32::from(motion_changed) * 12_000),
                },
            };
            let mut bad = snapshot.clone();
            bad.inputs.face[0] = false;
            let invalid = if is_uinput {
                bad.inputs.set_motion(motion);
                Some((
                    bad,
                    ControlError::UnavailableInRealization {
                        selected_target: target,
                        available_in: motion_targets(),
                    },
                ))
            } else {
                bad.inputs.set_touch(
                    TouchSlot::Second,
                    Some(DualSenseTouchContact::new(128, 0, 0).unwrap()),
                );
                Some((
                    bad,
                    ControlError::ValueOutOfRange {
                        control: "touch contact ID",
                        value: 128,
                        maximum: 127,
                    },
                ))
            };
            check_snapshot_session!(
                controller,
                io,
                snapshot,
                expected,
                invalid,
                DualSenseDefinition::default()
                    .encode(controller.0.selection(), controller.test_state())
                    .unwrap(),
                &[(6, 255), (27, 255), (28, 255), (29, 255), (30, 255)]
            );
            assert_eq!(controller.identity(), identity);
        }
    }

    #[test]
    fn evdev_companions_keep_exact_contacts_and_release_off_the_gamepad() {
        for touches in [
            [
                Some(DualSenseTouchContact::new(1, 123, 456).unwrap()),
                Some(DualSenseTouchContact::new(2, 1800, 900).unwrap()),
            ],
            [
                None,
                Some(DualSenseTouchContact::new(2, 1800, 900).unwrap()),
            ],
            [None, None],
        ] {
            let state = DualSenseSessionState {
                inputs: DualSenseInputs {
                    touches,
                    ..Default::default()
                },
                status: DualSenseStatus::default(),
            };
            let selection = RealizationSelection {
                controller: ControllerId::new("virtualgamepad.dualsense"),
                target: RealizationTarget::LINUX_UINPUT,
            };
            let ProviderFrame::Evdev(original) = DualSenseDefinition::default()
                .encode(selection, &state)
                .unwrap()
            else {
                panic!()
            };
            let frames = crate::sony_evdev::split(original.clone());
            let ProviderFrame::Evdev(gamepad) = &frames[0].frame else {
                panic!()
            };
            let ProviderFrame::Evdev(touch) = &frames[1].frame else {
                panic!()
            };
            assert!(
                !gamepad.iter().any(|e| matches!(e.code, 325 | 330)
                    || (e.event_type == common::EV_ABS && e.code >= 47))
            );
            assert_eq!(
                touch
                    .iter()
                    .filter(|e| e.event_type == common::EV_ABS && e.code >= 47)
                    .collect::<Vec<_>>(),
                original
                    .iter()
                    .filter(|e| e.event_type == common::EV_ABS && e.code >= 47)
                    .collect::<Vec<_>>()
            );
            assert_eq!(
                touch.iter().find(|e| e.code == 330).unwrap().value,
                i32::from(touches.iter().any(Option::is_some))
            );
            assert_eq!(
                touch.iter().find(|e| e.code == 325).unwrap().value,
                i32::from(touches.iter().any(Option::is_some))
            );
            for events in [gamepad, touch] {
                assert_eq!(events.last().unwrap().event_type, common::EV_SYN);
            }
        }
    }

    #[test]
    fn dualsense_topology_tracks_target_motion_support() {
        for topology in [&INPUT_TOPOLOGY, &INPUT_TOPOLOGY_WITH_MOTION] {
            assert_eq!(topology.validate(), Ok(()));
            assert_eq!(topology.touchpads()[0].contacts(), 2);
        }
        assert!(SURFACE.common.input_topology().motion().is_empty());
        assert_eq!(HID_SURFACE.common.input_topology().motion().len(), 1);
        assert_eq!(USB_SURFACE.common.input_topology().motion().len(), 1);
    }

    #[test]
    fn neutralization_releases_native_inputs_and_preserves_metadata() {
        let mut expected = DualSenseSessionState::default();
        expected.status.battery.set_exposed(true);
        expected
            .status
            .battery
            .set_level(crate::BatteryLevel::new(37).unwrap());
        expected.status.input_sequence = 77;
        expected.status.sensor_timestamp = 12345;
        let mut state = expected.clone();
        state.inputs.face.fill(true);
        state.inputs.dpad.fill(true);
        state.inputs.buttons.fill(true);
        state.inputs.left = (DualSenseAxis(100), DualSenseAxis(200));
        state.inputs.right = (DualSenseAxis(200), DualSenseAxis(100));
        state.inputs.triggers = (DualSenseTrigger(255), DualSenseTrigger(255));
        state.inputs.touches = [
            Some(DualSenseTouchContact::new(1, 100, 200).unwrap()),
            Some(DualSenseTouchContact::new(2, 300, 400).unwrap()),
        ];
        state.inputs.motion.accelerometer = [100; 3];
        state.inputs.motion.gyroscope = [200; 3];
        expected.status.sensor_timestamp += 12_000;
        expected.status.input_sequence += 1;
        let previous = state.clone();
        <DualSenseDefinition as common::HidDriver>::neutralize_state(&mut state);
        <DualSenseDefinition as common::HidDriver>::transition_inputs(&previous, &mut state);
        assert_eq!(state, expected);
        let previous = state.clone();
        <DualSenseDefinition as common::HidDriver>::neutralize_state(&mut state);
        <DualSenseDefinition as common::HidDriver>::transition_inputs(&previous, &mut state);
        assert_eq!(state, expected);
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn live_uhid_creation_rejects_unsupported_platform() {
        let target = RealizationTarget::LINUX_UHID_USB;
        assert!(matches!(
            create_dualsense(
                CreationOptions { target, session: RealizationSessionId(7) },
                DualSenseOptions::default(),
            ),
            Err(ProviderError::Preflight(
                gr_realization_api::ProviderPreflightError::UnsupportedPlatform { target: rejected }
            )) if rejected == target
        ));
    }

    #[test]
    fn identity_roundtrip_flags_and_target_rejection_require_no_host() {
        for first in 0..=255 {
            let mut bytes = common::test_address(1);
            bytes[0] = first;
            let restored = DualSenseIdentity::from_bytes(bytes).ok();
            assert_eq!(restored.is_some(), first & 3 == 2);
            if let Some(identity) = restored {
                assert_eq!(identity.bytes(), bytes);
                assert!(identity.unique_id().len() < 64);
                for target in [
                    RealizationTarget::LINUX_UINPUT,
                    RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
                ] {
                    assert!(matches!(
                        create_dualsense(
                            CreationOptions {
                                target,
                                session: RealizationSessionId(7),
                            },
                            DualSenseOptions::default().with_identity(identity)
                        ),
                        Err(ProviderError::Unsupported { .. })
                    ));
                }
            }
        }
    }

    use proptest::prelude::*;

    #[test]
    fn hid_trigger_buttons_follow_analog_press_and_release_independently() {
        for (left, right, mask) in [
            (0, 0, 0),
            (1, 0, 4),
            (255, 0, 4),
            (0, 1, 8),
            (0, 255, 8),
            (255, 255, 12),
            (0, 0, 0),
        ] {
            let state = DualSenseSessionState {
                inputs: DualSenseInputs {
                    triggers: (DualSenseTrigger::new(left), DualSenseTrigger::new(right)),
                    ..Default::default()
                },
                status: DualSenseStatus::default(),
            };
            let ProviderFrame::HidInput { bytes, .. } = dualsense_hid_input_report(&state) else {
                panic!("HID input")
            };
            assert_eq!(bytes[8], mask);
            assert_eq!((bytes[4], bytes[5]), (left, right));
        }
    }

    #[test]
    fn evdev_auxiliary_buttons_do_not_alias_stick_presses() {
        let selection = RealizationSelection {
            controller: DualSenseDefinition::default().controller_id(),
            target: RealizationTarget::LINUX_UINPUT,
        };
        for (control, code) in [
            (DualSenseControl::TouchpadClick, 704),
            (DualSenseControl::LeftStickPress, 317),
            (DualSenseControl::RightStickPress, 318),
            (DualSenseControl::PlayStation, 316),
        ] {
            let mut state = DualSenseSessionState::default();
            for pressed in [true, false] {
                state.inputs.set_native(control, pressed);
                let ProviderFrame::Evdev(events) = DualSenseDefinition::default()
                    .encode(selection, &state)
                    .unwrap()
                else {
                    panic!("evdev")
                };
                let active: Vec<_> = events
                    .iter()
                    .filter(|event| event.event_type == common::EV_KEY && event.value != 0)
                    .map(|event| event.code)
                    .collect();
                assert_eq!(active, if pressed { vec![code] } else { vec![] });
            }
        }
    }

    #[test]
    fn evdev_sony_mapping_and_digital_triggers_follow_standard_linux_layout() {
        let NativeControllerRealization::Evdev(spec) = realization() else {
            panic!("evdev")
        };
        assert_eq!(spec.identity.version, 0x8111);
        assert!(spec.key_codes.contains(&312) && spec.key_codes.contains(&313));
        let selection = RealizationSelection {
            controller: DualSenseDefinition::default().controller_id(),
            target: RealizationTarget::LINUX_UINPUT,
        };
        for (left, right, expected) in [
            (0, 0, vec![]),
            (1, 0, vec![312]),
            (0, 255, vec![313]),
            (255, 255, vec![312, 313]),
        ] {
            let state = DualSenseSessionState {
                inputs: DualSenseInputs {
                    triggers: (DualSenseTrigger::new(left), DualSenseTrigger::new(right)),
                    ..Default::default()
                },
                status: DualSenseStatus::default(),
            };
            let ProviderFrame::Evdev(events) = DualSenseDefinition::default()
                .encode(selection, &state)
                .unwrap()
            else {
                panic!("evdev")
            };
            let active: Vec<_> = events
                .iter()
                .filter(|event| event.event_type == common::EV_KEY && event.value != 0)
                .map(|event| event.code)
                .collect();
            assert_eq!(active, expected);
        }
    }

    #[test]
    fn evdev_rumble_surface_matches_capabilities_and_explicit_trigger_limit() {
        let NativeControllerRealization::Evdev(spec) = realization() else {
            panic!("evdev")
        };
        assert!(spec.event_codes.contains(&common::EV_FF));
        assert_eq!(spec.force_feedback_codes, [0x50]);
        assert_eq!(SURFACE.common.outputs().len(), 1);
        assert_eq!(
            (
                SURFACE.common.outputs()[0].event_type,
                SURFACE.common.outputs()[0].event_code
            ),
            (21, 0x50)
        );
        assert!(
            SURFACE
                .common
                .restrictions()
                .iter()
                .any(|restriction| restriction.feature == "automatic force-feedback trigger")
        );
    }

    #[test]
    fn contact_packing_matches_pinned_hhd_and_openpuck_field_fixture() {
        let expected = common::fixture_bytes(include_str!(
            "../../../tests/fixtures/protocol-research/sony-contact-pair.hex"
        ));
        let mut actual = [0; 8];
        encode_hid_touches(
            &mut actual,
            [
                Some(DualSenseTouchContact::new(0, 1234, 567).unwrap()),
                Some(DualSenseTouchContact::new(1, 1919, 941).unwrap()),
            ],
        );
        assert_eq!(actual.as_slice(), expected);
    }

    #[test]
    fn touch_validation_rejects_without_state_mutation() {
        assert!(DualSenseTouchContact::new(0, 1920, 0).is_err());
        assert!(DualSenseTouchContact::new(0, 0, 942).is_err());
    }
    #[test]
    fn spatial_and_native_faces_are_equivalent() {
        let mut state = DualSenseSessionState::default();
        DualSenseDefinition::default()
            .apply_digital(
                &mut state,
                DigitalControlUpdate::FaceButton {
                    button: FaceButton::South,
                    pressed: true,
                },
            )
            .expect("face");
        assert!(state.inputs.face[0]);
        state.inputs.set_native(DualSenseControl::Triangle, true);
        assert!(state.inputs.face[3]);
    }

    #[test]
    fn evdev_surface_declares_touch_and_rejects_unfaithful_features() {
        assert!(
            SURFACE
                .common
                .axes()
                .iter()
                .any(|axis| axis.control == "touch-x")
        );
        assert!(
            RESTRICTIONS
                .iter()
                .any(|restriction| restriction.feature == "adaptive triggers")
        );
    }

    #[test]
    fn hid_surface_is_explicitly_research_backed() {
        assert_eq!(
            HID_SURFACE.common.validation_status(),
            RealizationValidationStatus::ResearchBacked
        );
        assert_eq!(
            HID_SURFACE.common.target(),
            RealizationTarget::LINUX_UHID_USB
        );
    }

    #[test]
    fn all_dpad_patterns_preserve_hid_hat_codes() {
        // Pre-extraction HID hat mapping, mask order: up/down/left/right.
        let expected = [8, 0, 4, 8, 6, 7, 5, 8, 2, 1, 3, 8, 8, 8, 8, 8];
        for (mask, hat) in expected.into_iter().enumerate() {
            let dpad = std::array::from_fn(|bit| mask & (1 << bit) != 0);
            let mut state = DualSenseSessionState::default();
            state.inputs.dpad = dpad;
            let ProviderFrame::HidInput { bytes, .. } = dualsense_hid_input_report(&state)
            else {
                unreachable!()
            };
            assert_eq!(bytes[7], hat);
        }
    }

    #[test]
    fn signed_extremes_and_contact_release_match_pre_cleanup_usb_and_bt_frames() {
        // Synthetic golden bytes derived from the original encoder, not a capture.
        let mut state = DualSenseSessionState::default();
        state.inputs.left = (DualSenseAxis::new(10), DualSenseAxis::new(20));
        state.inputs.right = (DualSenseAxis::new(30), DualSenseAxis::new(40));
        state.inputs.triggers = (DualSenseTrigger::new(255), DualSenseTrigger::new(0));
        state.inputs.face = [true, false, true, true];
        state.inputs.dpad = [true, false, true, false];
        state.inputs.buttons = [true, false, true, false, true, true, false, true, true];
        state.inputs.motion = MotionSample {
            gyroscope: [i16::MIN, i16::MIN, i16::MAX],
            accelerometer: [i16::MAX, i16::MIN, -1],
        };
        state.status.input_sequence = 0xab;
        state.status.sensor_timestamp = 0x1234_5678;
        state.status.battery.set_exposed(true);
        state
            .status
            .battery
            .set_level(crate::BatteryLevel::new(37).unwrap());
        state.inputs.touches = [
            Some(DualSenseTouchContact::new(127, 1919, 941).unwrap()),
            Some(DualSenseTouchContact::new(9, 0x345, 0x2a1).unwrap()),
        ];

        for (released, usb, simple, full) in [
            (
                false,
                concat!(
                    "0a141e28ff00abb7950700000000000080ff7f0080ff7f0080ffff7856341200",
                    "7f7fd73a0945132a0000000000000000000000000400000000000000000000",
                ),
                "010a141e28b79507ff00",
                concat!(
                    "31000a141e28ff00abb7950700000000000080ff7f0080ff7f0080ffff785634",
                    "12007f7fd73a0945132a00000000000000000000000004000000000000000000",
                    "00000000000000000000e363754a",
                ),
            ),
            (
                true,
                concat!(
                    "0a141e28ff00abb7950700000000000080ff7f0080ff7f0080ffff7856341200",
                    "80000000800000000000000000000000000000000400000000000000000000",
                ),
                "010a141e28b79507ff00",
                concat!(
                    "31000a141e28ff00abb7950700000000000080ff7f0080ff7f0080ffff785634",
                    "1200800000008000000000000000000000000000000004000000000000000000",
                    "00000000000000000000956fa007",
                ),
            ),
        ] {
            if released {
                state.inputs.touches = [None, None];
            }
            let usb = common::fixture_bytes(usb);
            let simple = common::fixture_bytes(simple);
            let full = common::fixture_bytes(full);
            assert_eq!(
                dualsense_hid_input_report(&state),
                ProviderFrame::HidInput {
                    report_id: Some(1),
                    bytes: usb,
                }
            );
            assert_eq!(bluetooth::simple_input(&state).wire(), simple);
            assert_eq!(bluetooth::enhanced_input(&state).wire(), full);
        }
    }

    #[test]
    fn hid_codec_uses_numbered_usb_report_with_motion_and_touches() {
        let mut state = DualSenseSessionState::default();
        state.inputs.set_native(DualSenseControl::Cross, true);
        state.inputs.motion = MotionSample {
            gyroscope: [1, -2, 3],
            accelerometer: [-4, 5, -6],
        };
        state.status.sensor_timestamp = 3_000;
        state
            .inputs
            .set_native(DualSenseControl::MicrophoneMute, true);
        state.inputs.touches[0] =
            Some(DualSenseTouchContact::new(9, 0x345, 0x2a1).expect("contact"));
        let ProviderFrame::HidInput { report_id, bytes } = dualsense_hid_input_report(&state)
        else {
            panic!("DualSense HID report must be an input frame");
        };
        assert_eq!(report_id, Some(1));
        assert_eq!(bytes.len(), 63);
        assert_eq!(bytes[6], 1);
        assert_eq!(bytes[7], 0x28); // neutral hat plus Cross.
        // The USB gyro wire order is X, Z, -Y (OpenPuck / hid-playstation).
        assert_eq!(&bytes[15..21], &[1, 0, 3, 0, 2, 0]);
        assert_eq!(&bytes[21..27], &[252, 255, 5, 0, 250, 255]);
        assert_eq!(&bytes[27..31], &3_000_u32.to_le_bytes());
        assert_eq!(bytes[9] & 0x04, 0x04);
        assert_eq!(&bytes[32..36], &[9, 0x45, 0x13, 0x2a]);
        assert_eq!(bytes[36], 0x80);
    }

    #[test]
    fn dummy_hcd_uses_the_fixed_usb_transport_frame() {
        let state = DualSenseSessionState::default();
        let dummy = DualSenseDefinition::default()
            .encode(
                RealizationSelection {
                    controller: DualSenseDefinition::default().controller_id(),
                    target: RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
                },
                &state,
            )
            .expect("dummy_hcd frame");
        assert!(
            matches!(dummy, ProviderFrame::DummyHcdInput(bytes) if bytes.len() == 64 && bytes[0] == 1)
        );
    }

    #[test]
    fn motion_support_includes_dummy_hcd_and_reports_the_exact_available_targets() {
        assert!(supports_motion(RealizationTarget::LINUX_UHID_USB));
        assert!(supports_motion(RealizationTarget::LINUX_UHID_BLUETOOTH));
        assert!(supports_motion(RealizationTarget::LINUX_DUMMY_HCD_USB_HID));
        assert!(supports_motion(RealizationTarget::LINUX_USBIP_USB_AUDIO));
        assert!(!supports_motion(RealizationTarget::LINUX_UINPUT));
        assert_eq!(
            motion_targets(),
            RealizationTargetSet::new(&[
                RealizationTarget::LINUX_UHID_USB,
                RealizationTarget::LINUX_UHID_BLUETOOTH,
                RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
                RealizationTarget::LINUX_USBIP_USB_AUDIO,
            ])
        );
    }

    #[test]
    fn hid_battery_is_hidden_by_default_and_live_when_enabled() {
        let mut state = DualSenseSessionState::default();
        let report = |state: &DualSenseSessionState| {
            let ProviderFrame::HidInput { bytes, .. } = dualsense_hid_input_report(state) else {
                panic!("DualSense HID report must be an input frame");
            };
            bytes
        };
        // Avoid the historical all-zero status, which Linux reports as a
        // nearly empty, discharging battery.
        assert_eq!(report(&state)[52], 0x20);

        state.status.battery.set_exposed(true);
        state
            .status
            .battery
            .set_level(BatteryLevel::new(1).expect("battery level"));
        assert_eq!(report(&state)[52], 1, "non-zero levels round up");

        state
            .status
            .battery
            .set_level(BatteryLevel::new(57).expect("battery level"));
        assert_eq!(report(&state)[52], 6);

        state.status.battery.set_exposed(false);
        assert_eq!(report(&state)[52], 0x20, "live hide restores powered mode");
    }

    #[test]
    fn hid_realization_declares_dualsense_report_ids() {
        let NativeControllerRealization::Uhid(realization) =
            hid_realization(RealizationSessionId(1))
        else {
            panic!("DualSense HID realization");
        };
        assert!(realization.numbered_input_reports);
        assert!(realization.numbered_output_reports);
        assert!(realization.numbered_feature_reports);
        assert_eq!(realization.descriptor.len(), 273);
        assert_eq!(realization.device_name, "DualSense Wireless Controller");
        assert_eq!(realization.identity.version, 0x0111);
        assert!(
            realization
                .descriptor
                .windows(2)
                .any(|item| item == [0x85, 0x01])
        );
        assert!(
            realization
                .descriptor
                .windows(2)
                .any(|item| item == [0x85, 0x02])
        );
        let features = dualsense_feature_responses([2, 1, 2, 3, 4, 5]);
        for report_id in [0x03, 0x05, 0x09, 0x20] {
            let bytes = features
                .get(&NativeHidReportKey {
                    report_id,
                    report_type: 0,
                })
                .expect("DualSense Linux probe reply");
            assert_eq!(bytes[0], report_id);
        }
        let capabilities = features
            .get(&NativeHidReportKey {
                report_id: 0x03,
                report_type: 0,
            })
            .expect("DualSense SDL capability reply");
        assert_eq!(capabilities.len(), 48);
        assert_eq!(&capabilities[2..6], &[0x28, 0x01, 0x00, 0x0e]);
        let firmware = features
            .get(&NativeHidReportKey {
                report_id: 0x20,
                report_type: 0,
            })
            .expect("DualSense firmware feature");
        assert_eq!(&firmware[24..28], &1_u32.to_le_bytes());
        assert_eq!(&firmware[28..32], &1_u32.to_le_bytes());
        assert_eq!(&firmware[44..46], &0x0224_u16.to_le_bytes());
    }

    #[test]
    fn bluetooth_uhid_identity_uses_the_bluetooth_version() {
        let NativeControllerRealization::Uhid(realization) =
            bluetooth_realization(RealizationSessionId(1))
        else {
            panic!("DualSense Bluetooth HID realization");
        };
        assert_eq!(realization.target, RealizationTarget::LINUX_UHID_BLUETOOTH);
        assert_eq!(realization.bus_type, 5);
        assert_eq!(realization.identity.version, 0x0100);
    }

    #[test]
    fn calibration_feature_has_non_zero_motion_denominators() {
        let calibration = dualsense_feature_responses([2, 1, 2, 3, 4, 5])
            .remove(&NativeHidReportKey {
                report_id: 0x05,
                report_type: 0,
            })
            .expect("DualSense calibration feature");
        let sample = |offset| i16::from_le_bytes([calibration[offset], calibration[offset + 1]]);
        let speed_2x = i32::from(sample(19)) + i32::from(sample(21));
        assert_eq!(speed_2x, 4_000);
        for (plus, minus) in [(7, 9), (11, 13), (15, 17)] {
            assert_eq!(
                i32::from(sample(plus)).abs() + i32::from(sample(minus)).abs(),
                64_000
            );
            // SDL accepts DualSense hardware calibration only when its gyro
            // scale is close to 64 raw counts per degree/second.
            let speed_2x = i16::try_from(speed_2x).expect("synthetic speed fits i16");
            let scale = f32::from(speed_2x) * 1_024.0
                / (f32::from(sample(plus)) - f32::from(sample(minus)));
            assert!((scale - 64.0).abs() < f32::EPSILON);
        }
        for (plus, minus) in [(23, 25), (27, 29), (31, 33)] {
            // SDL's DualSense HID path accepts a calibrated accelerometer
            // only when this yields one raw count per reported raw count.
            let range = i32::from(sample(plus)) - i32::from(sample(minus));
            assert_eq!(range, 16_384);
        }
        for (plus, minus) in [(23, 25), (27, 29), (31, 33)] {
            assert_eq!(i32::from(sample(plus)) - i32::from(sample(minus)), 16_384);
        }
    }

    #[test]
    fn pairing_feature_uses_a_distinct_local_identity_per_session() {
        let pairing = |identity| {
            dualsense_feature_responses(identity)
                .remove(&NativeHidReportKey {
                    report_id: 0x09,
                    report_type: 0,
                })
                .expect("pairing feature")
        };
        let first = pairing([2, 1, 2, 3, 4, 5]);
        let second = pairing([2, 1, 2, 3, 4, 6]);
        assert_eq!(first[1] & 0x03, 0x02, "locally administered unicast MAC");
        assert_ne!(&first[1..7], &second[1..7]);
    }

    #[test]
    fn motion_updates_advance_the_sensor_timestamp_and_wrap_safely() {
        let mut state = DualSenseSessionState::default();
        advance_sensor_timestamp(&mut state);
        assert_eq!(state.status.sensor_timestamp, 12_000);
        assert_eq!(state.status.input_sequence, 2);
        state.status.sensor_timestamp = u32::MAX - 4_000;
        state.status.input_sequence = u8::MAX;
        advance_sensor_timestamp(&mut state);
        assert_eq!(state.status.sensor_timestamp, 7_999);
        assert_eq!(state.status.input_sequence, 0);
    }

    #[test]
    fn neutral_motion_makes_no_orientation_assumption() {
        assert_eq!(
            DualSenseInputs::default().motion(),
            MotionSample {
                gyroscope: [0; 3],
                accelerometer: [0; 3],
            }
        );
    }

    #[test]
    fn known_usb_output_exposes_effect_fields_and_preserves_raw_bytes() {
        let mut raw = vec![0_u8; 47];
        raw[0..4].copy_from_slice(&[0x03, 0x15, 0x33, 0x44]);
        raw[10..21].copy_from_slice(&[1; 11]);
        raw[21..32].copy_from_slice(&[2; 11]);
        raw[8] = 1;
        raw[43..47].copy_from_slice(&[0x1f, 0x11, 0x22, 0x33]);
        assert_eq!(
            decode_dualsense_hid_output(Some(2), raw.clone()),
            DualSenseHidOutput::UsbOutput {
                raw,
                valid_flag0: 0x03,
                valid_flag1: 0x15,
                valid_flag2: 0,
                right_motor: Some(0x33),
                left_motor: Some(0x44),
                right_trigger_effect: [1; 11],
                left_trigger_effect: [2; 11],
                mute_button_led: Some(DualSenseMuteLed::On),
                led_brightness: 0,
                lightbar_setup: None,
                release_leds: None,
                player_led_instant: Some(false),
                microphone_muted: None,
                audio_path: None,
                speaker_volume: None,
                microphone_volume: None,
                speaker_preamp: None,
                player_leds: Some(0x1f),
                lightbar_rgb: Some([0x11, 0x22, 0x33]),
            }
        );
    }

    #[test]
    fn microphone_mute_is_validity_gated_and_independent_of_indicator() {
        for length in [47, 62] {
            for valid in [false, true] {
                for muted in [false, true] {
                    let mut raw = vec![0_u8; length];
                    raw[1] = 1 | if valid { 2 } else { 0 };
                    raw[8] = u8::from(!muted); // Deliberately disagree with mute.
                    raw[9] = 0x80 | if muted { 0x10 } else { 0 };
                    let DualSenseHidOutput::UsbOutput {
                        microphone_muted,
                        mute_button_led,
                        raw: retained,
                        ..
                    } = decode_dualsense_hid_output(Some(2), raw.clone())
                    else {
                        panic!()
                    };
                    assert_eq!(microphone_muted, valid.then_some(muted));
                    assert_eq!(
                        mute_button_led,
                        Some(if muted {
                            DualSenseMuteLed::Off
                        } else {
                            DualSenseMuteLed::On
                        })
                    );
                    assert_eq!(retained, raw);
                }
            }
        }
        assert!(matches!(
            decode_dualsense_hid_output(Some(2), vec![0; 46]),
            DualSenseHidOutput::Unknown { .. }
        ));
    }

    #[test]
    fn native_audio_route_and_levels_are_validity_gated_without_touching_raw() {
        let routes = [
            DualSenseAudioPath::HeadphonesStereo,
            DualSenseAudioPath::HeadphonesDualMono,
            DualSenseAudioPath::HeadphonesLeftSpeakerRight,
            DualSenseAudioPath::SpeakerRightOnly,
        ];
        for (index, expected) in routes.into_iter().enumerate() {
            let mut raw = vec![0_u8; 47];
            raw[5] = 0x64;
            raw[6] = 0x40;
            raw[7] = u8::try_from(index).unwrap() << 4;
            raw[37] = 0xfa;
            assert!(matches!(
                decode_dualsense_hid_output(Some(2), raw.clone()),
                DualSenseHidOutput::UsbOutput {
                    audio_path: None,
                    speaker_volume: None,
                    microphone_volume: None,
                    speaker_preamp: None,
                    ..
                }
            ));
            raw[0] = 0xe0;
            raw[1] = 0x80;
            let DualSenseHidOutput::UsbOutput {
                audio_path,
                speaker_volume,
                microphone_volume,
                speaker_preamp,
                raw: retained,
                ..
            } = decode_dualsense_hid_output(Some(2), raw.clone())
            else {
                panic!()
            };
            assert_eq!(audio_path, Some(expected));
            assert_eq!(speaker_volume, Some(0x64));
            assert_eq!(microphone_volume, Some(0x40));
            assert_eq!(speaker_preamp, Some(2));
            assert_eq!(retained, raw);
        }
    }

    #[test]
    fn rumble_only_output_does_not_claim_a_lightbar_or_mute_led_update() {
        let mut raw = vec![0_u8; 47];
        raw[0] = 0x01; // compatible vibration is the only valid field
        raw[2] = 0x55;
        raw[3] = 0x66;
        raw[44..47].copy_from_slice(&[0, 0, 0]);
        assert!(matches!(
            decode_dualsense_hid_output(Some(0x02), raw),
            DualSenseHidOutput::UsbOutput {
                right_motor: Some(0x55),
                left_motor: Some(0x66),
                mute_button_led: None,
                player_leds: None,
                lightbar_rgb: None,
                ..
            }
        ));
    }

    #[test]
    fn output_without_a_vibration_valid_flag_does_not_claim_rumble() {
        let mut raw = vec![0_u8; 47];
        raw[2] = 0x55;
        raw[3] = 0x66;
        assert!(matches!(
            decode_dualsense_hid_output(Some(0x02), raw),
            DualSenseHidOutput::UsbOutput {
                right_motor: None,
                left_motor: None,
                ..
            }
        ));
    }

    #[test]
    fn v2_vibration_uses_the_dualsense_valid_flag2_offset() {
        let mut raw = vec![0_u8; 47];
        raw[2] = 0x55;
        raw[3] = 0x66;
        raw[38] = 0x04;
        assert!(matches!(
            decode_dualsense_hid_output(Some(0x02), raw),
            DualSenseHidOutput::UsbOutput {
                valid_flag2: 0x04,
                right_motor: Some(0x55),
                left_motor: Some(0x66),
                ..
            }
        ));
    }

    proptest! {
        #[test]
        fn touch_constructor_accepts_exact_native_domain(id in any::<u8>(), x in 0_u16..=1919, y in 0_u16..=941) {
            let contact = DualSenseTouchContact::new(id, x, y).expect("in range");
            prop_assert_eq!(contact.x(), x);
            prop_assert_eq!(contact.y(), y);
        }
    }
}
