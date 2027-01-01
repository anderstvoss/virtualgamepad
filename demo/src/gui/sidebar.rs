use super::{
    CONTROLLER_DELETE_WIDTH, CONTROLLER_ID_WIDTH, CONTROLLER_NAME_MAX_CHARS, CONTROLLER_ROW_HEIGHT,
    CREATE_COUNT_SPINBOX_WIDTH, NamedController, families::Kind,
};
use eframe::egui::{self, Button, Color32, Pos2, Sense, Stroke, Vec2};
use std::cmp::Ordering;
use virtualgamepad::RealizationId;

pub(super) fn controller_tab_indices(controller_count: usize) -> std::ops::Range<usize> {
    0..controller_count
}

pub(super) fn selection_after_removal(
    remaining_count: usize,
    removed_index: usize,
    selected_index: Option<usize>,
) -> Option<usize> {
    if remaining_count == 0 {
        None
    } else {
        selected_index.map(|selected_index| match selected_index.cmp(&removed_index) {
            Ordering::Equal => removed_index.min(remaining_count - 1),
            Ordering::Greater => selected_index - 1,
            Ordering::Less => selected_index,
        })
    }
}

pub(super) fn selection_after_controller_click(
    selected_index: Option<usize>,
    clicked_index: usize,
    clicked: bool,
) -> Option<usize> {
    clicked.then_some(clicked_index).or(selected_index)
}

pub(super) fn controller_removal_after_delete_click(index: usize, clicked: bool) -> Option<usize> {
    clicked.then_some(index)
}

pub(super) fn successful_controller_close_message(name: &str) -> String {
    format!("Closed {name}.")
}

pub(super) const fn stop_all_after_click(clicked: bool) -> bool {
    clicked
}

pub(super) fn sidebar_list_fill(ui: &egui::Ui) -> Color32 {
    ui.visuals().extreme_bg_color
}

pub(super) fn destructive_button_fill(ui: &egui::Ui) -> Color32 {
    ui.visuals().error_fg_color.gamma_multiply(0.55)
}

pub(super) fn sidebar_choice_chip(
    ui: &mut egui::Ui,
    label: &'static str,
    selected: bool,
    width: f32,
) -> egui::Response {
    let highlighted = ui.visuals().strong_text_color();
    ui.scope(|ui| {
        ui.visuals_mut().widgets.hovered.fg_stroke.color = highlighted;
        if selected {
            ui.visuals_mut().widgets.inactive.fg_stroke.color = highlighted;
        }
        ui.add_sized([width, 22.0], egui::Button::new(label).selected(selected))
    })
    .inner
}

pub(super) fn next_available_name(
    kind: Kind,
    existing_names: impl Iterator<Item = String>,
) -> String {
    let existing_names: std::collections::HashSet<String> = existing_names.collect();
    (0..=existing_names.len())
        .map(|number| format!("{} {number}", kind.label()))
        .find(|name| !existing_names.contains(name))
        .expect("unbounded controller name search must find an available name")
}

pub(super) fn sanitized_controller_name(draft: &str) -> Result<String, &'static str> {
    let name = draft.trim();
    if name.is_empty() {
        return Err("Name cannot be empty");
    }
    if name.chars().count() > CONTROLLER_NAME_MAX_CHARS {
        return Err("Name must be 64 characters or fewer");
    }
    if name.chars().any(char::is_control) {
        return Err("Name cannot contain control characters");
    }
    Ok(name.to_owned())
}

pub(super) fn apply_controller_name(controller: &mut NamedController) {
    match sanitized_controller_name(&controller.name_draft) {
        Ok(name) => {
            controller.name_draft.clone_from(&name);
            controller.name = name;
            controller.name_error = None;
        }
        Err(error) => controller.name_error = Some(error.into()),
    }
}

pub(super) fn truncate_identifier(identifier: &str, max_chars: usize) -> String {
    let mut chars = identifier.chars();
    let visible: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{visible}…")
    } else {
        visible
    }
}

pub(super) fn controller_identifier(controller: &NamedController) -> String {
    truncate_identifier(
        &controller_id(
            controller.options.id,
            controller.options.target,
            controller.kind,
        ),
        28,
    )
}

pub(super) fn controller_id(number: u64, target: RealizationId, kind: Kind) -> String {
    format!(
        "{:0width$}-{}-{}",
        number % 1_000,
        target_identifier_abbreviation(target),
        kind.identifier_abbreviation(),
        width = CONTROLLER_ID_WIDTH,
    )
}

fn target_identifier_abbreviation(target: RealizationId) -> &'static str {
    match target {
        RealizationId::LINUX_UINPUT => "UIN",
        RealizationId::LINUX_UHID_USB => "HID",
        RealizationId::LINUX_UHID_BLUETOOTH => "HBT",
        RealizationId::LINUX_DUMMY_HCD_USB_HID => "USB",
        RealizationId::LINUX_USBIP_USB_AUDIO => "UIP",
        _ => "UNK",
    }
}

pub(super) fn controller_remove_button(ui: &mut egui::Ui, name: &str) -> egui::Response {
    let response = ui
        .add_sized(
            [CONTROLLER_DELETE_WIDTH, CONTROLLER_ROW_HEIGHT],
            Button::new("×").fill(destructive_button_fill(ui)),
        )
        .on_hover_text("Remove controller");
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            response.enabled(),
            format!("Remove controller {name}"),
        )
    });
    response
}

pub(super) fn clear_name_button(ui: &mut egui::Ui, rect: egui::Rect) -> egui::Response {
    let response = ui
        .put(rect, Button::new("×").frame(false).min_size(Vec2::ZERO))
        .on_hover_text("Clear name");
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            response.enabled(),
            "Clear optional controller name",
        )
    });
    response
}

