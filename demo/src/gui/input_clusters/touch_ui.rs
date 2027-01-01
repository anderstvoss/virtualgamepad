use super::axis_editors::emit_axis_slider;
use super::touch_state::{
    TouchKeyboardCommand, clear_touchpad_input, configure_touchpad_lockout, emit_touch_move,
    normalize_touch_contacts, select_touch_contact, touch_contact_persists,
    touch_contact_selectable, touchpad_lockout_expired, update_touch_keyboard,
};
use super::{
    CONTROL_HEIGHT, HoldKey, InputEvent, InputUiState, TOUCHPAD_WIDTH, holdable_button_sized,
    labeled_hold_card, touch_point, touchpad_display_height,
};
use crate::gui::native_editor::TouchpadSource;
use eframe::egui::{self, Button, Color32, Pos2, Sense, Stroke, Vec2};
use std::time::Instant;
use virtualgamepad::TouchpadActuation;

const TOUCHPAD_ACTION_WIDTH: f32 = 112.0;

pub(super) fn draw_touch_lockout_seconds(
    ui: &mut egui::Ui,
    seconds: &mut u32,
    enabled: bool,
) -> egui::Response {
    let response = ui.add_enabled(
        enabled,
        // Seconds are integral; a fractional default makes arrow steps inert.
        egui::DragValue::new(seconds)
            .speed(1.0)
            .range(1..=3600)
            .suffix(" seconds"),
    );
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::drag_value(response.enabled(), f64::from(*seconds));
        info.label = Some("Touchpad lockout duration in seconds".into());
        info
    });
    response
}

