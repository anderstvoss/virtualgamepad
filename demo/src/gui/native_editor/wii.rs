//! Wii Remote native input editor and event conversion.

use super::{
    InputEditor, InputEvent, InputValue, MotionSensorView, MotionValues, MotionView, PlacedButton,
    PlacedButtonGroup, TouchPoints, TouchpadView,
};
use virtualgamepad::{InputControlId, InputTopology};

const fn placed(id: &'static str, label: &'static str, column: u8, row: u8) -> PlacedButton {
    PlacedButton {
        id: Some(InputControlId::new(id)),
        label,
        column,
        row,
        help: None,
    }
}
const WII_REMOTE_BUTTONS: &[PlacedButton] = &[
    PlacedButton {
        id: None,
        label: "Power",
        column: 1,
        row: 0,
        help: Some("not an input report"),
    },
    placed("up", "Up", 1, 1),
    placed("left", "Left", 0, 2),
    placed("right", "Right", 2, 2),
    placed("down", "Down", 1, 3),
    placed("a", "A", 1, 4),
    placed("b", "B (trigger)", 1, 5),
    placed("minus", "−", 0, 6),
    placed("home", "Home", 1, 6),
    placed("plus", "+", 2, 6),
    placed("one", "1", 1, 7),
    placed("two", "2", 1, 8),
];
const WII_NUNCHUK_BUTTONS: &[PlacedButton] = &[
    placed("nunchuk.c", "C", 0, 0),
    placed("nunchuk.z", "Z", 1, 0),
];
const WII_CLASSIC_BUTTONS: &[PlacedButton] = &[
    placed("classic.up", "Up", 1, 0),
    placed("classic.left", "Left", 0, 1),
    placed("classic.right", "Right", 2, 1),
    placed("classic.down", "Down", 1, 2),
    placed("classic.x", "X", 4, 0),
    placed("classic.y", "Y", 3, 1),
    placed("classic.a", "A", 5, 1),
    placed("classic.b", "B", 4, 2),
    placed("classic.l", "L", 0, 3),
    placed("classic.r", "R", 5, 3),
    placed("classic.zl", "ZL", 0, 4),
    placed("classic.zr", "ZR", 5, 4),
    placed("classic.minus", "−", 1, 5),
    placed("classic.home", "Home", 2, 5),
    placed("classic.plus", "+", 3, 5),
];

const WII_NUNCHUK_STICKS: &[InputControlId] = &[InputControlId::new("nunchuk.stick")];

