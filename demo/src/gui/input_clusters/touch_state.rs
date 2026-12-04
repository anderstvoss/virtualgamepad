use super::{HoldKey, InputEvent, InputUiState};
use crate::gui::native_editor::TouchpadSource;
use std::time::{Duration, Instant};
use virtualgamepad::TouchpadActuation;
#[cfg(test)]
use virtualgamepad::{InputControlId, TouchpadInput};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // Independent contact lifecycle, hold, and translation state.
pub(in crate::gui) struct TouchContactState {
    pub(in crate::gui) active: bool,
    pub(in crate::gui) held: bool,
    pub(in crate::gui) relative: bool,
    pub(in crate::gui) x: u32,
    pub(in crate::gui) y: u32,
    pub(super) release_pending: bool,
}

#[derive(Debug)]
#[allow(clippy::struct_excessive_bools)] // Timer configuration and stale-contact suppression states.
pub(super) struct TouchpadState {
    pub(super) selected: usize,
    pub(super) contacts: Vec<TouchContactState>,
    pub(super) relative_input: bool,
    pub(super) lockout_timer_enabled: bool,
    pub(super) lockout_timer_seconds: u32,
    pub(super) lockout_started: Option<Instant>,
    pub(super) suppress_until_neutral: bool,
    pub(super) suppress_until_pointer_release: bool,
    pub(super) keyboard_contact: Option<usize>,
    pub(super) suppress_until_keyboard_release: bool,
}

impl Default for TouchpadState {
    fn default() -> Self {
        Self {
            selected: 0,
            contacts: Vec::new(),
            relative_input: false,
            lockout_timer_enabled: true,
            lockout_timer_seconds: 30,
            lockout_started: None,
            suppress_until_neutral: false,
            suppress_until_pointer_release: false,
            keyboard_contact: None,
            suppress_until_keyboard_release: false,
        }
    }
}

#[derive(Default, Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent focus, press edge, held key and lockout evidence.
pub(super) struct TouchKeyboardCommand {
    pub(super) focused: bool,
    pub(super) space_pressed: bool,
    pub(super) space_down: bool,
    pub(super) direction: (i8, i8),
    pub(super) suppressed: bool,
}

fn reset_touchpad(
    input: &impl TouchpadSource,
    state: &mut InputUiState,
    events: &mut Vec<InputEvent>,
) {
    let touch_state = state.touchpad(input);
    for (index, contact) in touch_state.contacts.iter_mut().enumerate() {
        if contact.active {
            events.push(InputEvent::Touch {
                id: input.id(),
                contact: u8::try_from(index).expect("contact count is u8"),
                point: None,
            });
        }
        *contact = TouchContactState::default();
    }
    touch_state.selected = 0;
    touch_state.relative_input = false;
    touch_state.lockout_started = None;
    touch_state.keyboard_contact = None;
    touch_state.suppress_until_keyboard_release = true;
}

fn release_keyboard_contact(
    input: &impl TouchpadSource,
    state: &mut TouchpadState,
    multitouch: bool,
    events: &mut Vec<InputEvent>,
) {
    if let Some(index) = state.keyboard_contact.take() {
        if let Some(contact) = state.contacts.get_mut(index) {
            if contact.active && !touch_contact_persists(index, multitouch, contact.held) {
                contact.active = false;
                contact.release_pending = false;
                events.push(InputEvent::Touch {
                    id: input.id(),
                    contact: u8::try_from(index).expect("contact count is u8"),
                    point: None,
                });
            }
        }
    }
}