#[allow(clippy::cast_precision_loss, clippy::too_many_lines)]
pub(in crate::gui) fn draw_touchpad(
    ui: &mut egui::Ui,
    controller_id: u64,
    input: &impl TouchpadSource,
    current: &[Option<(u32, u32)>],
    state: &mut InputUiState,
    events: &mut Vec<InputEvent>,
) {
    {
        let multitouch = state.held(input.id());
        let touch_state = state.touchpad(input);
        if touch_state.suppress_until_neutral && current.iter().all(Option::is_none) {
            touch_state.suppress_until_neutral = false;
        }
        if !touch_state.suppress_until_neutral {
            for (index, point) in current.iter().copied().enumerate() {
                if let Some(contact) = touch_state.contacts.get_mut(index) {
                    if contact.release_pending {
                        contact.active = false;
                        contact.release_pending = false;
                        events.push(InputEvent::Touch {
                            id: input.id(),
                            contact: u8::try_from(index).expect("contact count is u8"),
                            point: None,
                        });
                        continue;
                    }
                    if let Some((x, y)) = point {
                        contact.active = true;
                        contact.x = x;
                        contact.y = y;
                    } else if !contact.held || !multitouch {
                        contact.active = false;
                    }
                }
            }
        }
        if !touch_state.lockout_timer_enabled
            || !touch_state.contacts.iter().any(|contact| contact.active)
        {
            touch_state.lockout_started = None;
        } else if touch_state.lockout_started.is_none() {
            touch_state.lockout_started = Some(Instant::now());
        }
    }
    labeled_hold_card(
        ui,
        input.title(),
        "Multitouch",
        input.id(),
        state,
        |ui, state, released| {
            let mut reset_this_frame = false;
            if released {
                clear_touchpad_input(input, state, events);
                reset_this_frame = true;
            }
            let (was_enabled, previous_seconds) = {
                let touchpad = state.touchpad(input);
                (
                    touchpad.lockout_timer_enabled,
                    touchpad.lockout_timer_seconds,
                )
            };
            let mut timer_enabled = was_enabled;
            let mut timer_seconds = previous_seconds;
            ui.horizontal(|ui| {
                let label_color = if timer_enabled {
                    ui.visuals().text_color()
                } else {
                    Color32::RED
                };
                ui.checkbox(
                    &mut timer_enabled,
                    egui::RichText::new("Lockout timer").color(label_color),
                );
                draw_touch_lockout_seconds(ui, &mut timer_seconds, timer_enabled);
            });
            reset_this_frame |=
                configure_touchpad_lockout(input, state, timer_enabled, timer_seconds, events);
            let mut reset_requested = false;
            ui.horizontal(|ui| {
                match input.actuation() {
                    TouchpadActuation::None => {}
                    TouchpadActuation::Button(button) => {
                        holdable_button_sized(
                            ui,
                            input.id(),
                            HoldKey::Control(button.id),
                            button.label,
                            TOUCHPAD_ACTION_WIDTH,
                            state,
                            |pressed| {
                                events.push(InputEvent::Button {
                                    id: button.id,
                                    pressed,
                                });
                            },
                        );
                    }
                    TouchpadActuation::Deflection { id, range } => {
                        let mut value = range.neutral;
                        let response = ui.add(
                            egui::Slider::new(&mut value, range.minimum..=range.maximum)
                                .text("Deflection"),
                        );
                        emit_axis_slider(
                            ui,
                            &response,
                            id,
                            range,
                            value,
                            state.held(input.id()),
                            events,
                        );
                    }
                }
                reset_requested = ui
                    .add(
                        Button::new("Reset touchpad")
                            .fill(touchpad_reset_fill(ui))
                            .min_size(Vec2::new(TOUCHPAD_ACTION_WIDTH, CONTROL_HEIGHT)),
                    )
                    .clicked();
            });
            if reset_requested {
                clear_touchpad_input(input, state, events);
                reset_this_frame = true;
            }

            let multitouch = state.held(input.id());
            let touch_state = state.touchpad(input);
            let height = touchpad_display_height(input.width(), input.height());
            let (rect, response) =
                ui.allocate_exact_size(Vec2::new(TOUCHPAD_WIDTH, height), Sense::click_and_drag());
            ui.painter().rect_stroke(
                rect,
                3.0,
                Stroke::new(1.0, Color32::GRAY),
                egui::StrokeKind::Inside,
            );
            let pointer_down = response.is_pointer_button_down_on();
            let pointer_clicked = response.clicked()
                && ui.input(|input| input.pointer.button_released(egui::PointerButton::Primary));
            let mut touch_input_suppressed = reset_this_frame;
            if reset_this_frame {
                touch_state.suppress_until_neutral |= current.iter().any(Option::is_some);
                touch_state.suppress_until_pointer_release = pointer_down;
            }
            touch_input_suppressed |=
                touch_state.suppress_until_neutral || touch_state.suppress_until_pointer_release;
            if !touch_input_suppressed && (pointer_down || pointer_clicked) {
                touch_state.keyboard_contact = None;
                if let Some(position) = response.interact_pointer_pos() {
                    let (x, y) = touch_point(rect, position, input.width(), input.height());
                    let selected = touch_state.selected;
                    let contact = &mut touch_state.contacts[selected];
                    contact.active = true;
                    contact.release_pending = pointer_clicked
                        && !touch_contact_persists(selected, multitouch, contact.held);
                    emit_touch_move(input, touch_state, selected, (x, y), events);
                }
            } else if !touch_input_suppressed && response.drag_stopped() {
                let selected = touch_state.selected;
                let contact = &mut touch_state.contacts[selected];
                if !touch_contact_persists(selected, multitouch, contact.held) {
                    contact.active = false;
                    contact.release_pending = false;
                    events.push(InputEvent::Touch {
                        id: input.id(),
                        contact: u8::try_from(selected).expect("contact count is u8"),
                        point: None,
                    });
                }
            }
            let keyboard = touch_keyboard_command(ui, &response, touch_input_suppressed);
            update_touch_keyboard(input, touch_state, multitouch, keyboard, events);
            for (index, contact) in touch_state.contacts.iter().enumerate() {
                if contact.active {
                    let point = Pos2::new(
                        rect.left() + contact.x as f32 / input.width() as f32 * rect.width(),
                        rect.top() + contact.y as f32 / input.height() as f32 * rect.height(),
                    );
                    ui.painter()
                        .circle_filled(point, 5.0, touch_contact_color(index, true));
                    if index == touch_state.selected {
                        ui.painter()
                            .circle_stroke(point, 7.0, Stroke::new(1.0, Color32::WHITE));
                    }
                }
            }

            let mut holds_changed = false;
            egui::ScrollArea::horizontal()
                .id_salt((controller_id, input.id().as_str(), "contacts"))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let mut next_selected = None;
                        let previous_contacts: Vec<(bool, bool)> = touch_state
                            .contacts
                            .iter()
                            .map(|contact| (contact.active, contact.held))
                            .collect();
                        for (index, contact) in touch_state.contacts.iter_mut().enumerate() {
                            let selected = touch_state.selected == index;
                            let selectable =
                                touch_contact_selectable(index, multitouch, &previous_contacts);
                            let response = ui.group(|ui| {
                                ui.vertical(|ui| {
                                    ui.set_min_width(88.0);
                                    let selected_clicked = ui
                                        .horizontal(|ui| {
                                            let clicked = ui
                                                .add_enabled(
                                                    selectable,
                                                    Button::selectable(
                                                        selected,
                                                        format!("Contact {}", index + 1),
                                                    ),
                                                )
                                                .clicked();
                                            let (indicator, _) = ui.allocate_exact_size(
                                                Vec2::splat(10.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().circle_filled(
                                                indicator.center(),
                                                4.0,
                                                touch_contact_color(index, contact.active),
                                            );
                                            clicked
                                        })
                                        .inner;
                                    holds_changed |= ui
                                        .add_enabled(
                                            selectable && (index == 0 || multitouch),
                                            egui::Checkbox::new(&mut contact.held, "Hold"),
                                        )
                                        .changed();
                                    let relative_enabled = touch_state.relative_input && selectable;
                                    ui.add_enabled(
                                        relative_enabled,
                                        egui::Checkbox::new(&mut contact.relative, "Relative"),
                                    );
                                    ui.monospace(if contact.active {
                                        format!("{}, {}", contact.x, contact.y)
                                    } else {
                                        "inactive".to_owned()
                                    });
                                    selected_clicked
                                })
                                .inner
                            });
                            if response.inner {
                                next_selected = Some(index);
                            }
                        }
                        if let Some(index) = next_selected {
                            let _ = select_touch_contact(touch_state, index);
                        }
                    });
                });
            if holds_changed {
                normalize_touch_contacts(input, touch_state, multitouch, events);
            }
            let mut relative_input = touch_state.relative_input;
            if ui.checkbox(&mut relative_input, "Relative input").changed() {
                touch_state.relative_input = relative_input;
                if !relative_input {
                    for contact in &mut touch_state.contacts {
                        contact.relative = false;
                    }
                }
            }
            let now = Instant::now();
            let timer_expired = {
                let touchpad = state.touchpad(input);
                touchpad_lockout_expired(
                    touchpad.lockout_timer_enabled,
                    touchpad.lockout_started,
                    touchpad.lockout_timer_seconds,
                    now,
                )
            };
            if timer_expired {
                clear_touchpad_input(input, state, events);
                let touchpad = state.touchpad(input);
                touchpad.suppress_until_neutral |= current.iter().any(Option::is_some);
                touchpad.suppress_until_pointer_release = pointer_down;
            } else {
                let touchpad = state.touchpad(input);
                if !touchpad.suppress_until_pointer_release && !touchpad.suppress_until_neutral {
                    if touchpad.lockout_timer_enabled
                        && touchpad.contacts.iter().any(|contact| contact.active)
                    {
                        touchpad.lockout_started.get_or_insert(now);
                    } else {
                        touchpad.lockout_started = None;
                    }
                }
                if touchpad.suppress_until_pointer_release && !pointer_down {
                    touchpad.suppress_until_pointer_release = false;
                }
                if touchpad.suppress_until_neutral && current.iter().all(Option::is_none) {
                    touchpad.suppress_until_neutral = false;
                }
            }
        },
    );
}