pub(super) fn show_information<R>(
    response: &egui::Response,
    label: &str,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<egui::InnerResponse<R>> {
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, response.enabled(), label)
    });
    if response.has_focus() {
        // Keyboard users have no pointer anchor. Keep information next to its
        // control and let Tab move on without creating another focus target.
        egui::Tooltip::always_open(
            response.ctx.clone(),
            response.layer_id,
            response.id,
            response.rect,
        )
        .show(contents)
    } else if response.hovered() {
        egui::Tooltip::for_widget(response)
            .at_pointer()
            .show(contents)
    } else {
        None
    }
}

pub(super) fn draw_name_field(
    ui: &mut egui::Ui,
    draft: &mut String,
    size: [f32; 2],
    hint: Option<&str>,
) -> egui::Response {
    let previous = draft.clone();
    let mut edit = egui::TextEdit::singleline(draft).vertical_align(egui::Align::Center);
    if let Some(hint) = hint {
        edit = edit
            .hint_text(hint)
            .desired_width(size[0])
            .margin(egui::Margin {
                left: 4,
                right: 22,
                top: 2,
                bottom: 2,
            });
    }
    let response = ui.add_sized(size, edit);
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::text_edit(
            response.enabled(),
            &previous,
            draft.as_str(),
            hint.unwrap_or_default(),
        );
        info.label = Some(
            if hint.is_some() {
                "Optional controller name"
            } else {
                "Controller name"
            }
            .into(),
        );
        info
    });
    response
}

pub(super) fn requested_create_count(name: &str, count: u32) -> u32 {
    if name.trim().is_empty() {
        count.max(1)
    } else {
        1
    }
}

pub(super) fn step_create_count(count: u32, increment: bool) -> u32 {
    if increment {
        count.saturating_add(1)
    } else {
        count.saturating_sub(1).max(1)
    }
}

pub(super) fn spinbox_arrow_rects(rect: egui::Rect, arrow_width: f32) -> (egui::Rect, egui::Rect) {
    let arrow_left = rect.right() - arrow_width;
    (
        egui::Rect::from_min_max(
            Pos2::new(arrow_left, rect.top()),
            Pos2::new(rect.right(), rect.center().y),
        ),
        egui::Rect::from_min_max(Pos2::new(arrow_left, rect.center().y), rect.right_bottom()),
    )
}

fn paint_spinbox_arrow(ui: &egui::Ui, rect: egui::Rect, points_up: bool, hovered: bool) {
    let center = rect.center();
    let inset = 3.0;
    let half_width = 3.0;
    let points = if points_up {
        vec![
            Pos2::new(center.x, rect.top() + inset),
            Pos2::new(center.x - half_width, rect.bottom() - inset),
            Pos2::new(center.x + half_width, rect.bottom() - inset),
        ]
    } else {
        vec![
            Pos2::new(center.x - half_width, rect.top() + inset),
            Pos2::new(center.x + half_width, rect.top() + inset),
            Pos2::new(center.x, rect.bottom() - inset),
        ]
    };
    let color = if hovered {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    ui.painter()
        .add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
}

pub(super) fn create_count_spinbox(ui: &mut egui::Ui, value: &mut u32) -> egui::Response {
    const ARROW_WIDTH: f32 = 16.0;
    const SPINBOX_HEIGHT: f32 = 22.0;
    let id = ui.make_persistent_id("create_count_spinbox");
    let mut text = ui.data_mut(|data| {
        data.get_temp::<String>(id)
            .unwrap_or_else(|| value.to_string())
    });
    let previous_text = text.clone();
    let text_response = ui.add_sized(
        [CREATE_COUNT_SPINBOX_WIDTH, SPINBOX_HEIGHT],
        egui::TextEdit::singleline(&mut text)
            .desired_width(CREATE_COUNT_SPINBOX_WIDTH)
            .horizontal_align(egui::Align::RIGHT)
            .vertical_align(egui::Align::Center)
            .margin(egui::Margin {
                left: 4,
                right: 20,
                top: 2,
                bottom: 2,
            })
            .id(id),
    );
    text_response.widget_info(|| {
        let mut info =
            egui::WidgetInfo::text_edit(text_response.enabled(), &previous_text, &text, "");
        info.label = Some("Controller count".into());
        info
    });
    if text_response.changed() {
        if let Ok(parsed) = text.trim().parse::<u32>() {
            *value = parsed.max(1);
            if parsed == 0 {
                text = value.to_string();
            }
        }
    }
    if text_response.lost_focus() {
        text = value.to_string();
    }
    let (increment_rect, decrement_rect) = spinbox_arrow_rects(text_response.rect, ARROW_WIDTH);
    let increment_response = ui.interact(increment_rect, id.with("increment"), Sense::click());
    let decrement_response = ui.interact(decrement_rect, id.with("decrement"), Sense::click());
    for (response, label) in [
        (&increment_response, "Increase controller count"),
        (&decrement_response, "Decrease controller count"),
    ] {
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, response.enabled(), label)
        });
        if response.has_focus() {
            ui.painter().rect_stroke(
                response.rect.shrink(0.5),
                0.0,
                ui.visuals().selection.stroke,
                egui::StrokeKind::Inside,
            );
        }
    }
    paint_spinbox_arrow(ui, increment_rect, true, increment_response.hovered());
    paint_spinbox_arrow(ui, decrement_rect, false, decrement_response.hovered());
    if increment_response.clicked() {
        *value = step_create_count(*value, true);
        text = value.to_string();
    }
    if decrement_response.clicked() {
        *value = step_create_count(*value, false);
        text = value.to_string();
    }
    let response = text_response
        .union(increment_response)
        .union(decrement_response);
    ui.data_mut(|data| data.insert_temp(id, text));
    response
}
