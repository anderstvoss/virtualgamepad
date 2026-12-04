//! Demo-only native conversions. No generic mutable controller state is exported.
use super::{
    DigitalControlUpdate, DualSenseAxis, DualSenseControl, DualSenseEditor, DualSenseTouchContact,
    DualSenseTrigger, DualShock4Axis, DualShock4Control, DualShock4Editor, DualShock4MotionSample,
    DualShock4TouchContact, DualShock4TouchSlot, DualShock4Trigger, InputEvent, InputValue,
    MotionSample, SwitchProAxis, SwitchProControl, SwitchProEditor, SwitchProMotionSample,
    TouchSlot, Xbox360Axis, Xbox360Control, Xbox360Editor, Xbox360Trigger,
};
use virtualgamepad::{InputControlId, InputTopology};

mod wii;
pub(super) use wii::apply_wii_event;

pub(super) type MotionValues = ([i32; 3], [i32; 3]);
pub(super) type TouchPoints = Vec<Option<(u32, u32)>>;
#[derive(Clone, Copy)]
pub(super) struct PlacedButton {
    pub(super) id: Option<InputControlId>,
    pub(super) label: &'static str,
    pub(super) column: u8,
    pub(super) row: u8,
    pub(super) help: Option<&'static str>,
}
pub(super) struct PlacedButtonGroup {
    pub(super) title: &'static str,
    pub(super) hold_key: InputControlId,
    pub(super) buttons: &'static [PlacedButton],
    pub(super) beside_sticks: &'static [InputControlId],
}
#[derive(Clone, Copy)]
pub(super) struct MotionSensorView {
    pub(super) range: virtualgamepad::InputAxisRange,
    pub(super) scale: [virtualgamepad::InputScale; 3],
    pub(super) enabled: bool,
}
#[derive(Clone, Copy)]
pub(super) struct MotionView {
    pub(super) id: InputControlId,
    pub(super) title: &'static str,
    pub(super) gyroscope: Option<MotionSensorView>,
    pub(super) accelerometer: MotionSensorView,
}
impl From<&virtualgamepad::MotionInput> for MotionView {
    fn from(input: &virtualgamepad::MotionInput) -> Self {
        Self {
            id: input.id(),
            title: input.title(),
            gyroscope: Some(MotionSensorView {
                range: input.range(),
                scale: input.gyroscope_scale(),
                enabled: true,
            }),
            accelerometer: MotionSensorView {
                range: input.range(),
                scale: input.accelerometer_scale(),
                enabled: true,
            },
        }
    }
}

// A demo view lets native point sets use the existing touch interaction machinery.
#[derive(Clone, Copy)]
pub(super) struct TouchpadView {
    pub(super) id: InputControlId,
    pub(super) title: &'static str,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) contacts: u8,
    pub(super) actuation: virtualgamepad::TouchpadActuation,
}
pub(super) trait TouchpadSource {
    fn id(&self) -> InputControlId;
    fn title(&self) -> &'static str;
    fn width(&self) -> u32;
    fn height(&self) -> u32;
    fn contacts(&self) -> u8;
    fn actuation(&self) -> virtualgamepad::TouchpadActuation;
}
impl TouchpadSource for TouchpadView {
    fn id(&self) -> InputControlId {
        self.id
    }
    fn title(&self) -> &'static str {
        self.title
    }
    fn width(&self) -> u32 {
        self.width
    }
    fn height(&self) -> u32 {
        self.height
    }
    fn contacts(&self) -> u8 {
        self.contacts
    }
    fn actuation(&self) -> virtualgamepad::TouchpadActuation {
        self.actuation
    }
}
impl TouchpadSource for virtualgamepad::TouchpadInput {
    fn id(&self) -> InputControlId {
        self.id()
    }
    fn title(&self) -> &'static str {
        self.title()
    }
    fn width(&self) -> u32 {
        self.width()
    }
    fn height(&self) -> u32 {
        self.height()
    }
    fn contacts(&self) -> u8 {
        self.contacts()
    }
    fn actuation(&self) -> virtualgamepad::TouchpadActuation {
        self.actuation()
    }
}
impl From<&virtualgamepad::TouchpadInput> for TouchpadView {
    fn from(input: &virtualgamepad::TouchpadInput) -> Self {
        Self {
            id: input.id(),
            title: input.title(),
            width: input.width(),
            height: input.height(),
            contacts: input.contacts(),
            actuation: input.actuation(),
        }
    }
}