pub(super) fn update_touch_keyboard(
    input: &impl TouchpadSource,
    state: &mut TouchpadState,
    multitouch: bool,
    command: TouchKeyboardCommand,
    events: &mut Vec<InputEvent>,
) {
    if !command.space_down {
        state.suppress_until_keyboard_release = false;
    }
    if !command.focused || command.suppressed {
        release_keyboard_contact(input, state, multitouch, events);
        state.suppress_until_keyboard_release |= command.space_down;
        return;
    }
    if state.suppress_until_keyboard_release {
        return;
    }
    if state
        .keyboard_contact
        .is_some_and(|index| index != state.selected)
        || !command.space_down
    {
        release_keyboard_contact(input, state, multitouch, events);
    }
    let selected = state.selected;
    let contacts: Vec<_> = state
        .contacts
        .iter()
        .map(|contact| (contact.active, contact.held))
        .collect();
    if !touch_contact_selectable(selected, multitouch, &contacts) {
        return;
    }
    let Some(contact) = state.contacts.get(selected).copied() else {
        return;
    };
    if command.space_pressed {
        if contact.active && touch_contact_persists(selected, multitouch, contact.held) {
            state.contacts[selected].active = false;
            state.contacts[selected].release_pending = false;
            state.keyboard_contact = None;
            events.push(InputEvent::Touch {
                id: input.id(),
                contact: u8::try_from(selected).expect("contact count is u8"),
                point: None,
            });
            return;
        }
        state.keyboard_contact = Some(selected);
        emit_touch_move(input, state, selected, (contact.x, contact.y), events);
    }
    if state.contacts[selected].active && command.direction != (0, 0) {
        let contact = state.contacts[selected];
        let move_axis = |value: u32, direction: i8, extent: u32| {
            clamp_touch_coordinate(
                i64::from(value) + i64::from(direction) * i64::from((extent / 100).max(1)),
                extent,
            )
        };
        emit_touch_move(
            input,
            state,
            selected,
            (
                move_axis(contact.x, command.direction.0, input.width()),
                move_axis(contact.y, command.direction.1, input.height()),
            ),
            events,
        );
    }
}

pub(super) fn clear_touchpad_input(
    input: &impl TouchpadSource,
    state: &mut InputUiState,
    events: &mut Vec<InputEvent>,
) {
    state.set_hold(input.id(), false);
    reset_touchpad(input, state, events);
    match input.actuation() {
        TouchpadActuation::Button(button) => {
            let key = HoldKey::Control(button.id);
            let was_pressed =
                state.latched_buttons.remove(&key) | state.momentary_buttons.remove(&key);
            if was_pressed {
                events.push(InputEvent::Button {
                    id: button.id,
                    pressed: false,
                });
            }
        }
        TouchpadActuation::Deflection { id, range } => {
            events.push(InputEvent::Axis1 {
                id,
                value: range.neutral,
            });
        }
        TouchpadActuation::None => {}
    }
}

pub(super) fn touchpad_lockout_expired(
    enabled: bool,
    started: Option<Instant>,
    seconds: u32,
    now: Instant,
) -> bool {
    enabled
        && started.is_some_and(|started| {
            now.saturating_duration_since(started) >= Duration::from_secs(u64::from(seconds))
        })
}

pub(super) fn configure_touchpad_lockout(
    input: &impl TouchpadSource,
    state: &mut InputUiState,
    enabled: bool,
    seconds: u32,
    events: &mut Vec<InputEvent>,
) -> bool {
    let (was_enabled, previous_seconds) = {
        let touchpad = state.touchpad(input);
        (
            touchpad.lockout_timer_enabled,
            touchpad.lockout_timer_seconds,
        )
    };
    let changed = was_enabled != enabled || previous_seconds != seconds;
    let disabled = was_enabled && !enabled;
    if disabled {
        clear_touchpad_input(input, state, events);
    }
    let touchpad = state.touchpad(input);
    touchpad.lockout_timer_enabled = enabled;
    touchpad.lockout_timer_seconds = seconds.clamp(1, 3600);
    if !enabled {
        touchpad.lockout_started = None;
    } else if changed && touchpad.contacts.iter().any(|contact| contact.active) {
        touchpad.lockout_started = Some(Instant::now());
    }
    disabled
}

pub(super) fn normalize_touch_contacts(
    input: &impl TouchpadSource,
    state: &mut TouchpadState,
    multitouch: bool,
    events: &mut Vec<InputEvent>,
) {
    let mut prior_held_active = true;
    for (index, contact) in state.contacts.iter_mut().enumerate() {
        let valid = if index == 0 {
            contact.held
        } else {
            multitouch && prior_held_active && contact.held
        };
        if !valid {
            if contact.active {
                events.push(InputEvent::Touch {
                    id: input.id(),
                    contact: u8::try_from(index).expect("contact count is u8"),
                    point: None,
                });
            }
            contact.active = false;
            contact.relative = false;
        }
        prior_held_active &= contact.active && contact.held;
    }
    if state.selected > 0
        && !(multitouch
            && state.contacts[..state.selected]
                .iter()
                .all(|contact| contact.active && contact.held))
    {
        state.selected = 0;
    }
}

pub(super) fn touch_contact_selectable(
    index: usize,
    multitouch: bool,
    contacts: &[(bool, bool)],
) -> bool {
    index == 0
        || (multitouch
            && contacts
                .get(index.saturating_sub(1))
                .is_some_and(|(active, held)| *active && *held))
}