pub(super) fn touch_keyboard_command(
    ui: &mut egui::Ui,
    response: &egui::Response,
    suppressed: bool,
) -> TouchKeyboardCommand {
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Other,
            ui.is_enabled(),
            "Touch canvas: Space for contact, W/A/S/D to move",
        )
    });
    ui.small("Keyboard simulates a finger: Space down/up · W/A/S/D move · Tab focus")
        .on_hover_text("These keys operate the demo, not a physical controller. They send the same touch coordinates and contact releases as mouse input. Hold keeps the selected contact down; leaving the canvas releases a momentary contact.");
    let focused = response.has_focus() && ui.is_enabled();
    if focused {
        ui.painter().rect_stroke(
            response.rect,
            3.0,
            ui.visuals().selection.stroke,
            egui::StrokeKind::Inside,
        );
    }
    ui.input(|input| {
        let space_pressed = input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key {
                    key: egui::Key::Space,
                    pressed: true,
                    repeat: false,
                    ..
                }
            )
        });
        let keys = [egui::Key::A, egui::Key::D, egui::Key::W, egui::Key::S]
            .map(|key| input.key_pressed(key));
        TouchKeyboardCommand {
            focused,
            space_pressed,
            space_down: input.key_down(egui::Key::Space),
            direction: (
                i8::from(keys[1]) - i8::from(keys[0]),
                i8::from(keys[3]) - i8::from(keys[2]),
            ),
            suppressed,
        }
    })
}

/// Contact colour is tied to its slot, never selection state. The white ring on the pad marks
/// selection, so switching contacts cannot make an existing touch appear to become another one.
pub(super) fn touch_contact_color(index: usize, active: bool) -> Color32 {
    let (active_colour, inactive_colour) = match index % 4 {
        0 => (Color32::LIGHT_BLUE, Color32::from_rgb(43, 74, 91)),
        1 => (Color32::LIGHT_GREEN, Color32::from_rgb(48, 79, 53)),
        2 => (Color32::LIGHT_YELLOW, Color32::from_rgb(85, 77, 42)),
        _ => (Color32::LIGHT_RED, Color32::from_rgb(88, 48, 51)),
    };
    if active {
        active_colour
    } else {
        inactive_colour
    }
}

fn touchpad_reset_fill(ui: &egui::Ui) -> Color32 {
    ui.visuals().error_fg_color.gamma_multiply(0.55)
}