pub(super) trait InputEditor {
    fn touchpad_views(&self) -> Vec<TouchpadView> {
        self.current_topology()
            .touchpads()
            .iter()
            .map(TouchpadView::from)
            .collect()
    }
    fn motion_views(&self) -> Vec<MotionView> {
        self.current_topology()
            .motion()
            .iter()
            .map(MotionView::from)
            .collect()
    }
    fn covers_extra_axis(&self, _id: InputControlId) -> bool {
        false
    }
    fn placed_button_groups(&self) -> Vec<PlacedButtonGroup> {
        Vec::new()
    }
    fn current_topology(&self) -> &'static InputTopology;
    fn stick_value(&self, id: InputControlId) -> Option<(i32, i32)>;
    fn trigger_values(&self) -> Vec<(InputControlId, InputValue)>;
    fn touch_points(&self, _id: InputControlId) -> TouchPoints {
        Vec::new()
    }
    fn motion_values(&self, _id: InputControlId) -> Option<MotionValues> {
        None
    }
    fn extra_axis(&self, _id: InputControlId) -> Option<(i32, i32)> {
        None
    }
    fn handles_module(&self, _id: InputControlId) -> bool {
        false
    }
    fn apply_events(&mut self, events: Vec<InputEvent>);
}

impl InputEditor for Xbox360Editor {
    fn current_topology(&self) -> &'static InputTopology {
        self.surface().common().input_topology()
    }
    fn stick_value(&self, id: InputControlId) -> Option<(i32, i32)> {
        let value = match id.as_str() {
            "left-stick" => self.state().left_stick(),
            "right-stick" => self.state().right_stick(),
            _ => return None,
        };
        Some((i32::from(value.0.raw()), i32::from(value.1.raw())))
    }
    fn trigger_values(&self) -> Vec<(InputControlId, InputValue)> {
        let (left_trigger, right_trigger) = self.state().triggers();
        vec![
            (
                virtualgamepad::InputControlId::new("left-shoulder"),
                InputValue::Button(self.state().native_pressed(Xbox360Control::LeftShoulder)),
            ),
            (
                virtualgamepad::InputControlId::new("left-trigger"),
                InputValue::Axis(i32::from(left_trigger.raw())),
            ),
            (
                virtualgamepad::InputControlId::new("right-shoulder"),
                InputValue::Button(self.state().native_pressed(Xbox360Control::RightShoulder)),
            ),
            (
                virtualgamepad::InputControlId::new("right-trigger"),
                InputValue::Axis(i32::from(right_trigger.raw())),
            ),
        ]
    }
    fn apply_events(&mut self, events: Vec<InputEvent>) {
        let (left_trigger, right_trigger) = self.state().triggers();
        let mut triggers = (left_trigger.raw(), right_trigger.raw());
        let mut triggers_changed = false;
        for event in events {
            match event {
                InputEvent::Face { button, pressed } => {
                    let _ = self.set_digital(DigitalControlUpdate::FaceButton { button, pressed });
                }
                InputEvent::Dpad { direction, pressed } => {
                    let _ = self.set_digital(DigitalControlUpdate::Dpad { direction, pressed });
                }
                InputEvent::Button { id, pressed } => {
                    let control = match id.as_str() {
                        "back" => Xbox360Control::Back,
                        "start" => Xbox360Control::Start,
                        "guide" => Xbox360Control::Guide,
                        "left-stick-press" => Xbox360Control::LeftStickPress,
                        "right-stick-press" => Xbox360Control::RightStickPress,
                        "left-shoulder" => Xbox360Control::LeftShoulder,
                        "right-shoulder" => Xbox360Control::RightShoulder,
                        _ => continue,
                    };
                    let _ = self.set_native(control, pressed);
                }
                InputEvent::Axis1 { id, value } => {
                    let value = u8::try_from(value).expect("Xbox trigger topology uses u8 range");
                    match id.as_str() {
                        "left-trigger" => triggers.0 = value,
                        "right-trigger" => triggers.1 = value,
                        _ => continue,
                    }
                    triggers_changed = true;
                }
                InputEvent::Axis2 { id, x, y } => {
                    let x = Xbox360Axis::new(
                        i16::try_from(x).expect("Xbox stick topology uses i16 range"),
                    );
                    let y = Xbox360Axis::new(
                        i16::try_from(y).expect("Xbox stick topology uses i16 range"),
                    );
                    match id.as_str() {
                        "left-stick" => {
                            let _ = self.set_left_stick(x, y);
                        }
                        "right-stick" => {
                            let _ = self.set_right_stick(x, y);
                        }
                        _ => {}
                    }
                }
                InputEvent::Touch { .. } | InputEvent::Motion { .. } => {}
            }
        }
        if triggers_changed {
            let _ = self.set_triggers(
                Xbox360Trigger::new(triggers.0),
                Xbox360Trigger::new(triggers.1),
            );
        }
    }
}

