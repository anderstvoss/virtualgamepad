use super::super::sidebar::{
    clear_name_button, controller_removal_after_delete_click, controller_remove_button,
    controller_tab_indices, create_count_spinbox, next_available_name, requested_create_count,
    sanitized_controller_name, selection_after_controller_click, selection_after_removal,
    spinbox_arrow_rects, step_create_count, stop_all_after_click,
    successful_controller_close_message, truncate_identifier,
};
use super::super::{
    CONTROLLER_DELETE_WIDTH, CONTROLLER_NAME_MAX_CHARS, CONTROLLER_ROW_HEIGHT, NAME_INPUT_HEIGHT,
    families::Kind,
};
use eframe::egui::{self, Pos2, Sense, Vec2};

#[test]
fn removing_any_tab_selects_the_nearest_remaining_controller() {
    assert_eq!(selection_after_removal(0, 0, Some(0)), None);
    assert_eq!(selection_after_removal(2, 0, Some(0)), Some(0));
    assert_eq!(selection_after_removal(2, 1, Some(1)), Some(1));
    assert_eq!(selection_after_removal(2, 2, Some(2)), Some(1));
}

#[test]
fn removing_another_tab_preserves_the_selected_controller() {
    assert_eq!(selection_after_removal(2, 0, Some(2)), Some(1));
    assert_eq!(selection_after_removal(2, 2, Some(0)), Some(0));
    assert_eq!(selection_after_removal(2, 1, None), None);
}

#[test]
fn automatic_controller_names_reuse_only_unused_suffixes() {
    assert_eq!(
        next_available_name(
            Kind::DualSense,
            ["DualSense 0".to_owned(), "DualSense 2".to_owned()].into_iter(),
        ),
        "DualSense 1"
    );
    assert_eq!(
        next_available_name(Kind::Xbox360, ["DualSense 0".to_owned()].into_iter(),),
        "Xbox 360 0"
    );
}

#[test]
fn controller_name_sanitization_trims_and_rejects_invalid_drafts() {
    assert_eq!(
        sanitized_controller_name("  Player one  "),
        Ok("Player one".into())
    );
    assert_eq!(
        sanitized_controller_name("\t\n"),
        Err("Name cannot be empty")
    );
    assert_eq!(
        sanitized_controller_name("name\nnext"),
        Err("Name cannot contain control characters")
    );
    assert_eq!(
        sanitized_controller_name(&"x".repeat(CONTROLLER_NAME_MAX_CHARS + 1)),
        Err("Name must be 64 characters or fewer")
    );
}

#[test]
fn default_creation_count_is_bounded_to_automatic_names() {
    assert_eq!(requested_create_count("", 0), 1);
    assert_eq!(requested_create_count("  ", 4), 4);
    assert_eq!(requested_create_count("Named pad", 9), 1);
}

#[test]
fn symbol_buttons_describe_and_activate_keyboard_actions_beyond_the_viewport() {
    let context = egui::Context::default();
    let mut names: Vec<String> = (0..28).map(|index| format!("Controller {index}")).collect();
    let mut draft = String::from("Optional name");
    let mut labels = std::collections::BTreeSet::new();
    let mut activate = false;
    let mut removed = Vec::new();
    let key = |key, pressed| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    for frame in 0..68 {
        let mut keys = if frame == 0 {
            vec![]
        } else {
            vec![key(egui::Key::Tab, frame % 2 == 1)]
        };
        keys.push(key(egui::Key::Space, activate));
        activate = false;
        let output = context.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(320.0, 160.0),
                )),
                events: keys,
                ..Default::default()
            },
            |context| {
                egui::CentralPanel::default().show(context, |ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    if clear_name_button(ui, rect).clicked() {
                        draft.clear();
                    }
                    let mut remove = None;
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for (index, name) in names.iter().enumerate() {
                            ui.push_id(name, |ui| {
                                if controller_remove_button(ui, name).clicked() {
                                    remove = Some(index);
                                }
                            });
                        }
                    });
                    if let Some(index) = remove {
                        removed.push(names.remove(index));
                    }
                });
            },
        );
        for event in output.platform_output.events {
            if let Some(label) = &event.widget_info().label {
                labels.insert(label.clone());
                if matches!(event, egui::output::OutputEvent::FocusGained(_))
                    && (label == "Clear optional controller name"
                        || label == "Remove controller Controller 23")
                {
                    activate = true;
                }
            }
        }
    }
    assert!(draft.is_empty(), "clear must activate without a pointer");
    assert_eq!(removed, ["Controller 23"]);
    assert_eq!(names.len(), 27);
    assert!(names.contains(&String::from("Controller 22")));
    assert!(names.contains(&String::from("Controller 24")));
    assert!(labels.contains("Clear optional controller name"));
    assert!(labels.contains("Remove controller Controller 23"));
}

#[test]
fn create_count_spinbox_steps_without_crossing_its_minimum() {
    assert_eq!(step_create_count(1, false), 1);
    assert_eq!(step_create_count(4, false), 3);
    assert_eq!(step_create_count(9_999, true), 10_000);
}

