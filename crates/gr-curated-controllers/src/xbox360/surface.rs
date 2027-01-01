use super::Xbox360Surface;
use crate::common;
use gr_controller_contract::{
    AbsoluteAxisSurface, AuxiliaryButtonInput, ClusterPlacement, ControllerSurface,
    ControllerSurfaceInfo, DigitalControlSurface, DpadCluster, DpadHoldBehavior, DpadPresentation,
    FaceButton, FaceButtonCluster, FaceButtonInput, InputAxisRange, InputControlId, InputTopology,
    MotorRole, OutputKind, OutputSurface, RealizationValidationStatus, StickInput,
    TargetRestriction, TriggerInput, TriggerInputKind, TriggerStack,
};
use gr_realization_api::RealizationTarget;

impl ControllerSurfaceInfo for Xbox360Surface {
    fn common_surface(&self) -> &ControllerSurface {
        &self.common
    }
}
impl Xbox360Surface {
    #[must_use]
    pub const fn common(&self) -> &ControllerSurface {
        &self.common
    }
}
pub(super) static DIGITAL: [DigitalControlSurface; 11] = [
    DigitalControlSurface {
        control: "a",
        event_code: 304,
    },
    DigitalControlSurface {
        control: "b",
        event_code: 305,
    },
    DigitalControlSurface {
        control: "x",
        event_code: 307,
    },
    DigitalControlSurface {
        control: "y",
        event_code: 308,
    },
    DigitalControlSurface {
        control: "left-shoulder",
        event_code: 310,
    },
    DigitalControlSurface {
        control: "right-shoulder",
        event_code: 311,
    },
    DigitalControlSurface {
        control: "back",
        event_code: 314,
    },
    DigitalControlSurface {
        control: "start",
        event_code: 315,
    },
    DigitalControlSurface {
        control: "guide",
        event_code: 316,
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
pub(super) static AXES: [AbsoluteAxisSurface; 8] = [
    AbsoluteAxisSurface {
        control: "left-stick-x",
        event_code: 0,
        minimum: -32768,
        maximum: 32767,
        neutral: 0,
        flat: 7849,
    },
    AbsoluteAxisSurface {
        control: "left-stick-y",
        event_code: 1,
        minimum: -32768,
        maximum: 32767,
        neutral: 0,
        flat: 7849,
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
        minimum: -32768,
        maximum: 32767,
        neutral: 0,
        flat: 8689,
    },
    AbsoluteAxisSurface {
        control: "right-stick-y",
        event_code: 4,
        minimum: -32768,
        maximum: 32767,
        neutral: 0,
        flat: 8689,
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
];
static NATIVE_OUTPUT_KINDS: &[OutputKind] = &[];
pub(super) static EVDEV_OUTPUT_KINDS: &[OutputKind] = &[OutputKind::Rumble {
    motors: &[MotorRole::Strong, MotorRole::Weak],
}];
static OUTPUTS: [OutputSurface; 1] = [OutputSurface {
    name: "conventional-rumble",
    event_type: 21,
    event_code: 80,
}];
static HID_OUTPUTS: [OutputSurface; 0] = [];
pub(super) const STANDARD_HID_IDENTITY_RESTRICTION: TargetRestriction = TargetRestriction {
    feature: "Xbox protocol identity",
    reason: "standard HID uses a neutral virtual identity; vendor-native Xbox decoders require a different wire layout",
};
static DUMMY_HCD_RESTRICTIONS: [TargetRestriction; 4] = [
    STANDARD_HID_IDENTITY_RESTRICTION,
    TargetRestriction {
        feature: "headset-audio",
        reason: "requires a separately declared audio sidecar",
    },
    TargetRestriction {
        feature: "chatpad",
        reason: "requires controller-native accessory transport",
    },
    TargetRestriction {
        feature: "XInput/xpad protocol",
        reason: "this best-effort USB attachment is curated standard HID, not the proprietary Xbox USB protocol",
    },
];
pub(super) static USBIP_RESTRICTIONS: [TargetRestriction; 4] = [
    STANDARD_HID_IDENTITY_RESTRICTION,
    TargetRestriction {
        feature: "chatpad",
        reason: "requires controller-native accessory transport",
    },
    TargetRestriction {
        feature: "XInput/xpad protocol",
        reason: "this functional USB attachment uses standard HID, not the proprietary Xbox USB protocol",
    },
    common::USBIP_JOURNAL_RESTRICTION,
];
pub(super) static RESTRICTIONS: [TargetRestriction; 3] = [
    common::FEEDBACK_RESTRICTION,
    TargetRestriction {
        feature: "headset-audio",
        reason: "requires a separately declared audio sidecar",
    },
    TargetRestriction {
        feature: "chatpad",
        reason: "requires controller-native accessory transport",
    },
];
static HID_RESTRICTIONS: [TargetRestriction; 4] = [
    RESTRICTIONS[0],
    RESTRICTIONS[1],
    RESTRICTIONS[2],
    STANDARD_HID_IDENTITY_RESTRICTION,
];
const STICK_AXIS: InputAxisRange = InputAxisRange {
    minimum: i16::MIN as i32,
    maximum: i16::MAX as i32,
    neutral: 0,
};
const TRIGGER_AXIS: InputAxisRange = InputAxisRange {
    minimum: 0,
    maximum: 255,
    neutral: 0,
};
static INPUT_AUXILIARY: [AuxiliaryButtonInput; 3] = [
    AuxiliaryButtonInput {
        id: InputControlId::new("back"),
        label: "Back",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("start"),
        label: "Start",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("guide"),
        label: "Guide",
    },
];
static INPUT_FACE_BUTTONS: [FaceButtonInput; 4] = [
    FaceButtonInput {
        button: FaceButton::South,
        label: "A",
        placement: ClusterPlacement::SOUTH,
    },
    FaceButtonInput {
        button: FaceButton::East,
        label: "B",
        placement: ClusterPlacement::EAST,
    },
    FaceButtonInput {
        button: FaceButton::West,
        label: "X",
        placement: ClusterPlacement::WEST,
    },
    FaceButtonInput {
        button: FaceButton::North,
        label: "Y",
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
        label: "Left shoulder",
        kind: TriggerInputKind::Button {
            id: InputControlId::new("left-shoulder"),
        },
    },
    TriggerInput {
        label: "Left trigger",
        kind: TriggerInputKind::Axis {
            id: InputControlId::new("left-trigger"),
            range: TRIGGER_AXIS,
        },
    },
];
static RIGHT_TRIGGER_CONTROLS: [TriggerInput; 2] = [
    TriggerInput {
        label: "Right shoulder",
        kind: TriggerInputKind::Button {
            id: InputControlId::new("right-shoulder"),
        },
    },
    TriggerInput {
        label: "Right trigger",
        kind: TriggerInputKind::Axis {
            id: InputControlId::new("right-trigger"),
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
pub(super) static SURFACE: Xbox360Surface = Xbox360Surface {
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
pub(super) static HID_SURFACE: Xbox360Surface = Xbox360Surface {
    common: gr_controller_contract::construction::ControllerSurfaceSpec {
        target: RealizationTarget::LINUX_UHID_USB,
        validation_status: RealizationValidationStatus::ResearchBacked,
        digital_controls: &DIGITAL,
        axes: &AXES,
        outputs: &HID_OUTPUTS,
        output_kinds: NATIVE_OUTPUT_KINDS,
        restrictions: &HID_RESTRICTIONS,
        input_topology: &INPUT_TOPOLOGY,
    }
    .build(),
};
pub(super) static RETAINED_DUMMY: [TargetRestriction; 6] = [
    DUMMY_HCD_RESTRICTIONS[0],
    DUMMY_HCD_RESTRICTIONS[1],
    DUMMY_HCD_RESTRICTIONS[2],
    DUMMY_HCD_RESTRICTIONS[3],
    crate::retained::DUMMY_RESTRICTION,
    common::DUMMY_JOURNAL_RESTRICTION,
];
pub(super) static DUMMY_HCD_SURFACE: Xbox360Surface = Xbox360Surface {
    common: gr_controller_contract::construction::ControllerSurfaceSpec {
        target: RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
        validation_status: RealizationValidationStatus::ResearchBacked,
        digital_controls: &DIGITAL,
        axes: &AXES,
        outputs: &HID_OUTPUTS,
        output_kinds: NATIVE_OUTPUT_KINDS,
        restrictions: &RETAINED_DUMMY,
        input_topology: &INPUT_TOPOLOGY,
    }
    .build(),
};
pub(super) static USBIP_SURFACE: Xbox360Surface = Xbox360Surface {
    common: gr_controller_contract::construction::ControllerSurfaceSpec {
        target: RealizationTarget::LINUX_USBIP_USB_AUDIO,
        validation_status: RealizationValidationStatus::ResearchBacked,
        digital_controls: &DIGITAL,
        axes: &AXES,
        outputs: &HID_OUTPUTS,
        output_kinds: NATIVE_OUTPUT_KINDS,
        restrictions: &USBIP_RESTRICTIONS,
        input_topology: &INPUT_TOPOLOGY,
    }
    .build(),
};