impl InputEditor for DualSenseEditor {
    fn current_topology(&self) -> &'static InputTopology {
        self.surface().common().input_topology()
    }
    fn stick_value(&self, id: InputControlId) -> Option<(i32, i32)> {
        let value = match id.as_str() {
            "left-stick" => self.state().left_stick(),
            "right-stick" => self.state().right_stick(),
            _ => return None,
        };
        Some((i32::from(value.0.raw()), i32::from(value.1.raw())))
    }
    fn trigger_values(&self) -> Vec<(InputControlId, InputValue)> {
        let (left_trigger, right_trigger) = self.state().triggers();
        vec![
            (
                virtualgamepad::InputControlId::new("l1"),
                InputValue::Button(self.state().native_pressed(DualSenseControl::L1)),
            ),
            (
                virtualgamepad::InputControlId::new("l2"),
                InputValue::Axis(i32::from(left_trigger.raw())),
            ),
            (
                virtualgamepad::InputControlId::new("r1"),
                InputValue::Button(self.state().native_pressed(DualSenseControl::R1)),
            ),
            (
                virtualgamepad::InputControlId::new("r2"),
                InputValue::Axis(i32::from(right_trigger.raw())),
            ),
        ]
    }
    fn touch_points(&self, id: InputControlId) -> TouchPoints {
        if id.as_str() != "touchpad" {
            return Vec::new();
        }
        [TouchSlot::First, TouchSlot::Second]
            .into_iter()
            .map(|slot| {
                self.state()
                    .touch(slot)
                    .map(|contact| (u32::from(contact.x()), u32::from(contact.y())))
            })
            .collect()
    }
    fn motion_values(&self, id: InputControlId) -> Option<MotionValues> {
        if id.as_str() != "motion" {
            return None;
        }
        let current = self.state().motion();
        Some((
            current.gyroscope.map(i32::from),
            current.accelerometer.map(i32::from),
        ))
    }
    fn apply_events(&mut self, events: Vec<InputEvent>) {
        let (left_trigger, right_trigger) = self.state().triggers();
        let mut triggers = (left_trigger.raw(), right_trigger.raw());
        let mut triggers_changed = false;
        for event in events {
            match event {
                InputEvent::Face { button, pressed } => {
                    let _ = self.set_digital(DigitalControlUpdate::FaceButton { button, pressed });
                }
                InputEvent::Dpad { direction, pressed } => {
                    let _ = self.set_digital(DigitalControlUpdate::Dpad { direction, pressed });
                }
                InputEvent::Button { id, pressed } => {
                    let control = match id.as_str() {
                        "create" => DualSenseControl::Create,
                        "options" => DualSenseControl::Options,
                        "playstation" => DualSenseControl::PlayStation,
                        "microphone-mute" => DualSenseControl::MicrophoneMute,
                        "touchpad-click" => DualSenseControl::TouchpadClick,
                        "left-stick-press" => DualSenseControl::LeftStickPress,
                        "right-stick-press" => DualSenseControl::RightStickPress,
                        "l1" => DualSenseControl::L1,
                        "r1" => DualSenseControl::R1,
                        _ => continue,
                    };
                    let _ = self.set_native(control, pressed);
                }
                InputEvent::Axis1 { id, value } => {
                    let value =
                        u8::try_from(value).expect("DualSense trigger topology uses u8 range");
                    match id.as_str() {
                        "l2" => triggers.0 = value,
                        "r2" => triggers.1 = value,
                        _ => continue,
                    }
                    triggers_changed = true;
                }
                InputEvent::Axis2 { id, x, y } => {
                    let x = DualSenseAxis::new(
                        u8::try_from(x).expect("DualSense stick topology uses u8 range"),
                    );
                    let y = DualSenseAxis::new(
                        u8::try_from(y).expect("DualSense stick topology uses u8 range"),
                    );
                    match id.as_str() {
                        "left-stick" => {
                            let _ = self.set_left_stick(x, y);
                        }
                        "right-stick" => {
                            let _ = self.set_right_stick(x, y);
                        }
                        _ => {}
                    }
                }
                InputEvent::Touch { id, contact, point } if id.as_str() == "touchpad" => {
                    let slot = if contact == 0 {
                        TouchSlot::First
                    } else {
                        TouchSlot::Second
                    };
                    let point = point.map(|(x, y)| {
                        DualSenseTouchContact::new(
                            contact,
                            u16::try_from(x).expect("touch topology uses u16 width"),
                            u16::try_from(y).expect("touch topology uses u16 height"),
                        )
                        .expect("touch topology matches DualSense domain")
                    });
                    let _ = self.set_touch(slot, point);
                }
                InputEvent::Motion {
                    id,
                    gyroscope,
                    accelerometer,
                } if id.as_str() == "motion" => {
                    let _ = self.set_motion(MotionSample {
                        gyroscope: gyroscope.map(|value| {
                            i16::try_from(value).expect("motion topology uses i16 range")
                        }),
                        accelerometer: accelerometer.map(|value| {
                            i16::try_from(value).expect("motion topology uses i16 range")
                        }),
                    });
                }
                InputEvent::Touch { .. } | InputEvent::Motion { .. } => {}
            }
        }
        if triggers_changed {
            let _ = self.set_triggers(
                DualSenseTrigger::new(triggers.0),
                DualSenseTrigger::new(triggers.1),
            );
        }
    }
}