#[test]
fn create_count_arrows_handle_keyboard_traversal_and_describe_focus() {
    let context = egui::Context::default();
    let mut count = 2;
    let mut labels = Vec::new();
    let mut adjacent_focused = false;
    let mut increment_rect = egui::Rect::NOTHING;
    let mut focus_outline = false;
    let key = |key, pressed| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let frames = [
        vec![],
        vec![key(egui::Key::Space, true)],
        vec![key(egui::Key::Space, false), key(egui::Key::Tab, true)],
        vec![key(egui::Key::Tab, false), key(egui::Key::Space, true)],
        vec![key(egui::Key::Space, false), key(egui::Key::Tab, true)],
    ];
    for (frame, events) in frames.into_iter().enumerate() {
        let output = context.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |context| {
                egui::CentralPanel::default().show(context, |ui| {
                    ui.horizontal(|ui| {
                        let id = ui.make_persistent_id("create_count_spinbox");
                        let response = create_count_spinbox(ui, &mut count);
                        increment_rect = spinbox_arrow_rects(response.rect, 16.0).0;
                        if frame == 0 {
                            ui.memory_mut(|memory| memory.request_focus(id.with("increment")));
                        }
                        adjacent_focused |= ui.button("Adjacent control").has_focus();
                    });
                });
            },
        );
        if frame == 1 {
            focus_outline = output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Rect(rect)
                    if rect.rect == increment_rect.shrink(0.5) && rect.stroke.width > 0.0)
            });
        }
        labels.extend(
            output
                .platform_output
                .events
                .into_iter()
                .filter_map(|event| event.widget_info().label.clone()),
        );
        assert_eq!(count, [2, 3, 3, 2, 2][frame]);
    }
    assert!(adjacent_focused, "Tab must leave the complete spinbox");
    assert!(focus_outline, "keyboard focus must have a visible outline");
    assert!(
        labels
            .iter()
            .any(|label| label == "Increase controller count")
    );
    assert!(
        labels
            .iter()
            .any(|label| label == "Decrease controller count")
    );
}

#[test]
fn controller_rows_match_the_name_input_height() {
    assert!((CONTROLLER_ROW_HEIGHT - NAME_INPUT_HEIGHT).abs() < f32::EPSILON);
    assert!((CONTROLLER_DELETE_WIDTH - NAME_INPUT_HEIGHT).abs() < f32::EPSILON);
}

#[test]
fn spinbox_arrows_stay_inside_the_number_field() {
    let field = egui::Rect::from_min_size(Pos2::new(20.0, 30.0), Vec2::new(58.0, 22.0));
    let (increment, decrement) = spinbox_arrow_rects(field, 16.0);

    assert!(field.contains_rect(increment));
    assert!(field.contains_rect(decrement));
    assert!((increment.bottom() - decrement.top()).abs() < f32::EPSILON);
    assert!((increment.right() - field.right()).abs() < f32::EPSILON);
    assert!((decrement.right() - field.right()).abs() < f32::EPSILON);
}

#[test]
fn controller_identifier_is_truncated_for_sidebar_rows() {
    assert_eq!(truncate_identifier("abc", 4), "abc");
    assert_eq!(truncate_identifier("abcdef", 4), "abcd…");
}

#[test]
fn tab_list_keeps_controllers_beyond_the_third_position() {
    assert_eq!(
        controller_tab_indices(4).collect::<Vec<_>>(),
        vec![0, 1, 2, 3]
    );
    assert_eq!(controller_tab_indices(12).count(), 12);
}

#[test]
fn controller_row_click_selects_the_clicked_controller() {
    assert_eq!(selection_after_controller_click(Some(0), 3, true), Some(3));
    assert_eq!(selection_after_controller_click(Some(3), 1, false), Some(3));
}

#[test]
fn selection_and_removal_preserve_positions_beyond_the_viewport() {
    for count in [12, 257, 1024] {
        assert_eq!(controller_tab_indices(count).count(), count);
        for position in 0..count {
            let selected = selection_after_controller_click(Some(0), position, true);
            assert_eq!(selected, Some(position));
            let remaining = count - 1;
            assert_eq!(
                selection_after_removal(remaining, position, selected),
                Some(position.min(remaining - 1))
            );
            if position > 0 {
                assert_eq!(
                    selection_after_removal(remaining, 0, selected),
                    Some(position - 1)
                );
            }
        }
    }
}

#[test]
fn controller_delete_click_requests_immediate_removal() {
    assert_eq!(controller_removal_after_delete_click(3, false), None);
    assert_eq!(controller_removal_after_delete_click(3, true), Some(3));
}

#[test]
fn successful_controller_close_is_logged() {
    assert_eq!(
        successful_controller_close_message("Xbox 360 0"),
        "Closed Xbox 360 0."
    );
}

#[test]
fn stop_all_click_requests_immediate_cleanup() {
    assert!(!stop_all_after_click(false));
    assert!(stop_all_after_click(true));
}
