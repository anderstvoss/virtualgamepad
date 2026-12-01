//! Xbox 360 controller with XInput-native numeric domains.

mod worker_state;
use crate::{BatteryLevel, BatteryState, CreationOptions, common};
use gr_controller_contract::{
    AbsoluteAxisSurface, AuxiliaryButtonInput, ClusterPlacement, CommitError, ControlError,
    ControllerSurface, ControllerSurfaceInfo, DigitalControlSurface, DigitalControlUpdate,
    DpadCluster, DpadHoldBehavior, DpadPresentation, FaceButton, FaceButtonCluster,
    FaceButtonInput, InputAxisRange, InputControlId, InputTopology, MotorRole, OutputKind,
    OutputSurface, RealizationControllerDefinition, RealizationManifest, RealizationManifestEntry,
    RealizationValidationStatus, StickInput, TargetAwareControllerDriver, TargetRestriction,
    TriggerInput, TriggerInputKind, TriggerStack,
};
use gr_realization_api::{
    ControllerId, EvdevEvent, NativeAbsoluteAxis, NativeControllerRealization,
    NativeDeviceIdentity, NativeDummyHcdRealization, NativeEvdevRealization, ProviderError,
    ProviderFrame, ProviderRequirements, RawReverseEvent, RealizationSelection, RealizationTarget,
};