impl InputEditor for DualShock4Editor {
    fn current_topology(&self) -> &'static InputTopology {
        self.surface().common().input_topology()
    }
    fn stick_value(&self, id: InputControlId) -> Option<(i32, i32)> {
        let value = match id.as_str() {
            "left-stick" => self.state().left_stick(),
            "right-stick" => self.state().right_stick(),
            _ => return None,
        };
        Some((i32::from(value.0.raw()), i32::from(value.1.raw())))
    }
    fn trigger_values(&self) -> Vec<(InputControlId, InputValue)> {
        let (left_trigger, right_trigger) = self.state().triggers();
        vec![
            (
                virtualgamepad::InputControlId::new("l1"),
                InputValue::Button(self.state().native_pressed(DualShock4Control::L1)),
            ),
            (
                virtualgamepad::InputControlId::new("l2"),
                InputValue::Axis(i32::from(left_trigger.raw())),
            ),
            (
                virtualgamepad::InputControlId::new("r1"),
                InputValue::Button(self.state().native_pressed(DualShock4Control::R1)),
            ),
            (
                virtualgamepad::InputControlId::new("r2"),
                InputValue::Axis(i32::from(right_trigger.raw())),
            ),
        ]
    }
    fn touch_points(&self, id: InputControlId) -> TouchPoints {
        if id.as_str() != "touchpad" {
            return Vec::new();
        }
        [DualShock4TouchSlot::First, DualShock4TouchSlot::Second]
            .into_iter()
            .map(|slot| {
                self.state()
                    .touch(slot)
                    .map(|contact| (u32::from(contact.x()), u32::from(contact.y())))
            })
            .collect()
    }
    fn motion_values(&self, id: InputControlId) -> Option<MotionValues> {
        if id.as_str() != "motion" {
            return None;
        }
        let current = self.state().motion();
        Some((
            current.gyroscope.map(i32::from),
            current.accelerometer.map(i32::from),
        ))
    }
    fn apply_events(&mut self, events: Vec<InputEvent>) {
        let (left_trigger, right_trigger) = self.state().triggers();
        let mut triggers = (left_trigger.raw(), right_trigger.raw());
        let mut triggers_changed = false;
        for event in events {
            match event {
                InputEvent::Face { button, pressed } => {
                    let _ = self.set_digital(DigitalControlUpdate::FaceButton { button, pressed });
                }
                InputEvent::Dpad { direction, pressed } => {
                    let _ = self.set_digital(DigitalControlUpdate::Dpad { direction, pressed });
                }
                InputEvent::Button { id, pressed } => {
                    let control = match id.as_str() {
                        "share" => DualShock4Control::Share,
                        "options" => DualShock4Control::Options,
                        "playstation" => DualShock4Control::PlayStation,
                        "touchpad-click" => DualShock4Control::TouchpadClick,
                        "left-stick-press" => DualShock4Control::LeftStickPress,
                        "right-stick-press" => DualShock4Control::RightStickPress,
                        "l1" => DualShock4Control::L1,
                        "r1" => DualShock4Control::R1,
                        _ => continue,
                    };
                    let _ = self.set_native(control, pressed);
                }
                InputEvent::Axis1 { id, value } => {
                    let value =
                        u8::try_from(value).expect("DualShock 4 trigger topology uses u8 range");
                    match id.as_str() {
                        "l2" => triggers.0 = value,
                        "r2" => triggers.1 = value,
                        _ => continue,
                    }
                    triggers_changed = true;
                }
                InputEvent::Axis2 { id, x, y } => {
                    let x = DualShock4Axis::new(
                        u8::try_from(x).expect("DualShock 4 stick topology uses u8 range"),
                    );
                    let y = DualShock4Axis::new(
                        u8::try_from(y).expect("DualShock 4 stick topology uses u8 range"),
                    );
                    match id.as_str() {
                        "left-stick" => {
                            let _ = self.set_left_stick(x, y);
                        }
                        "right-stick" => {
                            let _ = self.set_right_stick(x, y);
                        }
                        _ => {}
                    }
                }
                InputEvent::Touch { id, contact, point } if id.as_str() == "touchpad" => {
                    let slot = if contact == 0 {
                        DualShock4TouchSlot::First
                    } else {
                        DualShock4TouchSlot::Second
                    };
                    let point = point.map(|(x, y)| {
                        DualShock4TouchContact::new(
                            contact,
                            u16::try_from(x).expect("touch topology uses u16 width"),
                            u16::try_from(y).expect("touch topology uses u16 height"),
                        )
                        .expect("touch topology matches DualShock 4 domain")
                    });
                    let _ = self.set_touch(slot, point);
                }
                InputEvent::Motion {
                    id,
                    gyroscope,
                    accelerometer,
                } if id.as_str() == "motion" => {
                    let _ = self.set_motion(DualShock4MotionSample {
                        gyroscope: gyroscope.map(|value| {
                            i16::try_from(value).expect("motion topology uses i16 range")
                        }),
                        accelerometer: accelerometer.map(|value| {
                            i16::try_from(value).expect("motion topology uses i16 range")
                        }),
                    });
                }
                InputEvent::Touch { .. } | InputEvent::Motion { .. } => {}
            }
        }
        if triggers_changed {
            let _ = self.set_triggers(
                DualShock4Trigger::new(triggers.0),
                DualShock4Trigger::new(triggers.1),
            );
        }
    }
}

