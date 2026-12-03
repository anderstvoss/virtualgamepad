use super::touch_state::keyboard_touch_fixture;
use super::*;
use std::time::Duration;

#[test]
fn touch_canvas_handles_real_space_movement_and_focus_events() {
    let (input, mut state) = keyboard_touch_fixture();
    let context = egui::Context::default();
    let mut id = None;
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    for (frame, keys) in [
        vec![],
        vec![key(egui::Key::Space)],
        vec![key(egui::Key::D)],
        vec![],
    ]
    .into_iter()
    .enumerate()
    {
        if frame == 3 {
            context.memory_mut(|memory| memory.surrender_focus(id.unwrap()));
        }
        let mut events = Vec::new();
        let _ = context.run(
            egui::RawInput {
                events: keys,
                ..Default::default()
            },
            |context| {
                egui::CentralPanel::default().show(context, |ui| {
                    ui.horizontal(|ui| {
                        let (_, response) =
                            ui.allocate_exact_size(Vec2::splat(100.0), Sense::click_and_drag());
                        id = Some(response.id);
                        if frame == 0 {
                            response.request_focus();
                        }
                        let command = touch_keyboard_command(ui, &response, false);
                        update_touch_keyboard(&input, &mut state, false, command, &mut events);
                        let _ = ui.button("Adjacent control");
                    });
                });
            },
        );
        let expected = match frame {
            0 => vec![],
            1 => vec![Some((0, 0))],
            2 => vec![Some((1, 0))],
            _ => vec![None],
        };
        assert_eq!(
            events,
            expected
                .into_iter()
                .map(|point| InputEvent::Touch {
                    id: input.id(),
                    contact: 0,
                    point
                })
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn touch_canvas_tab_traversal_releases_momentary_contact() {
    let (input, mut state) = keyboard_touch_fixture();
    let context = egui::Context::default();
    let mut events = Vec::new();
    let mut adjacent_focused = false;
    for frame in 0..4 {
        let keys = match frame {
            1 => vec![egui::Key::Space],
            2 => vec![egui::Key::Tab],
            _ => vec![],
        };
        let _ = context.run(
            egui::RawInput {
                events: keys
                    .into_iter()
                    .map(|key| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .collect(),
                ..Default::default()
            },
            |context| {
                egui::CentralPanel::default().show(context, |ui| {
                    let (_, response) =
                        ui.allocate_exact_size(Vec2::splat(100.0), Sense::click_and_drag());
                    if frame == 0 {
                        response.request_focus();
                    }
                    let command = touch_keyboard_command(ui, &response, false);
                    update_touch_keyboard(&input, &mut state, false, command, &mut events);
                    adjacent_focused |= ui.button("Next control").has_focus();
                });
            },
        );
    }
    assert!(adjacent_focused, "Tab must reach the adjacent focus target");
    assert_eq!(
        events,
        vec![
            InputEvent::Touch {
                id: input.id(),
                contact: 0,
                point: Some((0, 0))
            },
            InputEvent::Touch {
                id: input.id(),
                contact: 0,
                point: None
            },
        ]
    );
}

#[test]
fn touchpad_lockout_defaults_to_thirty_seconds_and_expires_at_deadline() {
    let state = TouchpadState::default();
    assert!(state.lockout_timer_enabled);
    assert_eq!(state.lockout_timer_seconds, 30);

    let started = Instant::now();
    assert!(!touchpad_lockout_expired(
        true,
        Some(started),
        30,
        started + Duration::from_secs(29)
    ));
    assert!(touchpad_lockout_expired(
        true,
        Some(started),
        30,
        started + Duration::from_secs(30)
    ));
    assert!(!touchpad_lockout_expired(
        false,
        Some(started),
        30,
        started + Duration::from_secs(60)
    ));
    assert!(!touchpad_lockout_expired(true, None, 30, started));
}

#[test]
fn clearing_touchpad_input_releases_active_contacts_and_click_button() {
    let click_id = InputControlId::new("touch-click");
    let input = gr_controller_contract::construction::TouchpadInputSpec {
        id: InputControlId::new("touch"),
        title: "Touch",
        width: 100,
        height: 50,
        contacts: 1,
        actuation: TouchpadActuation::Button(virtualgamepad::AuxiliaryButtonInput {
            id: click_id,
            label: "Click",
        }),
    }
    .build();
    let mut state = InputUiState::default();
    let contact = &mut state.touchpad(&input).contacts[0];
    contact.active = true;
    contact.held = true;
    state.set_hold(input.id(), true);
    state.latched_buttons.insert(HoldKey::Control(click_id));
    let mut events = Vec::new();

    clear_touchpad_input(&input, &mut state, &mut events);

    assert!(!state.held(input.id()));
    assert!(!state.touchpad(&input).contacts[0].active);
    assert_eq!(
        events,
        [
            InputEvent::Touch {
                id: input.id(),
                contact: 0,
                point: None,
            },
            InputEvent::Button {
                id: click_id,
                pressed: false,
            },
        ]
    );
}

#[test]
fn disabling_lockout_timer_clears_active_touch_contacts() {
    let input = gr_controller_contract::construction::TouchpadInputSpec {
        id: InputControlId::new("touch"),
        title: "Touch",
        width: 100,
        height: 50,
        contacts: 1,
        actuation: TouchpadActuation::None,
    }
    .build();
    let mut state = InputUiState::default();
    state.touchpad(&input).contacts[0].active = true;
    state.touchpad(&input).lockout_started = Some(Instant::now());
    let mut events = Vec::new();

    assert!(configure_touchpad_lockout(
        &input,
        &mut state,
        false,
        30,
        &mut events,
    ));
    assert!(!state.touchpad(&input).lockout_timer_enabled);
    assert!(!state.touchpad(&input).contacts[0].active);
    assert!(state.touchpad(&input).lockout_started.is_none());
    assert_eq!(
        events,
        [InputEvent::Touch {
            id: input.id(),
            contact: 0,
            point: None,
        }]
    );
}

#[test]
fn touch_lockout_seconds_supports_whole_keyboard_steps_bounds_and_disabled_state() {
    for (initial, enabled, key, expected) in [
        (120, true, egui::Key::ArrowUp, 121),
        (1, true, egui::Key::ArrowDown, 1),
        (3600, true, egui::Key::ArrowUp, 3600),
        (120, false, egui::Key::ArrowUp, 120),
    ] {
        let context = egui::Context::default();
        let mut seconds = initial;
        let mut named = false;
        let mut adjacent = false;
        let event = |key, pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let frames = [
            vec![],
            vec![event(egui::Key::Tab, true)],
            vec![event(egui::Key::Tab, false)],
            vec![event(key, true)],
            vec![event(key, false), event(egui::Key::Tab, true)],
            vec![event(egui::Key::Tab, false)],
        ];
        for keys in frames {
            let output = context.run(
                egui::RawInput {
                    events: keys,
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                        draw_touch_lockout_seconds(ui, &mut seconds, enabled);
                        adjacent |= ui.button("Adjacent control").has_focus();
                    });
                },
            );
            named |= output.platform_output.events.iter().any(|event| {
                event.widget_info().label.as_deref()
                    == Some("Touchpad lockout duration in seconds")
            });
        }
        assert_eq!(seconds, expected, "whole-second adjustment/bounds");
        assert_eq!(named, enabled);
        assert!(adjacent, "Tab must leave the duration field");
    }
}
