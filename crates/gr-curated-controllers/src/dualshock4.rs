//! `DualShock 4` USB HID-Gyro controller, modelled from `OpenPuck`'s PC mode.
mod bluetooth;
#[cfg(test)]
mod evdev;
mod worker_state;

use crate::{BatteryState, CreationOptions, common};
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
use gr_controller_wire::{DUALSHOCK4_USB_DESCRIPTOR, dualshock4_feature_responses};
use gr_realization_api::{
    ControllerId, EvdevEvent, NativeAbsoluteAxis, NativeControllerRealization,
    NativeDeviceIdentity, NativeDummyHcdRealization, NativeEvdevRealization, NativeHidRealization,
    NativeHidReportKey, ProviderError, ProviderFrame, ProviderRequirements, RawReverseEvent,
    RealizationSelection, RealizationSessionId, RealizationTarget, RealizationTargetSet,
};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualShock4Axis(u8);
impl DualShock4Axis {
    #[must_use]
    pub const fn new(raw: u8) -> Self {
        Self(raw)
    }
    #[must_use]
    pub const fn raw(self) -> u8 {
        self.0
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualShock4Trigger(u8);
impl DualShock4Trigger {
    #[must_use]
    pub const fn new(raw: u8) -> Self {
        Self(raw)
    }
    #[must_use]
    pub const fn raw(self) -> u8 {
        self.0
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualShock4MotionSample {
    pub accelerometer: [i16; 3],
    pub gyroscope: [i16; 3],
}
/// One native `DualShock 4` touch contact in the 1920×942 touch-surface domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualShock4TouchContact {
    id: u8,
    x: u16,
    y: u16,
}
impl DualShock4TouchContact {
    pub fn new(id: u8, x: u16, y: u16) -> Result<Self, ControlError> {
        if x > 1919 {
            return Err(ControlError::ValueOutOfRange {
                control: "dualshock4 touch x",
                value: u32::from(x),
                maximum: 1919,
            });
        }
        if y > 941 {
            return Err(ControlError::ValueOutOfRange {
                control: "dualshock4 touch y",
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DualShock4TouchSlot {
    First,
    Second,
}
impl DualShock4TouchSlot {
    const fn index(self) -> usize {
        match self {
            Self::First => 0,
            Self::Second => 1,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DualShock4Control {
    Cross,
    Circle,
    Square,
    Triangle,

    L1,
    R1,
    Share,
    Options,
    PlayStation,
    TouchpadClick,
    LeftStickPress,
    RightStickPress,
}

/// Caller-owned native input levels. Battery and protocol clocks are separate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DualShock4Inputs {
    face: [bool; 4],
    dpad: [bool; 4],
    left: (DualShock4Axis, DualShock4Axis),
    right: (DualShock4Axis, DualShock4Axis),
    triggers: (DualShock4Trigger, DualShock4Trigger),
    buttons: [bool; 8],
    touches: [Option<DualShock4TouchContact>; 2],
    motion: DualShock4MotionSample,
}
impl Default for DualShock4Inputs {
    fn default() -> Self {
        Self {
            face: [false; 4],
            dpad: [false; 4],
            left: (DualShock4Axis(128), DualShock4Axis(128)),
            right: (DualShock4Axis(128), DualShock4Axis(128)),
            triggers: (DualShock4Trigger(0), DualShock4Trigger(0)),
            buttons: [false; 8],
            touches: [None, None],
            motion: DualShock4MotionSample {
                accelerometer: [0; 3],
                gyroscope: [0; 3],
            },
        }
    }
}
const fn motion_targets() -> RealizationTargetSet {
    RealizationTargetSet::new(&[
        RealizationTarget::LINUX_UHID_USB,
        RealizationTarget::LINUX_UHID_BLUETOOTH,
        RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
        RealizationTarget::LINUX_USBIP_USB_AUDIO,
    ])
}

impl DualShock4Inputs {
    #[must_use]
    pub const fn motion(&self) -> DualShock4MotionSample {
        self.motion
    }
    #[must_use]
    pub const fn left_stick(&self) -> (DualShock4Axis, DualShock4Axis) {
        self.left
    }
    #[must_use]
    pub const fn right_stick(&self) -> (DualShock4Axis, DualShock4Axis) {
        self.right
    }
    #[must_use]
    pub const fn triggers(&self) -> (DualShock4Trigger, DualShock4Trigger) {
        self.triggers
    }
    #[must_use]
    pub const fn touch(&self, slot: DualShock4TouchSlot) -> Option<DualShock4TouchContact> {
        self.touches[slot.index()]
    }
    /// Current accepted value of a controller-native button.
    #[must_use]
    pub const fn native_pressed(&self, control: DualShock4Control) -> bool {
        match control {
            DualShock4Control::Cross => self.face[0],
            DualShock4Control::Circle => self.face[1],
            DualShock4Control::Square => self.face[2],
            DualShock4Control::Triangle => self.face[3],
            DualShock4Control::L1 => self.buttons[0],
            DualShock4Control::R1 => self.buttons[1],
            DualShock4Control::Share => self.buttons[2],
            DualShock4Control::Options => self.buttons[3],
            DualShock4Control::PlayStation => self.buttons[4],
            DualShock4Control::TouchpadClick => self.buttons[5],
            DualShock4Control::LeftStickPress => self.buttons[6],
            DualShock4Control::RightStickPress => self.buttons[7],
        }
    }
    /// Current accepted D-pad direction, before realization-specific encoding.
    #[must_use]
    pub const fn dpad_pressed(&self, direction: gr_controller_contract::DpadDirection) -> bool {
        self.dpad[common::dpad_index(direction)]
    }
    /// Current accepted spatial face button, independent of printed labels.
    #[must_use]
    pub const fn face_pressed(&self, button: gr_controller_contract::FaceButton) -> bool {
        self.face[common::face_index(button)]
    }
    /// Set both sticks in the family's native units.
    pub fn set_sticks(
        &mut self,
        left: (DualShock4Axis, DualShock4Axis),
        right: (DualShock4Axis, DualShock4Axis),
    ) {
        self.left = left;
        self.right = right;
    }
    /// Set both triggers in the family's native units.
    pub fn set_triggers(&mut self, left: DualShock4Trigger, right: DualShock4Trigger) {
        self.triggers = (left, right);
    }
    /// Set or clear an independent touch slot.
    pub fn set_touch(
        &mut self,
        slot: DualShock4TouchSlot,
        contact: Option<DualShock4TouchContact>,
    ) {
        self.touches[slot.index()] = contact;
    }
    /// Set the motion sample in native units.
    pub fn set_motion(&mut self, motion: DualShock4MotionSample) {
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
    pub fn set_native(&mut self, control: DualShock4Control, pressed: bool) {
        match control {
            DualShock4Control::Cross => self.face[0] = pressed,
            DualShock4Control::Circle => self.face[1] = pressed,
            DualShock4Control::Square => self.face[2] = pressed,
            DualShock4Control::Triangle => self.face[3] = pressed,
            DualShock4Control::L1 => self.buttons[0] = pressed,
            DualShock4Control::R1 => self.buttons[1] = pressed,
            DualShock4Control::Share => self.buttons[2] = pressed,
            DualShock4Control::Options => self.buttons[3] = pressed,
            DualShock4Control::PlayStation => self.buttons[4] = pressed,
            DualShock4Control::TouchpadClick => self.buttons[5] = pressed,
            DualShock4Control::LeftStickPress => self.buttons[6] = pressed,
            DualShock4Control::RightStickPress => self.buttons[7] = pressed,
        }
    }
}
/// Accepted battery metadata and controller-owned motion/contact clocks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DualShock4Status {
    battery: BatteryState,
    sequence: u8,
    sensor_timestamp: u16,
    touch_sequence: u8,
}
impl DualShock4Status {
    #[must_use]
    pub const fn battery(self) -> BatteryState {
        self.battery
    }
    /// Accepted motion sequence; transport cadence may maintain its own sequence.
    #[must_use]
    pub const fn sequence(self) -> u8 {
        self.sequence
    }
    /// Accepted sensor timestamp in native 5.33-microsecond units.
    #[must_use]
    pub const fn sensor_timestamp(self) -> u16 {
        self.sensor_timestamp
    }
    /// Accepted touch packet sequence, including last-contact release.
    #[must_use]
    pub const fn touch_sequence(self) -> u8 {
        self.touch_sequence
    }
}
/// Supporting runtime/worker state. Applications edit `DualShock4Inputs`.
#[doc(hidden)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DualShock4SessionState {
    inputs: DualShock4Inputs,
    status: DualShock4Status,
}
impl DualShock4SessionState {
    #[must_use]
    pub const fn inputs(&self) -> &DualShock4Inputs {
        &self.inputs
    }
    #[must_use]
    pub const fn status(&self) -> DualShock4Status {
        self.status
    }
    fn transition_inputs(&mut self, previous: &Self) {
        self.status = previous.status;
        self.advance_input_timing(previous.inputs.motion, previous.inputs.touches);
    }

    fn advance_input_timing(
        &mut self,
        previous_motion: DualShock4MotionSample,
        previous_touches: [Option<DualShock4TouchContact>; 2],
    ) {
        let previous_touch_sequence = self.status.touch_sequence;
        if self.inputs.motion != previous_motion {
            advance_ds4_timing(self);
        }
        // Motion already advances the touch packet when a contact is active.
        if self.inputs.touches != previous_touches
            && self.status.touch_sequence == previous_touch_sequence
        {
            self.status.touch_sequence = self.status.touch_sequence.wrapping_add(1);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualShock4Surface {
    common: ControllerSurface,
}
impl ControllerSurfaceInfo for DualShock4Surface {
    fn common_surface(&self) -> &ControllerSurface {
        &self.common
    }
}
impl DualShock4Surface {
    #[must_use]
    pub const fn common(&self) -> &ControllerSurface {
        &self.common
    }
}
static DIGITAL: [DigitalControlSurface; 14] = [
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
        control: "share",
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
        control: "touch-tracking-id",
        event_code: 57,
        minimum: -1,
        maximum: 127,
        neutral: -1,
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
];
static NATIVE_OUTPUT_KINDS: &[OutputKind] = &[
    OutputKind::Rumble {
        motors: &[MotorRole::Left, MotorRole::Right],
    },
    OutputKind::Led { kind: LedKind::Rgb },
];
static EVDEV_OUTPUT_KINDS: &[OutputKind] = &[OutputKind::Rumble {
    motors: &[MotorRole::Strong, MotorRole::Weak],
}];
static OUTPUTS: [OutputSurface; 1] = [OutputSurface {
    name: "dualshock4-rumble",
    event_type: 0,
    event_code: 5,
}];
static HID_OUTPUTS: [OutputSurface; 2] = [
    OUTPUTS[0],
    OutputSurface {
        name: "RGB lightbar",
        event_type: 0,
        event_code: 5,
    },
];
static RESTRICTIONS: [TargetRestriction; 1] = [TargetRestriction {
    feature: "physical-device fidelity",
    reason: "OpenPuck-derived USB HID-Gyro protocol requires external-device comparison",
}];
static BT_RESTRICTIONS: [TargetRestriction; 2] = [
    TargetRestriction {
        feature: "Bluetooth device fidelity",
        reason: "Bluetooth-bus UHID is a synthetic local HID node; radio, pairing and retail descriptor/timing equivalence are not provided",
    },
    TargetRestriction {
        feature: "Bluetooth audio",
        reason: "Bluetooth-bus UHID has no PCM audio transport, headset or speaker endpoint; audio is reserved for other realizations",
    },
];
static EVDEV_RESTRICTIONS: [TargetRestriction; 6] = [
    TargetRestriction {
        feature: "touch companion",
        reason: "evdev exposes associated touch contacts separately so udev classifies the primary device as a gamepad; SDL gamepad touch APIs do not consume this companion",
    },
    common::FEEDBACK_RESTRICTION,
    TargetRestriction {
        feature: "motion",
        reason: "evdev has no faithful DualShock 4 IMU presentation",
    },
    TargetRestriction {
        feature: "battery reporting",
        reason: "uinput cannot create the physical DualShock 4 power-supply device",
    },
    TargetRestriction {
        feature: "RGB lightbar",
        reason: "generic evdev LEDs cannot faithfully express DualShock 4 RGB reports",
    },
    RESTRICTIONS[0],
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
static INPUT_AUXILIARY: [AuxiliaryButtonInput; 3] = [
    AuxiliaryButtonInput {
        id: InputControlId::new("share"),
        label: "Share",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("options"),
        label: "Options",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("playstation"),
        label: "PlayStation",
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
static EVDEV_SURFACE: DualShock4Surface = DualShock4Surface {
    common: gr_controller_contract::construction::ControllerSurfaceSpec {
        target: RealizationTarget::LINUX_UINPUT,
        validation_status: RealizationValidationStatus::HostValidated,
        digital_controls: &DIGITAL,
        axes: &AXES,
        outputs: &common::CONVENTIONAL_RUMBLE,
        output_kinds: EVDEV_OUTPUT_KINDS,
        restrictions: &EVDEV_RESTRICTIONS,
        input_topology: &INPUT_TOPOLOGY,
    }
    .build(),
};
static HID_SURFACE: DualShock4Surface = DualShock4Surface {
    common: gr_controller_contract::construction::ControllerSurfaceSpec {
        target: RealizationTarget::LINUX_UHID_USB,
        validation_status: RealizationValidationStatus::ResearchBacked,
        digital_controls: &DIGITAL,
        axes: &AXES,
        outputs: &HID_OUTPUTS,
        output_kinds: NATIVE_OUTPUT_KINDS,
        restrictions: &RESTRICTIONS,
        input_topology: &INPUT_TOPOLOGY_WITH_MOTION,
    }
    .build(),
};
static BT_SURFACE: DualShock4Surface = DualShock4Surface {
    common: gr_controller_contract::construction::ControllerSurfaceSpec {
        target: RealizationTarget::LINUX_UHID_BLUETOOTH,
        validation_status: RealizationValidationStatus::ResearchBacked,
        digital_controls: &DIGITAL,
        axes: &AXES,
        outputs: &HID_OUTPUTS,
        output_kinds: NATIVE_OUTPUT_KINDS,
        restrictions: &BT_RESTRICTIONS,
        input_topology: &INPUT_TOPOLOGY_WITH_MOTION,
    }
    .build(),
};
static RETAINED_DUMMY: [TargetRestriction; 3] = [
    RESTRICTIONS[0],
    crate::retained::DUMMY_RESTRICTION,
    common::DUMMY_JOURNAL_RESTRICTION,
];
static USBIP_RESTRICTIONS: [TargetRestriction; 2] =
    [RESTRICTIONS[0], common::USBIP_JOURNAL_RESTRICTION];
static USB_SURFACE: DualShock4Surface = DualShock4Surface {
    common: gr_controller_contract::construction::ControllerSurfaceSpec {
        target: RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
        validation_status: RealizationValidationStatus::ResearchBacked,
        digital_controls: &DIGITAL,
        axes: &AXES,
        outputs: &HID_OUTPUTS,
        output_kinds: NATIVE_OUTPUT_KINDS,
        restrictions: &RETAINED_DUMMY,
        input_topology: &INPUT_TOPOLOGY_WITH_MOTION,
    }
    .build(),
};
static USBIP_SURFACE: DualShock4Surface = DualShock4Surface {
    common: gr_controller_contract::construction::ControllerSurfaceSpec {
        target: RealizationTarget::LINUX_USBIP_USB_AUDIO,
        validation_status: RealizationValidationStatus::ResearchBacked,
        digital_controls: &DIGITAL,
        axes: &AXES,
        outputs: &HID_OUTPUTS,
        output_kinds: NATIVE_OUTPUT_KINDS,
        restrictions: &USBIP_RESTRICTIONS,
        input_topology: &INPUT_TOPOLOGY_WITH_MOTION,
    }
    .build(),
};

#[derive(Clone, Default)]
pub struct DualShock4Definition {
    bluetooth: bool,
    device_data: Option<DualShock4DeviceData>,
}
impl DualShock4Definition {
    pub(crate) const fn bluetooth() -> Self {
        Self {
            bluetooth: true,
            device_data: None,
        }
    }
    #[cfg(test)]
    pub(crate) const fn configured(device_data: DualShock4DeviceData) -> Self {
        Self {
            bluetooth: false,
            device_data: Some(device_data),
        }
    }
}
impl RealizationControllerDefinition for DualShock4Definition {
    fn controller_id(&self) -> ControllerId {
        ControllerId::new("virtualgamepad.dualshock4")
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
                target: RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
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
impl TargetAwareControllerDriver for DualShock4Definition {
    type State = DualShock4SessionState;
    type Frame = ProviderFrame;
    fn neutral_state(&self) -> Self::State {
        DualShock4SessionState::default()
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
        // The DS4 evdev tracking ID range also ends at 127.
        common::validate_touch_ids(
            state
                .inputs
                .touches
                .into_iter()
                .flatten()
                .map(DualShock4TouchContact::id),
        )?;
        if state.inputs.motion != DualShock4Inputs::default().motion {
            common::require_input_target(selection.target, motion_targets())?;
        }
        Ok(())
    }
    fn encode(
        &self,
        selection: RealizationSelection,
        state: &Self::State,
    ) -> Result<ProviderFrame, ControlError> {
        if selection.target == RealizationTarget::LINUX_UINPUT {
            return Ok(ds4_evdev_frame(state));
        }
        let frame = ds4_frame(state);
        if selection.target == RealizationTarget::LINUX_UHID_BLUETOOTH {
            return Ok(bluetooth::full_frame(state));
        }
        if selection.target == RealizationTarget::LINUX_UHID_USB {
            let ProviderFrame::HidInput {
                report_id: Some(id),
                bytes,
            } = frame
            else {
                unreachable!()
            };
            Ok(ProviderFrame::HidInput {
                report_id: Some(id),
                bytes,
            })
        } else {
            let ProviderFrame::HidInput {
                report_id: Some(report_id),
                bytes,
            } = frame
            else {
                unreachable!("DualShock 4 USB reports are numbered")
            };
            let mut wire = Vec::with_capacity(bytes.len() + 1);
            wire.push(report_id);
            wire.extend_from_slice(&bytes);
            Ok(ProviderFrame::DummyHcdInput(wire))
        }
    }
}
fn ds4_evdev_frame(state: &DualShock4SessionState) -> ProviderFrame {
    let mut events = Vec::with_capacity(31);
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
    for (code, value) in [
        (0, i32::from(state.inputs.left.0.raw())),
        (1, i32::from(state.inputs.left.1.raw())),
        (2, i32::from(state.inputs.triggers.0.raw())),
        (3, i32::from(state.inputs.right.0.raw())),
        (4, i32::from(state.inputs.right.1.raw())),
        (5, i32::from(state.inputs.triggers.1.raw())),
        (
            16,
            i32::from(state.inputs.dpad[3]) - i32::from(state.inputs.dpad[2]),
        ),
        (
            17,
            i32::from(state.inputs.dpad[1]) - i32::from(state.inputs.dpad[0]),
        ),
    ] {
        events.push(EvdevEvent {
            event_type: common::EV_ABS,
            code,
            value,
        });
    }
    for (slot, contact) in state.inputs.touches.into_iter().enumerate() {
        events.push(EvdevEvent {
            event_type: common::EV_ABS,
            code: 47, // ABS_MT_SLOT
            value: i32::try_from(slot).expect("two DS4 touch slots fit i32"),
        });
        events.push(EvdevEvent {
            event_type: common::EV_ABS,
            code: 57, // ABS_MT_TRACKING_ID
            value: contact.map_or(-1, |contact| i32::from(contact.id())),
        });
        if let Some(contact) = contact {
            events.extend([
                EvdevEvent {
                    event_type: common::EV_ABS,
                    code: 53, // ABS_MT_POSITION_X
                    value: i32::from(contact.x()),
                },
                EvdevEvent {
                    event_type: common::EV_ABS,
                    code: 54, // ABS_MT_POSITION_Y
                    value: i32::from(contact.y()),
                },
            ]);
        }
    }
    events.push(EvdevEvent {
        event_type: common::EV_KEY,
        code: 330, // BTN_TOUCH
        value: i32::from(state.inputs.touches.iter().any(Option::is_some)),
    });
    events.push(EvdevEvent {
        event_type: common::EV_SYN,
        code: common::SYN_REPORT,
        value: 0,
    });
    ProviderFrame::Evdev(events)
}
fn hat(d: [bool; 4]) -> u8 {
    match (d[0], d[1], d[2], d[3]) {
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
fn ds4_frame(state: &DualShock4SessionState) -> ProviderFrame {
    let mut b = vec![0; 63];
    b[..4].copy_from_slice(&[
        state.inputs.left.0.raw(),
        state.inputs.left.1.raw(),
        state.inputs.right.0.raw(),
        state.inputs.right.1.raw(),
    ]);
    b[4] = hat(state.inputs.dpad)
        | (u8::from(state.inputs.face[2]) << 4)
        | (u8::from(state.inputs.face[0]) << 5)
        | (u8::from(state.inputs.face[1]) << 6)
        | (u8::from(state.inputs.face[3]) << 7);
    b[5] = u8::from(state.inputs.buttons[0])
        | (u8::from(state.inputs.buttons[1]) << 1)
        | (u8::from(state.inputs.triggers.0.raw() != 0) << 2)
        | (u8::from(state.inputs.triggers.1.raw() != 0) << 3)
        | (u8::from(state.inputs.buttons[2]) << 4)
        | (u8::from(state.inputs.buttons[3]) << 5)
        | (u8::from(state.inputs.buttons[6]) << 6)
        | (u8::from(state.inputs.buttons[7]) << 7);
    b[6] = (state.status.sequence << 4)
        | u8::from(state.inputs.buttons[4])
        | (u8::from(state.inputs.buttons[5]) << 1);
    b[7] = state.inputs.triggers.0.raw();
    b[8] = state.inputs.triggers.1.raw();
    b[9..11].copy_from_slice(&state.status.sensor_timestamp.to_le_bytes());
    for (i, v) in [
        state.inputs.motion.gyroscope[0],
        state.inputs.motion.gyroscope[2],
        state.inputs.motion.gyroscope[1].wrapping_neg(),
    ]
    .into_iter()
    .enumerate()
    {
        b[12 + i * 2..14 + i * 2].copy_from_slice(&v.to_le_bytes());
    }
    for (i, v) in state.inputs.motion.accelerometer.into_iter().enumerate() {
        b[18 + i * 2..20 + i * 2].copy_from_slice(&v.to_le_bytes());
    }
    // A zero count means "no update", not "all contacts released" to the host.
    b[32] = 1;
    b[33] = state.status.touch_sequence;
    encode_ds4_touches(&mut b[34..42], state.inputs.touches);
    b[29] = 0x1b;
    ProviderFrame::HidInput {
        report_id: Some(1),
        bytes: b,
    }
}
fn encode_ds4_touches(bytes: &mut [u8], touches: [Option<DualShock4TouchContact>; 2]) {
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

fn advance_ds4_timing(state: &mut DualShock4SessionState) {
    state.status.sequence = state.status.sequence.wrapping_add(1);
    // 4 ms at 5.33 µs/tick. This matches the motion worker cadence and lets
    // hid-playstation produce monotonically timed samples.
    state.status.sensor_timestamp = state.status.sensor_timestamp.wrapping_add(750);
    if state.inputs.touches.iter().any(Option::is_some) {
        state.status.touch_sequence = state.status.touch_sequence.wrapping_add(1);
    }
}

#[cfg(test)]
fn features(identity: [u8; 6]) -> BTreeMap<NativeHidReportKey, Vec<u8>> {
    features_with_data(identity, None)
}
fn features_with_data(
    identity: [u8; 6],
    data: Option<DualShock4DeviceData>,
) -> BTreeMap<NativeHidReportKey, Vec<u8>> {
    const F: u8 = 0;
    let data = data.unwrap_or_default();
    dualshock4_feature_responses(identity)
        .into_iter()
        .map(|(report_id, bytes)| match report_id {
            0x02 => (report_id, data.calibration.to_vec()),
            0xa3 => (report_id, data.firmware.to_vec()),
            _ => (report_id, bytes),
        })
        .map(|(report_id, bytes)| {
            (
                NativeHidReportKey {
                    report_id,
                    report_type: F,
                },
                bytes,
            )
        })
        .collect()
}
fn bluetooth_features(identity: [u8; 6]) -> BTreeMap<NativeHidReportKey, Vec<u8>> {
    bluetooth::features(identity)
        .into_iter()
        .map(|(report_id, bytes)| {
            (
                NativeHidReportKey {
                    report_id,
                    report_type: 0,
                },
                bytes,
            )
        })
        .collect()
}
fn hid(_session: RealizationSessionId) -> NativeControllerRealization {
    NativeControllerRealization::Uhid(NativeHidRealization {
        target: RealizationTarget::LINUX_UHID_USB,
        bus_type: 3,
        // Match the product name advertised by a physical DS4 and OpenPuck.
        device_name: "Wireless Controller".into(),
        // `common::create` appends a compact creation identity exactly once.
        physical_path: "virtualgamepad/uhid/dualshock4".into(),
        unique_id: "virtualgamepad-dualshock4".into(),
        identity: NativeDeviceIdentity {
            vendor_id: 0x054c,
            product_id: 0x05c4,
            version: 0x0120,
        },
        descriptor: DUALSHOCK4_USB_DESCRIPTOR.to_vec(),
        numbered_input_reports: true,
        numbered_output_reports: true,
        numbered_feature_reports: true,
    })
}
fn evdev_realization() -> NativeControllerRealization {
    NativeControllerRealization::Evdev(NativeEvdevRealization {
        bus_type: 0x03,
        physical_path: None,
        device_name: "Wireless Controller".into(),
        identity: NativeDeviceIdentity {
            vendor_id: 0x054c,
            product_id: 0x05c4,
            version: 0x0120,
        },
        event_codes: vec![common::EV_KEY, common::EV_ABS, common::EV_FF],
        key_codes: DIGITAL
            .iter()
            .map(|control| control.event_code)
            .chain([330]) // BTN_TOUCH
            .collect(),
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
pub struct DualShock4Controller(
    common::ControllerSession<DualShock4Definition>,
    DualShock4DeviceData,
);
impl DualShock4Controller {
    /// Exact validated calibration and firmware for this instance, after close too.
    #[must_use]
    pub const fn device_data(&self) -> &DualShock4DeviceData {
        &self.1
    }
    /// Pairing identity of a local USB/UHID session, if available.
    #[must_use]
    pub fn identity(&self) -> Option<DualShock4Identity> {
        self.0.hid_identity().map(DualShock4Identity)
    }

    /// Latest accepted host values and revision, retained after close.
    /// USB worker snapshots refresh during service and orderly close.
    pub fn host_outputs(&self) -> Result<crate::retained::DualShock4OutputState, ControlError> {
        self.0.retained_outputs()
    }

    crate::host_output::journal_reads!(0, DualShock4HostCommand);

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
    pub const fn inputs(&self) -> &DualShock4Inputs {
        &self.0.state().inputs
    }
    /// Accepted battery metadata and controller-owned motion/contact clocks.
    #[must_use]
    pub const fn status(&self) -> DualShock4Status {
        self.0.state().status
    }
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.0.is_dirty()
    }
    #[must_use]
    pub fn surface(&self) -> &'static DualShock4Surface {
        match self.0.selection().target {
            RealizationTarget::LINUX_UINPUT => &EVDEV_SURFACE,
            RealizationTarget::LINUX_UHID_USB => &HID_SURFACE,
            RealizationTarget::LINUX_UHID_BLUETOOTH => &BT_SURFACE,
            RealizationTarget::LINUX_USBIP_USB_AUDIO => &USBIP_SURFACE,
            _ => &USB_SURFACE,
        }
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
        edit: impl FnOnce(&mut DualShock4Inputs) -> Result<(), ControlError>,
    ) -> Result<(), ControlError> {
        self.0.edit_inputs(|state| edit(&mut state.inputs))
    }
    /// Replace the complete native input state as one validated edit.
    /// Call `commit()` to deliver it. Protocol counters are session-owned.
    ///
    /// # Errors
    /// Returns a control error if the session is closed or the snapshot cannot
    /// be represented by the selected realization.
    pub fn set_inputs(&mut self, state: DualShock4Inputs) -> Result<(), ControlError> {
        self.edit_inputs(|current| {
            *current = state;
            Ok(())
        })
    }
    pub fn set_digital(&mut self, u: DigitalControlUpdate) -> Result<(), ControlError> {
        self.0.apply_digital(u)
    }
    pub fn set_native(&mut self, c: DualShock4Control, p: bool) -> Result<(), ControlError> {
        self.edit_inputs(|s| {
            s.set_native(c, p);
            Ok(())
        })
    }
    pub fn set_left_stick(
        &mut self,
        x: DualShock4Axis,
        y: DualShock4Axis,
    ) -> Result<(), ControlError> {
        self.edit_inputs(|s| {
            s.left = (x, y);
            Ok(())
        })
    }
    pub fn set_right_stick(
        &mut self,
        x: DualShock4Axis,
        y: DualShock4Axis,
    ) -> Result<(), ControlError> {
        self.edit_inputs(|s| {
            s.right = (x, y);
            Ok(())
        })
    }
    pub fn set_triggers(
        &mut self,
        l: DualShock4Trigger,
        r: DualShock4Trigger,
    ) -> Result<(), ControlError> {
        self.edit_inputs(|s| {
            s.set_triggers(l, r);
            Ok(())
        })
    }
    pub fn set_motion(&mut self, m: DualShock4MotionSample) -> Result<(), ControlError> {
        let target = self.0.selection().target;
        self.edit_inputs(|state| {
            common::require_input_target(target, motion_targets())?;
            state.set_motion(m);
            Ok(())
        })
    }
    pub fn set_touch(
        &mut self,
        slot: DualShock4TouchSlot,
        contact: Option<DualShock4TouchContact>,
    ) -> Result<(), ControlError> {
        self.edit_inputs(|state| {
            state.set_touch(slot, contact);
            Ok(())
        })
    }
    /// Release inputs as one accepted edit; call `commit()` to deliver it.
    /// Preserves identity, battery metadata and host outputs. Changed inputs advance clocks.
    pub fn neutralize(&mut self) -> Result<(), ControlError> {
        self.0.neutralize()
    }
    /// Requested component labels and the cached creation-time host observation.
    #[must_use]
    pub fn association(&self) -> &crate::ControllerAssociation {
        self.0.association()
    }

    /// Current transport and retained cleanup diagnostics.
    pub fn provider_diagnostics(&mut self) -> gr_realization_api::ProviderDiagnostics {
        self.0.diagnostics()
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
                advance_ds4_timing(state);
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
        callback: &mut dyn FnMut(DualShock4OutputEvent),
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
        callback: &mut dyn FnMut(DualShock4OutputEvent),
    ) -> Result<(), ProviderError> {
        self.0
            .with_sink(|sink| sink.drain(&mut |event| callback(DualShock4OutputEvent::from(event))))
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DualShock4OutputEvent {
    ForceFeedback(gr_realization_api::ForceFeedbackEvent),
    ProviderEvent(Vec<EvdevEvent>),
    HidLifecycle(gr_hid::Lifecycle),
    HidOutput(DualShock4HidOutput),
    HostRequest {
        request_id: u32,
        report_id: u8,
        report_type: u8,
    },
    Other,
}
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DualShock4HidOutput {
    UsbOutput {
        raw: Vec<u8>,
        right_motor: u8,
        left_motor: u8,
        /// Present only when the host enables the RGB lightbar update.
        lightbar_rgb: Option<[u8; 3]>,
        /// Host-requested on/off durations, in centiseconds (10 ms); absent if not updated.
        blink: Option<[u8; 2]>,
    },
    /// Accepted Bluetooth 0x11 effects with source-derived CRC and validity flags.
    BluetoothOutput {
        raw: Vec<u8>,
        right_motor: u8,
        left_motor: u8,
        lightbar_rgb: Option<[u8; 3]>,
        /// Host-requested on/off durations, in centiseconds (10 ms); absent if not updated.
        blink: Option<[u8; 2]>,
    },
    Unknown {
        report_id: Option<u8>,
        raw: Vec<u8>,
    },
}
/// Validated native `DualShock 4` effect fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DualShock4HostCommand {
    pub valid_flags: u8,
    pub motors: Option<[u8; 2]>,
    pub lightbar_rgb: Option<[u8; 3]>,
    pub blink: Option<[u8; 2]>,
}
fn journal_command(
    retained: &crate::retained::DualShock4OutputState,
    report: &gr_hid::Report,
) -> (DualShock4HostCommand, Option<u64>) {
    let bytes = report.payload();
    let bytes = if report.id() == Some(0x11) {
        &bytes[2..]
    } else {
        bytes
    };
    let flags = bytes[0];
    (
        DualShock4HostCommand {
            valid_flags: flags,
            motors: (flags & 1 != 0).then(|| [bytes[4], bytes[3]]),
            lightbar_rgb: (flags & 2 != 0).then(|| [bytes[5], bytes[6], bytes[7]]),
            blink: (flags & 4 != 0).then(|| [bytes[8], bytes[9]]),
        },
        Some(retained.revision),
    )
}
fn decode_ds4_hid_output(report_id: Option<u8>, raw: Vec<u8>) -> DualShock4HidOutput {
    if report_id == Some(0x05) && raw.len() >= 5 {
        return DualShock4HidOutput::UsbOutput {
            right_motor: raw[3],
            left_motor: raw[4],
            lightbar_rgb: if raw[0] & 2 != 0 {
                raw.get(5..8).map(|bytes| [bytes[0], bytes[1], bytes[2]])
            } else {
                None
            },
            blink: if raw[0] & 4 != 0 {
                raw.get(8..10).map(|bytes| [bytes[0], bytes[1]])
            } else {
                None
            },
            raw,
        };
    }
    if report_id == Some(0x11) && bluetooth::valid_output(&raw) {
        return DualShock4HidOutput::BluetoothOutput {
            right_motor: raw[5],
            left_motor: raw[6],
            lightbar_rgb: (raw[2] & 2 != 0).then(|| [raw[7], raw[8], raw[9]]),
            blink: (raw[2] & 4 != 0).then(|| [raw[10], raw[11]]),
            raw,
        };
    }
    DualShock4HidOutput::Unknown { report_id, raw }
}
impl From<RawReverseEvent> for DualShock4OutputEvent {
    fn from(value: RawReverseEvent) -> Self {
        match value {
            RawReverseEvent::ForceFeedback(event) => Self::ForceFeedback(event),
            RawReverseEvent::Evdev(events) => Self::ProviderEvent(events),
            RawReverseEvent::HidLifecycle(event) => Self::HidLifecycle(event),
            RawReverseEvent::HidOutput { report_id, bytes } => {
                Self::HidOutput(decode_ds4_hid_output(report_id, bytes))
            }
            RawReverseEvent::HidGetReportRequest {
                request_id,
                report_id,
                report_type,
            }
            | RawReverseEvent::HidSetReportRequest {
                request_id,
                report_id,
                report_type,
                ..
            } => Self::HostRequest {
                request_id,
                report_id,
                report_type,
            },
            _ => Self::Other,
        }
    }
}
/// Validated numbered USB calibration and firmware, without pairing identity.
///
/// Defaults are byte-stable synthetic reports, not captured physical-device data.
/// Bluetooth-framed reports are rejected rather than bypassing CRC verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualShock4DeviceData {
    calibration: [u8; 37],
    firmware: [u8; 49],
}
impl Default for DualShock4DeviceData {
    fn default() -> Self {
        let mut calibration = [0; 37];
        calibration[0] = 0x02;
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
        let mut firmware = [0; 49];
        firmware[0] = 0xa3;
        firmware[1] = 1;
        Self {
            calibration,
            firmware,
        }
    }
}
impl DualShock4DeviceData {
    /// Atomically validate two numbered USB feature reports.
    pub fn from_feature_reports(calibration: &[u8], firmware: &[u8]) -> std::io::Result<Self> {
        Self::default()
            .with_feature_report(0x02, calibration)?
            .with_feature_report(0xa3, firmware)
    }
    /// Validate one report without changing the original value on error.
    ///
    /// Address-bearing feature reports are not accepted. Identity is held
    /// separately by `DualShock4Identity`.
    pub fn with_feature_report(mut self, id: u8, bytes: &[u8]) -> std::io::Result<Self> {
        match id {
            0x02 => {
                let data = crate::sony_device_data::validate::<37>(id, bytes, 0x02)?;
                crate::sony_device_data::validate_motion(&data)?;
                self.calibration = data;
            }
            0xa3 => self.firmware = crate::sony_device_data::validate::<49>(id, bytes, 0xa3)?,
            _ => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "unsupported DualShock4 device-data feature report",
                ));
            }
        }
        Ok(self)
    }
    /// Read one exact validated feature report, never pairing data.
    #[must_use]
    pub fn feature_report(&self, id: u8) -> Option<&[u8]> {
        match id {
            0x02 => Some(&self.calibration),
            0xa3 => Some(&self.firmware),
            _ => None,
        }
    }
    /// Import a strict UTF-8 file selected by the caller at runtime.
    pub fn load_file(path: impl AsRef<std::path::Path>) -> std::io::Result<Self> {
        let (cal, fw) = crate::sony_device_data::load(path, 0x02, 0xa3, 37, 49)?;
        Self::from_feature_reports(&cal, &fw)
    }
    /// Write only calibration and firmware to a caller-selected file.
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
pub struct DualShock4Identity([u8; 6]);
impl DualShock4Identity {
    /// Generate identity from OS entropy. No provider is opened.
    pub fn generate() -> Result<Self, ProviderError> {
        common::creation_identity().map(Self)
    }
    /// Restore pairing-feature bytes with locally administered unicast flags.
    pub fn from_bytes(bytes: [u8; 6]) -> Result<Self, ProviderError> {
        common::validate_address(bytes, "DualShock4").map(Self)
    }
    #[must_use]
    pub const fn bytes(self) -> [u8; 6] {
        self.0
    }
    fn unique_id(self) -> String {
        let bytes = self.0;
        format!(
            "virtualgamepad-dualshock4-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]
        )
    }
}

/// Bind a pre-opened, unprivileged USB worker to the typed controller contract.
#[must_use]
pub fn create_dualshock4_usb_worker(
    bridge: Box<dyn common::WorkerBridge<DualShock4SessionState>>,
) -> DualShock4Controller {
    let selection = RealizationSelection {
        controller: ControllerId::new("virtualgamepad.dualshock4"),
        target: RealizationTarget::LINUX_USBIP_USB_AUDIO,
    };
    DualShock4Controller(
        common::ControllerSession::worker(DualShock4Definition::default(), selection, bridge),
        DualShock4DeviceData::default(),
    )
}

/// Family options for a new `DualShock4` session.
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct DualShock4Options {
    identity: Option<DualShock4Identity>,
    device_data: Option<DualShock4DeviceData>,
}

impl DualShock4Options {
    /// Supply validated per-instance calibration and firmware.
    #[must_use]
    pub const fn with_device_data(mut self, device_data: DualShock4DeviceData) -> Self {
        self.device_data = Some(device_data);
        self
    }
    /// Explicit caller data, or None for the synthetic baseline.
    #[must_use]
    pub const fn device_data(self) -> Option<DualShock4DeviceData> {
        self.device_data
    }

    /// Restore a caller-owned controller identity. Restoration is supported on USB- and Bluetooth-bus UHID. Pairing bytes and the UHID
    /// unique ID remain stable, and the physical path and session state are fresh.
    #[must_use]
    pub const fn with_identity(mut self, identity: DualShock4Identity) -> Self {
        self.identity = Some(identity);
        self
    }

    /// An explicitly supplied identity, if any.
    #[must_use]
    pub const fn identity(self) -> Option<DualShock4Identity> {
        self.identity
    }
}

/// Create an exact realization with fresh session state.
pub fn create_dualshock4(
    options: CreationOptions,
    family: DualShock4Options,
) -> Result<DualShock4Controller, ProviderError> {
    if matches!(
        options.target,
        RealizationTarget::LINUX_UHID_USB | RealizationTarget::LINUX_UHID_BLUETOOTH
    ) {
        common::require_linux_platform(options.target)?;
    }
    let identity = match (options.target, family.identity()) {
        (RealizationTarget::LINUX_UHID_BLUETOOTH, None) => Some(DualShock4Identity::generate()?),
        (_, supplied) => supplied,
    };
    let device_data = family.device_data().unwrap_or_default();
    let mut realization = match options.target {
        RealizationTarget::LINUX_UINPUT => evdev_realization(),
        RealizationTarget::LINUX_UHID_USB => hid(options.session),
        RealizationTarget::LINUX_UHID_BLUETOOTH => bluetooth::realization(),
        RealizationTarget::LINUX_DUMMY_HCD_USB_HID => {
            NativeControllerRealization::DummyHcd(NativeDummyHcdRealization {
                controller: gr_controller_wire::registry::ids::DUALSHOCK4,
            })
        }
        _ => {
            return Err(ProviderError::Unsupported {
                reason: "unknown deployment target".into(),
            });
        }
    };
    if let (Some(identity), NativeControllerRealization::Uhid(spec)) = (identity, &mut realization)
    {
        spec.unique_id = if options.target == RealizationTarget::LINUX_UHID_BLUETOOTH {
            // Linux renders the six USB pairing bytes in reverse wire order.
            // Preserve the exact controller-owned identity across bus choices.
            let mut bytes = identity.bytes();
            bytes.reverse();
            common::address_label(bytes)
        } else {
            identity.unique_id()
        };
    }
    let definition = if options.target == RealizationTarget::LINUX_UHID_BLUETOOTH {
        if family.device_data().is_some() {
            return Err(ProviderError::Unsupported {
                reason:
                    "caller-supplied DualShock 4 device data is unsupported on Bluetooth-bus UHID"
                        .into(),
            });
        }
        DualShock4Definition::bluetooth()
    } else {
        DualShock4Definition {
            bluetooth: false,
            device_data: family.device_data(),
        }
    };
    let mut c = common::create_restored(
        definition,
        realization,
        options,
        identity.map(DualShock4Identity::bytes),
    )?;
    if matches!(
        options.target,
        RealizationTarget::LINUX_UHID_USB
            | RealizationTarget::LINUX_UHID_BLUETOOTH
            | RealizationTarget::LINUX_DUMMY_HCD_USB_HID
    ) {
        c.commit().map_err(|e| ProviderError::Open {
            reason: e.to_string(),
        })?;
    }
    Ok(DualShock4Controller(c, device_data))
}
impl common::HidDriver for DualShock4Definition {
    type HostCommand = DualShock4HostCommand;
    const JOURNAL_LIMITS: Option<crate::host_output::FamilyJournalLimits> =
        Some(crate::host_output::FamilyJournalLimits {
            records: 128,
            bytes: 12288,
            record_bytes: 144,
            batch: 32,
            hid_wire_bytes: 78,
        });

    fn attach_journal(
        protocol: &mut Self::Hid,
        journal: crate::host_output::Journal<Self::HostCommand>,
    ) {
        protocol.attach_journal(journal, Some(journal_command));
    }

    fn transition_inputs(previous: &Self::State, next: &mut Self::State) {
        next.transition_inputs(previous);
    }
    fn open_native(
        &self,
        request: gr_realization_api::ProviderOpenRequest,
        association: &mut crate::ControllerAssociation,
    ) -> Result<Box<dyn gr_realization_api::NativeProviderSession>, gr_realization_api::ProviderError>
    {
        crate::sony_evdev::open_native(request, association)
    }
    fn neutralize_state(state: &mut Self::State) {
        state.inputs = DualShock4Inputs::default();
    }

    type Hid = common::SnapshotProtocol<
        DualShock4SessionState,
        crate::retained::DualShock4OutputState,
        DualShock4HostCommand,
    >;
    fn hid_identity(&self) -> Result<[u8; 6], ProviderError> {
        common::creation_identity()
    }
    fn hid_protocol(&self, _: RealizationSessionId, identity: [u8; 6]) -> Self::Hid {
        #[allow(clippy::cast_possible_truncation)] // Protocol counters wrap at their declared width.
        fn encode(state: &DualShock4SessionState, now: u64, sequence: u8) -> gr_hid::Report {
            let mut wire = state.clone();
            wire.status.sequence = sequence;
            wire.status.sensor_timestamp = ((now / 16).wrapping_mul(3)) as u16;
            wire.status.touch_sequence = sequence;
            common::logical_input(ds4_frame(&wire))
        }
        fn validate(report: &gr_hid::Report) -> Result<(), gr_hid::ReplyError> {
            if report.kind != gr_hid::ReportType::Output || report.id() != Some(5) {
                return Err(gr_hid::ReplyError::Unsupported);
            }
            if report.payload().len() != 31 {
                return Err(gr_hid::ReplyError::Invalid);
            }
            Ok(())
        }
        let encoder: fn(&DualShock4SessionState, u64, u8) -> gr_hid::Report = if self.bluetooth {
            bluetooth::minimal_report
        } else {
            encode
        };
        let validator: fn(&gr_hid::Report) -> Result<(), gr_hid::ReplyError> = if self.bluetooth {
            bluetooth::validate_output
        } else {
            validate
        };
        let responses = if self.bluetooth {
            bluetooth_features(identity)
        } else {
            features_with_data(identity, self.device_data)
        };
        let protocol = common::SnapshotProtocol::new(
            DualShock4SessionState::default(),
            encoder,
            validator,
            responses,
            [true; 3],
            Some(4000),
        );
        if self.bluetooth {
            protocol
                .with_feature_enhancement([0x02, 0x05], bluetooth::full_report)
                .reject_invalid_host_output()
        } else {
            protocol
        }
    }
}

/// Workspace test seam. Never opens a real provider or accepts runtime profiles.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub fn test_controller(
    session: Box<dyn gr_realization_api::NativeProviderSession>,
) -> Result<DualShock4Controller, ProviderError> {
    common::injected(DualShock4Definition::default(), session)
        .map(|session| DualShock4Controller(session, DualShock4DeviceData::default()))
}

impl crate::registry::ControllerFamily for DualShock4Definition {
    const SPEC: &'static crate::registry::FamilySpec = &gr_controller_wire::registry::DUALSHOCK4;
    const OUTPUT_KINDS: &'static [OutputKind] = NATIVE_OUTPUT_KINDS;
    const SUBSYSTEMS: &'static [crate::registry::FamilyOperation] =
        crate::registry::AUDIO_SUBSYSTEMS;
    const REFUSED_OPERATIONS: &'static [crate::registry::FamilyOperation] = &[
        crate::registry::refusal(EVDEV_RESTRICTIONS[0], &[RealizationTarget::LINUX_UINPUT]),
        crate::registry::refusal(EVDEV_RESTRICTIONS[1], &[RealizationTarget::LINUX_UINPUT]),
        crate::registry::refusal(EVDEV_RESTRICTIONS[2], &[RealizationTarget::LINUX_UINPUT]),
        crate::registry::refusal(EVDEV_RESTRICTIONS[3], &[RealizationTarget::LINUX_UINPUT]),
        crate::registry::refusal(EVDEV_RESTRICTIONS[4], &[RealizationTarget::LINUX_UINPUT]),
        crate::registry::refusal(
            BT_RESTRICTIONS[0],
            &[RealizationTarget::LINUX_UHID_BLUETOOTH],
        ),
        crate::registry::refusal(
            BT_RESTRICTIONS[1],
            &[RealizationTarget::LINUX_UHID_BLUETOOTH],
        ),
        crate::registry::refusal(
            RESTRICTIONS[0],
            &[
                RealizationTarget::LINUX_UINPUT,
                RealizationTarget::LINUX_UHID_USB,
                RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
                RealizationTarget::LINUX_USBIP_USB_AUDIO,
            ],
        ),
        crate::registry::FamilyOperation {
            name: "dummy_hcd retained host outputs",
            ..crate::registry::refusal(
                RETAINED_DUMMY[1],
                &[RealizationTarget::LINUX_DUMMY_HCD_USB_HID],
            )
        },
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
                &EVDEV_SURFACE.common,
                crate::registry::RealizationTier::Generic,
                crate::registry::PermissionClass::Uinput,
            ),
            crate::registry::FamilyRealization::new(
                &HID_SURFACE.common,
                crate::registry::RealizationTier::NativeHid,
                crate::registry::PermissionClass::Uhid,
            ),
            crate::registry::FamilyRealization::new(
                &BT_SURFACE.common,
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
impl crate::common::session_tests::InputFixture for DualShock4SessionState {
    type Inputs = DualShock4Inputs;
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
impl crate::common::session_tests::ControllerFixture for DualShock4Controller {
    type State = DualShock4SessionState;
    fn test_state(&self) -> &Self::State {
        self.0.state()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::session_tests::{ControllerFixture as _, InputFixture as _};

    fn neutral_inputs() -> DualShock4Inputs {
        let neutral = DualShock4Inputs::default();
        assert_eq!(neutral, neutral.clone());
        assert_eq!(
            neutral.left_stick(),
            (DualShock4Axis::new(128), DualShock4Axis::new(128))
        );
        assert_eq!(
            neutral.motion(),
            DualShock4MotionSample {
                accelerometer: [0; 3],
                gyroscope: [0; 3]
            }
        );
        neutral
    }

    #[test]
    fn input_values_are_independent_of_battery_and_controller_clocks() {
        use common::session_tests::input_validation_session as validation_session;
        let neutral = neutral_inputs();
        for target in [
            RealizationTarget::LINUX_UINPUT,
            RealizationTarget::LINUX_UHID_USB,
            RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
            RealizationTarget::LINUX_USBIP_USB_AUDIO,
        ] {
            let session = validation_session(DualShock4Definition::default(), target, [true; 3]);
            let mut controller = DualShock4Controller(session, DualShock4DeviceData::default());
            controller.service(&mut |_| {}).unwrap();
            controller
                .0
                .update_state(|state| {
                    state.status.battery.set_exposed(true);
                    state
                        .status
                        .battery
                        .set_level(crate::BatteryLevel::new(37).unwrap());
                    Ok(())
                })
                .unwrap();
            let status = controller.status();
            let outputs = controller.host_outputs();
            let mut inputs = neutral.clone();
            inputs.set_native(DualShock4Control::Cross, true);
            inputs.set_digital(DigitalControlUpdate::Dpad {
                direction: gr_controller_contract::DpadDirection::Up,
                pressed: true,
            });
            inputs.set_touch(
                DualShock4TouchSlot::First,
                Some(DualShock4TouchContact::new(7, 100, 200).unwrap()),
            );
            let motion = target != RealizationTarget::LINUX_UINPUT;
            if motion {
                inputs.set_motion(DualShock4MotionSample {
                    accelerometer: [1, 2, 3],
                    gyroscope: [4, 5, 6],
                });
            }
            controller.set_inputs(inputs.clone()).unwrap();
            assert_eq!(controller.inputs(), &inputs);
            assert_eq!(controller.status().battery(), status.battery());
            let expected_ticks = if motion { 750 } else { 0 };
            assert_eq!(
                controller.status().sensor_timestamp(),
                status.sensor_timestamp().wrapping_add(expected_ticks)
            );
            assert_eq!(
                controller.status().sequence(),
                status.sequence().wrapping_add(u8::from(motion))
            );
            assert_eq!(
                controller.status().touch_sequence(),
                status.touch_sequence().wrapping_add(1)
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
                            .set_triggers(DualShock4Trigger::new(19), DualShock4Trigger::new(23));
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
            assert_eq!(
                controller.status().touch_sequence(),
                status.touch_sequence().wrapping_add(2)
            );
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
            let (session, io) =
                snapshot_session(DualShock4Definition::default(), target, [true; 3]);
            let mut controller = DualShock4Controller(session, DualShock4DeviceData::default());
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
                .set_motion(DualShock4MotionSample {
                    accelerometer: [10, 20, 30],
                    gyroscope: [40, 50, 60],
                })
                .unwrap();
            controller
                .set_native(DualShock4Control::Cross, true)
                .unwrap();
            controller
                .set_touch(
                    DualShock4TouchSlot::First,
                    Some(DualShock4TouchContact::new(7, 100, 200).unwrap()),
                )
                .unwrap();
            controller
                .0
                .update_state(|state| {
                    state.status.sensor_timestamp = u16::MAX - 750;
                    state.status.sequence = u8::MAX;
                    state.status.touch_sequence = u8::MAX;
                    Ok(())
                })
                .unwrap();
            check_motion_refresh!(
                controller,
                io,
                expected,
                |state: &mut DualShock4SessionState| {
                    state.status.sensor_timestamp = state.status.sensor_timestamp.wrapping_add(750);
                    state.status.sequence = state.status.sequence.wrapping_add(1);
                    state.status.touch_sequence = state.status.touch_sequence.wrapping_add(1);
                },
                DualShock4Definition::default()
                    .encode(controller.0.selection(), &expected)
                    .unwrap(),
                if target == RealizationTarget::LINUX_UHID_USB {
                    &[(6, 0xf0), (9, 255), (10, 255), (33, 255)]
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
            let (session, io) =
                snapshot_session(DualShock4Definition::default(), target, [true; 3]);
            let mut controller = DualShock4Controller(session, DualShock4DeviceData::default());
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
                |state: &mut DualShock4Inputs| {
                    state.set_native(DualShock4Control::Cross, true);
                    state.set_digital(DigitalControlUpdate::Dpad {
                        direction: gr_controller_contract::DpadDirection::Up,
                        pressed: true,
                    });
                    Ok(())
                },
                |state: &mut DualShock4Inputs| {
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
        controller: &mut DualShock4Controller,
        is_uinput: bool,
        unavailable: ControlError,
    ) {
        use common::session_tests::assert_input_rejected;
        let motion = DualShock4MotionSample {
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
            let sequence = controller.test_state().status.sequence;
            controller.set_motion(motion).unwrap();
            let changed = controller.test_state().clone();
            assert_eq!(changed.status.sensor_timestamp, timestamp.wrapping_add(750));
            assert_eq!(changed.status.sequence, sequence.wrapping_add(1));
            controller.set_motion(motion).unwrap();
            controller.set_inputs(candidate.test_into_inputs()).unwrap();
            controller
                .edit_inputs(|state| {
                    state.set_motion(motion);
                    Ok(())
                })
                .unwrap();
            assert_eq!(controller.test_state(), &changed);
            controller.neutralize().unwrap();
            assert_eq!(
                controller.test_state().status.sensor_timestamp,
                timestamp.wrapping_add(1500)
            );
            assert_eq!(
                controller.test_state().status.sequence,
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
                input_validation_session(DualShock4Definition::default(), target, [true; 3]);
            let mut controller = DualShock4Controller(session, DualShock4DeviceData::default());
            controller.service(&mut |_| {}).unwrap();
            check_opposing_dpad!(controller, true);
            controller.neutralize().unwrap();
            controller.commit().unwrap();
            let unavailable = ControlError::UnavailableInRealization {
                selected_target: target,
                available_in: motion_targets(),
            };

            let contact = Some(DualShock4TouchContact::new(128, 0, 0).unwrap());
            let mut touched = controller.test_state().clone();
            touched
                .inputs
                .set_touch(DualShock4TouchSlot::Second, contact);
            assert_input_rejected!(
                controller,
                touched,
                controller.set_touch(DualShock4TouchSlot::Second, contact),
                ControlError::ValueOutOfRange {
                    control: "touch contact ID",
                    value: 128,
                    maximum: 127,
                }
            );

            let contact = Some(DualShock4TouchContact::new(127, 0, 0).unwrap());
            let first = DualShock4TouchSlot::First;
            let sequence = controller.test_state().status.touch_sequence;
            controller.set_touch(first, None).unwrap();
            assert_eq!(controller.test_state().status.touch_sequence, sequence);
            controller.set_touch(first, contact).unwrap();
            assert_eq!(
                controller.test_state().status.touch_sequence,
                sequence.wrapping_add(1)
            );
            controller.set_touch(first, contact).unwrap();
            assert_eq!(
                controller.test_state().status.touch_sequence,
                sequence.wrapping_add(1)
            );
            controller.set_touch(first, None).unwrap();
            assert_eq!(
                controller.test_state().status.touch_sequence,
                sequence.wrapping_add(2)
            );
            controller.set_touch(first, None).unwrap();
            assert_eq!(
                controller.test_state().status.touch_sequence,
                sequence.wrapping_add(2)
            );

            check_motion_edit_paths(&mut controller, is_uinput, unavailable);
            controller.close();
            controller.close();
            let accepted = controller.test_state().clone();
            assert_eq!(controller.neutralize(), Err(ControlError::Closed));
            assert_eq!(controller.test_state(), &accepted);
        }
    }

    fn populated_inputs(
        target: RealizationTarget,
    ) -> (DualShock4SessionState, DualShock4MotionSample) {
        let axis = DualShock4Axis::new;
        let mut snapshot = DualShock4SessionState {
            inputs: DualShock4Inputs {
                face: [true; 4],
                dpad: [true, false, false, true],
                left: (axis(0), axis(255)),
                right: (axis(255), axis(0)),
                buttons: [true; 8],
                triggers: (DualShock4Trigger::new(255), DualShock4Trigger::new(23)),
                ..Default::default()
            },
            status: DualShock4Status::default(),
        };
        let first_id = 127;
        let first = DualShock4TouchContact::new(first_id, 1919, 941).unwrap();
        let second = DualShock4TouchContact::new(7, 0, 0).unwrap();
        snapshot
            .inputs
            .set_touch(DualShock4TouchSlot::First, Some(first));
        snapshot
            .inputs
            .set_touch(DualShock4TouchSlot::Second, Some(second));
        assert_eq!(
            snapshot.inputs.touch(DualShock4TouchSlot::First),
            Some(first)
        );
        assert_eq!(
            snapshot.inputs.touch(DualShock4TouchSlot::Second),
            Some(second)
        );
        let motion = DualShock4MotionSample {
            accelerometer: [i16::MIN, 24, i16::MAX],
            gyroscope: [50, -60, 70],
        };
        if target != RealizationTarget::LINUX_UINPUT {
            snapshot.inputs.set_motion(motion);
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
            let (session, io) =
                snapshot_session(DualShock4Definition::default(), target, [true, true, true]);
            let mut controller = DualShock4Controller(session, DualShock4DeviceData::default());
            controller
                .0
                .update_state(|current| {
                    current.status.battery.set_exposed(true);
                    current
                        .status
                        .battery
                        .set_level(crate::BatteryLevel::new(37).unwrap());
                    current.status.sequence = 17;
                    current.status.sensor_timestamp = 17;
                    current.status.touch_sequence = 17;
                    Ok(())
                })
                .unwrap();
            let identity = controller.identity();
            let (snapshot, motion) = populated_inputs(target);
            let current = controller.test_state();
            let motion_changed = snapshot.inputs.motion != current.inputs.motion;
            let expected = DualShock4SessionState {
                inputs: (snapshot.clone()).inputs,
                status: DualShock4Status {
                    battery: current.status.battery,
                    sequence: current
                        .status
                        .sequence
                        .wrapping_add(u8::from(motion_changed)),
                    sensor_timestamp: current
                        .status
                        .sensor_timestamp
                        .wrapping_add(u16::from(motion_changed) * 750),
                    touch_sequence: current.status.touch_sequence.wrapping_add(1),
                },
            };
            let mut bad = snapshot.clone();
            bad.inputs.face[0] = false;
            let invalid = if target == RealizationTarget::LINUX_UINPUT {
                bad.inputs.set_motion(motion);
                Some((
                    bad,
                    ControlError::UnavailableInRealization {
                        selected_target: target,
                        available_in: RealizationTargetSet::new(&[
                            RealizationTarget::LINUX_UHID_USB,
                            RealizationTarget::LINUX_UHID_BLUETOOTH,
                            RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
                            RealizationTarget::LINUX_USBIP_USB_AUDIO,
                        ]),
                    },
                ))
            } else {
                bad.inputs.set_touch(
                    DualShock4TouchSlot::Second,
                    Some(DualShock4TouchContact::new(128, 0, 0).unwrap()),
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
                DualShock4Definition::default()
                    .encode(controller.0.selection(), controller.test_state())
                    .unwrap(),
                &[(6, 0xf0), (9, 255), (10, 255), (33, 255)]
            );
            assert_eq!(controller.identity(), identity);
        }
    }

    #[test]
    fn whole_state_sequences_the_last_touch_release_with_changed_motion() {
        use common::session_tests::snapshot_session;
        let (session, _) = snapshot_session(
            DualShock4Definition::default(),
            RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
            [true; 3],
        );
        let mut controller = DualShock4Controller(session, DualShock4DeviceData::default());
        let mut snapshot = DualShock4SessionState::default();
        snapshot.inputs.set_touch(
            DualShock4TouchSlot::First,
            Some(DualShock4TouchContact::new(7, 10, 20).unwrap()),
        );
        controller
            .set_inputs(snapshot.clone().test_into_inputs())
            .unwrap();
        assert_eq!(controller.test_state().status.touch_sequence, 1);
        assert_eq!(controller.test_state().status.sensor_timestamp, 0);

        snapshot.inputs.set_touch(DualShock4TouchSlot::First, None);
        snapshot.inputs.motion.gyroscope[0] = 123;
        controller
            .set_inputs(snapshot.clone().test_into_inputs())
            .unwrap();
        assert_eq!(controller.test_state().status.touch_sequence, 2);
        assert_eq!(controller.test_state().status.sensor_timestamp, 750);
        assert_eq!(
            controller
                .test_state()
                .inputs
                .touch(DualShock4TouchSlot::First),
            None
        );

        let accepted = controller.test_state().clone();
        controller.set_inputs(snapshot.test_into_inputs()).unwrap();
        assert_eq!(controller.test_state(), &accepted);
        controller.close();
    }

    #[test]
    fn dualshock4_topology_tracks_target_motion_support() {
        for topology in [&INPUT_TOPOLOGY, &INPUT_TOPOLOGY_WITH_MOTION] {
            assert_eq!(topology.validate(), Ok(()));
            assert_eq!(topology.touchpads()[0].contacts(), 2);
        }
        assert!(EVDEV_SURFACE.common.input_topology().motion().is_empty());
        assert_eq!(HID_SURFACE.common.input_topology().motion().len(), 1);
        assert_eq!(USB_SURFACE.common.input_topology().motion().len(), 1);
    }

    #[test]
    fn neutralization_releases_native_inputs_and_preserves_metadata() {
        let mut expected = DualShock4SessionState::default();
        expected.status.battery.set_exposed(true);
        expected
            .status
            .battery
            .set_level(crate::BatteryLevel::new(37).unwrap());
        expected.status.sequence = 77;
        expected.status.sensor_timestamp = 12345;
        expected.status.touch_sequence = 9;
        let mut state = expected.clone();
        state.inputs.face.fill(true);
        state.inputs.dpad.fill(true);
        state.inputs.buttons.fill(true);
        state.inputs.left = (DualShock4Axis(100), DualShock4Axis(200));
        state.inputs.right = (DualShock4Axis(200), DualShock4Axis(100));
        state.inputs.triggers = (DualShock4Trigger(255), DualShock4Trigger(255));
        state.inputs.touches = [
            Some(DualShock4TouchContact::new(1, 100, 200).unwrap()),
            Some(DualShock4TouchContact::new(2, 300, 400).unwrap()),
        ];
        state.status.touch_sequence = 8;
        state.inputs.motion.accelerometer = [100; 3];
        state.inputs.motion.gyroscope = [200; 3];
        expected.status.sensor_timestamp += 750;
        expected.status.sequence += 1;
        let previous = state.clone();
        <DualShock4Definition as common::HidDriver>::neutralize_state(&mut state);
        <DualShock4Definition as common::HidDriver>::transition_inputs(&previous, &mut state);
        assert_eq!(state, expected);
        let previous = state.clone();
        <DualShock4Definition as common::HidDriver>::neutralize_state(&mut state);
        <DualShock4Definition as common::HidDriver>::transition_inputs(&previous, &mut state);
        assert_eq!(state, expected);
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn live_uhid_creation_rejects_unsupported_platform() {
        let target = RealizationTarget::LINUX_UHID_USB;
        assert!(matches!(
            create_dualshock4(
                CreationOptions { target, session: RealizationSessionId(7) },
                DualShock4Options::default(),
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
            let restored = DualShock4Identity::from_bytes(bytes).ok();
            assert_eq!(restored.is_some(), first & 3 == 2);
            if let Some(identity) = restored {
                assert_eq!(identity.bytes(), bytes);
                assert!(identity.unique_id().len() < 64);
                for target in [
                    RealizationTarget::LINUX_UINPUT,
                    RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
                ] {
                    assert!(matches!(
                        create_dualshock4(
                            CreationOptions {
                                target,
                                session: RealizationSessionId(7),
                            },
                            DualShock4Options::default().with_identity(identity)
                        ),
                        Err(ProviderError::Unsupported { .. })
                    ));
                }
            }
        }
    }

    #[test]
    fn evdev_retains_touch_contacts_and_exposes_combined_node_discovery_limit() {
        let NativeControllerRealization::Evdev(spec) = evdev_realization() else {
            panic!("evdev")
        };
        assert!(spec.key_codes.contains(&330));
        for code in [0, 1, 47, 53, 54, 57] {
            assert!(spec.absolute_axes.iter().any(|axis| axis.code == code));
        }
        assert!(
            EVDEV_RESTRICTIONS
                .iter()
                .any(|restriction| restriction.feature == "touch companion")
        );
    }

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
            let state = DualShock4SessionState {
                inputs: DualShock4Inputs {
                    triggers: (DualShock4Trigger::new(left), DualShock4Trigger::new(right)),
                    ..Default::default()
                },
                status: DualShock4Status::default(),
            };
            let ProviderFrame::HidInput { bytes, .. } = ds4_frame(&state) else {
                panic!("HID input")
            };
            assert_eq!(bytes[5], mask);
            assert_eq!((bytes[7], bytes[8]), (left, right));
        }
    }

    #[test]
    fn evdev_auxiliary_buttons_do_not_alias_stick_presses() {
        let selection = RealizationSelection {
            controller: DualShock4Definition::default().controller_id(),
            target: RealizationTarget::LINUX_UINPUT,
        };
        for (control, code) in [
            (DualShock4Control::TouchpadClick, 704),
            (DualShock4Control::LeftStickPress, 317),
            (DualShock4Control::RightStickPress, 318),
            (DualShock4Control::PlayStation, 316),
        ] {
            let mut state = DualShock4SessionState::default();
            for pressed in [true, false] {
                state.inputs.set_native(control, pressed);
                let ProviderFrame::Evdev(events) = DualShock4Definition::default()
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
        let NativeControllerRealization::Evdev(spec) = evdev_realization() else {
            panic!("evdev")
        };
        assert!(spec.key_codes.contains(&312) && spec.key_codes.contains(&313));
        let selection = RealizationSelection {
            controller: DualShock4Definition::default().controller_id(),
            target: RealizationTarget::LINUX_UINPUT,
        };
        for (left, right, expected) in [
            (0, 0, vec![]),
            (1, 0, vec![312]),
            (0, 255, vec![313]),
            (255, 255, vec![312, 313]),
        ] {
            let state = DualShock4SessionState {
                inputs: DualShock4Inputs {
                    triggers: (DualShock4Trigger::new(left), DualShock4Trigger::new(right)),
                    ..Default::default()
                },
                status: DualShock4Status::default(),
            };
            let ProviderFrame::Evdev(events) = DualShock4Definition::default()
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
        let NativeControllerRealization::Evdev(spec) = evdev_realization() else {
            panic!("evdev")
        };
        assert!(spec.event_codes.contains(&common::EV_FF));
        assert_eq!(spec.force_feedback_codes, [0x50]);
        assert_eq!(EVDEV_SURFACE.common.outputs().len(), 1);
        assert_eq!(
            (
                EVDEV_SURFACE.common.outputs()[0].event_type,
                EVDEV_SURFACE.common.outputs()[0].event_code
            ),
            (21, 0x50)
        );
        assert!(
            EVDEV_SURFACE
                .common
                .restrictions()
                .iter()
                .any(|restriction| restriction.feature == "automatic force-feedback trigger")
        );
    }

    #[test]
    fn pairing_requests_keep_injected_creation_identity_not_session_bits() {
        use common::HidDriver;
        use gr_hid::{Protocol, Reply, ReportType, RequestKind};
        let get = RequestKind::Get {
            kind: ReportType::Feature,
            id: Some(0x12),
        };
        for session in [7, 7 + (1 << 16)] {
            let mut first = DualShock4Definition::default()
                .hid_protocol(RealizationSessionId(session), [2, 1, 2, 3, 4, 5]);
            let mut second = DualShock4Definition::default()
                .hid_protocol(RealizationSessionId(session), [2, 1, 2, 3, 4, 6]);
            let expected = first.request(&get, 0).0;
            assert_ne!(expected, second.request(&get, 0).0);
            let Reply::Get(Ok(report)) = &expected else {
                panic!("missing pairing reply")
            };
            assert_eq!(&report.payload()[..6], &[2, 1, 2, 3, 4, 5]);
            for now in [1, 100, 10000] {
                assert_eq!(first.request(&get, now).0, expected);
            }
        }
    }

    #[test]
    fn openpuck_ds4_motion_layout_and_feature_reports_are_stable() {
        let s = DualShock4SessionState {
            inputs: DualShock4Inputs {
                motion: DualShock4MotionSample {
                    gyroscope: [1, -2, 3],
                    accelerometer: [-4, 5, -6],
                },
                ..Default::default()
            },
            status: DualShock4Status::default(),
        };
        let ProviderFrame::HidInput { report_id, bytes } = ds4_frame(&s) else {
            unreachable!()
        };
        assert_eq!(report_id, Some(1));
        assert_eq!(bytes.len(), 63);
        assert_eq!(
            &bytes[12..24],
            &[1, 0, 3, 0, 2, 0, 252, 255, 5, 0, 250, 255]
        );
        let f = features([2, 0, 0, 0, 4, 0]);
        assert_eq!(
            f[&NativeHidReportKey {
                report_id: 2,
                report_type: 0
            }]
                .len(),
            37
        );
        assert_eq!(
            f[&NativeHidReportKey {
                report_id: 0xa3,
                report_type: 0
            }][1],
            1
        );
    }

    #[test]
    fn dummy_hcd_frame_preserves_the_numbered_openpuck_usb_report() {
        let frame = DualShock4Definition::default()
            .encode(
                RealizationSelection {
                    controller: DualShock4Definition::default().controller_id(),
                    target: RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
                },
                &DualShock4SessionState::default(),
            )
            .expect("DummyHcd DS4 frame");
        assert!(
            matches!(frame, ProviderFrame::DummyHcdInput(bytes) if bytes.len() == 64 && bytes[0] == 1)
        );
        assert!(
            DualShock4Definition::default()
                .realization_manifest()
                .entries()
                .iter()
                .any(|entry| entry.target == RealizationTarget::LINUX_DUMMY_HCD_USB_HID)
        );
    }

    #[test]
    #[ignore = "requires the installed root-owned DummyHcd broker"]
    fn dummy_hcd_broker_opens_and_delivers_the_initial_ds4_report() {
        let mut controller = create_dualshock4(
            CreationOptions {
                target: RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
                session: RealizationSessionId(0x4453_3401),
            },
            DualShock4Options::default(),
        )
        .expect("open DS4 through the privileged broker");
        controller.commit().expect("deliver initial DS4 report");
        controller.close();
    }
    #[test]
    fn usb_frame_is_numbered() {
        let f = DualShock4Definition::default()
            .encode(
                RealizationSelection {
                    controller: DualShock4Definition::default().controller_id(),
                    target: RealizationTarget::LINUX_UHID_USB,
                },
                &DualShock4SessionState::default(),
            )
            .unwrap();
        assert!(matches!(f,ProviderFrame::HidInput{report_id:Some(1),bytes}if bytes.len()==63));
    }

    #[test]
    fn evdev_realization_preserves_hid_controls_without_motion_claims() {
        let frame = DualShock4Definition::default()
            .encode(
                RealizationSelection {
                    controller: DualShock4Definition::default().controller_id(),
                    target: RealizationTarget::LINUX_UINPUT,
                },
                &DualShock4SessionState::default(),
            )
            .expect("evdev frame");
        assert!(
            matches!(frame, ProviderFrame::Evdev(events) if events.last().is_some_and(|event| event.event_type == common::EV_SYN))
        );
        assert!(
            EVDEV_RESTRICTIONS
                .iter()
                .any(|restriction| restriction.feature == "motion")
        );
        let NativeControllerRealization::Evdev(realization) = evdev_realization() else {
            panic!("evdev realization")
        };
        assert_eq!(realization.identity.product_id, 0x05c4);
        assert_eq!(realization.absolute_axes.len(), AXES.len());
    }

    #[test]
    fn sticks_triggers_and_native_buttons_reach_both_presentations() {
        let mut state = DualShock4SessionState {
            inputs: DualShock4Inputs {
                left: (DualShock4Axis(10), DualShock4Axis(20)),
                right: (DualShock4Axis(30), DualShock4Axis(40)),
                triggers: (DualShock4Trigger(50), DualShock4Trigger(60)),
                ..Default::default()
            },
            status: DualShock4Status::default(),
        };
        state.inputs.set_native(DualShock4Control::L1, true);
        let ProviderFrame::HidInput { bytes, .. } = ds4_frame(&state) else {
            unreachable!()
        };
        assert_eq!(&bytes[..9], &[10, 20, 30, 40, 8, 13, 0, 50, 60]);
        let ProviderFrame::Evdev(events) = ds4_evdev_frame(&state) else {
            unreachable!()
        };
        assert!(
            events
                .iter()
                .any(|event| event.code == 310 && event.value == 1)
        );
        assert!(
            events
                .iter()
                .any(|event| event.code == 2 && event.value == 50)
        );
        assert!(
            events
                .iter()
                .any(|event| event.code == 5 && event.value == 60)
        );
    }

    #[test]
    fn motion_refresh_advances_the_ds4_sensor_and_touch_timestamps() {
        let mut state = DualShock4SessionState {
            inputs: DualShock4Inputs {
                touches: [
                    Some(DualShock4TouchContact::new(1, 100, 200).expect("touch")),
                    None,
                ],
                ..Default::default()
            },
            status: DualShock4Status::default(),
        };
        state.status.sensor_timestamp = 100;
        state.status.touch_sequence = 4;
        advance_ds4_timing(&mut state);
        let ProviderFrame::HidInput { bytes, .. } = ds4_frame(&state) else {
            unreachable!()
        };
        assert_eq!(u16::from_le_bytes([bytes[9], bytes[10]]), 850);
        assert_eq!(bytes[33], 5);
    }

    #[test]
    fn touch_release_is_an_explicit_report_for_both_usb_transports() {
        let mut host_active = [false; 2];
        for (sequence, touches) in [
            [None, None],
            [
                Some(DualShock4TouchContact::new(1, 10, 20).unwrap()),
                Some(DualShock4TouchContact::new(2, 30, 40).unwrap()),
            ],
            [None, Some(DualShock4TouchContact::new(2, 31, 41).unwrap())],
            [None, None],
            [None, None],
        ]
        .into_iter()
        .enumerate()
        {
            let state = DualShock4SessionState {
                inputs: DualShock4Inputs {
                    touches,
                    ..Default::default()
                },
                status: DualShock4Status {
                    touch_sequence: u8::try_from(sequence).unwrap(),
                    ..Default::default()
                },
            };
            let ProviderFrame::HidInput { bytes, .. } = ds4_frame(&state) else {
                panic!("HID input")
            };
            // Model the host's count-gated contact updates: no report retains old state.
            if bytes[32] > 0 {
                host_active = [bytes[34] & 0x80 == 0, bytes[38] & 0x80 == 0];
            }
            assert_eq!(host_active, touches.map(|contact| contact.is_some()));
            assert_eq!(bytes[32], 1);
            assert_eq!(usize::from(bytes[33]), sequence);
            for target in [
                RealizationTarget::LINUX_UHID_USB,
                RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
            ] {
                let encoded = DualShock4Definition::default()
                    .encode(
                        RealizationSelection {
                            controller: DualShock4Definition::default().controller_id(),
                            target,
                        },
                        &state,
                    )
                    .unwrap();
                match encoded {
                    ProviderFrame::HidInput { bytes: payload, .. } => assert_eq!(payload, bytes),
                    ProviderFrame::DummyHcdInput(payload) => {
                        assert_eq!(payload[0], 1);
                        assert_eq!(&payload[1..], bytes);
                    }
                    _ => panic!("USB report"),
                }
            }
        }
    }

    #[test]
    fn active_report_matches_pinned_openpuck_field_layout() {
        let expected = common::fixture_bytes(include_str!(
            "../../../tests/fixtures/protocol-research/ds4-active-layout.hex"
        ));
        let mut state = DualShock4SessionState {
            inputs: DualShock4Inputs {
                left: (DualShock4Axis::new(10), DualShock4Axis::new(20)),
                right: (DualShock4Axis::new(30), DualShock4Axis::new(40)),
                triggers: (DualShock4Trigger::new(255), DualShock4Trigger::new(127)),
                dpad: [false, false, false, true],
                touches: [
                    Some(DualShock4TouchContact::new(0, 1234, 567).unwrap()),
                    Some(DualShock4TouchContact::new(1, 1919, 941).unwrap()),
                ],
                ..Default::default()
            },
            status: DualShock4Status::default(),
        };
        state.inputs.face[0] = true;
        state.inputs.buttons[4] = true;
        state.inputs.buttons[5] = true;
        let ProviderFrame::HidInput { report_id, bytes } = ds4_frame(&state) else {
            panic!("HID input");
        };
        assert_eq!(report_id, Some(expected[0]));
        assert_eq!(bytes, expected[1..]);
    }

    #[test]
    fn touchpad_contacts_use_the_ds4_timestamped_touch_block() {
        let state = DualShock4SessionState {
            inputs: DualShock4Inputs {
                touches: [
                    Some(DualShock4TouchContact::new(9, 0x345, 0x2a1).expect("contact")),
                    None,
                ],
                ..Default::default()
            },
            status: DualShock4Status {
                touch_sequence: 7,
                ..Default::default()
            },
        };
        let ProviderFrame::HidInput { bytes, .. } = ds4_frame(&state) else {
            unreachable!()
        };
        assert_eq!(bytes[32], 1);
        assert_eq!(bytes[33], 7);
        assert_eq!(&bytes[34..38], &[9, 0x45, 0x13, 0x2a]);
        assert_eq!(bytes[38], 0x80);
    }

    #[test]
    fn evdev_preserves_ds4_touch_contacts_when_the_provider_supports_them() {
        let state = DualShock4SessionState {
            inputs: DualShock4Inputs {
                touches: [
                    Some(DualShock4TouchContact::new(7, 1_234, 567).expect("touch")),
                    None,
                ],
                ..Default::default()
            },
            status: DualShock4Status::default(),
        };
        let ProviderFrame::Evdev(events) = ds4_evdev_frame(&state) else {
            unreachable!()
        };
        assert!(events.iter().any(|event| {
            event.event_type == common::EV_ABS && event.code == 57 && event.value == 7
        }));
        assert!(events.iter().any(|event| {
            event.event_type == common::EV_ABS && event.code == 53 && event.value == 1_234
        }));
        assert!(events.iter().any(|event| {
            event.event_type == common::EV_ABS && event.code == 54 && event.value == 567
        }));
        assert!(events.iter().any(|event| {
            event.event_type == common::EV_KEY && event.code == 330 && event.value == 1
        }));
    }

    #[test]
    fn rgb_surface_is_advertised_for_hid_and_explicitly_limited_for_evdev() {
        for surface in [&HID_SURFACE, &USB_SURFACE] {
            assert!(
                surface
                    .common
                    .outputs()
                    .iter()
                    .any(|output| output.name == "RGB lightbar")
            );
        }
        assert!(
            !EVDEV_SURFACE
                .common
                .outputs()
                .iter()
                .any(|output| output.name == "RGB lightbar")
        );
        assert!(
            EVDEV_SURFACE
                .common
                .restrictions()
                .iter()
                .any(|restriction| restriction.feature == "RGB lightbar"
                    && restriction.reason.contains("evdev"))
        );
    }

    #[test]
    fn rgb_output_requires_a_valid_flag_and_complete_color() {
        for (flags, color, expected) in [
            (2, vec![32, 64, 128], Some([32, 64, 128])),
            (1, vec![32, 64, 128], None),
            (2, vec![32, 64], None),
        ] {
            let mut raw = vec![flags, 0, 0, 0, 0];
            raw.extend(color);
            let DualShock4HidOutput::UsbOutput { lightbar_rgb, .. } =
                decode_ds4_hid_output(Some(5), raw)
            else {
                panic!("missing decoded output")
            };
            assert_eq!(lightbar_rgb, expected);
        }
    }

    #[test]
    fn usb_blink_decode_matches_retained_output() {
        use crate::retained::{DualShock4OutputState, OutputState};
        use gr_hid::{Report, ReportType};

        let mut retained = DualShock4OutputState::default();
        for (flags, durations, expected, expected_retained) in [
            (4, [6, 7], Some([6, 7]), Some([6, 7])),
            (2, [99, 98], None, Some([6, 7])),
            (4, [0, 0], Some([0, 0]), Some([0, 0])),
            (6, [255, 255], Some([255, 255]), Some([255, 255])),
        ] {
            let mut raw = vec![0; 31];
            raw[0] = flags;
            raw[8..10].copy_from_slice(&durations);
            let DualShock4HidOutput::UsbOutput { blink, .. } =
                decode_ds4_hid_output(Some(5), raw.clone())
            else {
                panic!("missing decoded USB output");
            };
            assert_eq!(blink, expected);
            let report = Report::new(ReportType::Output, Some(5), raw).unwrap();
            retained.apply(&report).unwrap();
            assert_eq!(retained.blink, expected_retained);
        }

        let DualShock4HidOutput::UsbOutput { blink, .. } =
            decode_ds4_hid_output(Some(5), vec![4; 9])
        else {
            panic!("missing decoded USB output");
        };
        assert_eq!(blink, None);
    }

    #[test]
    fn usb_rumble_output_decodes_the_ds4_motor_offsets() {
        assert_eq!(
            decode_ds4_hid_output(Some(0x05), vec![0, 0, 0, 0x40, 0x20]),
            DualShock4HidOutput::UsbOutput {
                raw: vec![0, 0, 0, 0x40, 0x20],
                right_motor: 0x40,
                left_motor: 0x20,
                lightbar_rgb: None,
                blink: None,
            }
        );
    }
    #[test]
    fn bluetooth_has_restrictions_and_no_implicit_usb_selection() {
        let realization = bluetooth::realization();
        let NativeControllerRealization::Uhid(spec) = realization else {
            panic!("Bluetooth UHID");
        };
        assert_eq!(spec.target, RealizationTarget::LINUX_UHID_BLUETOOTH);
        assert_eq!(spec.bus_type, 5);
        assert_eq!(spec.identity.product_id, 0x05c4);
        assert!(
            BT_SURFACE
                .common
                .restrictions()
                .iter()
                .any(|r| r.feature == "Bluetooth audio")
        );
        assert!(
            BT_SURFACE
                .common
                .restrictions()
                .iter()
                .any(|r| r.feature == "Bluetooth device fidelity")
        );
        let manifest = DualShock4Definition::default().realization_manifest();
        assert!(
            manifest
                .entries()
                .iter()
                .any(|r| r.target == RealizationTarget::LINUX_UHID_BLUETOOTH)
        );
        let usb = hid(RealizationSessionId(1));
        let NativeControllerRealization::Uhid(usb_spec) = usb else {
            panic!("USB UHID");
        };
        assert_eq!(usb_spec.target, RealizationTarget::LINUX_UHID_USB);
        assert_ne!(usb_spec.descriptor, spec.descriptor);
        let one = common::test_address(1);
        let two = common::test_address(2);
        let mut reversed = one;
        reversed.reverse();
        let mut reversed_two = two;
        reversed_two.reverse();
        let one_label = common::address_label(reversed);
        let two_label = common::address_label(reversed_two);
        assert_ne!(one_label, two_label);
        assert_eq!(one_label.split(':').count(), 6);
    }

    #[test]
    fn bluetooth_mode_neutral_and_two_controllers_are_isolated_from_usb() {
        use crate::retained::RetainedProtocol;
        use common::HidDriver;
        use gr_hid::{Protocol, Reply, Report, ReportType, RequestKind};

        let mut first = DualShock4Definition::bluetooth()
            .hid_protocol(RealizationSessionId(1), common::test_address(1));
        let mut second = DualShock4Definition::bluetooth()
            .hid_protocol(RealizationSessionId(2), common::test_address(2));
        let mut usb = DualShock4Definition::default()
            .hid_protocol(RealizationSessionId(3), common::test_address(3));
        let neutral = DualShock4SessionState::default();
        let minimal = first.input(&neutral, 0).unwrap();
        assert_eq!(minimal.len(), 1);
        assert_eq!(minimal[0].wire().len(), 10);
        assert_eq!(minimal[0].id(), Some(1));
        assert_eq!(second.input(&neutral, 0).unwrap()[0].wire().len(), 10);
        assert_eq!(usb.input(&neutral, 0).unwrap()[0].wire().len(), 64);
        let get_calibration = RequestKind::Get {
            kind: ReportType::Feature,
            id: Some(0x05),
        };
        let Reply::Get(Ok(report)) = first.request(&get_calibration, 1).0 else {
            panic!("Bluetooth calibration must be available");
        };
        assert_eq!(report.wire().len(), 41);
        for (id, size) in [(0x02, 37), (0x05, 41), (0xa3, 49)] {
            let get = RequestKind::Get {
                kind: ReportType::Feature,
                id: Some(id),
            };
            let Reply::Get(Ok(response)) = first.request(&get, 1).0 else {
                panic!("missing source-required DS4 feature reply");
            };
            assert_eq!(response.wire().len(), size);
        }
        assert_eq!(first.input(&neutral, 2).unwrap()[0].wire().len(), 78);
        assert_eq!(second.input(&neutral, 2).unwrap()[0].wire().len(), 10);
        assert_eq!(usb.input(&neutral, 2).unwrap()[0].wire().len(), 64);

        let get_pairing = RequestKind::Get {
            kind: ReportType::Feature,
            id: Some(0x12),
        };
        assert_eq!(
            first.request(&get_pairing, 3).0,
            Reply::Get(Err(gr_hid::ReplyError::Unsupported))
        );
        assert!(matches!(usb.request(&get_pairing, 3).0, Reply::Get(Ok(_))));

        // Known synthetic Bluetooth effect; CRC computed independently from
        // report byte 0x11 with HID output seed 0xa2, not from device capture.
        let mut payload = vec![0_u8; 77];
        payload[0] = 0xc0;
        payload[2] = 0x07;
        payload[5..12].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7]);
        payload[73..].copy_from_slice(&[206, 157, 236, 19]);
        assert_eq!(
            decode_ds4_hid_output(Some(0x11), payload.clone()),
            DualShock4HidOutput::BluetoothOutput {
                raw: payload.clone(),
                right_motor: 1,
                left_motor: 2,
                lightbar_rgb: Some([3, 4, 5]),
                blink: Some([6, 7]),
            }
        );
        let set =
            RequestKind::Set(Report::new(ReportType::Output, Some(0x11), payload.clone()).unwrap());
        assert_eq!(first.request(&set, 4).0, Reply::Set(Ok(())));
        assert_eq!(first.retained().motors, Some([2, 1]));
        assert_eq!(first.retained().lightbar_rgb, Some([3, 4, 5]));
        assert_eq!(first.retained().blink, Some([6, 7]));
        assert_eq!(second.retained().revision, 0);
        let old = first.retained().clone();
        payload[5] ^= 1;
        let invalid =
            RequestKind::Set(Report::new(ReportType::Output, Some(0x11), payload).unwrap());
        assert_eq!(
            first.request(&invalid, 5).0,
            Reply::Set(Err(gr_hid::ReplyError::Invalid))
        );
        assert_eq!(*first.retained(), old);
        let mut bad = vec![0_u8; 77];
        bad[2] = 1;
        let invalid_raw = Report::new(ReportType::Output, Some(0x11), bad).unwrap();
        assert!(matches!(first.output(invalid_raw, 6), Ok(None)));
        assert_eq!(*first.retained(), old);
    }
}