/// Xbox 360 signed thumb-stick value (`-32768..=32767`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Xbox360Axis(i16);
impl Xbox360Axis {
    #[must_use]
    pub const fn raw(self) -> i16 {
        self.0
    }
    #[must_use]
    pub const fn new(raw: i16) -> Self {
        Self(raw)
    }
}
/// Xbox 360 trigger value (`0..=255`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Xbox360Trigger(u8);
impl Xbox360Trigger {
    #[must_use]
    pub const fn raw(self) -> u8 {
        self.0
    }
    #[must_use]
    pub const fn new(raw: u8) -> Self {
        Self(raw)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Xbox360Control {
    A,
    B,
    X,
    Y,
    LeftShoulder,
    RightShoulder,
    Back,
    Start,
    Guide,
    LeftStickPress,
    RightStickPress,
}

/// Caller-owned native input levels. Battery metadata is separate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Xbox360Inputs {
    face: [bool; 4],
    dpad: [bool; 4],
    left: (Xbox360Axis, Xbox360Axis),
    right: (Xbox360Axis, Xbox360Axis),
    triggers: (Xbox360Trigger, Xbox360Trigger),
    buttons: [bool; 7],
}
impl Default for Xbox360Inputs {
    fn default() -> Self {
        Self {
            face: [false; 4],
            dpad: [false; 4],
            left: (Xbox360Axis(0), Xbox360Axis(0)),
            right: (Xbox360Axis(0), Xbox360Axis(0)),
            triggers: (Xbox360Trigger(0), Xbox360Trigger(0)),
            buttons: [false; 7],
        }
    }
}
impl Xbox360Inputs {
    #[must_use]
    pub const fn left_stick(&self) -> (Xbox360Axis, Xbox360Axis) {
        self.left
    }
    #[must_use]
    pub const fn right_stick(&self) -> (Xbox360Axis, Xbox360Axis) {
        self.right
    }
    #[must_use]
    pub const fn triggers(&self) -> (Xbox360Trigger, Xbox360Trigger) {
        self.triggers
    }
    #[must_use]
    pub const fn face_pressed(&self, button: FaceButton) -> bool {
        self.face[common::face_index(button)]
    }
    /// Current accepted value of a controller-native button.
    #[must_use]
    pub const fn native_pressed(&self, control: Xbox360Control) -> bool {
        match control {
            Xbox360Control::A => self.face[0],
            Xbox360Control::B => self.face[1],
            Xbox360Control::X => self.face[2],
            Xbox360Control::Y => self.face[3],
            Xbox360Control::LeftShoulder => self.buttons[0],
            Xbox360Control::RightShoulder => self.buttons[1],
            Xbox360Control::Back => self.buttons[2],
            Xbox360Control::Start => self.buttons[3],
            Xbox360Control::Guide => self.buttons[4],
            Xbox360Control::LeftStickPress => self.buttons[5],
            Xbox360Control::RightStickPress => self.buttons[6],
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
        left: (Xbox360Axis, Xbox360Axis),
        right: (Xbox360Axis, Xbox360Axis),
    ) {
        self.left = left;
        self.right = right;
    }
    /// Set both triggers in the family's native units.
    pub fn set_triggers(&mut self, left: Xbox360Trigger, right: Xbox360Trigger) {
        self.triggers = (left, right);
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
    pub fn set_native(&mut self, control: Xbox360Control, pressed: bool) {
        match control {
            Xbox360Control::A => self.face[0] = pressed,
            Xbox360Control::B => self.face[1] = pressed,
            Xbox360Control::X => self.face[2] = pressed,
            Xbox360Control::Y => self.face[3] = pressed,
            Xbox360Control::LeftShoulder => self.buttons[0] = pressed,
            Xbox360Control::RightShoulder => self.buttons[1] = pressed,
            Xbox360Control::Back => self.buttons[2] = pressed,
            Xbox360Control::Start => self.buttons[3] = pressed,
            Xbox360Control::Guide => self.buttons[4] = pressed,
            Xbox360Control::LeftStickPress => self.buttons[5] = pressed,
            Xbox360Control::RightStickPress => self.buttons[6] = pressed,
        }
    }
}
/// Accepted controller-owned battery metadata.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Xbox360Status {
    battery: BatteryState,
}
impl Xbox360Status {
    #[must_use]
    pub const fn battery(self) -> BatteryState {
        self.battery
    }
}
/// Supporting runtime/worker state. Applications edit `Xbox360Inputs`.
#[doc(hidden)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Xbox360SessionState {
    inputs: Xbox360Inputs,
    status: Xbox360Status,
}
impl Xbox360SessionState {
    #[must_use]
    pub const fn inputs(&self) -> &Xbox360Inputs {
        &self.inputs
    }
    #[must_use]
    pub const fn status(&self) -> Xbox360Status {
        self.status
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Xbox360Surface {
    common: ControllerSurface,
}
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
static DIGITAL: [DigitalControlSurface; 11] = [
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
static AXES: [AbsoluteAxisSurface; 8] = [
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
static EVDEV_OUTPUT_KINDS: &[OutputKind] = &[OutputKind::Rumble {
    motors: &[MotorRole::Strong, MotorRole::Weak],
}];
static OUTPUTS: [OutputSurface; 1] = [OutputSurface {
    name: "conventional-rumble",
    event_type: 21,
    event_code: 80,
}];
static HID_OUTPUTS: [OutputSurface; 0] = [];
const STANDARD_HID_IDENTITY_RESTRICTION: TargetRestriction = TargetRestriction {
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
static USBIP_RESTRICTIONS: [TargetRestriction; 4] = [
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
static RESTRICTIONS: [TargetRestriction; 3] = [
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
static INPUT_TOPOLOGY: InputTopology = gr_controller_contract::construction::InputTopologySpec {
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
static SURFACE: Xbox360Surface = Xbox360Surface {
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
static HID_SURFACE: Xbox360Surface = Xbox360Surface {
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
static RETAINED_DUMMY: [TargetRestriction; 6] = [
    DUMMY_HCD_RESTRICTIONS[0],
    DUMMY_HCD_RESTRICTIONS[1],
    DUMMY_HCD_RESTRICTIONS[2],
    DUMMY_HCD_RESTRICTIONS[3],
    crate::retained::DUMMY_RESTRICTION,
    common::DUMMY_JOURNAL_RESTRICTION,
];
static DUMMY_HCD_SURFACE: Xbox360Surface = Xbox360Surface {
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
static USBIP_SURFACE: Xbox360Surface = Xbox360Surface {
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

pub struct Xbox360Definition;
impl RealizationControllerDefinition for Xbox360Definition {
    fn controller_id(&self) -> ControllerId {
        ControllerId::new("virtualgamepad.xbox360")
    }
    fn realization_manifest(&self) -> RealizationManifest {
        static ENTRIES: [RealizationManifestEntry; 4] = [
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
                    requires_reverse_output: false,
                },
                audio_sidecar: None,
            },
            RealizationManifestEntry {
                target: RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
                provider_requirements: ProviderRequirements {
                    requires_reverse_output: false,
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
impl TargetAwareControllerDriver for Xbox360Definition {
    type State = Xbox360SessionState;
    type Frame = ProviderFrame;
    fn neutral_state(&self) -> Self::State {
        Xbox360SessionState::default()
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
                | RealizationTarget::LINUX_DUMMY_HCD_USB_HID
                | RealizationTarget::LINUX_USBIP_USB_AUDIO
        ) {
            return Err(common::unavailable(selection.target));
        }
        common::validate_hat(state.inputs.dpad)?;
        Ok(())
    }
    fn encode(
        &self,
        selection: RealizationSelection,
        state: &Self::State,
    ) -> Result<Self::Frame, ControlError> {
        if matches!(
            selection.target,
            RealizationTarget::LINUX_UHID_USB | RealizationTarget::LINUX_DUMMY_HCD_USB_HID
        ) {
            let frame = xbox_hid_frame(state);
            return if selection.target == RealizationTarget::LINUX_DUMMY_HCD_USB_HID {
                let ProviderFrame::HidInput {
                    report_id: None,
                    bytes,
                } = frame
                else {
                    unreachable!("standard Xbox HID report is unnumbered")
                };
                Ok(ProviderFrame::DummyHcdInput(bytes))
            } else {
                Ok(frame)
            };
        }
        let mut events = Vec::new();
        for (code, pressed) in [304, 305, 307, 308].into_iter().zip(state.inputs.face) {
            events.push(EvdevEvent {
                event_type: common::EV_KEY,
                code,
                value: i32::from(pressed),
            });
        }
        for (code, pressed) in [310, 311, 314, 315, 316, 317, 318]
            .into_iter()
            .zip(state.inputs.buttons)
        {
            events.push(EvdevEvent {
                event_type: common::EV_KEY,
                code,
                value: i32::from(pressed),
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
            EvdevEvent {
                event_type: common::EV_SYN,
                code: common::SYN_REPORT,
                value: 0,
            },
        ]);
        Ok(ProviderFrame::Evdev(events))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Xbox360OutputEvent {
    Other,
    HidLifecycle(gr_hid::Lifecycle),
    ForceFeedback(gr_realization_api::ForceFeedbackEvent),
    ProviderEvent(Vec<EvdevEvent>),
    HidOutput {
        report_id: Option<u8>,
        bytes: Vec<u8>,
    },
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
pub struct Xbox360Controller(common::ControllerSession<Xbox360Definition>);
impl Xbox360Controller {
    /// Latest accepted host values and revision, retained after close.
    /// USB worker snapshots refresh during service and orderly close.
    pub fn host_outputs(&self) -> Result<crate::retained::Xbox360OutputState, ControlError> {
        self.0.retained_outputs()
    }

    crate::host_output::journal_reads!(0, std::convert::Infallible);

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
    pub const fn inputs(&self) -> &Xbox360Inputs {
        &self.0.state().inputs
    }
    /// Accepted controller-owned battery metadata.
    #[must_use]
    pub const fn status(&self) -> Xbox360Status {
        self.0.state().status
    }
    #[must_use]
    pub fn surface(&self) -> &'static Xbox360Surface {
        match self.0.selection().target {
            RealizationTarget::LINUX_UHID_USB => &HID_SURFACE,
            RealizationTarget::LINUX_DUMMY_HCD_USB_HID => &DUMMY_HCD_SURFACE,
            RealizationTarget::LINUX_USBIP_USB_AUDIO => &USBIP_SURFACE,
            _ => &SURFACE,
        }
    }
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.0.is_dirty()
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
        edit: impl FnOnce(&mut Xbox360Inputs) -> Result<(), ControlError>,
    ) -> Result<(), ControlError> {
        self.0.edit_inputs(|state| edit(&mut state.inputs))
    }
    /// Replace the complete native input state as one validated edit.
    /// Call `commit()` to deliver it. Session metadata is preserved.
    ///
    /// # Errors
    /// Returns a control error if the session is closed or the snapshot cannot
    /// be represented by the selected realization.
    pub fn set_inputs(&mut self, state: Xbox360Inputs) -> Result<(), ControlError> {
        self.edit_inputs(|current| {
            *current = state;
            Ok(())
        })
    }
    pub fn set_digital(&mut self, update: DigitalControlUpdate) -> Result<(), ControlError> {
        self.0.apply_digital(update)
    }
    /// Enable or hide the semantic battery state without recreating the controller.
    pub fn set_battery_exposed(&mut self, exposed: bool) -> Result<(), ControlError> {
        self.0.update_state(|state| {
            state.status.battery.set_exposed(exposed);
            Ok(())
        })
    }
    /// Update the semantic battery percentage without recreating the controller.
    pub fn set_battery_level(&mut self, level: BatteryLevel) -> Result<(), ControlError> {
        self.0.update_state(|state| {
            state.status.battery.set_level(level);
            Ok(())
        })
    }
    pub fn set_native(
        &mut self,
        control: Xbox360Control,
        pressed: bool,
    ) -> Result<(), ControlError> {
        self.edit_inputs(|state| {
            state.set_native(control, pressed);
            Ok(())
        })
    }
    pub fn set_left_stick(&mut self, x: Xbox360Axis, y: Xbox360Axis) -> Result<(), ControlError> {
        self.edit_inputs(|state| {
            state.left = (x, y);
            Ok(())
        })
    }
    pub fn set_right_stick(&mut self, x: Xbox360Axis, y: Xbox360Axis) -> Result<(), ControlError> {
        self.edit_inputs(|state| {
            state.right = (x, y);
            Ok(())
        })
    }
    pub fn set_triggers(
        &mut self,
        left: Xbox360Trigger,
        right: Xbox360Trigger,
    ) -> Result<(), ControlError> {
        self.edit_inputs(|state| {
            state.set_triggers(left, right);
            Ok(())
        })
    }
    /// Release inputs as one accepted edit; call `commit()` to deliver it.
    /// Identity, battery metadata, protocol clocks and host-owned outputs survive.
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
    pub fn commit(&mut self) -> Result<(), CommitError> {
        self.0.commit()
    }
    pub fn close(&mut self) {
        self.0.close();
    }
    /// Compatibility alias for [`Self::service`]; this performs required protocol work.
    pub fn poll_output(
        &mut self,
        callback: &mut dyn FnMut(Xbox360OutputEvent),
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
        callback: &mut dyn FnMut(Xbox360OutputEvent),
    ) -> Result<(), ProviderError> {
        self.0.with_sink(|sink| {
            sink.drain(&mut |event| {
                let output = match event {
                    RawReverseEvent::HidLifecycle(event) => Xbox360OutputEvent::HidLifecycle(event),
                    RawReverseEvent::ForceFeedbackUpload { .. }
                    | RawReverseEvent::ForceFeedbackErase { .. } => Xbox360OutputEvent::Other,
                    RawReverseEvent::ForceFeedback(event) => {
                        Xbox360OutputEvent::ForceFeedback(event)
                    }
                    RawReverseEvent::Evdev(events) => Xbox360OutputEvent::ProviderEvent(events),
                    RawReverseEvent::HidOutput { report_id, bytes } => {
                        Xbox360OutputEvent::HidOutput { report_id, bytes }
                    }
                    RawReverseEvent::HidGetReportRequest {
                        request_id,
                        report_id,
                        report_type,
                    } => Xbox360OutputEvent::HidGetReportRequest {
                        request_id,
                        report_id,
                        report_type,
                    },
                    RawReverseEvent::HidSetReportRequest {
                        request_id,
                        report_id,
                        report_type,
                        bytes,
                    } => Xbox360OutputEvent::HidSetReportRequest {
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
fn realization() -> NativeControllerRealization {
    NativeControllerRealization::Evdev(NativeEvdevRealization {
        bus_type: 0x03,
        physical_path: None,
        device_name: "Virtual Xbox 360".into(),
        identity: NativeDeviceIdentity {
            vendor_id: 0x045e,
            product_id: 0x028e,
            version: 1,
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
fn hid_realization() -> NativeControllerRealization {
    // Microsoft Xbox identity would select native XInput packet decoding, while
    // this presentation uses the descriptor's generic nine-byte input layout.
    let (vendor, product) = gr_controller_wire::STANDARD_GAMEPAD_VIRTUAL_IDENTITY;
    common::hid_realization("Virtual Xbox 360 (standard HID)", vendor, product)
}
/// Family options for the wired Xbox 360 presentation. This family has no
/// restorable host-visible controller identity.
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct Xbox360Options {}

/// Create an exact realization with fresh session state.
pub fn create_xbox360(
    options: CreationOptions,
    _family: Xbox360Options,
) -> Result<Xbox360Controller, ProviderError> {
    let realization = match options.target {
        RealizationTarget::LINUX_UINPUT => realization(),
        RealizationTarget::LINUX_UHID_USB => hid_realization(),
        RealizationTarget::LINUX_DUMMY_HCD_USB_HID => {
            NativeControllerRealization::DummyHcd(NativeDummyHcdRealization {
                controller: gr_controller_wire::registry::ids::XBOX360,
            })
        }
        _ => {
            return Err(ProviderError::Unsupported {
                reason: "unknown deployment target".into(),
            });
        }
    };
    common::create(Xbox360Definition, realization, options).map(Xbox360Controller)
}

/// Bind a pre-opened, unprivileged USB worker to the typed controller contract.
#[must_use]
pub fn create_xbox360_usb_worker(
    bridge: Box<dyn common::WorkerBridge<Xbox360SessionState>>,
) -> Xbox360Controller {
    let selection = RealizationSelection {
        controller: ControllerId::new("virtualgamepad.xbox360"),
        target: RealizationTarget::LINUX_USBIP_USB_AUDIO,
    };
    Xbox360Controller(common::ControllerSession::worker(
        Xbox360Definition,
        selection,
        bridge,
    ))
}

impl common::HidDriver for Xbox360Definition {
    type HostCommand = std::convert::Infallible;
    const JOURNAL_LIMITS: Option<crate::host_output::FamilyJournalLimits> =
        Some(crate::host_output::FamilyJournalLimits {
            records: 64,
            bytes: 4096,
            record_bytes: 80,
            batch: 16,
            hid_wire_bytes: 0,
        });

    fn attach_journal(
        protocol: &mut Self::Hid,
        journal: crate::host_output::Journal<Self::HostCommand>,
    ) {
        protocol.attach_journal(journal, None);
    }

    fn transition_inputs(previous: &Self::State, next: &mut Self::State) {
        next.status = previous.status;
    }

    fn neutralize_state(state: &mut Self::State) {
        state.inputs = Xbox360Inputs::default();
    }

    type Hid = common::SnapshotProtocol<Xbox360SessionState, crate::retained::Xbox360OutputState>;
    fn hid_protocol(&self, _: gr_realization_api::RealizationSessionId, _: [u8; 6]) -> Self::Hid {
        fn encode(state: &Xbox360SessionState, _: u64, _: u8) -> gr_hid::Report {
            common::logical_input(xbox_hid_frame(state))
        }
        common::SnapshotProtocol::new(
            Xbox360SessionState::default(),
            encode,
            |_| Err(gr_hid::ReplyError::Unsupported),
            std::collections::BTreeMap::new(),
            [false; 3],
            None,
        )
    }
}

fn xbox_hid_frame(state: &Xbox360SessionState) -> ProviderFrame {
    let byte = |value: i16| u8::try_from((i32::from(value) + 32_768) >> 8).unwrap_or(0);
    common::hid_gamepad_frame(
        state.inputs.face,
        state.inputs.dpad,
        &state.inputs.buttons,
        [
            byte(state.inputs.left.0.raw()),
            byte(state.inputs.left.1.raw()),
            state.inputs.triggers.0.raw(),
            byte(state.inputs.right.0.raw()),
            byte(state.inputs.right.1.raw()),
            state.inputs.triggers.1.raw(),
        ],
    )
}

/// Workspace test seam. Never opens a real provider or accepts runtime profiles.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub fn test_controller(
    session: Box<dyn gr_realization_api::NativeProviderSession>,
) -> Result<Xbox360Controller, ProviderError> {
    common::injected(Xbox360Definition, session).map(Xbox360Controller)
}

impl crate::registry::ControllerFamily for Xbox360Definition {
    const SPEC: &'static crate::registry::FamilySpec = &gr_controller_wire::registry::XBOX360;
    const OUTPUT_KINDS: &'static [OutputKind] = EVDEV_OUTPUT_KINDS;
    const SUBSYSTEMS: &'static [crate::registry::FamilyOperation] =
        crate::registry::AUDIO_SUBSYSTEMS;
    const REFUSED_OPERATIONS: &'static [crate::registry::FamilyOperation] = &[
        crate::registry::refusal(
            RESTRICTIONS[0],
            &[
                RealizationTarget::LINUX_UINPUT,
                RealizationTarget::LINUX_UHID_USB,
            ],
        ),
        crate::registry::refusal(
            RESTRICTIONS[1],
            &[
                RealizationTarget::LINUX_UINPUT,
                RealizationTarget::LINUX_UHID_USB,
                RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
            ],
        ),
        crate::registry::refusal(
            RESTRICTIONS[2],
            &[
                RealizationTarget::LINUX_UINPUT,
                RealizationTarget::LINUX_UHID_USB,
                RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
                RealizationTarget::LINUX_USBIP_USB_AUDIO,
            ],
        ),
        crate::registry::refusal(
            STANDARD_HID_IDENTITY_RESTRICTION,
            &[
                RealizationTarget::LINUX_UHID_USB,
                RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
                RealizationTarget::LINUX_USBIP_USB_AUDIO,
            ],
        ),
        crate::registry::FamilyOperation {
            name: "dummy_hcd XInput/xpad protocol",
            ..crate::registry::refusal(
                RETAINED_DUMMY[3],
                &[RealizationTarget::LINUX_DUMMY_HCD_USB_HID],
            )
        },
        crate::registry::FamilyOperation {
            name: "dummy_hcd retained host outputs",
            ..crate::registry::refusal(
                RETAINED_DUMMY[4],
                &[RealizationTarget::LINUX_DUMMY_HCD_USB_HID],
            )
        },
        crate::registry::FamilyOperation {
            name: "USB/IP XInput/xpad protocol",
            ..crate::registry::refusal(
                USBIP_RESTRICTIONS[2],
                &[RealizationTarget::LINUX_USBIP_USB_AUDIO],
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
        &INPUT_TOPOLOGY
    }
    fn manifest() -> RealizationManifest {
        Self.realization_manifest()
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
                &DUMMY_HCD_SURFACE.common,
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
impl crate::common::session_tests::InputFixture for Xbox360SessionState {
    type Inputs = Xbox360Inputs;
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
impl crate::common::session_tests::ControllerFixture for Xbox360Controller {
    type State = Xbox360SessionState;
    fn test_state(&self) -> &Self::State {
        self.0.state()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::session_tests::ControllerFixture as _;

    #[test]
    fn input_values_are_independent_of_battery_metadata() {
        use common::session_tests::input_validation_session;
        let neutral = Xbox360Inputs::default();
        assert_eq!(neutral, neutral.clone());
        assert_eq!(
            neutral.left_stick(),
            (Xbox360Axis::new(0), Xbox360Axis::new(0))
        );
        assert_eq!(
            neutral.triggers(),
            (Xbox360Trigger::new(0), Xbox360Trigger::new(0))
        );
        for target in [
            RealizationTarget::LINUX_UINPUT,
            RealizationTarget::LINUX_UHID_USB,
            RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
            RealizationTarget::LINUX_USBIP_USB_AUDIO,
        ] {
            let session = input_validation_session(Xbox360Definition, target, [false; 3]);
            let mut controller = Xbox360Controller(session);
            controller.service(&mut |_| {}).unwrap();
            controller.set_battery_exposed(true).unwrap();
            controller
                .set_battery_level(BatteryLevel::new(37).unwrap())
                .unwrap();
            let status = controller.status();
            let outputs = controller.host_outputs();
            let mut inputs = neutral.clone();
            inputs.set_native(Xbox360Control::A, true);
            inputs.set_sticks(
                (Xbox360Axis::new(i16::MIN), Xbox360Axis::new(i16::MAX)),
                (Xbox360Axis::new(123), Xbox360Axis::new(-456)),
            );
            inputs.set_triggers(Xbox360Trigger::new(17), Xbox360Trigger::new(231));
            inputs.set_digital(DigitalControlUpdate::Dpad {
                direction: gr_controller_contract::DpadDirection::Up,
                pressed: true,
            });
            controller.set_inputs(inputs.clone()).unwrap();
            assert_eq!(controller.inputs(), &inputs);
            assert_eq!(controller.status(), status);
            controller.commit().unwrap();
            controller.edit_inputs(|_| Ok(())).unwrap();
            controller.set_inputs(inputs.clone()).unwrap();
            assert!(!controller.is_dirty());
            assert!(
                controller
                    .edit_inputs(|candidate| {
                        candidate.set_triggers(Xbox360Trigger::new(99), Xbox360Trigger::new(77));
                        candidate.set_digital(DigitalControlUpdate::Dpad {
                            direction: gr_controller_contract::DpadDirection::Down,
                            pressed: true,
                        });
                        Ok(())
                    })
                    .is_err()
            );
            assert_eq!(controller.inputs(), &inputs);
            assert_eq!(controller.status(), status);
            assert!(!controller.is_dirty());
            controller.neutralize().unwrap();
            assert_eq!(controller.inputs(), &neutral);
            assert_eq!(controller.status(), status);
            assert_eq!(controller.host_outputs(), outputs);
            controller.close();
            controller.close();
            assert_eq!(controller.status(), status);
            assert_eq!(
                controller.set_inputs(neutral.clone()),
                Err(ControlError::Closed)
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
            let (session, io) = snapshot_session(Xbox360Definition, target, [false; 3]);
            let mut controller = Xbox360Controller(session);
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
                |state: &mut Xbox360Inputs| {
                    state.set_native(Xbox360Control::A, true);
                    state.set_digital(DigitalControlUpdate::Dpad {
                        direction: gr_controller_contract::DpadDirection::Up,
                        pressed: true,
                    });
                    Ok(())
                },
                |state: &mut Xbox360Inputs| {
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

    #[test]
    fn field_edits_and_snapshots_share_validation_and_transitions() {
        use common::session_tests::{check_opposing_dpad, input_validation_session};

        for target in [
            RealizationTarget::LINUX_UINPUT,
            RealizationTarget::LINUX_UHID_USB,
            RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
            RealizationTarget::LINUX_USBIP_USB_AUDIO,
        ] {
            let session = input_validation_session(Xbox360Definition, target, [false; 3]);
            let mut controller = Xbox360Controller(session);
            controller.service(&mut |_| {}).unwrap();
            check_opposing_dpad!(controller, true);
            controller.neutralize().unwrap();
            controller.commit().unwrap();
            controller.close();
            controller.close();
            let accepted = controller.test_state().clone();
            assert_eq!(controller.neutralize(), Err(ControlError::Closed));
            assert_eq!(controller.test_state(), &accepted);
        }
    }

    #[test]
    fn whole_state_through_each_report_encoder() {
        use common::session_tests::{check_snapshot_session, snapshot_session};
        for target in [
            RealizationTarget::LINUX_UINPUT,
            RealizationTarget::LINUX_UHID_USB,
            RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
        ] {
            let (session, io) = snapshot_session(Xbox360Definition, target, [false, false, false]);
            let mut controller = Xbox360Controller(session);
            controller
                .0
                .update_state(|current| {
                    current.status.battery.set_exposed(true);
                    current
                        .status
                        .battery
                        .set_level(crate::BatteryLevel::new(37).unwrap());
                    Ok(())
                })
                .unwrap();
            let axis = Xbox360Axis::new;
            let snapshot = Xbox360SessionState {
                inputs: Xbox360Inputs {
                    face: [true; 4],
                    dpad: [true, false, false, true],
                    left: (axis(i16::MIN), axis(i16::MAX)),
                    right: (axis(i16::MAX), axis(i16::MIN)),
                    buttons: [true; 7],
                    triggers: (Xbox360Trigger::new(255), Xbox360Trigger::new(23)),
                },
                status: Xbox360Status::default(),
            };
            let expected = Xbox360SessionState {
                inputs: (snapshot.clone()).inputs,
                status: Xbox360Status {
                    battery: controller.test_state().status.battery,
                },
            };
            let mut bad = snapshot.clone();
            bad.inputs.face[0] = false;
            bad.inputs.dpad[1] = true;
            let invalid = Some((
                bad,
                ControlError::UnsupportedControl {
                    control: "opposing D-pad directions on a hat",
                },
            ));
            check_snapshot_session!(
                controller,
                io,
                snapshot,
                expected,
                invalid,
                Xbox360Definition
                    .encode(controller.0.selection(), controller.test_state())
                    .unwrap(),
                &[]
            );
        }
    }

    use gr_realization_api::RealizationSessionId;

    #[test]
    fn standard_hid_identity_does_not_select_a_native_xbox_wire_decoder() {
        let NativeControllerRealization::Uhid(profile) = hid_realization() else {
            panic!("UHID presentation required");
        };
        // Microsoft 045e:028e selects a native Xbox decoder in HIDAPI consumers.
        // This controller instead emits the descriptor's nine-byte generic frame.
        assert_eq!(
            (profile.identity.vendor_id, profile.identity.product_id),
            (0, 0)
        );
        assert!(profile.device_name.contains("standard HID"));
        for surface in [&HID_SURFACE, &DUMMY_HCD_SURFACE, &USBIP_SURFACE] {
            assert!(
                surface
                    .common
                    .restrictions()
                    .iter()
                    .any(
                        |restriction| restriction.feature == "Xbox protocol identity"
                            && restriction.reason.contains("neutral virtual identity")
                            && restriction.reason.contains("different wire layout")
                    )
            );
        }
        assert_eq!(
            profile.descriptor,
            gr_controller_wire::STANDARD_GAMEPAD_DESCRIPTOR
        );
        let ProviderFrame::HidInput { bytes, report_id } =
            xbox_hid_frame(&Xbox360SessionState::default())
        else {
            panic!("generic HID input required");
        };
        assert_eq!(report_id, None);
        assert_eq!(bytes.len(), 9);
        let NativeControllerRealization::Evdev(evdev) = realization() else {
            panic!("evdev presentation required");
        };
        assert_eq!(
            (evdev.identity.vendor_id, evdev.identity.product_id),
            (0x045e, 0x028e)
        );
    }

    #[test]
    fn every_xbox_target_has_the_valid_complete_input_topology() {
        for surface in [&SURFACE, &HID_SURFACE, &DUMMY_HCD_SURFACE] {
            assert_eq!(surface.common.input_topology().validate(), Ok(()));
            assert_eq!(surface.common.input_topology().sticks().len(), 2);
            assert_eq!(surface.common.input_topology().trigger_stacks().len(), 2);
            assert!(surface.common.input_topology().motion().is_empty());
        }
    }

    #[test]
    fn neutralization_releases_native_inputs_and_preserves_metadata() {
        let mut expected = Xbox360SessionState::default();
        expected.status.battery.set_exposed(true);
        expected
            .status
            .battery
            .set_level(crate::BatteryLevel::new(37).unwrap());
        let mut state = expected.clone();
        state.inputs.face.fill(true);
        state.inputs.dpad.fill(true);
        state.inputs.buttons.fill(true);
        state.inputs.left = (Xbox360Axis(100), Xbox360Axis(200));
        state.inputs.right = (Xbox360Axis(200), Xbox360Axis(100));
        state.inputs.triggers = (Xbox360Trigger(255), Xbox360Trigger(255));
        <Xbox360Definition as common::HidDriver>::neutralize_state(&mut state);
        assert_eq!(state, expected);
        <Xbox360Definition as common::HidDriver>::neutralize_state(&mut state);
        assert_eq!(state, expected);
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

    // Decode this descriptor's short items independently of the encoder. This
    // models Linux generic Game Pad button mapping: BTN_GAMEPAD + usage - 1.
    fn standard_hid_button_codes() -> Vec<(usize, u16)> {
        let descriptor = gr_controller_wire::STANDARD_GAMEPAD_DESCRIPTOR;
        let (mut page, mut size, mut count, mut offset) = (0, 0, 0, 0);
        let mut usages = Vec::new();
        let mut mapped = Vec::new();
        let mut cursor = 0;
        while cursor < descriptor.len() {
            let tag = descriptor[cursor];
            let length = match tag & 3 {
                3 => 4,
                n => usize::from(n),
            };
            let mut value = 0;
            for byte in 0..length {
                value |= usize::from(descriptor[cursor + 1 + byte]) << (8 * byte);
            }
            match tag & 0xfc {
                0x04 => page = value,
                0x74 => size = value,
                0x94 => count = value,
                0x08 | 0x18 => usages.push(value),
                0x28 => {
                    let first = usages.pop().unwrap();
                    usages.extend(first..=value);
                }
                0x80 => {
                    if page == 9 && value & 1 == 0 {
                        assert_eq!(size, 1);
                        assert_eq!(usages.len(), count);
                        for (bit, usage) in usages.iter().enumerate() {
                            mapped.push((offset + bit, 304 + u16::try_from(usage - 1).unwrap()));
                        }
                    }
                    offset += size * count;
                    usages.clear();
                }
                // Main items reset local usages.
                _ if tag & 0x0c == 0 => usages.clear(),
                _ => {}
            }
            cursor += 1 + length;
        }
        assert_eq!(offset, 72);
        mapped
    }

    #[test]
    fn standard_hid_individual_buttons_match_xpad_evdev_without_phantom_keys() {
        let mapping = standard_hid_button_codes();
        let controls = [
            (Xbox360Control::A, 304),
            (Xbox360Control::B, 305),
            (Xbox360Control::X, 307),
            (Xbox360Control::Y, 308),
            (Xbox360Control::LeftShoulder, 310),
            (Xbox360Control::RightShoulder, 311),
            (Xbox360Control::Back, 314),
            (Xbox360Control::Start, 315),
            (Xbox360Control::Guide, 316),
            (Xbox360Control::LeftStickPress, 317),
            (Xbox360Control::RightStickPress, 318),
        ];
        assert_eq!(
            mapping.iter().map(|(_, code)| *code).collect::<Vec<_>>(),
            controls.iter().map(|(_, code)| *code).collect::<Vec<_>>()
        );
        for (control, expected) in controls {
            let mut state = Xbox360SessionState::default();
            for pressed in [true, false, true, false] {
                state.inputs.set_native(control, pressed);
                for target in [
                    RealizationTarget::LINUX_UHID_USB,
                    RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
                ] {
                    let frame = Xbox360Definition
                        .encode(
                            RealizationSelection {
                                controller: Xbox360Definition.controller_id(),
                                target,
                            },
                            &state,
                        )
                        .unwrap();
                    let (ProviderFrame::HidInput { bytes, .. }
                    | ProviderFrame::DummyHcdInput(bytes)) = frame
                    else {
                        panic!("HID realization");
                    };
                    let active: Vec<_> = mapping
                        .iter()
                        .filter(|(bit, _)| bytes[bit / 8] & (1 << (bit % 8)) != 0)
                        .map(|(_, code)| *code)
                        .collect();
                    assert_eq!(active, if pressed { vec![expected] } else { vec![] });
                    assert_eq!(bytes[1] & 0xf8, 0, "padding remains clear");
                }
            }
        }
    }

    #[test]
    fn standard_hid_axes_match_unsigned_descriptor_and_trigger_positions() {
        let axes = |state: &Xbox360SessionState| {
            let ProviderFrame::HidInput { bytes, .. } = xbox_hid_frame(state) else {
                panic!("expected HID frame");
            };
            assert_eq!(bytes.len(), 9);
            bytes[3..].to_vec()
        };
        assert_eq!(
            axes(&Xbox360SessionState::default()),
            [128, 128, 0, 128, 128, 0]
        );
        let mut state = Xbox360SessionState {
            inputs: Xbox360Inputs {
                left: (Xbox360Axis(i16::MIN), Xbox360Axis(i16::MAX)),
                right: (Xbox360Axis(i16::MAX), Xbox360Axis(i16::MIN)),
                triggers: (Xbox360Trigger(17), Xbox360Trigger(231)),
                ..Default::default()
            },
            status: Xbox360Status::default(),
        };
        assert_eq!(axes(&state), [0, 255, 17, 255, 0, 231]);
        state.inputs.triggers = (Xbox360Trigger(255), Xbox360Trigger(0));
        assert_eq!(axes(&state), [0, 255, 255, 255, 0, 0]);
    }

    #[test]
    fn battery_state_is_available_in_the_xbox_controller_model() {
        let mut state = Xbox360SessionState::default();
        assert!(!state.status.battery().is_exposed());
        state.status.battery.set_exposed(true);
        state
            .status
            .battery
            .set_level(BatteryLevel::new(42).expect("battery level"));
        assert!(state.status.battery().is_exposed());
        assert_eq!(state.status.battery().level().percent(), 42);
    }

    #[test]
    fn native_a_and_spatial_south_share_one_physical_button() {
        let mut state = Xbox360SessionState::default();
        Xbox360Definition
            .apply_digital(
                &mut state,
                DigitalControlUpdate::FaceButton {
                    button: FaceButton::South,
                    pressed: true,
                },
            )
            .expect("digital update");
        assert!(state.inputs.face_pressed(FaceButton::South));
        state.inputs.set_native(Xbox360Control::A, false);
        assert!(!state.inputs.face_pressed(FaceButton::South));
    }

    #[test]
    fn surface_keeps_xbox_dead_zones_visible_to_callers() {
        assert_eq!(SURFACE.common.axes()[0].flat, 7849);
        assert_eq!(SURFACE.common.axes()[3].flat, 8689);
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
        assert!(HID_SURFACE.common.outputs().is_empty());
        assert!(
            !Xbox360Definition.realization_manifest().entries()[1]
                .provider_requirements
                .requires_reverse_output
        );
    }

    #[test]
    fn dummy_hcd_is_explicit_standard_hid_not_xinput() {
        let frame = Xbox360Definition
            .encode(
                RealizationSelection {
                    controller: Xbox360Definition.controller_id(),
                    target: RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
                },
                &Xbox360SessionState::default(),
            )
            .expect("DummyHcd Xbox HID frame");
        assert!(matches!(frame, ProviderFrame::DummyHcdInput(bytes) if bytes.len() == 9));
        assert!(
            DUMMY_HCD_SURFACE
                .common
                .restrictions()
                .iter()
                .any(|restriction| restriction.feature == "XInput/xpad protocol")
        );
    }

    #[test]
    #[ignore = "requires the installed root-owned DummyHcd broker"]
    fn dummy_hcd_broker_opens_and_delivers_the_xbox_hid_report() {
        let mut controller = create_xbox360(
            CreationOptions {
                target: RealizationTarget::LINUX_DUMMY_HCD_USB_HID,
                session: RealizationSessionId(0x5842_4f58),
            },
            Xbox360Options::default(),
        )
        .expect("open Xbox HID through the privileged broker");
        controller.commit().expect("deliver Xbox HID report");
        controller.close();
    }
}