impl InputEditor for SwitchProEditor {
    fn current_topology(&self) -> &'static InputTopology {
        self.surface().common().input_topology()
    }
    fn stick_value(&self, id: InputControlId) -> Option<(i32, i32)> {
        let value = match id.as_str() {
            "left-stick" => self.state().left_stick(),
            "right-stick" => self.state().right_stick(),
            _ => return None,
        };
        Some((i32::from(value.0.raw()), i32::from(value.1.raw())))
    }
    fn trigger_values(&self) -> Vec<(InputControlId, InputValue)> {
        vec![
            (
                virtualgamepad::InputControlId::new("l"),
                InputValue::Button(self.state().native_pressed(SwitchProControl::L)),
            ),
            (
                virtualgamepad::InputControlId::new("zl"),
                InputValue::Button(self.state().native_pressed(SwitchProControl::Zl)),
            ),
            (
                virtualgamepad::InputControlId::new("r"),
                InputValue::Button(self.state().native_pressed(SwitchProControl::R)),
            ),
            (
                virtualgamepad::InputControlId::new("zr"),
                InputValue::Button(self.state().native_pressed(SwitchProControl::Zr)),
            ),
        ]
    }
    fn motion_values(&self, id: InputControlId) -> Option<MotionValues> {
        if id.as_str() != "motion" {
            return None;
        }
        let current = self.state().motion();
        Some((
            current.gyroscope.map(i32::from),
            current.accelerometer.map(i32::from),
        ))
    }
    fn apply_events(&mut self, events: Vec<InputEvent>) {
        for event in events {
            match event {
                InputEvent::Face { button, pressed } => {
                    let _ = self.set_digital(DigitalControlUpdate::FaceButton { button, pressed });
                }
                InputEvent::Dpad { direction, pressed } => {
                    let _ = self.set_digital(DigitalControlUpdate::Dpad { direction, pressed });
                }
                InputEvent::Button { id, pressed } => {
                    let control = match id.as_str() {
                        "minus" => SwitchProControl::Minus,
                        "plus" => SwitchProControl::Plus,
                        "home" => SwitchProControl::Home,
                        "capture" => SwitchProControl::Capture,
                        "left-stick-press" => SwitchProControl::LeftStickPress,
                        "right-stick-press" => SwitchProControl::RightStickPress,
                        "l" => SwitchProControl::L,
                        "zl" => SwitchProControl::Zl,
                        "r" => SwitchProControl::R,
                        "zr" => SwitchProControl::Zr,
                        _ => continue,
                    };
                    let _ = self.set_native(control, pressed);
                }
                InputEvent::Axis2 { id, x, y } => {
                    let x = SwitchProAxis::new(
                        i16::try_from(x).expect("Switch Pro stick topology uses i16 range"),
                    );
                    let y = SwitchProAxis::new(
                        i16::try_from(y).expect("Switch Pro stick topology uses i16 range"),
                    );
                    match id.as_str() {
                        "left-stick" => {
                            let _ = self.set_left_stick(x, y);
                        }
                        "right-stick" => {
                            let _ = self.set_right_stick(x, y);
                        }
                        _ => {}
                    }
                }
                InputEvent::Motion {
                    id,
                    gyroscope,
                    accelerometer,
                } if id.as_str() == "motion" => {
                    let _ = self.set_motion(SwitchProMotionSample {
                        gyroscope: gyroscope.map(|value| {
                            i16::try_from(value).expect("motion topology uses i16 range")
                        }),
                        accelerometer: accelerometer.map(|value| {
                            i16::try_from(value).expect("motion topology uses i16 range")
                        }),
                    });
                }
                InputEvent::Axis1 { .. } | InputEvent::Touch { .. } | InputEvent::Motion { .. } => {
                }
            }
        }
    }
}

impl InputEditor for super::editor::SteamEditor {
    fn current_topology(&self) -> &'static InputTopology {
        self.surface().common().input_topology()
    }
    fn stick_value(&self, id: InputControlId) -> Option<(i32, i32)> {
        let i = match id.as_str() {
            "left_stick" => 0,
            "right_stick" => 1,
            _ => return None,
        };
        let p = self.state().sticks[i];
        Some((p[0].into(), p[1].into()))
    }
    fn trigger_values(&self) -> Vec<(InputControlId, InputValue)> {
        use gr_curated_controllers::steam_controller_2026::SteamController2026Button as B;
        vec![
            (
                InputControlId::new("left_trigger.axis"),
                InputValue::Axis(self.state().triggers[0].into()),
            ),
            (
                InputControlId::new("right_trigger.axis"),
                InputValue::Axis(self.state().triggers[1].into()),
            ),
            (
                InputControlId::new("left_trigger.click"),
                InputValue::Button(self.state().pressed(B::LeftTrigger)),
            ),
            (
                InputControlId::new("right_trigger.click"),
                InputValue::Button(self.state().pressed(B::RightTrigger)),
            ),
        ]
    }
    fn touch_points(&self, id: InputControlId) -> TouchPoints {
        let i = match id.as_str() {
            "left_pad" => 0,
            "right_pad" => 1,
            _ => return vec![],
        };
        let p = self.state().pads[i];
        vec![p.touch.then(|| {
            (
                u32::try_from(i32::from(p.position[0]) + 32768).expect("shifted s16"),
                u32::try_from(i32::from(p.position[1]) + 32768).expect("shifted s16"),
            )
        })]
    }
    fn motion_values(&self, _: InputControlId) -> Option<MotionValues> {
        Some((
            self.state().motion.gyroscope.map(i32::from),
            self.state().motion.accelerometer.map(i32::from),
        ))
    }
    fn apply_events(&mut self, events: Vec<InputEvent>) {
        self.edit_steam(events);
    }
}

