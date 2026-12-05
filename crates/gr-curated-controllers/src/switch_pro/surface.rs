use crate::common;
use gr_controller_contract::{
    AbsoluteAxisSurface, AuxiliaryButtonInput, ClusterPlacement, ControllerSurface,
    ControllerSurfaceInfo, DigitalControlSurface, DpadCluster, DpadHoldBehavior, DpadPresentation,
    FaceButton, FaceButtonCluster, FaceButtonInput, InputAxisRange, InputControlId, InputScale,
    InputTopology, MotionInput, MotorRole, OutputKind, OutputSurface, RealizationValidationStatus,
    StickInput, TargetRestriction, TriggerInput, TriggerInputKind, TriggerStack,
};
use gr_realization_api::RealizationTarget;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitchProSurface {
    common: ControllerSurface,
}
impl ControllerSurfaceInfo for SwitchProSurface {
    fn common_surface(&self) -> &ControllerSurface {
        &self.common
    }
}
impl SwitchProSurface {
    #[must_use]
    pub const fn common(&self) -> &ControllerSurface {
        &self.common
    }
}
pub(super) static DIGITAL: [DigitalControlSurface; 14] = [
    DigitalControlSurface {
        control: "b",
        event_code: 304,
    },
    DigitalControlSurface {
        control: "a",
        event_code: 305,
    },
    DigitalControlSurface {
        control: "y",
        event_code: 308,
    },
    DigitalControlSurface {
        control: "x",
        event_code: 307,
    },
    DigitalControlSurface {
        control: "l",
        event_code: 310,
    },
    DigitalControlSurface {
        control: "r",
        event_code: 311,
    },
    DigitalControlSurface {
        control: "zl",
        event_code: 312,
    },
    DigitalControlSurface {
        control: "zr",
        event_code: 313,
    },
    DigitalControlSurface {
        control: "minus",
        event_code: 314,
    },
    DigitalControlSurface {
        control: "plus",
        event_code: 315,
    },
    DigitalControlSurface {
        control: "home",
        event_code: 316,
    },
    DigitalControlSurface {
        control: "capture",
        event_code: 309,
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
pub(super) static AXES: [AbsoluteAxisSurface; 6] = [
    AbsoluteAxisSurface {
        control: "left-stick-x",
        event_code: 0,
        minimum: -32768,
        maximum: 32767,
        neutral: 0,
        flat: 0,
    },
    AbsoluteAxisSurface {
        control: "left-stick-y",
        event_code: 1,
        minimum: -32768,
        maximum: 32767,
        neutral: 0,
        flat: 0,
    },
    AbsoluteAxisSurface {
        control: "right-stick-x",
        event_code: 3,
        minimum: -32768,
        maximum: 32767,
        neutral: 0,
        flat: 0,
    },
    AbsoluteAxisSurface {
        control: "right-stick-y",
        event_code: 4,
        minimum: -32768,
        maximum: 32767,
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
];
pub(super) static NATIVE_OUTPUT_KINDS: &[OutputKind] = &[
    OutputKind::Rumble {
        motors: &[MotorRole::Left, MotorRole::Right],
    },
    OutputKind::PlayerIndicator { count: 4 },
];
static EVDEV_OUTPUT_KINDS: &[OutputKind] = &[OutputKind::Rumble {
    motors: &[MotorRole::Strong, MotorRole::Weak],
}];
static OUTPUTS: [OutputSurface; 1] = [OutputSurface {
    name: "switch-hd-rumble",
    event_type: 0,
    event_code: 0x10,
}];
pub(super) static RESTRICTIONS: [TargetRestriction; 1] = [TargetRestriction {
    feature: "console pairing",
    reason: "Steam/Linux mode deliberately omits Switch-console pairing and SPI calibration persistence",
}];
pub(super) static BT_RESTRICTIONS: [TargetRestriction; 5] = [
    RESTRICTIONS[0],
    TargetRestriction {
        feature: "Bluetooth radio and reconnection",
        reason: "Bluetooth-bus UHID is a local HID presentation, with no radio, BlueZ, discovery, pairing or reconnection transport",
    },
    TargetRestriction {
        feature: "NFC and infrared MCU",
        reason: "the Switch Pro-specific MCU 0x11/0x31 exchange is not established by pinned consumer sources; controller-family research leads are insufficient",
    },
    TargetRestriction {
        feature: "Bluetooth controller audio",
        reason: "the selected UHID HID report surface carries no PCM or headset transport; Bluetooth audio requires a separate endpoint",
    },
    TargetRestriction {
        feature: "opposing D-pad directions in simple report mode",
        reason: "Bluetooth input report 0x3F uses a single hat that cannot represent simultaneous opposing directions; full mode 0x30 preserves independent bits",
    },
];
pub(super) static EVDEV_RESTRICTIONS: [TargetRestriction; 5] = [
    common::FEEDBACK_RESTRICTION,
    TargetRestriction {
        feature: "HD rumble",
        reason: "evdev FF_RUMBLE represents two magnitudes, not Switch frequency/amplitude encoding",
    },
    TargetRestriction {
        feature: "motion",
        reason: "evdev has no faithful Switch Pro IMU presentation",
    },
    TargetRestriction {
        feature: "host-visible controller address",
        reason: "uinput has neither a unique-ID setter nor a USB controller-info channel",
    },
    RESTRICTIONS[0],
];
const STICK_AXIS: InputAxisRange = InputAxisRange {
    minimum: i16::MIN as i32,
    maximum: i16::MAX as i32,
    neutral: 0,
};
const MOTION_AXIS: InputAxisRange = InputAxisRange {
    minimum: i16::MIN as i32,
    maximum: i16::MAX as i32,
    neutral: 0,
};
static INPUT_AUXILIARY: [AuxiliaryButtonInput; 4] = [
    AuxiliaryButtonInput {
        id: InputControlId::new("minus"),
        label: "Minus",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("plus"),
        label: "Plus",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("home"),
        label: "Home",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("capture"),
        label: "Capture",
    },
];
static INPUT_FACE_BUTTONS: [FaceButtonInput; 4] = [
    FaceButtonInput {
        button: FaceButton::South,
        label: "B",
        placement: ClusterPlacement::SOUTH,
    },
    FaceButtonInput {
        button: FaceButton::East,
        label: "A",
        placement: ClusterPlacement::EAST,
    },
    FaceButtonInput {
        button: FaceButton::West,
        label: "Y",
        placement: ClusterPlacement::WEST,
    },
    FaceButtonInput {
        button: FaceButton::North,
        label: "X",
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
        x: STICK_AXIS,
        y: STICK_AXIS,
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
        x: STICK_AXIS,
        y: STICK_AXIS,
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
        label: "L",
        kind: TriggerInputKind::Button {
            id: InputControlId::new("l"),
        },
    },
    TriggerInput {
        label: "ZL",
        kind: TriggerInputKind::Button {
            id: InputControlId::new("zl"),
        },
    },
];
static RIGHT_TRIGGER_CONTROLS: [TriggerInput; 2] = [
    TriggerInput {
        label: "R",
        kind: TriggerInputKind::Button {
            id: InputControlId::new("r"),
        },
    },
    TriggerInput {
        label: "ZR",
        kind: TriggerInputKind::Button {
            id: InputControlId::new("zr"),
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
        touchpads: &[],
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
pub(super) static EVDEV_SURFACE: SwitchProSurface = SwitchProSurface {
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
pub(super) static HID_SURFACE: SwitchProSurface = SwitchProSurface {
    common: gr_controller_contract::construction::ControllerSurfaceSpec {
        target: RealizationTarget::LINUX_UHID_USB,
        validation_status: RealizationValidationStatus::ResearchBacked,
        digital_controls: &DIGITAL,
        axes: &AXES,
        outputs: &OUTPUTS,
        output_kinds: NATIVE_OUTPUT_KINDS,
        restrictions: &RESTRICTIONS,
        input_topology: &INPUT_TOPOLOGY_WITH_MOTION,
    }
    .build(),
};

pub(super) static BT_SURFACE: SwitchProSurface = SwitchProSurface {
    common: gr_controller_contract::construction::ControllerSurfaceSpec {
        target: RealizationTarget::LINUX_UHID_BLUETOOTH,
        validation_status: RealizationValidationStatus::ResearchBacked,
        digital_controls: &DIGITAL,
        axes: &AXES,
        outputs: &OUTPUTS,
        output_kinds: NATIVE_OUTPUT_KINDS,
        restrictions: &BT_RESTRICTIONS,
        input_topology: &INPUT_TOPOLOGY_WITH_MOTION,
    }
    .build(),
};
pub(super) static RETAINED_DUMMY: [TargetRestriction; 2] =
    [RESTRICTIONS[0], crate::retained::DUMMY_RESTRICTION];
pub(super) static USB_SURFACE: SwitchProSurface = SwitchProSurface {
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