impl InputEditor for super::super::editor::WiiRemoteEditor {
    fn touchpad_views(&self) -> Vec<TouchpadView> {
        vec![TouchpadView {
            id: InputControlId::new("ir"),
            title: "IR points",
            width: 1024,
            height: 768,
            contacts: 4,
            actuation: virtualgamepad::TouchpadActuation::None,
        }]
    }
    fn touch_points(&self, id: InputControlId) -> TouchPoints {
        if id.as_str() != "ir" {
            return Vec::new();
        }
        self.state()
            .ir()
            .iter()
            .map(|point| {
                point.map(|point| {
                    let (x, y) = point.coordinates();
                    (u32::from(x), u32::from(y))
                })
            })
            .collect()
    }
    fn motion_views(&self) -> Vec<MotionView> {
        let mut views = vec![MotionView {
            // Reuse the live axis ID so topology reconciliation owns the Hold cache.
            id: InputControlId::new("accel.x"),
            title: "Motion",
            gyroscope: Some(Self::wii_sensor("gyro.pitch", self.motion_plus_attached())),
            accelerometer: Self::wii_sensor("accel.x", true),
        }];
        if matches!(
            self.state().extension(),
            gr_curated_controllers::wii_remote::WiiExtension::Nunchuk(_)
        ) {
            views.push(MotionView {
                id: InputControlId::new("nunchuk.accel.x"),
                title: "Nunchuk motion",
                gyroscope: None,
                accelerometer: Self::wii_sensor("nunchuk.accel.x", true),
            });
        }
        views
    }
    fn covers_extra_axis(&self, id: InputControlId) -> bool {
        ["accel.", "gyro.", "nunchuk.accel."]
            .iter()
            .any(|prefix| wii_axis_index(id.as_str(), prefix).is_some())
    }
    fn motion_values(&self, id: InputControlId) -> Option<MotionValues> {
        match id.as_str() {
            "accel.x" => Some((
                self.state().motion_plus().gyroscope.map(i32::from),
                self.state().accelerometer().map(i32::from),
            )),
            "nunchuk.accel.x" => match self.state().extension() {
                gr_curated_controllers::wii_remote::WiiExtension::Nunchuk(n) => {
                    Some(([0; 3], n.accelerometer.map(i32::from)))
                }
                _ => None,
            },
            _ => None,
        }
    }
    fn placed_button_groups(&self) -> Vec<PlacedButtonGroup> {
        use gr_curated_controllers::wii_remote::WiiExtension;
        let mut groups = vec![PlacedButtonGroup {
            title: "Wii Remote buttons",
            hold_key: super::super::input_clusters::AUXILIARY_HOLD,
            buttons: WII_REMOTE_BUTTONS,
            beside_sticks: &[],
        }];
        match self.state().extension() {
            WiiExtension::Nunchuk(_) => groups.push(PlacedButtonGroup {
                title: "Nunchuk buttons",
                hold_key: InputControlId::new("nunchuk"),
                buttons: WII_NUNCHUK_BUTTONS,
                beside_sticks: WII_NUNCHUK_STICKS,
            }),
            WiiExtension::Classic(_) | WiiExtension::ClassicPro(_) => {
                groups.push(PlacedButtonGroup {
                    title: if matches!(self.state().extension(), WiiExtension::ClassicPro(_)) {
                        "Classic Pro buttons"
                    } else {
                        "Classic buttons"
                    },
                    hold_key: InputControlId::new("classic"),
                    buttons: WII_CLASSIC_BUTTONS,
                    beside_sticks: &[],
                });
            }
            _ => {}
        }
        groups
    }
    fn handles_module(&self, id: InputControlId) -> bool {
        matches!(id.as_str(), "nunchuk" | "classic" | "motion-plus")
    }
    fn current_topology(&self) -> &'static InputTopology {
        self.state()
            .projected_input_topology(self.motion_plus_attached())
    }
    fn stick_value(&self, id: InputControlId) -> Option<(i32, i32)> {
        use gr_curated_controllers::wii_remote::WiiExtension;
        match (self.state().extension(), id.as_str()) {
            (WiiExtension::Nunchuk(n), "nunchuk.stick") => {
                Some((i32::from(n.stick[0]), i32::from(n.stick[1])))
            }
            (WiiExtension::Classic(c), "classic.left-stick") => {
                Some((i32::from(c.left[0]), i32::from(c.left[1])))
            }
            (WiiExtension::Classic(c), "classic.right-stick") => {
                Some((i32::from(c.right[0]), i32::from(c.right[1])))
            }
            _ => None,
        }
    }
    fn trigger_values(&self) -> Vec<(InputControlId, InputValue)> {
        vec![]
    }
    fn extra_axis(&self, id: InputControlId) -> Option<(i32, i32)> {
        use gr_curated_controllers::wii_remote::WiiExtension;
        let name = id.as_str();
        let value = if let Some(i) = wii_axis_index(name, "accel.") {
            i32::from(self.state().accelerometer()[i])
        } else if let Some(i) = wii_axis_index(name, "gyro.") {
            i32::from(self.state().motion_plus().gyroscope[i])
        } else {
            match (self.state().extension(), name) {
                (WiiExtension::Nunchuk(n), _) => {
                    i32::from(n.accelerometer[wii_axis_index(name, "nunchuk.accel.")?])
                }
                (WiiExtension::Classic(c), "classic.lt") => i32::from(c.triggers[0]),
                (WiiExtension::Classic(c), "classic.rt") => i32::from(c.triggers[1]),
                _ => return None,
            }
        };
        Some((value, 0))
    }
    fn apply_events(&mut self, events: Vec<InputEvent>) {
        for event in events {
            if let InputEvent::Touch { id, contact, point } = event {
                if id.as_str() == "ir" {
                    self.edit_wii_contact(contact, point);
                }
            } else {
                self.edit_wii(&event);
            }
        }
    }
}
impl super::super::editor::WiiRemoteEditor {
    fn wii_sensor(name: &str, enabled: bool) -> MotionSensorView {
        // Maximum shape provides the disabled gyro's declared neutral/range too.
        let axis = (super::super::Kind::WiiRemote.entry().topology)()
            .extra_axes()
            .iter()
            .find_map(|axis| match axis {
                virtualgamepad::ExtraAxisInput::OneDimensional { id, range, .. }
                    if id.as_str() == name =>
                {
                    Some(*range)
                }
                _ => None,
            })
            .expect("compiled Wii sensor axis");
        MotionSensorView {
            range: axis,
            scale: [virtualgamepad::InputScale::IDENTITY; 3],
            enabled,
        }
    }
}
fn apply_wii_motion(
    state: &mut gr_curated_controllers::wii_remote::WiiRemoteInputs,
    motion_plus_attached: bool,
    id: InputControlId,
    gyro: [i32; 3],
    accel: [i32; 3],
) -> bool {
    use gr_curated_controllers::wii_remote::WiiExtension;
    let convert = |values: [i32; 3]| -> Option<[u16; 3]> {
        Some([
            u16::try_from(values[0]).ok()?,
            u16::try_from(values[1]).ok()?,
            u16::try_from(values[2]).ok()?,
        ])
    };
    let Some(accel) = convert(accel) else {
        return false;
    };
    let mut candidate = state.clone();
    let accepted = match id.as_str() {
        "accel.x" => {
            if candidate.set_accelerometer(accel).is_err() {
                return false;
            }
            if motion_plus_attached {
                let Some(gyro) = convert(gyro) else {
                    return false;
                };
                let slow = candidate.motion_plus().slow;
                candidate.set_motion_plus_values(gyro, slow).is_ok()
            } else {
                true
            }
        }
        "nunchuk.accel.x" => {
            let WiiExtension::Nunchuk(mut n) = candidate.extension().clone() else {
                return false;
            };
            n.accelerometer = accel;
            candidate
                .set_extension_values(WiiExtension::Nunchuk(n))
                .is_ok()
        }
        _ => false,
    };
    if accepted {
        *state = candidate;
    }
    accepted
}