pub(super) fn apply_steam_event(
    state: &mut gr_curated_controllers::steam_controller_2026::SteamController2026Inputs,
    event: &InputEvent,
) -> bool {
    if let Some((button, pressed)) = steam_button(event) {
        state.set_button(button, pressed);
        return true;
    }
    apply_steam_axes(state, event)
}

fn steam_button(
    event: &InputEvent,
) -> Option<(
    gr_curated_controllers::steam_controller_2026::SteamController2026Button,
    bool,
)> {
    use gr_curated_controllers::steam_controller_2026::SteamController2026Button as B;
    use virtualgamepad::{DpadDirection as D, FaceButton as F};
    match event {
        InputEvent::Face { button, pressed } => Some((
            match button {
                F::South => B::A,
                F::East => B::B,
                F::West => B::X,
                F::North => B::Y,
            },
            *pressed,
        )),
        InputEvent::Dpad { direction, pressed } => Some((
            match direction {
                D::Up => B::Up,
                D::Down => B::Down,
                D::Left => B::Left,
                D::Right => B::Right,
            },
            *pressed,
        )),
        InputEvent::Button { id, pressed } => Some((
            match id.as_str() {
                "qam" => B::Qam,
                "menu" => B::Menu,
                "view" => B::View,
                "steam" => B::Steam,
                "left_shoulder" => B::LeftShoulder,
                "right_shoulder" => B::RightShoulder,
                "l4" => B::L4,
                "l5" => B::L5,
                "r4" => B::R4,
                "r5" => B::R5,
                "left_stick.click" => B::LeftStick,
                "right_stick.click" => B::RightStick,
                "left_trigger.click" => B::LeftTrigger,
                "right_trigger.click" => B::RightTrigger,
                _ => return None,
            },
            *pressed,
        )),
        _ => None,
    }
}
fn apply_steam_axes(
    state: &mut gr_curated_controllers::steam_controller_2026::SteamController2026Inputs,
    event: &InputEvent,
) -> bool {
    match event {
        InputEvent::Button { id, pressed }
            if matches!(id.as_str(), "left_pad.click" | "right_pad.click") =>
        {
            state.pads[usize::from(id.as_str() == "right_pad.click")].click = *pressed;
        }
        InputEvent::Axis2 { id, x, y } => {
            let (Ok(x), Ok(y)) = (i16::try_from(*x), i16::try_from(*y)) else {
                return false;
            };
            let i = match id.as_str() {
                "left_stick" => 0,
                "right_stick" => 1,
                _ => return false,
            };
            state.sticks[i] = [x, y];
        }
        InputEvent::Axis1 { id, value } => {
            let Ok(v) = i16::try_from(*value) else {
                return false;
            };
            let i = match id.as_str() {
                "left_trigger.axis" => 0,
                "right_trigger.axis" => 1,
                _ => return false,
            };
            state.triggers[i] = v;
        }
        InputEvent::Touch {
            id,
            contact: 0,
            point,
        } => {
            let i = match id.as_str() {
                "left_pad" => 0,
                "right_pad" => 1,
                _ => return false,
            };
            if let Some((x, y)) = point {
                if *x > 65535 || *y > 65535 {
                    return false;
                }
                state.pads[i].position = [
                    i16::try_from(i64::from(*x) - 32768).expect("bounded pad"),
                    i16::try_from(i64::from(*y) - 32768).expect("bounded pad"),
                ];
            }
            state.pads[i].touch = point.is_some();
        }
        InputEvent::Motion {
            id,
            gyroscope,
            accelerometer,
        } if id.as_str() == "imu" => {
            let g = gyroscope.map(i16::try_from);
            let a = accelerometer.map(i16::try_from);
            if g.iter().any(Result::is_err) || a.iter().any(Result::is_err) {
                return false;
            }
            state.motion.gyroscope = g.map(Result::unwrap);
            state.motion.accelerometer = a.map(Result::unwrap);
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod registry_tests {
    use super::super::{InputUiState, Kind, Pos2, RealizationId, Vec2, editor, egui};
    use super::wii::wii_classic_button_index;
    use super::*;

    #[test]
    fn wii_classic_lookup_covers_tail_positions_beyond_a_visible_row() {
        // Fifteen native extension keys; positions are independent of layout
        // viewport and incoming event order, including the tail R/L controls.
        for (name, index) in [
            ("classic.r", 14),
            ("classic.home", 8),
            ("classic.a", 0),
            ("classic.left", 9),
            ("classic.l", 13),
            ("classic.b", 1),
        ] {
            assert_eq!(
                wii_classic_button_index(InputControlId::new(name)),
                Some(index)
            );
        }
        assert_eq!(
            wii_classic_button_index(InputControlId::new("classic.unknown")),
            None
        );
        assert_eq!(wii_classic_button_index(InputControlId::new("home")), None);
    }
    #[test]
    fn wii_native_edits_cover_all_core_positions_and_raw_sensor_domains() {
        use gr_curated_controllers::wii_remote::{WiiRemoteButton, WiiRemoteInputs};
        let names = [
            "left", "right", "up", "down", "plus", "minus", "one", "two", "a", "b", "home",
        ];
        let buttons = [
            WiiRemoteButton::Left,
            WiiRemoteButton::Right,
            WiiRemoteButton::Up,
            WiiRemoteButton::Down,
            WiiRemoteButton::Plus,
            WiiRemoteButton::Minus,
            WiiRemoteButton::One,
            WiiRemoteButton::Two,
            WiiRemoteButton::A,
            WiiRemoteButton::B,
            WiiRemoteButton::Home,
        ];
        for (index, name) in names.into_iter().enumerate() {
            let mut state = WiiRemoteInputs::default();
            assert!(apply_wii_event(
                &mut state,
                true,
                &InputEvent::Button {
                    id: InputControlId::new(name),
                    pressed: true
                }
            ));
            for (i, button) in buttons.iter().enumerate() {
                assert_eq!(state.pressed(*button), i == index);
            }
        }
        let mut state = WiiRemoteInputs::default();
        for name in ["accel.x", "accel.y", "accel.z"] {
            assert!(apply_wii_event(
                &mut state,
                true,
                &InputEvent::Axis1 {
                    id: InputControlId::new(name),
                    value: 1023
                }
            ));
        }
        assert_eq!(state.accelerometer(), [1023; 3]);
        let before = state.clone();
        assert!(!apply_wii_event(
            &mut state,
            true,
            &InputEvent::Axis1 {
                id: InputControlId::new("accel.x"),
                value: 1024
            }
        ));
        assert_eq!(state, before);
        assert!(apply_wii_event(
            &mut state,
            true,
            &InputEvent::Axis1 {
                id: InputControlId::new("gyro.yaw"),
                value: 16383
            }
        ));
        assert_eq!(state.motion_plus().gyroscope, [8192, 8192, 16383]);
    }
    #[test]
    fn every_compiled_family_produces_a_native_topology_editor() {
        let registered = Kind::registered();
        assert_eq!(
            registered.len(),
            gr_curated_controllers::registry::FAMILIES.len()
        );
        for entry in gr_curated_controllers::registry::FAMILIES {
            let kind = registered
                .iter()
                .copied()
                .find(|kind| kind.id() == entry.id)
                .expect("compiled family lacks a typed demo adapter");
            let mut view = editor::neutral_view(kind);
            let native = view.input_editor();
            let topology = native.current_topology();
            topology.validate().unwrap();
            let selected = (entry.realizations)()
                .iter()
                .find(|r| r.surface.target() == RealizationId::LINUX_UINPUT)
                .unwrap();
            assert_eq!(topology, selected.surface.input_topology());
            for stick in topology.sticks() {
                assert!(native.stick_value(stick.id()).is_some());
            }
            let values = native.trigger_values();
            for stack in topology.trigger_stacks() {
                for control in stack.controls() {
                    match control.kind {
                        virtualgamepad::TriggerInputKind::Button { id } => assert!(values.iter().any(|(key, value)| *key == id && matches!(value, InputValue::Button(_)))),
                        virtualgamepad::TriggerInputKind::Axis { id, range } => assert!(values.iter().any(|(key, value)| *key == id && matches!(value, InputValue::Axis(v) if *v >= range.minimum && *v <= range.maximum))),
                    }
                }
            }
            for touchpad in topology.touchpads() {
                assert_eq!(
                    native.touch_points(touchpad.id()).len(),
                    usize::from(touchpad.contacts())
                );
            }
            for motion in topology.motion() {
                assert!(native.motion_values(motion.id()).is_some());
            }
        }
    }
    #[test]
    fn every_registered_editor_renders_headlessly_without_opening_a_provider() {
        for kind in Kind::registered() {
            let mut view = editor::neutral_view(kind);
            let mut input = InputUiState::default();
            let context = egui::Context::default();
            let _ = context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(1200.0, 900.0),
                    )),
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| view.draw(ui, 0, &mut input));
                },
            );
            assert!(view.take_edits().unwrap().is_empty());
        }
    }
}

