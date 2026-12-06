use crate::common;
use gr_controller_contract::{
    AbsoluteAxisSurface, AuxiliaryButtonInput, ClusterPlacement, ControllerSurface,
    ControllerSurfaceInfo, DigitalControlSurface, DpadCluster, DpadHoldBehavior, DpadPresentation,
    FaceButton, FaceButtonCluster, FaceButtonInput, InputAxisRange, InputControlId, InputScale,
    InputTopology, LedKind, MotionInput, MotorRole, OutputKind, OutputSurface,
    RealizationValidationStatus, StickInput, TargetRestriction, TouchpadActuation, TouchpadInput,
    TriggerInput, TriggerInputKind, TriggerStack,
};
use gr_realization_api::RealizationTarget;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualSenseSurface {
    pub(super) common: ControllerSurface,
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
pub(super) static DIGITAL: [DigitalControlSurface; 16] = [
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
pub(super) static AXES: [AbsoluteAxisSurface; 12] = [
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
pub(super) static NATIVE_OUTPUT_KINDS: &[OutputKind] = &[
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
pub(super) static EVDEV_OUTPUT_KINDS: &[OutputKind] = &[OutputKind::Rumble {
    motors: &[MotorRole::Strong, MotorRole::Weak],
}];
static OUTPUTS: [OutputSurface; 1] = [OutputSurface {
    name: "conventional-rumble",
    event_type: 21,
    event_code: 80,
}];
pub(super) static RESTRICTIONS: [TargetRestriction; 9] = [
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
pub(super) static HID_RESTRICTIONS: [TargetRestriction; 2] = [
    TargetRestriction {
        feature: "controller audio",
        reason: "UHID creates no USB-audio interface; an audio sidecar is required",
    },
    TargetRestriction {
        feature: "physical-device fidelity",
        reason: "the USB HID report contract is research-backed until reference-device comparison",
    },
];
pub(super) static BLUETOOTH_RESTRICTIONS: [TargetRestriction; 4] = [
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
pub(super) static INPUT_TOPOLOGY: InputTopology =
    gr_controller_contract::construction::InputTopologySpec {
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
pub(super) static INPUT_TOPOLOGY_WITH_MOTION: InputTopology =
    gr_controller_contract::construction::InputTopologySpec {
        motion: &INPUT_MOTION,
        ..gr_controller_contract::construction::InputTopologySpec::from_descriptor(INPUT_TOPOLOGY)
    }
    .build();
pub(super) static SURFACE: DualSenseSurface = DualSenseSurface {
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
pub(super) static HID_SURFACE: DualSenseSurface = DualSenseSurface {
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
pub(super) static BLUETOOTH_SURFACE: DualSenseSurface = DualSenseSurface {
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
pub(super) static USBIP_RESTRICTIONS: [TargetRestriction; 2] = [
    TargetRestriction {
        feature: "controller-matching audio",
        reason: "functional UAC2 emulation is not the reference DualSense UAC1 topology; physical comparison remains pending",
    },
    common::USBIP_JOURNAL_RESTRICTION,
];
pub(super) static RETAINED_DUMMY: [TargetRestriction; 4] = [
    USB_RESTRICTIONS[0],
    USB_RESTRICTIONS[1],
    crate::retained::DUMMY_RESTRICTION,
    common::DUMMY_JOURNAL_RESTRICTION,
];
pub(super) static USB_SURFACE: DualSenseSurface = DualSenseSurface {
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
pub(super) static USBIP_SURFACE: DualSenseSurface = DualSenseSurface {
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