pub(super) fn touch_contact_persists(index: usize, multitouch: bool, held: bool) -> bool {
    held && (index == 0 || multitouch)
}

pub(super) fn emit_touch_move(
    input: &impl TouchpadSource,
    state: &mut TouchpadState,
    selected: usize,
    point: (u32, u32),
    events: &mut Vec<InputEvent>,
) {
    let previous = state.contacts[selected];
    let relative_input = state.relative_input;
    let delta_x = i64::from(point.0) - i64::from(previous.x);
    let delta_y = i64::from(point.1) - i64::from(previous.y);
    for (index, contact) in state.contacts.iter_mut().enumerate() {
        let moves_with_selected =
            index == selected || (relative_input && contact.relative && contact.active);
        if !moves_with_selected {
            continue;
        }
        let next = if index == selected {
            point
        } else {
            (
                clamp_touch_coordinate(i64::from(contact.x) + delta_x, input.width()),
                clamp_touch_coordinate(i64::from(contact.y) + delta_y, input.height()),
            )
        };
        contact.active = true;
        contact.x = next.0;
        contact.y = next.1;
        events.push(InputEvent::Touch {
            id: input.id(),
            contact: u8::try_from(index).expect("contact count is u8"),
            point: Some(next),
        });
    }
}

fn clamp_touch_coordinate(value: i64, extent: u32) -> u32 {
    u32::try_from(value.clamp(0, i64::from(extent.saturating_sub(1))))
        .expect("clamped touch coordinate fits u32")
}

pub(super) fn select_touch_contact(state: &mut TouchpadState, index: usize) -> bool {
    if index >= state.contacts.len() {
        return false;
    }
    state.selected = index;
    true
}