impl InputEditor for super::editor::XboxSeriesEditor {
    fn current_topology(&self) -> &'static InputTopology {
        self.surface().common().input_topology()
    }

    fn stick_value(&self, id: InputControlId) -> Option<(i32, i32)> {
        let side = match id.as_str() {
            "left-stick" => 0,
            "right-stick" => 1,
            _ => return None,
        };
        let [x, y] = self.state().sticks[side];
        Some((x.into(), y.into()))
    }

    fn trigger_values(&self) -> Vec<(InputControlId, InputValue)> {
        use virtualgamepad::XboxSeriesButton as Button;
        let [left, right] = self.state().triggers();
        vec![
            (
                InputControlId::new("left-shoulder"),
                InputValue::Button(self.state().pressed(Button::LeftShoulder)),
            ),
            (
                InputControlId::new("left-trigger"),
                InputValue::Axis(left.raw().into()),
            ),
            (
                InputControlId::new("right-shoulder"),
                InputValue::Button(self.state().pressed(Button::RightShoulder)),
            ),
            (
                InputControlId::new("right-trigger"),
                InputValue::Axis(right.raw().into()),
            ),
        ]
    }

    fn apply_events(&mut self, events: Vec<InputEvent>) {
        self.edit_xbox_series(events);
    }
}