fn wii_axis_index(name: &str, prefix: &str) -> Option<usize> {
    match name.strip_prefix(prefix)? {
        "x" | "pitch" => Some(0),
        "y" | "roll" => Some(1),
        "z" | "yaw" => Some(2),
        _ => None,
    }
}
pub(in super::super) fn apply_wii_event(
    state: &mut gr_curated_controllers::wii_remote::WiiRemoteInputs,
    motion_plus_attached: bool,
    event: &InputEvent,
) -> bool {
    use gr_curated_controllers::wii_remote::WiiExtension;
    match *event {
        InputEvent::Motion {
            id,
            gyroscope,
            accelerometer,
        } => apply_wii_motion(state, motion_plus_attached, id, gyroscope, accelerometer),
        InputEvent::Button { id, pressed } => apply_wii_button(state, id, pressed),
        InputEvent::Axis1 { id, value } => {
            let Ok(value) = u16::try_from(value) else {
                return false;
            };
            if let Some(i) = wii_axis_index(id.as_str(), "accel.") {
                let mut v = state.accelerometer();
                v[i] = value;
                return state.set_accelerometer(v).is_ok();
            }
            if let Some(i) = wii_axis_index(id.as_str(), "gyro.") {
                if !motion_plus_attached {
                    return false;
                }
                let m = state.motion_plus();
                let mut v = m.gyroscope;
                v[i] = value;
                return state.set_motion_plus_values(v, m.slow).is_ok();
            }
            let mut extension = state.extension().clone();
            match &mut extension {
                WiiExtension::Nunchuk(n) => {
                    let Some(i) = wii_axis_index(id.as_str(), "nunchuk.accel.") else {
                        return false;
                    };
                    n.accelerometer[i] = value;
                }
                WiiExtension::Classic(c) => {
                    let i = match id.as_str() {
                        "classic.lt" => 0,
                        "classic.rt" => 1,
                        _ => return false,
                    };
                    let Ok(value) = u8::try_from(value) else {
                        return false;
                    };
                    c.triggers[i] = value;
                }
                _ => return false,
            }
            state.set_extension_values(extension).is_ok()
        }
        InputEvent::Axis2 { id, x, y } => {
            let (Ok(x), Ok(y)) = (u8::try_from(x), u8::try_from(y)) else {
                return false;
            };
            let mut extension = state.extension().clone();
            match (&mut extension, id.as_str()) {
                (WiiExtension::Nunchuk(n), "nunchuk.stick") => n.stick = [x, y],
                (WiiExtension::Classic(c), "classic.left-stick") => c.left = [x, y],
                (WiiExtension::Classic(c), "classic.right-stick") => c.right = [x, y],
                _ => return false,
            }
            state.set_extension_values(extension).is_ok()
        }
        _ => false,
    }
}

pub(super) fn wii_classic_button_index(id: InputControlId) -> Option<usize> {
    [
        "classic.a",
        "classic.b",
        "classic.x",
        "classic.y",
        "classic.zl",
        "classic.zr",
        "classic.plus",
        "classic.minus",
        "classic.home",
        "classic.left",
        "classic.right",
        "classic.up",
        "classic.down",
        "classic.l",
        "classic.r",
    ]
    .iter()
    .position(|name| *name == id.as_str())
}
fn apply_wii_button(
    state: &mut gr_curated_controllers::wii_remote::WiiRemoteInputs,
    id: InputControlId,
    pressed: bool,
) -> bool {
    use gr_curated_controllers::wii_remote::{WiiExtension, WiiRemoteButton as B};
    let button = match id.as_str() {
        "left" => Some(B::Left),
        "right" => Some(B::Right),
        "up" => Some(B::Up),
        "down" => Some(B::Down),
        "plus" => Some(B::Plus),
        "minus" => Some(B::Minus),
        "a" => Some(B::A),
        "b" => Some(B::B),
        "one" => Some(B::One),
        "two" => Some(B::Two),
        "home" => Some(B::Home),
        _ => None,
    };
    if let Some(button) = button {
        state.set_button(button, pressed);
        return true;
    }
    let mut extension = state.extension().clone();
    match &mut extension {
        WiiExtension::Nunchuk(n) => match id.as_str() {
            "nunchuk.c" => n.c = pressed,
            "nunchuk.z" => n.z = pressed,
            _ => return false,
        },
        WiiExtension::Classic(c) => {
            let Some(index) = wii_classic_button_index(id) else {
                return false;
            };
            c.buttons[index] = pressed;
        }
        _ => return false,
    }
    state.set_extension_values(extension).is_ok()
}