#[cfg(test)]
pub(super) fn keyboard_touch_fixture() -> (TouchpadInput, TouchpadState) {
    let input = gr_controller_contract::construction::TouchpadInputSpec {
        id: InputControlId::new("keyboard-touch"),
        title: "Synthetic touch",
        width: 100,
        height: 50,
        contacts: 2,
        actuation: TouchpadActuation::None,
    }
    .build();
    let state = TouchpadState {
        contacts: vec![TouchContactState::default(); 2],
        ..Default::default()
    };
    (input, state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_touch_quick_press_release_and_focus_loss_are_exact() {
        let (input, mut state) = keyboard_touch_fixture();
        let mut events = Vec::new();
        let pressed = TouchKeyboardCommand {
            focused: true,
            space_pressed: true,
            ..Default::default()
        };
        update_touch_keyboard(&input, &mut state, false, pressed, &mut events);
        assert_eq!(
            events,
            vec![InputEvent::Touch {
                id: input.id(),
                contact: 0,
                point: Some((0, 0))
            }]
        );
        assert!(state.contacts[0].active);
        events.clear();
        update_touch_keyboard(
            &input,
            &mut state,
            false,
            TouchKeyboardCommand {
                focused: true,
                ..Default::default()
            },
            &mut events,
        );
        assert_eq!(
            events,
            vec![InputEvent::Touch {
                id: input.id(),
                contact: 0,
                point: None
            }]
        );
        events.clear();
        let pressed = TouchKeyboardCommand {
            space_down: true,
            ..pressed
        };
        update_touch_keyboard(&input, &mut state, false, pressed, &mut events);
        events.clear();
        update_touch_keyboard(
            &input,
            &mut state,
            false,
            TouchKeyboardCommand {
                space_down: true,
                ..Default::default()
            },
            &mut events,
        );
        assert_eq!(
            events,
            vec![InputEvent::Touch {
                id: input.id(),
                contact: 0,
                point: None
            }]
        );
        events.clear();
        update_touch_keyboard(&input, &mut state, false, pressed, &mut events);
        assert!(
            events.is_empty(),
            "held key cannot reactivate after focus loss"
        );
    }

    #[test]
    fn keyboard_touch_hold_toggle_and_relative_motion_preserve_other_contact() {
        let (input, mut state) = keyboard_touch_fixture();
        state.relative_input = true;
        state.contacts[0] = TouchContactState {
            active: true,
            held: true,
            relative: true,
            x: 90,
            y: 49,
            ..Default::default()
        };
        state.contacts[1] = TouchContactState {
            held: true,
            x: 20,
            y: 10,
            ..Default::default()
        };
        state.selected = 1;
        let mut events = Vec::new();
        let press = TouchKeyboardCommand {
            focused: true,
            space_pressed: true,
            space_down: true,
            ..Default::default()
        };
        update_touch_keyboard(&input, &mut state, true, press, &mut events);
        events.clear();
        update_touch_keyboard(
            &input,
            &mut state,
            true,
            TouchKeyboardCommand {
                focused: true,
                direction: (1, 1),
                ..Default::default()
            },
            &mut events,
        );
        assert_eq!(
            events,
            vec![
                InputEvent::Touch {
                    id: input.id(),
                    contact: 0,
                    point: Some((91, 49))
                },
                InputEvent::Touch {
                    id: input.id(),
                    contact: 1,
                    point: Some((21, 11))
                },
            ]
        );
        events.clear();
        update_touch_keyboard(&input, &mut state, true, press, &mut events);
        assert_eq!(
            events,
            vec![InputEvent::Touch {
                id: input.id(),
                contact: 1,
                point: None
            }]
        );
        assert!(state.contacts[0].active);
    }

    #[test]
    fn keyboard_touch_reset_requires_key_release_and_clamps_coordinates() {
        let (input, _) = keyboard_touch_fixture();
        let mut ui_state = InputUiState::default();
        let state = ui_state.touchpad(&input);
        state.contacts[0] = TouchContactState {
            active: true,
            x: 99,
            y: 49,
            ..Default::default()
        };
        state.keyboard_contact = Some(0);
        let mut events = Vec::new();
        reset_touchpad(&input, &mut ui_state, &mut events);
        assert_eq!(events.len(), 1);
        events.clear();
        let press = TouchKeyboardCommand {
            focused: true,
            space_pressed: true,
            space_down: true,
            ..Default::default()
        };
        update_touch_keyboard(&input, ui_state.touchpad(&input), false, press, &mut events);
        assert!(events.is_empty());
        update_touch_keyboard(
            &input,
            ui_state.touchpad(&input),
            false,
            TouchKeyboardCommand {
                focused: true,
                ..Default::default()
            },
            &mut events,
        );
        let state = ui_state.touchpad(&input);
        state.contacts[0].x = 99;
        state.contacts[0].y = 49;
        update_touch_keyboard(
            &input,
            state,
            false,
            TouchKeyboardCommand {
                direction: (1, 1),
                ..press
            },
            &mut events,
        );
        assert!(events.iter().all(|event| matches!(
            event,
            InputEvent::Touch {
                point: Some((99, 49)),
                ..
            }
        )));
        ui_state.release_all();
        let state = ui_state.touchpad(&input);
        assert!(state.keyboard_contact.is_none());
        assert!(!state.contacts[0].active);
        assert!(!state.contacts[0].release_pending);
    }

    #[test]
    fn keyboard_touch_selection_change_and_suppression_release_only_owned_contact() {
        let (input, mut state) = keyboard_touch_fixture();
        let press = TouchKeyboardCommand {
            focused: true,
            space_pressed: true,
            space_down: true,
            ..Default::default()
        };
        let mut events = Vec::new();
        update_touch_keyboard(&input, &mut state, false, press, &mut events);
        state.selected = 1;
        events.clear();
        update_touch_keyboard(
            &input,
            &mut state,
            false,
            TouchKeyboardCommand {
                space_pressed: false,
                ..press
            },
            &mut events,
        );
        assert_eq!(
            events,
            vec![InputEvent::Touch {
                id: input.id(),
                contact: 0,
                point: None,
            }]
        );
        assert!(!state.contacts[1].active, "locked contact cannot activate");
        state.selected = 0;
        update_touch_keyboard(&input, &mut state, false, press, &mut events);
        events.clear();
        update_touch_keyboard(
            &input,
            &mut state,
            false,
            TouchKeyboardCommand {
                suppressed: true,
                ..press
            },
            &mut events,
        );
        assert_eq!(
            events,
            vec![InputEvent::Touch {
                id: input.id(),
                contact: 0,
                point: None,
            }]
        );
        events.clear();
        update_touch_keyboard(&input, &mut state, false, press, &mut events);
        assert!(events.is_empty(), "suppression cannot rearm a held key");
        state.selected = usize::MAX;
        update_touch_keyboard(
            &input,
            &mut state,
            true,
            TouchKeyboardCommand {
                focused: true,
                ..Default::default()
            },
            &mut events,
        );
        assert!(events.is_empty(), "removed selection cannot produce input");
    }
}