pub(super) fn apply_xbox_series_event(
    state: &mut virtualgamepad::XboxSeriesInputs,
    event: &InputEvent,
) -> bool {
    use virtualgamepad::XboxSeriesButton as Button;
    match *event {
        InputEvent::Face { button, pressed } => {
            state.set_digital(DigitalControlUpdate::FaceButton { button, pressed });
        }
        InputEvent::Dpad { direction, pressed } => {
            state.set_digital(DigitalControlUpdate::Dpad { direction, pressed });
        }
        InputEvent::Button { id, pressed } => {
            let button = match id.as_str() {
                "view" => Button::View,
                "menu" => Button::Menu,
                "guide" => Button::Guide,
                "share" => Button::Share,
                "left-stick-press" => Button::LeftStickPress,
                "right-stick-press" => Button::RightStickPress,
                "left-shoulder" => Button::LeftShoulder,
                "right-shoulder" => Button::RightShoulder,
                _ => return false,
            };
            state.set_button(button, pressed);
        }
        InputEvent::Axis1 { id, value } => {
            let Ok(value) = u16::try_from(value) else {
                return false;
            };
            let [left, right] = state.triggers().map(virtualgamepad::XboxSeriesTrigger::raw);
            return match id.as_str() {
                "left-trigger" => state.set_triggers(value, right).is_ok(),
                "right-trigger" => state.set_triggers(left, value).is_ok(),
                _ => false,
            };
        }
        InputEvent::Axis2 { id, x, y } => {
            let (Ok(x), Ok(y)) = (i16::try_from(x), i16::try_from(y)) else {
                return false;
            };
            let side = match id.as_str() {
                "left-stick" => 0,
                "right-stick" => 1,
                _ => return false,
            };
            state.sticks[side] = [x, y];
        }
        InputEvent::Touch { .. } | InputEvent::Motion { .. } => return false,
    }
    true
}

#[cfg(test)]
mod xbox_series_tests {
    use super::*;
    use virtualgamepad::{RealizationId, XboxSeriesButton, XboxSeriesInputs};

    #[test]
    fn selector_and_editor_expose_series_native_controls() {
        use super::super::Kind;
        let kinds = Kind::registered();
        assert_eq!(kinds.len(), 7);
        assert!(matches!(kinds.last(), Some(Kind::XboxSeries)));
        let targets = (Kind::XboxSeries.entry().realizations)();
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].surface.target(), RealizationId::LINUX_UINPUT);
        assert_eq!(
            targets[1].surface.target(),
            RealizationId::LINUX_UHID_BLUETOOTH
        );

        let mut state = XboxSeriesInputs::default();
        assert!(apply_xbox_series_event(
            &mut state,
            &InputEvent::Button {
                id: InputControlId::new("share"),
                pressed: true,
            }
        ));
        assert!(state.pressed(XboxSeriesButton::Share));
        assert!(!state.pressed(XboxSeriesButton::Guide));
        for (value, accepted) in [(1023, true), (1024, false), (-1, false)] {
            assert_eq!(
                apply_xbox_series_event(
                    &mut state,
                    &InputEvent::Axis1 {
                        id: InputControlId::new("right-trigger"),
                        value,
                    }
                ),
                accepted
            );
        }
        assert_eq!(
            state.triggers().map(virtualgamepad::XboxSeriesTrigger::raw),
            [0, 1023]
        );
        assert!(apply_xbox_series_event(
            &mut state,
            &InputEvent::Axis2 {
                id: InputControlId::new("right-stick"),
                x: -32768,
                y: 32767,
            }
        ));
        assert_eq!(state.sticks, [[0, 0], [i16::MIN, i16::MAX]]);
    }
}
