mod audio_lab;
mod audio_panel;
mod audio_topology;
mod editor;
mod families;
mod native_editor;
mod sony_device_data;
mod switch_pro_spi;
mod wii_eeprom;
mod wii_host;
mod wii_import;
#[cfg(test)]
mod wii_tests;
use families::{Controller, Kind};
mod host_audio;
mod input_clusters;
use editor::{
    Command, ControllerView, DualSenseEditor, DualShock4Editor, SwitchProEditor, Xbox360Editor,
};
use eframe::egui::{self, Button, Color32, Pos2, Sense, Stroke, Vec2};
use input_clusters::{InputEvent, InputUiState, InputValue, card};

use gr_curated_controllers::steam_controller_2026::SteamController2026Options;
use gr_curated_controllers::wii_remote::{WiiRemoteOptions, WiiRemoteRevision};
use std::{
    cmp::Ordering,
    collections::VecDeque,
    env,
    fmt::Write as _,
    fs,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use virtualgamepad::ControllerSurfaceInfo;
use virtualgamepad::{
    BatteryLevel, BatteryState, ControllerStatus, DigitalControlUpdate, DualSenseAxis,
    DualSenseControl, DualSenseController, DualSenseHidOutput, DualSenseMuteLed,
    DualSenseOutputEvent, DualSenseTouchContact, DualSenseTrigger, DualShock4Axis,
    DualShock4Control, DualShock4Controller, DualShock4HidOutput, DualShock4MotionSample,
    DualShock4TouchContact, DualShock4TouchSlot, DualShock4Trigger, MotionSample, RealizationId,
    SwitchProAxis, SwitchProControl, SwitchProController, SwitchProMotionSample, TouchSlot,
    Xbox360Axis, Xbox360Control, Xbox360Controller, Xbox360OutputEvent, Xbox360Trigger,
    create_dualsense, create_dualshock4, create_switch_pro, create_xbox360,
};

// Controller IDs are demo-local labels. The Wii supporting constructor also
// receives this creation token; provider-generated association labels stay unique.
#[derive(Clone)]
struct ControllerOptions {
    target: RealizationId,
    id: u64,
    audio: audio_lab::CreationAudio,
    wii_revision: WiiRemoteRevision,
    wii_imports: wii_import::Imports,
    wii_compat: WiiRemoteOptions,
    steam_options: SteamController2026Options,
    switch_spi: switch_pro_spi::Settings,
    sony_data: sony_device_data::Selections,
}

const OUTPUT_LOG_LIMIT: usize = 200;
const SERVICE_GAP_HISTORY_LIMIT: usize = 4_096;
const SERVICE_GAP_PERCENTILE_REFRESH: Duration = Duration::from_millis(250);
const CONTROLLER_ID_WIDTH: usize = 3;
const CONTROLLER_NAME_MAX_CHARS: usize = 64;
const DUALSENSE_MOTION_INTERVAL: Duration = Duration::from_millis(4);
const GUI_REPAINT_INTERVAL: Duration = Duration::from_millis(16);
const IDLE_REPAINT_INTERVAL: Duration = Duration::from_millis(50);
const INPUT_HEADER_BUTTON_WIDTH: f32 = 112.0;
// Checkbox, native-width slider, and percentage field plus their stable spacing.
const BATTERY_CARD_CONTENT_WIDTH: f32 = 232.0;
const SIDEBAR_WIDTH: f32 = 200.0;
const DIAGNOSTIC_LOG_LINE_COUNT: f32 = 5.0;
const DIAGNOSTIC_LOG_TOP_MARGIN: i8 = 4;
const HEALTH_BOTTOM_PADDING: f32 = 4.0;
const NAME_INPUT_HEIGHT: f32 = 22.0;
const CREATE_COUNT_SPINBOX_WIDTH: f32 = 58.0;
const CREATE_BUTTON_FILL: Color32 = Color32::from_rgb(92, 151, 183);
const CREATE_BUTTON_TEXT: Color32 = Color32::from_rgb(245, 250, 255);
const CONTROLLER_ROW_HEIGHT: f32 = NAME_INPUT_HEIGHT;
const CONTROLLER_NUMBER_WIDTH: f32 = 16.0;
const CONTROLLER_DELETE_WIDTH: f32 = CONTROLLER_ROW_HEIGHT;
const ADVANCED_OPTIONS_BODY_HEIGHT: f32 = CONTROLLER_ROW_HEIGHT * 6.0;
const CONTROLLER_LIST_MIN_HEIGHT: f32 = CONTROLLER_ROW_HEIGHT * 4.0;
const CONTROLLER_LIST_FRAME_VERTICAL_MARGIN: f32 = 8.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ControllerLabelMode {
    AssignedName,
    InternalIdentifier,
}

struct DiagnosticLogEntry {
    message: String,
    success: bool,
}

impl ControllerLabelMode {
    const fn label(self) -> &'static str {
        match self {
            Self::AssignedName => "Name",
            Self::InternalIdentifier => "Identifier",
        }
    }
}

const fn backend_status_is_healthy(status: ControllerStatus) -> bool {
    matches!(status, ControllerStatus::Open)
}

fn dualsense_motion_target(target: RealizationId) -> bool {
    matches!(
        target,
        RealizationId::LINUX_UHID_USB
            | RealizationId::LINUX_DUMMY_HCD_USB_HID
            | RealizationId::LINUX_USBIP_USB_AUDIO
    )
}

#[cfg(test)]
fn dualsense_motion_target_label(target: RealizationId) -> &'static str {
    if target == RealizationId::LINUX_UHID_USB {
        "UHID motion report"
    } else if target == RealizationId::LINUX_USBIP_USB_AUDIO {
        "USB/IP HID motion report"
    } else {
        "DummyHcd USB motion report"
    }
}

fn motion_refresh_target(target: RealizationId) -> bool {
    matches!(
        target,
        RealizationId::LINUX_UHID_USB
            | RealizationId::LINUX_DUMMY_HCD_USB_HID
            | RealizationId::LINUX_USBIP_USB_AUDIO
    )
}

fn repaint_interval(controller_count: usize) -> Duration {
    if controller_count == 0 {
        IDLE_REPAINT_INTERVAL
    } else {
        GUI_REPAINT_INTERVAL
    }
}

fn diagnostic_log_height(line_height: f32) -> f32 {
    (line_height * DIAGNOSTIC_LOG_LINE_COUNT) + f32::from(DIAGNOSTIC_LOG_TOP_MARGIN)
}

fn diagnostic_log_scroll_height(log_height: f32) -> f32 {
    (log_height - f32::from(DIAGNOSTIC_LOG_TOP_MARGIN)).max(0.0)
}

fn diagnostic_log_top_padding(
    viewport_height: f32,
    line_height: f32,
    entry_count: usize,
    line_spacing: f32,
) -> f32 {
    let entry_count = f32::from(
        u8::try_from(entry_count.clamp(1, OUTPUT_LOG_LIMIT))
            .expect("diagnostic log limit fits in u8"),
    );
    let content_height = (line_height * entry_count) + (line_spacing * (entry_count - 1.0));
    (viewport_height - content_height).max(0.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SidebarLayoutBudget {
    controller_list: f32,
    diagnostic_log: f32,
    footer: f32,
}

fn sidebar_layout_budget(
    available_height: f32,
    footer_controls_height: f32,
    diagnostic_log_height: f32,
    section_spacing: f32,
) -> SidebarLayoutBudget {
    let available_height = available_height.max(0.0);
    let footer_height = diagnostic_log_height + footer_controls_height;
    let controller_list_height = (available_height
        - footer_height
        - CONTROLLER_LIST_FRAME_VERTICAL_MARGIN
        - (section_spacing * 2.0))
        .max(CONTROLLER_LIST_MIN_HEIGHT);
    SidebarLayoutBudget {
        controller_list: controller_list_height,
        diagnostic_log: diagnostic_log_height,
        footer: footer_height,
    }
}

const fn advanced_options_available(_target: RealizationId) -> bool {
    true
}

fn advanced_options_max_height(available_height: f32, body_line_height: f32, spacing: f32) -> f32 {
    let footer_controls_height = (CONTROLLER_ROW_HEIGHT * 2.0) + 1.0 + HEALTH_BOTTOM_PADDING;
    let diagnostic_height = diagnostic_log_height(body_line_height);
    let reserved_after_options = 1.0
        + CONTROLLER_ROW_HEIGHT
        + CONTROLLER_LIST_MIN_HEIGHT
        + CONTROLLER_LIST_FRAME_VERTICAL_MARGIN
        + footer_controls_height
        + diagnostic_height
        + (spacing * 7.0);
    (available_height - reserved_after_options).max(ADVANCED_OPTIONS_BODY_HEIGHT)
}

#[derive(Debug)]
struct AdvancedOptionsLayout {
    panel_rect: egui::Rect,
    #[cfg(test)]
    viewport_rect: egui::Rect,
    #[cfg(test)]
    content_height: f32,
}

fn wii_revision_label(revision: WiiRemoteRevision) -> &'static str {
    match revision {
        WiiRemoteRevision::Original => "Original",
        WiiRemoteRevision::EarlyIntegratedPlus => "Early integrated Plus",
        WiiRemoteRevision::Tr => "Wii Remote Plus",
        _ => "Unknown revision",
    }
}
fn draw_wii_revision_selector(ui: &mut egui::Ui, kind: Kind, revision: &mut WiiRemoteRevision) {
    if kind != Kind::WiiRemote {
        return;
    }
    ui.strong("Wii revision");
    egui::ComboBox::from_id_salt("wii-creation-revision")
        .selected_text(wii_revision_label(*revision))
        .show_ui(ui, |ui| {
            for choice in [
                WiiRemoteRevision::Original,
                WiiRemoteRevision::EarlyIntegratedPlus,
                WiiRemoteRevision::Tr,
            ] {
                ui.selectable_value(revision, choice, wii_revision_label(choice));
            }
        });
    if !revision.has_identity_evidence() {
        ui.label("Early integrated Plus: no identity evidence");
    }
}
fn draw_wii_revision_state(ui: &mut egui::Ui, view: &ControllerView) {
    if let ControllerView::WiiRemote(editor) = view {
        ui.label("Revision");
        ui.label(wii_revision_label(editor.revision()));
        ui.end_row();
    }
}
fn validate_wii_recreation(
    kind: Kind,
    revision: WiiRemoteRevision,
) -> Result<(), virtualgamepad::ControllerError> {
    if kind == Kind::WiiRemote && !revision.has_identity_evidence() {
        Err(virtualgamepad::ControllerError::Open {
            reason: "Wii revision/target lacks source-backed identity".into(),
        })
    } else {
        Ok(())
    }
}

fn draw_advanced_options(
    ui: &mut egui::Ui,
    next_controller_id: u64,
    target: RealizationId,
    kind: Kind,
    audio_creation: &mut audio_lab::CreationAudio,
    (steam_options, sony_data, switch_spi): (
        &mut SteamController2026Options,
        &mut sony_device_data::Selections,
        &mut switch_pro_spi::Settings,
    ),
    (wii_revision, wii_imports, wii_compat): (
        &mut WiiRemoteRevision,
        &mut wii_import::Imports,
        &mut WiiRemoteOptions,
    ),
) -> AdvancedOptionsLayout {
    let max_height = advanced_options_max_height(
        ui.available_height(),
        ui.text_style_height(&egui::TextStyle::Body),
        ui.spacing().item_spacing.y,
    );
    let output = egui::Frame::NONE
        .fill(sidebar_list_fill(ui))
        .show(ui, |ui| {
            ui.set_width(SIDEBAR_WIDTH);
            egui::ScrollArea::vertical()
                .id_salt("advanced_options")
                .min_scrolled_height(ADVANCED_OPTIONS_BODY_HEIGHT)
                .max_height(max_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.set_width(SIDEBAR_WIDTH - 8.0);
                    ui.strong("Controller ID preview");
                    let mut preview = controller_id(next_controller_id, target, kind);
                    let preview_width = ui.available_width();
                    ui.add_sized(
                        [preview_width, NAME_INPUT_HEIGHT],
                        egui::TextEdit::singleline(&mut preview)
                            .interactive(false)
                            .desired_width(preview_width)
                            .vertical_align(egui::Align::Center)
                            .margin(egui::Margin {
                                left: 4,
                                right: 4,
                                top: 2,
                                bottom: 2,
                            }),
                    );
                    if kind == Kind::SwitchPro {
                        switch_spi.draw(ui);
                    }
                    draw_wii_revision_selector(ui, kind, wii_revision);
                    if kind == Kind::WiiRemote {
                        wii_imports.draw(ui, target);
                        wii_import::draw_compat(ui, target, *wii_revision, wii_compat);
                    }
                    if kind == Kind::Steam {
                        families::draw_steam_toggles(ui, target, steam_options);
                    }
                    sony_data.draw(ui, kind);
                    ui.strong("Audio configuration");
                    audio_lab::draw_creation(ui, audio_creation, target, kind.supports_audio());
                })
        });
    AdvancedOptionsLayout {
        panel_rect: output.response.rect,
        #[cfg(test)]
        viewport_rect: output.inner.inner_rect,
        #[cfg(test)]
        content_height: output.inner.content_size.y,
    }
}

fn service_repaint_interval(controller_count: usize, next_service: Option<Duration>) -> Duration {
    let fallback = repaint_interval(controller_count);
    next_service.map_or(fallback, |deadline| deadline.min(fallback))
}

const fn motion_worker_interval() -> Duration {
    DUALSENSE_MOTION_INTERVAL
}

fn controller_tab_indices(controller_count: usize) -> std::ops::Range<usize> {
    0..controller_count
}

fn selection_after_removal(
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

fn selection_after_controller_click(
    selected_index: Option<usize>,
    clicked_index: usize,
    clicked: bool,
) -> Option<usize> {
    clicked.then_some(clicked_index).or(selected_index)
}

fn controller_removal_after_delete_click(index: usize, clicked: bool) -> Option<usize> {
    clicked.then_some(index)
}

fn successful_controller_close_message(name: &str) -> String {
    format!("Closed {name}.")
}

const fn stop_all_after_click(clicked: bool) -> bool {
    clicked
}

fn sidebar_list_fill(ui: &egui::Ui) -> Color32 {
    ui.visuals().extreme_bg_color
}

fn destructive_button_fill(ui: &egui::Ui) -> Color32 {
    ui.visuals().error_fg_color.gamma_multiply(0.55)
}

const SUCCESS_LOG_COLOR: Color32 = Color32::from_rgb(105, 170, 105);

fn sidebar_choice_chip(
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

fn next_available_name(kind: Kind, existing_names: impl Iterator<Item = String>) -> String {
    let existing_names: std::collections::HashSet<String> = existing_names.collect();
    (0..=existing_names.len())
        .map(|number| format!("{} {number}", kind.label()))
        .find(|name| !existing_names.contains(name))
        .expect("unbounded controller name search must find an available name")
}

fn sanitized_controller_name(draft: &str) -> Result<String, &'static str> {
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

fn apply_controller_name(controller: &mut NamedController) {
    match sanitized_controller_name(&controller.name_draft) {
        Ok(name) => {
            controller.name_draft.clone_from(&name);
            controller.name = name;
            controller.name_error = None;
        }
        Err(error) => controller.name_error = Some(error.into()),
    }
}

fn truncate_identifier(identifier: &str, max_chars: usize) -> String {
    let mut chars = identifier.chars();
    let visible: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{visible}…")
    } else {
        visible
    }
}

fn controller_identifier(controller: &NamedController) -> String {
    truncate_identifier(
        &controller_id(
            controller.options.id,
            controller.options.target,
            controller.kind,
        ),
        28,
    )
}

fn controller_id(number: u64, target: RealizationId, kind: Kind) -> String {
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

struct TargetHelp {
    title: &'static str,
    body: &'static str,
}

fn target_help(target: RealizationId) -> Option<TargetHelp> {
    match target {
        RealizationId::LINUX_USBIP_USB_AUDIO => Some(TargetHelp {
            title: "Remote USB device (USB/IP; work in progress)",
            body: "Exports a virtual USB controller over USB/IP so a second computer can attach it as a USB device. Unlike UHID, which registers a local HID device on this machine, USB/IP transports the USB device to a remote host. This profile includes UAC2 audio and needs the prepared broker/worker, USB/IP resources, enabled emulated audio, and the audio-usbip feature. Native clients also need audio-pipewire. Installed security/recovery acceptance (#115) remains open.",
        }),
        RealizationId::LINUX_DUMMY_HCD_USB_HID => Some(TargetHelp {
            title: "Experimental USB gadget (dummy_hcd)",
            body: "Unavailable USB gadget test path: Linux f_hid exposes GET_REPORT IDs without report type/request length or an explicit negative reply. This transport cannot represent complete controller request semantics. Creation is rejected before host resources are opened; no alternative realization is selected automatically.",
        }),
        _ => None,
    }
}

fn controller_remove_button(ui: &mut egui::Ui, name: &str) -> egui::Response {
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

fn clear_name_button(ui: &mut egui::Ui, rect: egui::Rect) -> egui::Response {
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

fn show_information<R>(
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

fn draw_name_field(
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

fn draw_gap_period(ui: &mut egui::Ui, seconds: &mut u32) -> egui::Response {
    let response = ui
        .add_sized(
            [38.0, NAME_INPUT_HEIGHT],
            egui::DragValue::new(seconds).speed(1.0).suffix("s"),
        )
        .on_hover_text(format!(
            "0 includes all retained samples (up to {SERVICE_GAP_HISTORY_LIMIT})"
        ));
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::new(egui::WidgetType::DragValue);
        info.enabled = response.enabled();
        info.value = Some(f64::from(*seconds));
        info.label = Some("Gap measurement period (seconds)".into());
        info
    });
    response
}

fn show_readonly_details(ui: &egui::Ui, response: &egui::Response, label: &str, message: &str) {
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Label, response.enabled(), label)
    });
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect,
            0.0,
            response.ctx.style().visuals.selection.stroke,
            egui::StrokeKind::Inside,
        );
        egui::Tooltip::always_open(
            response.ctx.clone(),
            response.layer_id,
            response.id,
            response.rect,
        )
        .show(|ui| {
            ui.label(message);
        });
    } else if response.hovered() {
        egui::Tooltip::for_widget(response).at_pointer().show(|ui| {
            ui.label(message);
        });
    }
}

fn draw_diagnostic_entry(ui: &mut egui::Ui, message: &str, color: Color32) -> egui::Response {
    let response = ui.add(
        egui::Label::new(egui::RichText::new(message).color(color))
            .sense(Sense::focusable_noninteractive()),
    );
    show_readonly_details(ui, &response, "Diagnostic details", message);
    response
}

fn draw_kind_selector(ui: &mut egui::Ui, kind: &mut Kind) -> egui::Response {
    let response = egui::ComboBox::from_id_salt("controller_type")
        .selected_text(kind.label())
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for option in Kind::registered() {
                ui.selectable_value(kind, option, option.label());
            }
        })
        .response;
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::ComboBox,
            response.enabled(),
            format!("Controller family: {}", kind.label()),
        )
    });
    response
}

// Registry membership excludes fixture-only transports. USB/IP also needs its
// compiled factory; host permissions are checked when the user creates a device.
fn creation_targets(kind: Kind) -> Vec<RealizationId> {
    (kind.entry().realizations)()
        .iter()
        .map(|realization| realization.surface.target())
        .filter(|target| {
            *target != RealizationId::LINUX_USBIP_USB_AUDIO || cfg!(feature = "audio-usbip")
        })
        .collect()
}

/// Include the application-visible fidelity level and device access requirement.
fn target_display(kind: Kind, target: RealizationId) -> String {
    kind.entry().realization_for(target).map_or_else(
        || target.as_str().to_owned(),
        gr_curated_controllers::registry::FamilyRealization::display_label,
    )
}

fn valid_creation_target(kind: Kind, current: RealizationId) -> RealizationId {
    let targets = creation_targets(kind);
    if targets.contains(&current) {
        return current;
    }
    let preferred = if kind == Kind::WiiRemote {
        RealizationId::LINUX_UHID_BLUETOOTH
    } else {
        audio_lab::default_creation_target()
    };
    if targets.contains(&preferred) {
        preferred
    } else {
        *targets
            .first()
            .expect("compiled demo family has a realization")
    }
}

// Wii, Switch Pro and Steam resources belong to their saved sessions.
fn recreation_options(
    kind: Kind,
    saved: &ControllerOptions,
    choices: ControllerOptions,
) -> ControllerOptions {
    if matches!(
        kind,
        Kind::WiiRemote | Kind::Steam | Kind::DualSense | Kind::DualShock4 | Kind::SwitchPro
    ) {
        ControllerOptions {
            id: choices.id,
            ..saved.clone()
        }
    } else {
        ControllerOptions {
            target: valid_creation_target(kind, choices.target),
            ..choices
        }
    }
}

fn draw_target_selector(
    ui: &mut egui::Ui,
    target: &mut RealizationId,
    kind: Kind,
    row_width: f32,
) -> (egui::Rect, Option<egui::Rect>) {
    *target = valid_creation_target(kind, *target);
    let mut help_rect = None;
    let row = ui
        .horizontal(|ui| {
            let help = target_help(*target);
            let help_width = help
                .as_ref()
                .map_or(0.0, |_| 18.0 + ui.spacing().item_spacing.x);
            let combo_width = (row_width - help_width).max(0.0);
            let combo_height = ui.spacing().interact_size.y;
            ui.allocate_ui_with_layout(
                egui::vec2(combo_width, combo_height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    let response = egui::ComboBox::from_id_salt("controller_target")
                        .selected_text(target_display(kind, *target))
                        .truncate()
                        .width(combo_width)
                        .show_ui(ui, |ui| {
                            for option in creation_targets(kind) {
                                ui.selectable_value(target, option, target_display(kind, option));
                            }
                        })
                        .response;
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::ComboBox,
                            response.enabled(),
                            format!("Controller target: {}", target_display(kind, *target)),
                        )
                    });
                },
            );
            if let Some(help) = help {
                let response = ui.add_sized([18.0, 18.0], Button::new("!"));
                help_rect = Some(response.rect);
                show_information(&response, "Controller realization details", |ui| {
                    ui.strong(help.title);
                    ui.label(help.body);
                });
            }
        })
        .response
        .rect;
    (row, help_rect)
}

fn state_dump_directory() -> PathBuf {
    env::var_os("XDG_STATE_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .unwrap_or_else(env::temp_dir)
        .join("virtualgamepad")
}

fn state_dump_path(now: SystemTime) -> Result<PathBuf, String> {
    let timestamp = now
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("system clock is before the Unix epoch: {error}"))?
        .as_millis();
    Ok(state_dump_directory().join(format!("demo-state-{timestamp}-{}.log", std::process::id())))
}

fn requested_create_count(name: &str, count: u32) -> u32 {
    if name.trim().is_empty() {
        count.max(1)
    } else {
        1
    }
}

fn step_create_count(count: u32, increment: bool) -> u32 {
    if increment {
        count.saturating_add(1)
    } else {
        count.saturating_sub(1).max(1)
    }
}

fn spinbox_arrow_rects(rect: egui::Rect, arrow_width: f32) -> (egui::Rect, egui::Rect) {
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

fn create_count_spinbox(ui: &mut egui::Ui, value: &mut u32) -> egui::Response {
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

#[derive(Debug, Clone, PartialEq, Eq)]
enum ControllerLifecycleStatus {
    Created { name: String },
    CreationFailed { error: String },
    ClosedAfterFailure { name: String, error: String },
}

fn creation_error_message(
    error: &virtualgamepad::ControllerError,
    uhid_registered: Option<bool>,
) -> String {
    use virtualgamepad::ControllerError;
    let message = error.to_string();
    let (ControllerError::AccessDenied { target, path }
    | ControllerError::MissingDeviceNode { target, path }) = error
    else {
        return message;
    };
    if ![
        RealizationId::LINUX_UHID_USB,
        RealizationId::LINUX_UHID_BLUETOOTH,
    ]
    .contains(target)
        || path != "/dev/uhid"
    {
        return message;
    }
    let guidance = if uhid_registered == Some(false) {
        "UHID kernel registration is missing. Have an administrator load the uhid module, then retry. If this recurs after reboot, configure UHID boot loading in host setup."
    } else {
        "Check UHID device access for this login. Temporary helper access lasts only for this boot; persistent access requires administrator-configured host policy."
    };
    format!("{message}. {guidance}")
}

fn close_log(name: &str, error: Option<&str>) -> DiagnosticLogEntry {
    match error {
        Some(error) => DiagnosticLogEntry {
            message: format!("Closed {name} with retained terminal/cleanup errors: {error}"),
            success: false,
        },
        None => DiagnosticLogEntry {
            message: successful_controller_close_message(name),
            success: true,
        },
    }
}

fn status_after_runtime_failure(name: &str, error: String) -> ControllerLifecycleStatus {
    ControllerLifecycleStatus::ClosedAfterFailure {
        name: name.into(),
        error,
    }
}

#[derive(Default)]
struct EditProgress {
    submitted: u64,
    applied: u64,
}
impl EditProgress {
    fn ready(&self) -> bool {
        self.applied == self.submitted
    }
    fn observe(&mut self, applied: u64) -> bool {
        if applied != self.submitted {
            return false;
        }
        self.applied = applied;
        true
    }
    fn submit<C>(
        &mut self,
        sender: &mpsc::SyncSender<(u64, Vec<Command<C>>)>,
        edits: Vec<Command<C>>,
    ) -> Result<(), String> {
        if edits.is_empty() {
            return Ok(());
        }
        if !self.ready() {
            return Err("previous input batch is still pending".into());
        }
        let next = self
            .submitted
            .checked_add(1)
            .ok_or("edit sequence exhausted")?;
        sender.try_send((next, edits)).map_err(|_| {
            "edit queue unavailable; controller closed to avoid lost releases".to_owned()
        })?;
        self.submitted = next;
        Ok(())
    }
}

struct NamedController {
    kind: Kind,
    options: ControllerOptions,
    name: String,
    name_draft: String,
    name_error: Option<String>,
    view: ControllerView,
    edits: EditProgress,
    indicators: ReverseIndicators,
    output_log: Vec<String>,
    service_worker: Option<ServiceWorker<Controller>>,
    closed_controller: Option<Controller>,
    wii_binding: Option<wii_host::BindingCheck>,
    // Keep the status block allocated when the worker is briefly holding its display lock.
    service_metrics: ServiceMetrics,
    audio_view: Option<audio_lab::View>,
    input_ui: InputUiState,
}

fn update_cached_snapshot<T: Clone>(cached: &mut Option<T>, observed: Option<&Option<T>>) {
    if let Some(observed) = observed {
        cached.clone_from(observed);
    }
}

#[derive(Clone)]
struct ServiceMetrics {
    cycles: u64,
    max_gap: Duration,
    omitted_logs: u64,
    last_service: Option<Instant>,
    gap_history: Arc<Mutex<VecDeque<(Instant, Duration)>>>,
}

impl Default for ServiceMetrics {
    fn default() -> Self {
        Self {
            cycles: 0,
            max_gap: Duration::ZERO,
            omitted_logs: 0,
            last_service: None,
            gap_history: Arc::new(Mutex::new(VecDeque::new())),
        }
    }
}
impl ServiceMetrics {
    fn record(&mut self, now: Instant) {
        if let Some(previous) = self.last_service {
            let gap = now.saturating_duration_since(previous);
            self.max_gap = self.max_gap.max(gap);
            if let Ok(mut history) = self.gap_history.lock() {
                history.push_back((now, gap));
                if history.len() > SERVICE_GAP_HISTORY_LIMIT {
                    history.pop_front();
                }
            }
        }
        self.last_service = Some(now);
        self.cycles = self.cycles.saturating_add(1);
    }
    fn omit(&mut self, count: usize) {
        self.omitted_logs = self
            .omitted_logs
            .saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
    }
}

fn service_gap_percentiles(metrics: &ServiceMetrics, period_seconds: u32) -> Option<[Duration; 3]> {
    let cutoff = Instant::now().checked_sub(Duration::from_secs(u64::from(period_seconds)));
    let mut gaps: Vec<Duration> = metrics
        .gap_history
        .lock()
        .ok()?
        .iter()
        .filter(|(at, _)| period_seconds == 0 || cutoff.is_none_or(|cutoff| *at >= cutoff))
        .map(|(_, gap)| *gap)
        .collect();
    if gaps.is_empty() {
        return None;
    }
    gaps.sort_unstable();
    let percentile = |numerator: usize, denominator: usize| {
        let index = (gaps.len() * numerator)
            .div_ceil(denominator)
            .saturating_sub(1);
        gaps[index]
    };
    Some([
        percentile(90, 100),
        percentile(99, 100),
        percentile(999, 1_000),
    ])
}

#[derive(Default)]
struct ServiceGapPercentileCache {
    controller_id: Option<u64>,
    period_seconds: u32,
    updated_at: Option<Instant>,
    values: Option<[Duration; 3]>,
}

impl ServiceGapPercentileCache {
    fn get(
        &mut self,
        controller_id: u64,
        metrics: &ServiceMetrics,
        period_seconds: u32,
        now: Instant,
    ) -> Option<[Duration; 3]> {
        let cache_is_fresh = self.controller_id == Some(controller_id)
            && self.period_seconds == period_seconds
            && self.updated_at.is_some_and(|updated_at| {
                now.duration_since(updated_at) < SERVICE_GAP_PERCENTILE_REFRESH
            });
        if !cache_is_fresh {
            self.controller_id = Some(controller_id);
            self.period_seconds = period_seconds;
            self.updated_at = Some(now);
            self.values = service_gap_percentiles(metrics, period_seconds);
        }
        self.values
    }
}

#[derive(Default)]
struct WorkerDisplay {
    snapshot: Option<ControllerView>,
    applied: u64,
    logs: Vec<String>,
    metrics: ServiceMetrics,
    indicators: ReverseIndicators,
    backend_healthy: Option<bool>,
    audio: Option<audio_lab::View>,
}

struct ServiceWorker<C> {
    edits: mpsc::SyncSender<(u64, Vec<Command<C>>)>,
    audio_actions: mpsc::SyncSender<audio_lab::Action>,
    stop: mpsc::Sender<()>,
    failure: mpsc::Receiver<String>,
    display: Arc<Mutex<WorkerDisplay>>,
    handle: JoinHandle<C>,
}

fn worker_failure(receiver: &mpsc::Receiver<String>) -> Option<String> {
    match receiver.try_recv() {
        Ok(error) => Some(error),
        Err(mpsc::TryRecvError::Empty) => None,
        Err(mpsc::TryRecvError::Disconnected) => {
            Some("controller worker exited unexpectedly".into())
        }
    }
}

impl<C> ServiceWorker<C> {
    fn stop(self) -> Option<C> {
        let _ = self.stop.send(());
        self.handle.join().ok()
    }
}

fn retain_terminal<C>(worker: &mut Option<ServiceWorker<C>>, terminal: &mut Option<C>) {
    if let Some(worker) = worker.take() {
        *terminal = worker.stop();
    }
}

trait ServicedController: Send + Sized {
    fn audio(&mut self) -> Option<&mut virtualgamepad::ControllerAudio> {
        None
    }
    fn audio_cycle(
        &mut self,
        activity: &mut audio_lab::Activity,
        router: &mut audio_lab::AudioRouter,
        action: Option<audio_lab::Action>,
    ) -> Result<(), String> {
        if let Some(audio) = self.audio() {
            audio_lab::cycle(audio, activity, router, action)
                .map_err(|error| audio_lab::error_message(&error))?;
        }
        Ok(())
    }
    fn backend_healthy(&mut self) -> bool {
        true
    }

    fn snapshot(&mut self) -> Option<ControllerView> {
        None
    }
    fn commit_edits(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn apply(&mut self, edits: Vec<Command<Self>>) -> Result<(), String> {
        if edits.len() > editor::EDIT_LIMIT {
            return Err("native edit batch exceeded its bound".into());
        }
        for edit in edits {
            edit(self)?;
        }
        self.commit_edits()
    }
    fn neutralize(&mut self) -> Result<(), String>;
    fn refresh(&mut self) -> Result<(), String>;
    fn service(
        &mut self,
        log: &mut Vec<String>,
        indicators: &mut ReverseIndicators,
    ) -> Result<(), String>;
    fn deadline(&self) -> Option<Duration>;
    fn close(&mut self);
}
fn release_inputs<C: ServicedController + 'static>() -> Command<C> {
    Box::new(ServicedController::neutralize)
}

fn service_cycle<C: ServicedController>(
    controller: &mut C,
    now: Duration,
    next_motion: &mut Duration,
    logs: &mut Vec<String>,
    indicators: &mut ReverseIndicators,
) -> Result<Duration, String> {
    if now >= *next_motion {
        controller.refresh()?;
        *next_motion = now.saturating_add(motion_worker_interval());
    }
    controller.service(logs, indicators)?;
    Ok(controller
        .deadline()
        .unwrap_or(motion_worker_interval())
        .min(next_motion.saturating_sub(now)))
}

fn publish_display(display: &mut WorkerDisplay, logs: Vec<String>, indicators: &ReverseIndicators) {
    display.logs.extend(logs);
    let excess = display.logs.len().saturating_sub(OUTPUT_LOG_LIMIT);
    display.logs.drain(..excess);
    display.indicators = indicators.clone();
}

fn label_output_logs(label: &str, logs: &mut [String]) {
    for log in logs {
        *log = format!("{label}: {log}");
    }
}

#[cfg(test)]
fn spawn_service_worker<C: ServicedController + 'static>(controller: C) -> ServiceWorker<C> {
    spawn_service_worker_with_label(
        controller,
        "Controller".into(),
        audio_topology::ControllerFamily::DualSense,
        audio_lab::HostBackend::default(),
    )
}

fn spawn_service_worker_with_label<C: ServicedController + 'static>(
    mut controller: C,
    log_label: String,
    audio_family: audio_topology::ControllerFamily,
    audio_backend: audio_lab::HostBackend,
) -> ServiceWorker<C> {
    let (stop_sender, stop_receiver) = mpsc::channel();
    let (edit_sender, edit_receiver) = mpsc::sync_channel::<(u64, Vec<Command<C>>)>(1);
    let (failure_sender, failure_receiver) = mpsc::sync_channel(1);
    let (audio_sender, audio_receiver) = mpsc::sync_channel(1);
    let display = Arc::new(Mutex::new(WorkerDisplay::default()));
    let worker_display = Arc::clone(&display);

    let handle = thread::spawn(move || {
        let start = Instant::now();
        let mut next_motion = Duration::ZERO;
        let mut delay = Duration::ZERO;
        let mut indicators = ReverseIndicators::default();
        let mut metrics = ServiceMetrics::default();
        let mut applied = 0;
        let mut audio_activity = audio_lab::Activity::default();
        let mut audio_router = audio_lab::AudioRouter::default();
        loop {
            match stop_receiver.recv_timeout(delay) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let mut logs = Vec::new();
            let result = (|| {
                // At most one bounded edit batch per service cycle. Stop has a
                // separate channel and is checked before queued input.
                if let Ok((sequence, edits)) = edit_receiver.try_recv() {
                    controller.apply(edits)?;
                    applied = sequence;
                }
                let delay = service_cycle(
                    &mut controller,
                    start.elapsed(),
                    &mut next_motion,
                    &mut logs,
                    &mut indicators,
                )?;
                let action = audio_receiver.try_recv().ok();
                if controller.audio().is_some() {
                    audio_activity.initialize_for_family(audio_family, audio_backend);
                }
                controller.audio_cycle(&mut audio_activity, &mut audio_router, action)?;
                Ok(delay.min(controller.deadline().unwrap_or(delay)))
            })();
            label_output_logs(&log_label, &mut logs);
            let backend_healthy = controller.backend_healthy();
            // Optional UI output never owns or delays protocol replies.
            metrics.record(Instant::now());
            if let Ok(mut display) = worker_display.try_lock() {
                metrics.omit(
                    display
                        .logs
                        .len()
                        .saturating_add(logs.len())
                        .saturating_sub(OUTPUT_LOG_LIMIT),
                );
                publish_display(&mut display, logs, &indicators);
                display.metrics = metrics.clone();
                display.snapshot = controller.snapshot();
                display.applied = applied;
                display.backend_healthy = Some(backend_healthy);
                display.audio = controller
                    .audio()
                    .map(|audio| audio_lab::snapshot(audio, &audio_activity));
            } else {
                metrics.omit(logs.len());
            }
            match result {
                Ok(next) => delay = next.min(next_motion.saturating_sub(start.elapsed())),
                Err(error) => {
                    let _ = failure_sender.try_send(error);
                    break;
                }
            }
        }
        // Stop or failure closes immediately, even when the UI never repaints.
        controller.close();
        if let Ok(mut display) = worker_display.try_lock() {
            display.audio = controller
                .audio()
                .map(|audio| audio_lab::snapshot(audio, &audio_activity));
        }
        controller
    });
    ServiceWorker {
        edits: edit_sender,
        audio_actions: audio_sender,
        stop: stop_sender,
        failure: failure_receiver,
        display,
        handle,
    }
}

#[derive(Clone, Default)]
struct ReverseIndicators {
    wii_player_leds: Option<[bool; 4]>,
    switch_home_light: Option<virtualgamepad::SwitchProHomeLight>,
    led: Option<[u8; 3]>,
    ds4_blink: Option<[u8; 2]>,
    mute_led: Option<DualSenseMuteLed>,
    player_leds: Option<u8>,
    player_led_instant: Option<bool>,
    led_brightness: Option<u8>,
    rumble_until: Option<Instant>,
    rumble_active: bool,
    rumble_seen: bool,
    hid_motors: [u8; 2],
    rumble_started: Option<Instant>,
}
impl ReverseIndicators {
    fn apply_wii_outputs(&mut self, outputs: gr_curated_controllers::wii_remote::WiiRemoteOutputs) {
        self.wii_player_leds = Some(outputs.leds);
        self.set_rumble(outputs.rumble);
    }
    fn rumble_pulse(&mut self) {
        self.rumble_until = Some(Instant::now() + Duration::from_millis(750));
    }
    fn set_rumble(&mut self, active: bool) {
        self.rumble_seen = true;
        if active && !self.rumble_active {
            self.rumble_started = Some(Instant::now());
        }
        self.rumble_active = active;
        if active {
            self.rumble_until = None;
        }
    }
    fn apply_force_feedback(&mut self, event: virtualgamepad::ForceFeedbackEvent) {
        if let virtualgamepad::ForceFeedbackEvent::Playback {
            effect,
            repetitions,
        } = event
        {
            // Activity pulse, not a simulation of replay timing or physical motors.
            if repetitions != 0 && (effect.strong != 0 || effect.weak != 0) {
                self.rumble_pulse();
            } else {
                self.set_rumble(false);
                self.rumble_until = None;
            }
        }
    }
    fn apply_hid_output(
        &mut self,
        right_motor: Option<u8>,
        left_motor: Option<u8>,
        lightbar_rgb: Option<[u8; 3]>,
        mute_button_led: Option<bool>,
    ) {
        if let Some(value) = right_motor {
            self.hid_motors[0] = value;
        }
        if let Some(value) = left_motor {
            self.hid_motors[1] = value;
        }
        if right_motor.is_some() || left_motor.is_some() {
            self.rumble_seen = true;
            self.set_rumble(self.hid_motors.iter().any(|value| *value != 0));
        }
        if let Some(lightbar_rgb) = lightbar_rgb {
            self.led = Some(lightbar_rgb);
        }
        if let Some(mute_button_led) = mute_button_led {
            self.mute_led = Some(if mute_button_led {
                DualSenseMuteLed::On
            } else {
                DualSenseMuteLed::Off
            });
        }
    }
    fn apply_ds4_blink(&mut self, blink: Option<[u8; 2]>) {
        if let Some(blink) = blink {
            self.ds4_blink = Some(blink);
        }
    }
    fn apply_dualsense_led_output(
        &mut self,
        mute: Option<DualSenseMuteLed>,
        player_leds: Option<u8>,
        player_led_instant: Option<bool>,
        led_brightness: u8,
    ) {
        if let Some(mode) = mute {
            self.mute_led = Some(mode);
        }
        if let Some(indicators) = player_leds {
            self.player_leds = Some(indicators);
        }
        if let Some(instant) = player_led_instant {
            self.player_led_instant = Some(instant);
        }
        self.led_brightness = Some(led_brightness);
    }
}

pub struct App {
    kind: Kind,
    target: RealizationId,
    audio_creation: audio_lab::CreationAudio,
    wii_revision: WiiRemoteRevision,
    wii_imports: wii_import::Imports,
    wii_compat: WiiRemoteOptions,
    steam_options: SteamController2026Options,
    switch_spi: switch_pro_spi::Settings,
    sony_data: sony_device_data::Selections,
    name_draft: String,
    create_count: u32,
    advanced_options_open: bool,
    next_controller_id: u64,
    polling_period_seconds: u32,
    service_gap_percentiles: ServiceGapPercentileCache,
    last_cleanup: Option<String>,
    controllers: Vec<NamedController>,
    selected_controller: Option<usize>,
    controller_label_mode: ControllerLabelMode,
    diagnostic_log: Vec<DiagnosticLogEntry>,
    lifecycle_status: Option<ControllerLifecycleStatus>,
    backend_healthy: bool,
    discovery: host_audio::Discovery,
}
impl Default for App {
    fn default() -> Self {
        Self {
            kind: Kind::default(),
            target: audio_lab::default_creation_target(),
            audio_creation: audio_lab::CreationAudio::default(),
            wii_revision: WiiRemoteRevision::Original,
            wii_imports: wii_import::Imports::default(),
            wii_compat: WiiRemoteOptions::default(),
            steam_options: SteamController2026Options::default(),
            switch_spi: switch_pro_spi::Settings::default(),
            sony_data: sony_device_data::Selections::default(),
            name_draft: String::new(),
            create_count: 1,
            advanced_options_open: false,
            next_controller_id: 0,
            polling_period_seconds: 0,
            service_gap_percentiles: ServiceGapPercentileCache::default(),
            last_cleanup: None,
            controllers: vec![],
            selected_controller: None,
            controller_label_mode: ControllerLabelMode::AssignedName,
            diagnostic_log: Vec::new(),
            lifecycle_status: None,
            backend_healthy: true,
            discovery: host_audio::Discovery::default(),
        }
    }
}
impl App {
    /// Neutral, test-owned UHID workload for the separately invoked GUI soak example.
    #[allow(dead_code)] // Used by the validation example, not normal application startup.
    #[allow(clippy::field_reassign_with_default)] // App owns Drop resources and cannot use struct update syntax.
    pub(crate) fn validation_soak() -> Result<Self, String> {
        let mut app = Self::default();
        app.configure_neutral_soak();
        for _ in 0..2 {
            app.create();
        }
        if app.controllers.len() != 2 {
            return Err(format!("soak creation: {:?}", app.lifecycle_status));
        }
        Ok(app)
    }
    #[allow(dead_code)] // Used by the validation example and its configuration regression.
    fn configure_neutral_soak(&mut self) {
        self.kind = Kind::validation_soak();
        self.target = RealizationId::LINUX_UHID_USB;
        // The normal demo enables audio for some feature/target combinations.
        // This workload must not attach to the user's running audio session.
        self.audio_creation.enabled = false;
    }
    #[allow(dead_code)]
    pub(crate) fn validation_soak_cycle(&mut self) -> Result<(), String> {
        self.remove_controller(0);
        self.create();
        if self.controllers.len() != 2
            || self.controllers.iter().any(|named| {
                named
                    .service_worker
                    .as_ref()
                    .is_none_or(|worker| worker_failure(&worker.failure).is_some())
            })
        {
            return Err("GUI soak worker failed".into());
        }
        Ok(())
    }

    fn next_default_name(&self) -> String {
        next_available_name(
            self.kind,
            self.controllers
                .iter()
                .filter(|controller| controller.kind == self.kind)
                .map(|controller| controller.name.clone()),
        )
    }

    fn state_dump(&self) -> String {
        let mut dump = format!(
            "virtualgamepad demo state dump\nBackend health: {}\nSelected controller: {:?}\nController count: {}\n\n",
            if self.backend_healthy {
                "healthy"
            } else {
                "attention"
            },
            self.selected_controller,
            self.controllers.len(),
        );
        for (index, controller) in self.controllers.iter().enumerate() {
            let _ = writeln!(
                dump,
                "Controller {}\n  Name: {}\n  ID: {}\n  Target: {}\n  Type: {}\n  Input batch: applied {} / submitted {}\n  View diagnostics: {}",
                index + 1,
                controller.name,
                controller_identifier(controller),
                target_display(controller.kind, controller.options.target),
                controller.kind.label(),
                controller.edits.applied,
                controller.edits.submitted,
                controller.view.lab_details(),
            );
            if let Some(worker) = &controller.service_worker {
                if let Ok(display) = worker.display.try_lock() {
                    let _ = writeln!(
                        dump,
                        "  Service cycles: {}\n  Maximum observed service gap (us): {}\n  Omitted worker logs: {}\n  Backend healthy: {}",
                        display.metrics.cycles,
                        display.metrics.max_gap.as_micros(),
                        display.metrics.omitted_logs,
                        display.backend_healthy.unwrap_or(false),
                    );
                    let _ = writeln!(
                        dump,
                        "  Creation audio enabled: {} · Playback: {:?} · Microphone: {:?}\n  Audio snapshot: {:?}",
                        controller.options.audio.enabled,
                        controller.options.audio.playback,
                        controller.options.audio.microphone,
                        display.audio
                    );
                } else {
                    dump.push_str("  Worker display: busy\n");
                }
            }
            if !controller.output_log.is_empty() {
                dump.push_str("  Typed reverse output:\n");
                for entry in &controller.output_log {
                    let _ = writeln!(dump, "    {entry}");
                }
            }
            dump.push('\n');
        }
        if let Some(cleanup) = &self.last_cleanup {
            let _ = writeln!(dump, "Last cleanup diagnostics:\n{cleanup}\n");
        }
        dump.push_str("GUI diagnostic log:\n");
        for entry in &self.diagnostic_log {
            let _ = writeln!(
                dump,
                "[{}] {}",
                if entry.success { "success" } else { "error" },
                entry.message
            );
        }
        dump
    }

    fn write_state_dump(&mut self) {
        let result = (|| {
            let path = state_dump_path(SystemTime::now())?;
            let directory = path
                .parent()
                .ok_or_else(|| "state dump path has no parent directory".to_owned())?;
            fs::create_dir_all(directory)
                .map_err(|error| format!("could not create state-log directory: {error}"))?;
            fs::write(&path, self.state_dump())
                .map_err(|error| format!("could not write state dump: {error}"))?;
            Ok::<PathBuf, String>(path)
        })();
        match result {
            Ok(path) => self.diagnostic_log.push(DiagnosticLogEntry {
                message: format!("State dump saved to {}.", path.display()),
                success: true,
            }),
            Err(error) => self.diagnostic_log.push(DiagnosticLogEntry {
                message: format!("State dump failed: {error}"),
                success: false,
            }),
        }
    }

    fn create(&mut self) {
        let count = requested_create_count(&self.name_draft, self.create_count);
        for _ in 0..count {
            self.create_one();
            if matches!(
                self.lifecycle_status,
                Some(ControllerLifecycleStatus::CreationFailed { .. })
            ) {
                break;
            }
        }
    }

    fn creation_options(&self) -> ControllerOptions {
        ControllerOptions {
            target: self.target,
            id: self.next_controller_id,
            audio: self.audio_creation,
            wii_revision: self.wii_revision,
            wii_imports: self.wii_imports.clone(),
            wii_compat: self.wii_compat.clone(),
            steam_options: self.steam_options.clone(),
            switch_spi: self.switch_spi.clone(),
            sony_data: self.sony_data.clone(),
        }
    }

    fn create_one(&mut self) {
        self.create_one_with_options(self.creation_options());
    }

    fn create_one_with_options(&mut self, options: ControllerOptions) {
        let wii_bluetooth = self.kind == Kind::WiiRemote && wii_import::available(options.target);
        if wii_bluetooth {
            if let Some(warning) = wii_host::allocation_warning() {
                self.diagnostic_log.push(DiagnosticLogEntry {
                    message: format!("Warning: {warning}"),
                    success: false,
                });
            }
        }
        let result = self.kind.create(&options);
        match result {
            Ok(mut controller) => {
                let name = if self.name_draft.trim().is_empty() {
                    self.next_default_name()
                } else {
                    self.name_draft.trim().to_owned()
                };
                let wii_binding = match &controller {
                    Controller::WiiRemote(wii) if wii_bluetooth => wii
                        .association()
                        .requested_physical_path
                        .clone()
                        .map(wii_host::BindingCheck::new),
                    _ => None,
                };
                let view = controller.snapshot();
                let service_worker = Some(spawn_service_worker_with_label(
                    controller,
                    format!(
                        "{} · {}",
                        name,
                        controller_id(options.id, options.target, self.kind)
                    ),
                    self.kind.audio_family(),
                    options.audio.host_backend,
                ));
                self.controllers.push(NamedController {
                    kind: self.kind,
                    options,
                    name: name.clone(),
                    name_draft: name.clone(),
                    name_error: None,
                    view,
                    edits: EditProgress::default(),
                    indicators: ReverseIndicators::default(),
                    output_log: Vec::new(),
                    service_worker,
                    closed_controller: None,
                    wii_binding,
                    service_metrics: ServiceMetrics::default(),
                    audio_view: None,
                    input_ui: InputUiState::default(),
                });
                self.selected_controller = Some(self.controllers.len() - 1);
                self.name_draft.clear();
                self.next_controller_id = self.next_controller_id.wrapping_add(1);
                self.diagnostic_log.push(DiagnosticLogEntry {
                    message: format!("Created {name}."),
                    success: true,
                });
                self.lifecycle_status = Some(ControllerLifecycleStatus::Created { name });
            }
            Err(error) => {
                let error = creation_error_message(
                    &error,
                    std::path::Path::new("/sys/class/misc/uhid/dev")
                        .try_exists()
                        .ok(),
                );
                self.diagnostic_log.push(DiagnosticLogEntry {
                    message: format!("Creation failed: {error}"),
                    success: false,
                });
                self.lifecycle_status = Some(ControllerLifecycleStatus::CreationFailed { error });
            }
        }
    }

    fn remove_controller(&mut self, index: usize) {
        if index >= self.controllers.len() {
            return;
        }
        let selected_index = self.selected_controller;
        let mut removed = self.controllers.remove(index);
        let name = removed.name.clone();
        if let Some(worker) = removed.service_worker.take() {
            if let Some(mut controller) = worker.stop() {
                controller.close(); // Repeat is deliberately idempotent at the UI boundary.
                let retained_error = controller.retained_error();
                let audio = controller
                    .audio()
                    .map(|audio| format!("\nAudio terminal diagnostics: {:?}", audio.diagnostics()))
                    .unwrap_or_default();
                self.last_cleanup = Some(format!("{}{audio}", controller.snapshot().lab_details()));
                self.diagnostic_log
                    .push(close_log(&name, retained_error.as_deref()));
            } else {
                self.last_cleanup = Some(
                    "Worker exited without a returned controller; host cleanup requires verification"
                        .into(),
                );
                self.diagnostic_log.push(DiagnosticLogEntry {
                    message: format!("Close of {name} could not be verified."),
                    success: false,
                });
            }
        }
        self.selected_controller =
            selection_after_removal(self.controllers.len(), index, selected_index);
    }

    fn close_failed_controller(&mut self, index: usize, error: String) {
        let name = self.controllers[index].name.clone();
        self.diagnostic_log.push(DiagnosticLogEntry {
            message: format!("{name} closed after provider failure: {error}"),
            success: false,
        });
        self.lifecycle_status = Some(status_after_runtime_failure(&name, error));
        if self.controllers[index].kind == Kind::WiiRemote
            && wii_import::available(self.controllers[index].options.target)
        {
            let named = &mut self.controllers[index];
            retain_terminal(&mut named.service_worker, &mut named.closed_controller);
        } else {
            self.remove_controller(index);
        }
    }

    fn save_eeprom(&mut self, id: u64, path: &std::path::Path) -> Result<(), String> {
        wii_eeprom::validate_destination(path)?;
        let named = self
            .controllers
            .iter_mut()
            .find(|n| n.options.id == id)
            .ok_or("Controller was removed; no snapshot remains")?;
        if named.kind != Kind::WiiRemote || !wii_import::available(named.options.target) {
            return Err("EEPROM requires a Wii UHID Bluetooth instance".into());
        }
        retain_terminal(&mut named.service_worker, &mut named.closed_controller);
        let controller = named
            .closed_controller
            .as_mut()
            .ok_or("Worker did not return a controller; cleanup requires verification")?;
        let image = wii_eeprom::terminal_snapshot(controller)?;
        let error = controller.retained_error();
        self.last_cleanup = Some(controller.snapshot().lab_details());
        self.diagnostic_log
            .push(close_log(&named.name, error.as_deref()));
        let bytes = wii_eeprom::encode(&image, named.options.wii_revision)?;
        wii_eeprom::write(path, &bytes)?;
        self.diagnostic_log.push(DiagnosticLogEntry {
            message: "EEPROM saved; controller is closed. Load EEPROM to create a fresh instance."
                .into(),
            success: true,
        });
        Ok(())
    }
}
impl Drop for App {
    fn drop(&mut self) {
        for named in &mut self.controllers {
            if let Some(worker) = named.service_worker.take() {
                worker.stop();
            }
        }
    }
}
impl eframe::App for App {
    #[allow(clippy::too_many_lines)] // Coordinates the independent demo panels.
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let mut remove = None;
        let mut stop_all = false;
        let mut dump_state = false;
        let mut failed_controller = None;
        let mut recreate_controller = None;
        let mut save_eeprom = None;
        let mut backend_healthy = true;
        for (index, named) in self.controllers.iter_mut().enumerate() {
            if let Some(worker) = &named.service_worker {
                if let Some(error) = worker_failure(&worker.failure) {
                    backend_healthy = false;
                    failed_controller = Some((index, error));
                    break;
                }
            }
            if let Some(worker) = &named.service_worker {
                let display = worker.display.try_lock();
                update_cached_snapshot(
                    &mut named.audio_view,
                    display.as_ref().ok().map(|display| &display.audio),
                );
                if let Ok(mut display) = display {
                    named.output_log.append(&mut display.logs);
                    let excess = named.output_log.len().saturating_sub(OUTPUT_LOG_LIMIT);
                    named.output_log.drain(..excess);
                    named.indicators = display.indicators.clone();
                    named.service_metrics = display.metrics.clone();
                    if let Some(healthy) = display.backend_healthy {
                        backend_healthy &= healthy;
                    }
                    if display.snapshot.is_some() && named.edits.observe(display.applied) {
                        let mut next = display.snapshot.take().expect("checked snapshot");
                        next.preserve_editor_feedback(&named.view);
                        named.view = next;
                    }
                }
            }
        }
        if let Some(view) = self
            .selected_controller
            .and_then(|index| self.controllers.get(index))
            .and_then(|named| named.audio_view.as_ref())
        {
            self.discovery.poll(view.routing.backend);
        }
        for named in &mut self.controllers {
            if let Some(view) = named
                .audio_view
                .as_mut()
                .filter(|view| self.discovery.matches(view.routing.backend))
            {
                if let Some(Ok(devices)) = &self.discovery.result {
                    view.playback_devices.clone_from(&devices.playback);
                    view.capture_devices.clone_from(&devices.capture);
                }
                view.discovery_status = match &self.discovery.result {
                    None => Some("Discovering audio devices…".into()),
                    Some(Err(error)) => Some(format!("Audio discovery: {error}")),
                    Some(Ok(_)) => None,
                };
            }
        }
        self.backend_healthy = backend_healthy;
        ctx.request_repaint_after(service_repaint_interval(self.controllers.len(), None));
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::both()
                .auto_shrink([false, false])
                .scroll_source(egui::scroll_area::ScrollSource {
                    scroll_bar: true,
                    drag: false,
                    mouse_wheel: true,
                })
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(SIDEBAR_WIDTH);
                            ui.set_min_width(SIDEBAR_WIDTH);
                            ui.set_max_width(SIDEBAR_WIDTH);
                            ui.heading("Add Controller");
                            ui.add_sized([SIDEBAR_WIDTH, 1.0], egui::Separator::default());
                            let previous_kind = self.kind;
                            let previous_target = self.target;
                            egui::Grid::new("controller_creation_grid")
                                .num_columns(2)
                                .spacing([6.0, 4.0])
                                .show(ui, |ui| {
                                    ui.label("Type");
                                    let type_selector = draw_kind_selector(ui, &mut self.kind);
                                    let target_row_width = type_selector.rect.width();
                                    ui.end_row();
                                    ui.label("Target");
                                    let _ = draw_target_selector(
                                        ui,
                                        &mut self.target,
                                        self.kind,
                                        target_row_width,
                                    );
                                    ui.end_row();
                                });
                            if self.kind != previous_kind || self.target != previous_target {
                                self.audio_creation.enabled = audio_lab::default_audio_enabled(
                                    self.target,
                                    self.kind.supports_audio(),
                                );
                            }
                            let default_name = self.next_default_name();
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let name_is_default = self.name_draft.trim().is_empty();
                                let clear_width = 18.0;
                                let count_control_width = CREATE_COUNT_SPINBOX_WIDTH;
                                let edit_width = if name_is_default {
                                    (ui.available_width()
                                        - count_control_width
                                        - ui.spacing().item_spacing.x)
                                        .max(40.0)
                                } else {
                                    ui.available_width()
                                };
                                let name_response = draw_name_field(
                                    ui,
                                    &mut self.name_draft,
                                    [edit_width, NAME_INPUT_HEIGHT],
                                    Some(&default_name),
                                )
                            .on_hover_text(
                                "Optional name. Leave empty for the automatic controller name.",
                            );
                                if !name_is_default {
                                    let clear_rect = egui::Rect::from_min_max(
                                        Pos2::new(
                                            name_response.rect.right() - clear_width,
                                            name_response.rect.top(),
                                        ),
                                        name_response.rect.right_bottom(),
                                    );
                                    if clear_name_button(ui, clear_rect).clicked()
                                    {
                                        self.name_draft.clear();
                                    }
                                }
                                if name_is_default {
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(count_control_width, 22.0),
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            create_count_spinbox(ui, &mut self.create_count);
                                        },
                                    );
                                }
                            });
                            let create_clicked = ui
                                .scope(|ui| {
                                    ui.visuals_mut().widgets.inactive.fg_stroke.color =
                                        CREATE_BUTTON_TEXT;
                                    ui.visuals_mut().widgets.hovered.fg_stroke.color =
                                        CREATE_BUTTON_TEXT;
                                    ui.add_sized(
                                        [ui.available_width(), 22.0],
                                        egui::Button::new("Create").fill(CREATE_BUTTON_FILL),
                                    )
                                })
                                .inner
                                .clicked();
                            if create_clicked {
                                self.create();
                            }
                            let advanced_available = advanced_options_available(self.target);
                            if !advanced_available {
                                self.advanced_options_open = false;
                            }
                            let advanced_label = if self.advanced_options_open {
                                "v  Advanced options"
                            } else {
                                ">  Advanced options"
                            };
                            let advanced_width = ui.available_width();
                            let advanced_response = ui.add_enabled(
                                advanced_available,
                                Button::new(advanced_label)
                                    .selected(self.advanced_options_open)
                                    .right_text("")
                                    .min_size(Vec2::new(advanced_width, CONTROLLER_ROW_HEIGHT)),
                            );
                            if advanced_response.clicked() {
                                self.advanced_options_open = !self.advanced_options_open;
                            }
                            if self.advanced_options_open && advanced_available {
                                let _ = draw_advanced_options(
                                    ui,
                                    self.next_controller_id,
                                    self.target,
                                    self.kind,
                                    &mut self.audio_creation,
                                    (&mut self.steam_options, &mut self.sony_data, &mut self.switch_spi),
                                    (&mut self.wii_revision, &mut self.wii_imports, &mut self.wii_compat),
                                )
                                .panel_rect;
                            }
                            ui.add_sized([SIDEBAR_WIDTH, 1.0], egui::Separator::default());
                            let controller_surface_width = SIDEBAR_WIDTH - 8.0;
                            let selector_spacing = ui.spacing().item_spacing.x;
                            let controller_content_width =
                                controller_surface_width - selector_spacing;
                            let row_spacing = 1.0;
                            let controller_button_width = (controller_content_width
                                - CONTROLLER_NUMBER_WIDTH
                                - CONTROLLER_DELETE_WIDTH
                                - (row_spacing * 2.0))
                                .max(40.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(SIDEBAR_WIDTH, 22.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = selector_spacing;
                                    let chip_width = (SIDEBAR_WIDTH - selector_spacing) / 2.0;
                                    if sidebar_choice_chip(
                                        ui,
                                        ControllerLabelMode::AssignedName.label(),
                                        self.controller_label_mode
                                            == ControllerLabelMode::AssignedName,
                                        chip_width,
                                    )
                                    .clicked()
                                    {
                                        self.controller_label_mode =
                                            ControllerLabelMode::AssignedName;
                                    }
                                    if sidebar_choice_chip(
                                        ui,
                                        ControllerLabelMode::InternalIdentifier.label(),
                                        self.controller_label_mode
                                            == ControllerLabelMode::InternalIdentifier,
                                        chip_width,
                                    )
                                    .clicked()
                                    {
                                        self.controller_label_mode =
                                            ControllerLabelMode::InternalIdentifier;
                                    }
                                },
                            );
                            let footer_controls_height =
                                (CONTROLLER_ROW_HEIGHT * 2.0) + 1.0 + HEALTH_BOTTOM_PADDING;
                            let diagnostic_log_height =
                                diagnostic_log_height(ui.text_style_height(&egui::TextStyle::Body));
                            let sidebar_layout = sidebar_layout_budget(
                                ui.available_height(),
                                footer_controls_height,
                                diagnostic_log_height,
                                ui.spacing().item_spacing.y,
                            );
                            let list_height = sidebar_layout.controller_list;
                            let (controller_list_rect, _) = ui.allocate_exact_size(
                                Vec2::new(
                                    SIDEBAR_WIDTH,
                                    list_height + CONTROLLER_LIST_FRAME_VERTICAL_MARGIN,
                                ),
                                Sense::hover(),
                            );
                            ui.painter().rect_filled(
                                controller_list_rect,
                                0.0,
                                sidebar_list_fill(ui),
                            );
                            let controller_content_rect = controller_list_rect.shrink(4.0);
                            let mut list_ui = ui.new_child(
                                egui::UiBuilder::new().max_rect(controller_content_rect),
                            );
                            egui::ScrollArea::vertical()
                                .id_salt("controller_list")
                                .min_scrolled_height(list_height)
                                .max_height(list_height)
                                .auto_shrink([false, false])
                                .show(&mut list_ui, |ui| {
                                    ui.set_width(controller_surface_width);
                                    ui.scope(|ui| {
                                        ui.spacing_mut().item_spacing.x = 1.0;
                                        for index in controller_tab_indices(self.controllers.len())
                                        {
                                            let controller = &self.controllers[index];
                                            let active = self.selected_controller == Some(index);
                                            let label = match self.controller_label_mode {
                                                ControllerLabelMode::AssignedName => {
                                                    controller.name.clone()
                                                }
                                                ControllerLabelMode::InternalIdentifier => {
                                                    controller_identifier(controller)
                                                }
                                            };
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(
                                                    controller_content_width,
                                                    CONTROLLER_ROW_HEIGHT,
                                                ),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.add_sized(
                                                        [
                                                            CONTROLLER_NUMBER_WIDTH,
                                                            CONTROLLER_ROW_HEIGHT,
                                                        ],
                                                        egui::Label::new(format!("{}", index + 1)),
                                                    );
                                                    let controller_response = ui.add_sized(
                                                        [
                                                            controller_button_width,
                                                            CONTROLLER_ROW_HEIGHT,
                                                        ],
                                                        Button::new(label)
                                                            .selected(active)
                                                            .right_text("")
                                                            .truncate(),
                                                    );
                                                    self.selected_controller =
                                                        selection_after_controller_click(
                                                            self.selected_controller,
                                                            index,
                                                            controller_response.clicked(),
                                                        );
                                                    let delete_clicked = controller_remove_button(ui, &controller.name).clicked();
                                                    if let Some(index) =
                                                        controller_removal_after_delete_click(
                                                            index,
                                                            delete_clicked,
                                                        )
                                                    {
                                                        remove = Some(index);
                                                    }
                                                },
                                            );
                                        }
                                    });
                                    input_clusters::reveal_keyboard_focus(ui);
                                });
                            let footer_height = sidebar_layout.footer;
                            let log_height = sidebar_layout.diagnostic_log;
                            let (footer_rect, _) = ui.allocate_exact_size(
                                Vec2::new(SIDEBAR_WIDTH, footer_height),
                                Sense::hover(),
                            );
                            let mut footer_ui =
                                ui.new_child(egui::UiBuilder::new().max_rect(footer_rect));
                            footer_ui.spacing_mut().item_spacing = Vec2::ZERO;
                            let stop_all_clicked = footer_ui
                                .add_sized(
                                    [SIDEBAR_WIDTH, CONTROLLER_ROW_HEIGHT],
                                    egui::Button::new("Stop all controllers")
                                        .fill(destructive_button_fill(&footer_ui)),
                                )
                                .clicked();
                            stop_all = stop_all_after_click(stop_all_clicked);
                            footer_ui.add_sized([SIDEBAR_WIDTH, 1.0], egui::Separator::default());

                            let (log_rect, _) = footer_ui.allocate_exact_size(
                                Vec2::new(SIDEBAR_WIDTH, log_height),
                                Sense::hover(),
                            );
                            footer_ui.painter().rect_filled(
                                log_rect,
                                0.0,
                                sidebar_list_fill(&footer_ui),
                            );
                            let log_content_rect = egui::Rect::from_min_max(
                                log_rect.left_top()
                                    + egui::vec2(4.0, f32::from(DIAGNOSTIC_LOG_TOP_MARGIN)),
                                log_rect.right_bottom() - egui::vec2(4.0, 0.0),
                            );
                            let mut log_ui = footer_ui
                                .new_child(egui::UiBuilder::new().max_rect(log_content_rect));
                            let log_scroll_height = diagnostic_log_scroll_height(log_height);
                            egui::ScrollArea::vertical()
                                .id_salt("diagnostic_log")
                                .auto_shrink([false, false])
                                .min_scrolled_height(log_scroll_height)
                                .max_height(log_scroll_height)
                                .stick_to_bottom(true)
                                .show(&mut log_ui, |ui| {
                                    ui.set_width(SIDEBAR_WIDTH - 16.0);
                                    ui.add_space(diagnostic_log_top_padding(
                                        log_scroll_height,
                                        ui.text_style_height(&egui::TextStyle::Body),
                                        self.diagnostic_log.len(),
                                        ui.spacing().item_spacing.y,
                                    ));
                                    if self.diagnostic_log.is_empty() {
                                        ui.weak("Warnings and error codes will appear here");
                                    }
                                    for entry in &self.diagnostic_log {
                                        draw_diagnostic_entry(
                                            ui,
                                            &entry.message,
                                            if entry.success {
                                                SUCCESS_LOG_COLOR
                                            } else {
                                                footer_ui.visuals().error_fg_color
                                            },
                                        );
                                    }
                                });

                            let status_color = if self.backend_healthy {
                                Color32::GREEN
                            } else {
                                Color32::RED
                            };
                            footer_ui.allocate_ui_with_layout(
                                Vec2::new(SIDEBAR_WIDTH, CONTROLLER_ROW_HEIGHT),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let dump_width = 76.0;
                                    dump_state |= ui
                                        .add_sized(
                                            [dump_width, CONTROLLER_ROW_HEIGHT],
                                            Button::new("Dump log"),
                                        )
                                        .clicked();
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.colored_label(
                                                status_color,
                                                format!(
                                                    "● {}",
                                                    if self.backend_healthy {
                                                        "Healthy"
                                                    } else {
                                                        "Attention"
                                                    }
                                                ),
                                            );
                                        },
                                    );
                                },
                            );
                            footer_ui
                                .allocate_space(Vec2::new(SIDEBAR_WIDTH, HEALTH_BOTTOM_PADDING));
                        });
                        ui.separator();
                        ui.vertical(|ui| {
                            ui.set_min_width(448.0);
                            egui::ScrollArea::vertical()
                                .id_salt("live_panel_scroll")
                                .max_height(ui.available_height())
                                .auto_shrink([false, false])
                                .scroll_source(egui::scroll_area::ScrollSource {
                                    scroll_bar: true,
                                    drag: false,
                                    mouse_wheel: true,
                                })
                                .show(ui, |ui| {
                                    let mut polling_period_seconds = self.polling_period_seconds;
                                    if let Some(index) = self
                                        .selected_controller
                                        .filter(|index| *index < self.controllers.len())
                                    {
                                        let named = &mut self.controllers[index];
                                        ui.heading(&named.name);
                                        if named.kind == Kind::WiiRemote && wii_import::available(named.options.target) {
                                            if named.closed_controller.is_some() { ui.label("Closed; EEPROM snapshot available until removal."); }
                                            if ui.button("Save EEPROM…").clicked() { save_eeprom = Some(named.options.id); }
                                        }
                                        let audio_view = named.audio_view.clone();
                                        let mut audio_routing =
                                            audio_view.as_ref().map(|view| view.routing.clone());
                                        let mut audio_routing_changed = false;
                                        let mut recreation_clicked = false;
                                        if let Some(action) = draw_controller_state(
                                            ui,
                                            named,
                                            &mut polling_period_seconds,
                                            &mut self.service_gap_percentiles,
                                            audio_view.as_ref(),
                                            self.last_cleanup.as_deref(),
                                            &mut recreation_clicked,
                                        ) {
                                            if matches!(action, audio_lab::Action::RetryDiscovery) {
                                                if let Some(view) = &audio_view { self.discovery.refresh(view.routing.backend); }
                                            } else if !named
                                                .service_worker
                                                .as_ref()
                                                .is_some_and(|worker| {
                                                    worker.audio_actions.try_send(action).is_ok()
                                                })
                                            {
                                                self.diagnostic_log.push(DiagnosticLogEntry { message: "Audio action queue busy; retry after the next service cycle.".into(), success: false });
                                            }
                                        }
                                        if recreation_clicked {
                                            recreate_controller = Some(index);
                                        }
                                        let input_width = ui.available_width();
                                        let section_frame = egui::Frame::group(ui.style());
                                        let section_margin = section_frame.total_margin();
                                        let section_content_width = (input_width
                                            - section_margin.left
                                            - section_margin.right)
                                            .max(0.0);
                                        section_frame.show(ui, |ui| {
                                            ui.set_min_width(section_content_width);
                                            ui.horizontal(|ui| {
                                                ui.heading("Output");
                                            });
                                            ui.separator();
                                            draw_controller_output_cards(ui, named.kind, named.options.target, &named.indicators);
                                            if let Some((view, routing)) = audio_view.as_ref().zip(audio_routing.as_mut()).filter(|(_, routing)| routing.jack_connector.is_some() || !routing.outputs.is_empty())
                                            {
                                                audio_routing_changed |= wide_card(ui, "Audio", |ui| {
                                                    audio_lab::draw_output_routes(
                                                        ui,
                                                        routing,
                                                        &view.playback_devices,
                                                        &view.playback_channel_labels,
                                                    )
                                                })
                                                .inner;
                                            }
                                            wide_card(ui, "Reverse output log", |ui| {
                                                draw_reverse_output_log(ui, &mut named.output_log);
                                            });
                                        });
                                        section_frame.show(ui, |ui| {
                                            ui.set_min_width(section_content_width);
                                            let inputs_ready = named.service_worker.is_some() && named.edits.ready();
                                            let mut release_all = false;
                                            ui.horizontal(|ui| {
                                                ui.heading("Input");
                                                draw_target_surface_tooltip(
                                                    ui,
                                                    named.view.surface(),
                                                );
                                                release_all = ui
                                                    .add_enabled(
                                                        inputs_ready,
                                                        Button::new("Release all inputs")
                                                            .fill(destructive_button_fill(ui))
                                                            .min_size(Vec2::new(
                                                                INPUT_HEADER_BUTTON_WIDTH,
                                                                NAME_INPUT_HEIGHT,
                                                            )),
                                                    )
                                                    .clicked();
                                            });
                                            ui.separator();
                                            if release_all {
                                                named.input_ui.release_all();
                                                if let Err(error) = named.view.release_inputs() {
                                                    failed_controller = Some((index, error));
                                                }
                                            }
                                            draw_battery_emulation(
                                                ui,
                                                &mut named.view,
                                                inputs_ready,
                                            );
                                            if let (Some(view), Some(routing)) =
                                                (audio_view.as_ref(), audio_routing.as_mut())
                                            {
                                                if !routing.inputs.is_empty() {
                                                    wide_card_with_heading(
                                                        ui,
                                                        |ui| {
                                                            ui.horizontal(|ui| {
                                                                ui.strong("Microphone");
                                                                ui.small_button("!").on_hover_text(
                                                                    "Microphones are present on the emulated controller at all times. Host audio is sent to an emulated microphone only while that device's Enabled checkbox is selected.",
                                                                );
                                                            });
                                                        },
                                                        |ui| {
                                                        audio_routing_changed |= audio_lab::draw_input_routes(
                                                            ui,
                                                            routing,
                                                            &view.capture_devices,
                                                            &view.capture_channel_labels,
                                                        );
                                                    });
                                                }
                                            }
                                            ui.add_enabled_ui(inputs_ready, |ui| {
                                                // Keep the input surface allocated on the action frame. Skipping it
                                                // shrinks the parent scroll area and causes its offset to be clamped.
                                                named.view.draw(
                                                    ui,
                                                    named.options.id,
                                                    &mut named.input_ui,
                                                );
                                            });
                                            self.diagnostic_log.extend(named.view.take_diagnostics());
                                            if inputs_ready {
                                                let result =
                                                    named.view.take_edits().and_then(|edits| {
                                                        let worker = named
                                                            .service_worker
                                                            .as_ref()
                                                            .ok_or("worker unavailable")?;
                                                        named.edits.submit(&worker.edits, edits)
                                                    });
                                                if let Err(error) = result {
                                                    failed_controller = Some((index, error));
                                                }
                                            }
                                        });
                                        if audio_routing_changed {
                                            if let (Some(worker), Some(routing)) =
                                                (named.service_worker.as_ref(), audio_routing)
                                            {
                                                if worker
                                                    .audio_actions
                                                    .try_send(audio_lab::Action::Routing(routing))
                                                    .is_err()
                                                {
                                                    self.diagnostic_log.push(DiagnosticLogEntry { message: "Audio routing update queue busy; retry after the next service cycle.".into(), success: false });
                                                }
                                            }
                                        }
                                    }
                                    self.polling_period_seconds = polling_period_seconds;
                                    input_clusters::reveal_keyboard_focus(ui);
                                });
                        });
                    });
                });
        });
        if let Some(id) = save_eeprom {
            let selection = rfd::FileDialog::new()
                .set_title("Save EEPROM (closes this controller)")
                .add_filter("Wii EEPROM", &["wii-eeprom"])
                .set_file_name("snapshot.wii-eeprom")
                .save_file();
            if let Err(error) =
                wii_eeprom::save_selection(selection, |path| self.save_eeprom(id, path))
            {
                self.diagnostic_log.push(DiagnosticLogEntry {
                    message: error,
                    success: false,
                });
            }
        }
        if dump_state {
            self.write_state_dump();
        }
        match lifecycle_action(
            self.controllers.len(),
            stop_all,
            failed_controller,
            remove,
            recreate_controller,
        ) {
            Some(LifecycleAction::StopAll) => {
                while !self.controllers.is_empty() {
                    self.remove_controller(self.controllers.len() - 1);
                }
            }
            Some(LifecycleAction::Failed(index, error)) => {
                self.close_failed_controller(index, error);
            }
            Some(LifecycleAction::Remove(index)) => self.remove_controller(index),
            Some(LifecycleAction::Recreate(index)) => {
                let named = &self.controllers[index];
                let options =
                    recreation_options(named.kind, &named.options, self.creation_options());
                if let Err(error) = options
                    .audio
                    .options(options.target, named.kind.supports_audio())
                    .and_then(|_| validate_wii_recreation(named.kind, options.wii_revision))
                {
                    self.diagnostic_log.push(DiagnosticLogEntry {
                        message: format!("Recreation rejected; original stays open: {error}"),
                        success: false,
                    });
                } else {
                    self.kind = named.kind;
                    self.name_draft = named.name.clone();
                    self.remove_controller(index);
                    self.create_one_with_options(options);
                }
            }
            None => {}
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum LifecycleAction {
    StopAll,
    Failed(usize, String),
    Remove(usize),
    Recreate(usize),
}
fn lifecycle_action(
    count: usize,
    stop_all: bool,
    failed: Option<(usize, String)>,
    remove: Option<usize>,
    recreate: Option<usize>,
) -> Option<LifecycleAction> {
    if stop_all {
        return Some(LifecycleAction::StopAll);
    }
    if let Some((index, error)) = failed.filter(|(index, _)| *index < count) {
        return Some(LifecycleAction::Failed(index, error));
    }
    if let Some(index) = remove.filter(|index| *index < count) {
        return Some(LifecycleAction::Remove(index));
    }
    recreate
        .filter(|index| *index < count)
        .map(LifecycleAction::Recreate)
}

#[allow(clippy::too_many_lines)] // Keeps the compact diagnostics grid together.
fn draw_controller_state(
    ui: &mut egui::Ui,
    controller: &mut NamedController,
    polling_period_seconds: &mut u32,
    gap_percentiles: &mut ServiceGapPercentileCache,
    audio_view: Option<&audio_lab::View>,
    last_cleanup: Option<&str>,
    recreation_clicked: &mut bool,
) -> Option<audio_lab::Action> {
    let identifier = controller_identifier(controller);
    let target = target_display(controller.kind, controller.options.target);
    ui.group(|ui| {
        if controller.service_worker.is_some()
            && controller.wii_binding.as_mut().is_some_and(wii_host::BindingCheck::missing_driver)
        {
            ui.colored_label(
                Color32::YELLOW,
                format!("hid-wiimote has not bound to this controller. {}", wii_host::ALLOCATION_GUIDANCE),
            );
        }
        egui::Grid::new("controller_topology")
            .num_columns(2)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                ui.label("Name");
                ui.horizontal(|ui| {
                    draw_name_field(
                        ui,
                        &mut controller.name_draft,
                        [180.0, NAME_INPUT_HEIGHT],
                        None,
                    );
                    if ui.button("Apply").clicked() {
                        apply_controller_name(controller);
                    }
                });
                ui.end_row();
                if let Some(error) = &controller.name_error {
                    ui.label("");
                    ui.colored_label(Color32::RED, error);
                    ui.end_row();
                }
                ui.label("ID");
                ui.monospace(identifier);
                ui.end_row();
                ui.label("Target");
                ui.label(target);
                ui.end_row();
                ui.label("Type");
                ui.label(controller.kind.label());
                ui.end_row();
                draw_wii_revision_state(ui, &controller.view);
            });
        ui.collapsing("Component association", |ui| {
            if let Some(association) = controller.view.association() {
                ui.label(format!(
                    "Creation: {} · Primary: {}",
                    association.creation(),
                    association.realization()
                ));
                for component in association.components() {
                    ui.label(format!("{:?} · {}", component.kind(), component.role()));
                    if let Some(endpoint) = component.audio_endpoint() {
                        ui.label(format!(
                            "{} · {:?} · {:?}",
                            endpoint.group(),
                            endpoint.direction(),
                            endpoint.host()
                        ));
                    }
                }
            }
        });
        let mut audio_action = None;
        draw_controller_subsections(
            ui,
            audio_lab::controller_audio_enabled(controller.options.audio),
            |ui| {
                draw_controller_metrics(
                    ui,
                    controller.options.id,
                    &controller.service_metrics,
                    polling_period_seconds,
                    gap_percentiles,
                );
            },
            |ui| {
                audio_action = audio_lab::draw_diagnostics(ui, controller.options.target, audio_view);
            },
            |ui| {
                let (label, help) = if controller.kind == Kind::WiiRemote {
                    ("Recreate with original creation choices", "Closes this Wii first, then recreates its saved target, revision, calibration imports and compatibility options. Siblings stay open.")
                } else if controller.kind == Kind::Steam {
                    ("Recreate with original creation choices", "Closes this Steam controller first, then recreates its saved target and Steam options. Siblings stay open.")
                } else if controller.kind == Kind::SwitchPro {
                    ("Recreate with original creation choices", "Closes this Switch Pro controller first, then recreates its saved target and SPI image. Siblings stay open.")
                } else {
                    ("Recreate with current creation choices", "Closes this creation first, then creates the same family with supported sidebar realization/audio choices. Siblings stay open.")
                };
                if ui
                    .button(label)
                    .on_hover_text(help)
                    .clicked()
                {
                    *recreation_clicked = true;
                }
                if let Some(cleanup) = last_cleanup {
                    ui.collapsing("Last closed controller diagnostics", |ui| {
                        ui.label(cleanup);
                    });
                }
            },
        );
        audio_action
    })
    .inner
}

fn draw_controller_subsections(
    ui: &mut egui::Ui,
    audio_enabled: bool,
    statistics_content: impl FnOnce(&mut egui::Ui),
    audio_content: impl FnOnce(&mut egui::Ui),
    recreation_content: impl FnOnce(&mut egui::Ui),
) -> bool {
    let statistics = ui
        .collapsing("Statistics", statistics_content)
        .header_response
        .rect;
    let audio = audio_enabled.then(|| ui.collapsing("Audio", audio_content).header_response.rect);
    let recreation = ui
        .collapsing("Recreation", recreation_content)
        .header_response
        .rect;
    let ordered = statistics.bottom() <= recreation.top()
        && audio.is_none_or(|audio| {
            statistics.bottom() <= audio.top() && audio.bottom() <= recreation.top()
        });
    debug_assert!(ordered);
    ordered
}

fn draw_controller_metrics(
    ui: &mut egui::Ui,
    controller_id: u64,
    metrics: &ServiceMetrics,
    polling_period_seconds: &mut u32,
    gap_percentiles: &mut ServiceGapPercentileCache,
) -> egui::Rect {
    egui::Grid::new("controller_metrics")
        .num_columns(2)
        .spacing([8.0, 4.0])
        .show(ui, |ui| {
            ui.label("Service cycles");
            boxed_metric_output(ui, metrics.cycles.to_string());
            ui.end_row();
            ui.label("Omitted logs");
            boxed_metric_output(ui, metrics.omitted_logs.to_string());
            ui.end_row();
            ui.label("Max gap");
            let gaps = gap_percentiles.get(
                controller_id,
                metrics,
                *polling_period_seconds,
                Instant::now(),
            );
            ui.horizontal(|ui| {
                ui.label("Polling period:");
                draw_gap_period(ui, polling_period_seconds);
                for (label, gap) in [
                    ("10%:", gaps.map(|gaps| gaps[0])),
                    ("1%:", gaps.map(|gaps| gaps[1])),
                    ("0.1%:", gaps.map(|gaps| gaps[2])),
                ] {
                    ui.label(label);
                    if let Some(gap) = gap {
                        boxed_metric_output(ui, format_gap(gap));
                    } else {
                        boxed_metric_output(ui, "—");
                    }
                }
            });
            ui.end_row();
        })
        .response
        .rect
}

fn boxed_metric_output(ui: &mut egui::Ui, value: impl std::fmt::Display) {
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::symmetric(4, 2))
        .show(ui, |ui| {
            ui.monospace(value.to_string());
        });
}

fn format_gap(gap: Duration) -> String {
    format!("{:.2} ms", gap.as_secs_f64() * 1000.0)
}

fn draw_controller_output_cards(
    ui: &mut egui::Ui,
    kind: Kind,
    target: RealizationId,
    indicators: &ReverseIndicators,
) {
    wide_card(ui, "Controller output", |ui| {
        if kind == Kind::WiiRemote {
            draw_wii_feedback_rows(ui, target, indicators);
        } else {
            draw_feedback_rows(ui, kind, indicators);
        }
    });
    if kind == Kind::SwitchPro {
        wide_card(ui, "HOME light (host request)", |ui| {
            if let Some(light) = indicators.switch_home_light {
                ui.label(format!("Brightness: {}/15", light.brightness));
                ui.monospace(format!("Raw mini-cycle: {:?}", light.mini_cycle));
            } else {
                ui.weak("No HOME light command observed");
            }
            ui.small("Separate from the four player indicators; physical brightness unverified.");
        });
    }
    if kind == Kind::WiiRemote {
        wide_card(ui, "Speaker (planned)", |ui| {
            ui.add_enabled_ui(false, |ui| {
                egui::Grid::new("wii-planned-speaker")
                    .num_columns(2)
                    .show(ui, |ui| {
                        for label in ["State", "Format", "Volume", "Muted"] {
                            ui.label(label);
                            ui.label("—");
                            ui.end_row();
                        }
                    });
                ui.label("Audio plan phase A3");
            });
        });
    }
}
fn draw_wii_feedback_rows(
    ui: &mut egui::Ui,
    target: RealizationId,
    indicators: &ReverseIndicators,
) {
    ui.label("Player LEDs");
    if target == RealizationId::LINUX_UHID_BLUETOOTH {
        ui.horizontal_wrapped(|ui| {
            for (index, mut active) in indicators
                .wii_player_leds
                .unwrap_or([false; 4])
                .into_iter()
                .enumerate()
            {
                ui.vertical(|ui| {
                    ui.label(format!("Player {}", index + 1));
                    let label = if active { "On" } else { "Off" };
                    ui.add_enabled(false, egui::Checkbox::new(&mut active, label));
                });
            }
        });
    } else {
        ui.label("Not exposed on linux.uinput");
    }
    ui.horizontal(|ui| {
        ui.label("Rumble");
        draw_rumble_contents(ui, indicators);
    });
}

fn draw_feedback_rows(ui: &mut egui::Ui, kind: Kind, indicators: &ReverseIndicators) {
    egui::Grid::new("controller_feedback")
        .num_columns(2)
        .spacing([8.0, 4.0])
        .show(ui, |ui| {
            ui.label("LED");
            ui.horizontal(|ui| {
                let lightbar = indicators.led.unwrap_or([30, 30, 30]);
                draw_feedback_indicator(
                    ui,
                    "Lightbar",
                    Color32::from_rgb(lightbar[0], lightbar[1], lightbar[2]),
                    if indicators.led.is_some() {
                        "Lightbar output received"
                    } else {
                        "Lightbar output unknown"
                    },
                );
                if kind == Kind::DualShock4 {
                    ui.label(match indicators.ds4_blink {
                        None => "Blink request unknown".to_owned(),
                        Some([0, 0]) => "Blink disabled".to_owned(),
                        Some([on, off]) => format!("Blink: {on} cs on / {off} cs off"),
                    });
                    return;
                }
                draw_feedback_indicator(
                    ui,
                    "Mute",
                    if matches!(
                        indicators.mute_led,
                        Some(DualSenseMuteLed::On | DualSenseMuteLed::Pulse)
                    ) {
                        Color32::from_rgb(255, 130, 40)
                    } else {
                        Color32::DARK_GRAY
                    },
                    match indicators.mute_led {
                        Some(DualSenseMuteLed::On) => "Mute LED on",
                        Some(DualSenseMuteLed::Off) => "Mute LED off",
                        Some(DualSenseMuteLed::Pulse) => "Mute LED pulse (source decoding)",
                        Some(DualSenseMuteLed::Unknown(_)) => "Mute LED unrecognized mode",
                        None => "Mute LED unknown",
                    },
                );
            });
            ui.end_row();
            if indicators.led_brightness.is_some() {
                ui.label("Player LEDs");
                ui.horizontal_wrapped(|ui| {
                    for index in 0..5 {
                        let on = indicators
                            .player_leds
                            .is_some_and(|bits| bits & (1 << index) != 0);
                        draw_feedback_indicator(
                            ui,
                            &format!("{}", index + 1),
                            if on {
                                Color32::WHITE
                            } else {
                                Color32::DARK_GRAY
                            },
                            if indicators.player_leds.is_none() {
                                "Player LED state not yet observed"
                            } else if on {
                                "Player LED enabled (source decoding)"
                            } else {
                                "Player LED disabled (source decoding)"
                            },
                        );
                    }
                    ui.label(match indicators.player_led_instant {
                        Some(true) => "Instant",
                        Some(false) => "Fade",
                        None => "Transition unknown",
                    });
                });
                ui.end_row();
                ui.label("LED brightness");
                ui.monospace(format!(
                    "Raw 0x{:02X} (encoding disputed)",
                    indicators.led_brightness.unwrap_or_default()
                ));
                ui.end_row();
            }
            ui.label("Rumble");
            draw_rumble_contents(ui, indicators);
            ui.end_row();
        });
}

fn wide_card<R>(
    ui: &mut egui::Ui,
    title: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    wide_card_with_heading(
        ui,
        |ui| {
            ui.strong(title);
        },
        add,
    )
}

fn wide_card_with_heading<R>(
    ui: &mut egui::Ui,
    heading: impl FnOnce(&mut egui::Ui),
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let frame = egui::Frame::group(ui.style()).inner_margin(8.0);
    let margin = frame.total_margin();
    let content_width = (ui.available_width() - margin.left - margin.right).max(0.0);
    frame.show(ui, |ui| {
        ui.set_min_width(content_width);
        heading(ui);
        ui.separator();
        add(ui)
    })
}

fn draw_rumble_contents(ui: &mut egui::Ui, indicators: &ReverseIndicators) {
    let remaining = indicators
        .rumble_until
        .map(|until| until.saturating_duration_since(Instant::now()))
        .unwrap_or_default();
    let active = indicators.rumble_active || !remaining.is_zero();
    let phase = if indicators.rumble_active {
        indicators
            .rumble_started
            .map(|started| started.elapsed().as_secs_f32() * 8.0)
            .unwrap_or_default()
            .sin()
            .abs()
    } else {
        (remaining.as_secs_f32() * 8.0).sin().abs()
    };
    let radius = if active { 5.0 + phase * 4.0 } else { 5.0 };
    ui.horizontal(|ui| {
        draw_feedback_indicator(
            ui,
            "Motors",
            if active {
                Color32::from_rgb(220, 80, 80)
            } else {
                Color32::DARK_GRAY
            },
            if !indicators.rumble_seen {
                "Rumble unknown"
            } else if active {
                "Rumble active"
            } else {
                "Rumble inactive"
            },
        );
        if active {
            let (pulse_rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            ui.painter().circle_stroke(
                pulse_rect.center(),
                radius,
                Stroke::new(1.0, Color32::from_rgb(220, 80, 80)),
            );
        }
    });
}

fn draw_feedback_indicator(ui: &mut egui::Ui, label: &str, color: Color32, tooltip: &str) {
    ui.label(format!("{label}:"));
    let (rect, response) =
        ui.allocate_exact_size(Vec2::splat(14.0), Sense::focusable_noninteractive());
    ui.painter().circle_filled(rect.center(), 5.0, color);
    show_readonly_details(ui, &response, &format!("{label} status"), tooltip);
}

fn draw_battery_emulation(ui: &mut egui::Ui, view: &mut ControllerView, editable: bool) {
    if let ControllerView::SwitchPro(editor) = view {
        let mut battery = editor.battery();
        card(ui, "Switch Pro battery", |ui| {
            ui.set_min_width(BATTERY_CARD_CONTENT_WIDTH);
            ui.add_enabled_ui(editable, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Level");
                    egui::ComboBox::from_id_salt("switch-pro-battery-level")
                        .selected_text(format!("{:?}", battery.level))
                        .show_ui(ui, |ui| {
                            for level in [
                                virtualgamepad::SwitchProBatteryLevel::Empty,
                                virtualgamepad::SwitchProBatteryLevel::Critical,
                                virtualgamepad::SwitchProBatteryLevel::Low,
                                virtualgamepad::SwitchProBatteryLevel::Medium,
                                virtualgamepad::SwitchProBatteryLevel::Full,
                            ] {
                                ui.selectable_value(
                                    &mut battery.level,
                                    level,
                                    format!("{level:?}"),
                                );
                            }
                        });
                });
                ui.checkbox(&mut battery.charging, "Charging");
                ui.checkbox(&mut battery.usb_powered, "USB powered");
            });
        });
        if battery != editor.battery() {
            let _ = editor.set_battery(battery);
        }
        return;
    }
    let supported = view.supports_battery_emulation();
    let battery = view.battery();
    let mut exposed = battery.is_exposed();
    card(ui, "Battery", |ui| {
        // Exposure changes the widget implementation, not this card's footprint. Keeping the
        // allocation fixed prevents parent scroll areas from clamping their position mid-click.
        ui.set_min_width(BATTERY_CARD_CONTENT_WIDTH);
        ui.set_min_height(NAME_INPUT_HEIGHT);
        ui.horizontal(|ui| {
            let expose_response = ui.add_enabled(
                supported && editable,
                egui::Checkbox::new(&mut exposed, "Expose"),
            );
            if expose_response.changed() {
                let _ = view.set_battery_exposed(exposed);
            }
            if battery_controls_are_visible(supported, exposed) {
                let mut percentage = battery.level().percent();
                let changed = draw_battery_percentage_controls(ui, &mut percentage, editable);
                if let Some(level) = BatteryLevel::new(percentage).ok().filter(|_| changed) {
                    let _ = view.set_battery_level(level);
                }
            } else {
                draw_inactive_battery_slider(ui, 120.0);
                draw_inactive_battery_field(ui, 56.0);
                if !supported {
                    ui.weak("unsupported");
                }
            }
        });
    });
}

fn draw_battery_percentage_controls(
    ui: &mut egui::Ui,
    percentage: &mut u8,
    editable: bool,
) -> bool {
    let slider = ui
        .add_enabled_ui(editable, |ui| {
            let response = ui.add_sized(
                [120.0, NAME_INPUT_HEIGHT],
                egui::Slider::new(percentage, 0..=100).show_value(false),
            );
            if response.gained_focus() {
                ui.ctx()
                    .request_discard("establish numeric keyboard focus filter");
            }
            response.widget_info(|| {
                egui::WidgetInfo::slider(
                    response.enabled(),
                    f64::from(*percentage),
                    "Battery level",
                )
            });
            response
        })
        .inner;
    let entry = ui
        .add_enabled_ui(editable, |ui| {
            let response = ui.add_sized(
                [56.0, NAME_INPUT_HEIGHT],
                // The integral default is 0.25; each arrow step rounds to zero.
                egui::DragValue::new(percentage)
                    .speed(1.0)
                    .range(0..=100)
                    .suffix("%"),
            );
            if response.gained_focus() {
                ui.ctx()
                    .request_discard("establish numeric keyboard focus filter");
            }
            response.widget_info(|| {
                let mut info =
                    egui::WidgetInfo::drag_value(response.enabled(), f64::from(*percentage));
                info.label = Some("Battery percentage".into());
                info
            });
            response
        })
        .inner;
    slider.changed() || entry.changed()
}

const fn battery_controls_are_visible(supported: bool, exposed: bool) -> bool {
    supported && exposed
}

fn draw_inactive_battery_slider(ui: &mut egui::Ui, width: f32) {
    // `add_sized` only advances by the native slider width. Reserve that same
    // width without painting a disabled widget (and its handle).
    let native_width = ui.spacing().slider_width.min(width);
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(native_width, NAME_INPUT_HEIGHT), Sense::hover());
    let rail_height = ui.style().spacing.slider_rail_height;
    let rail = egui::Rect::from_min_max(
        Pos2::new(rect.left(), rect.center().y - rail_height / 2.0),
        Pos2::new(rect.right(), rect.center().y + rail_height / 2.0),
    );
    ui.painter().rect_filled(
        rail,
        ui.visuals().widgets.inactive.corner_radius,
        ui.visuals().widgets.inactive.bg_fill,
    );
}

fn draw_inactive_battery_field(ui: &mut egui::Ui, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, NAME_INPUT_HEIGHT), Sense::hover());
    ui.painter().rect_filled(
        rect,
        ui.visuals().widgets.inactive.corner_radius,
        ui.visuals().widgets.inactive.bg_fill,
    );
    ui.painter().rect_stroke(
        rect,
        ui.visuals().widgets.inactive.corner_radius,
        ui.visuals().widgets.inactive.bg_stroke,
        egui::StrokeKind::Inside,
    );
}

fn draw_reverse_output_log(ui: &mut egui::Ui, output_log: &mut Vec<String>) {
    ui.horizontal(|ui| {
        if ui
            .button("Clear")
            .on_hover_text("Clear reverse output")
            .clicked()
        {
            output_log.clear();
        }
    });
    egui::Frame::NONE
        .fill(ui.visuals().extreme_bg_color)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("selected_controller_reverse_output")
                .max_height(NAME_INPUT_HEIGHT * 5.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    if output_log.is_empty() {
                        ui.weak("No reverse output received.");
                    } else {
                        for entry in output_log.iter() {
                            ui.monospace(entry);
                        }
                    }
                });
        });
}

fn draw_target_surface_tooltip(ui: &mut egui::Ui, surface: &dyn ControllerSurfaceInfo) {
    let surface_response = ui.add_sized(
        [INPUT_HEADER_BUTTON_WIDTH, NAME_INPUT_HEIGHT],
        Button::new("Target surface"),
    );
    show_information(&surface_response, "Target surface details", |ui| {
        let surface = surface.common_surface();
        ui.strong("Selected target surface");
        ui.label(format!("Target: {}", surface.target()));
        ui.label(format!("Evidence: {:?}", surface.validation_status()));
        ui.label(format!(
            "{} axes, {} digital controls, {} output channels",
            surface.axes().len(),
            surface.digital_controls().len(),
            surface.outputs().len()
        ));
        for axis in surface.axes() {
            ui.monospace(format!(
                "{}: code {} {}..={} (neutral {})",
                axis.control, axis.event_code, axis.minimum, axis.maximum, axis.neutral
            ));
        }
        for restriction in surface.restrictions() {
            ui.small(format!(
                "Unavailable: {} — {}",
                restriction.feature, restriction.reason
            ));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_reveals_controls_beyond_both_scroll_viewports() {
        let context = egui::Context::default();
        context.style_mut(|style| {
            style.animation_time = 0.0;
            style.scroll_animation = egui::style::ScrollAnimation::none();
        });
        let mut seen = std::collections::BTreeSet::new();
        for frame in 0..241 {
            let _ = context.run(
                egui::RawInput {
                    time: Some(f64::from(frame) * 0.25),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO, egui::vec2(360.0, 240.0),
                    )),
                    events: match frame % 3 {
                        1 | 2 => vec![egui::Event::Key {
                            key: egui::Key::Tab, physical_key: None,
                            pressed: frame % 3 == 1, repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }],
                        _ => vec![],
                    },
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                        egui::ScrollArea::vertical().max_height(100.0).show(ui, |ui| {
                            for row in 0..12 {
                                input_clusters::horizontal_cards(ui, row, false, |ui| {
                                    for column in 0..4 {
                                        let response = ui.add_sized(
                                            [150.0, 28.0], egui::Button::new(format!("{row}/{column}")),
                                        );
                                        if frame % 3 == 0 && response.has_focus() {
                                            assert!(ui.clip_rect().contains_rect(response.rect),
                                                "focused control {row}/{column} must be visible: {:?} in {:?}",
                                                response.rect, ui.clip_rect());
                                            seen.insert((row, column));
                                        }
                                    }
                                });
                            }
                            input_clusters::reveal_keyboard_focus(ui);
                        });
                    });
                },
            );
        }
        assert_eq!(
            seen.len(),
            48,
            "real Tab traversal must reach every row and column"
        );
    }

    #[test]
    fn focus_reveal_preserves_manual_scroll_and_ignores_other_panels() {
        let context = egui::Context::default();
        context.style_mut(|style| style.scroll_animation = egui::style::ScrollAnimation::none());
        let mut target = None;
        for frame in 0..4 {
            let _ = context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(360.0, 240.0),
                    )),
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                    let outside = ui.button("Other panel");
                    if frame == 3 { outside.request_focus(); }
                    let area = egui::ScrollArea::vertical().max_height(70.0);
                    let area = if frame >= 2 { area.vertical_scroll_offset(0.0) } else { area };
                    let scroll = area
                        .show(ui, |ui| {
                            for row in 0..28 {
                                let response = ui.button(format!("Controller {row}"));
                                if row == 23 {
                                    target = Some(response.id);
                                    if frame == 0 { response.request_focus(); }
                                }
                            }
                            input_clusters::reveal_keyboard_focus(ui);
                        });
                    if frame == 1 {
                        assert!(scroll.state.offset.y > 0.0, "new off-viewport focus is revealed");
                    } else if frame >= 2 {
                        assert!(scroll.state.offset.y.abs() < f32::EPSILON,
                            "unchanged focus or another panel must not override manual scrolling");
                    }
                    if frame < 3 { assert_eq!(context.memory(egui::Memory::focused), target); }
                });
                },
            );
        }
    }

    #[test]
    fn neutral_soak_disables_inherited_audio_before_any_controller_creation() {
        for enabled in [false, true] {
            let mut app = App::default();
            app.kind = Kind::SwitchPro;
            app.target = RealizationId::LINUX_USBIP_USB_AUDIO;
            app.audio_creation.enabled = enabled;
            app.configure_neutral_soak();
            assert!(matches!(app.kind, Kind::DualSense));
            assert_eq!(app.target, RealizationId::LINUX_UHID_USB);
            assert!(app.controllers.is_empty());
            assert!(!app.audio_creation.enabled);
            assert_eq!(
                app.audio_creation
                    .options(app.target, true)
                    .unwrap()
                    .audio()
                    .exposure(),
                virtualgamepad::AudioExposure::Disabled
            );
        }
    }

    #[test]
    fn uhid_creation_failure_distinguishes_registration_from_access() {
        use virtualgamepad::ControllerError;
        for target in [
            RealizationId::LINUX_UHID_USB,
            RealizationId::LINUX_UHID_BLUETOOTH,
        ] {
            for preflight in [
                ControllerError::AccessDenied {
                    target,
                    path: "/dev/uhid".into(),
                },
                ControllerError::MissingDeviceNode {
                    target,
                    path: "/dev/uhid".into(),
                },
            ] {
                let error = preflight;
                let missing = creation_error_message(&error, Some(false));
                assert!(missing.starts_with(&error.to_string()));
                assert!(missing.contains("registration is missing"));
                assert!(missing.contains("load the uhid module"));
                // A retry after registration must not retain the missing-module hint.
                for registration in [Some(true), None] {
                    let access = creation_error_message(&error, registration);
                    assert!(access.starts_with(&error.to_string()));
                    assert!(!access.contains("registration is missing"));
                    assert!(access.contains("device access for this login"));
                }
            }
        }
        for error in [
            ControllerError::AccessDenied {
                target: RealizationId::LINUX_UINPUT,
                path: "/dev/uinput".into(),
            },
            ControllerError::Open {
                reason: "synthetic creation failure".into(),
            },
            ControllerError::Closed,
        ] {
            assert_eq!(
                creation_error_message(&error, Some(false)),
                error.to_string()
            );
        }
    }

    #[test]
    #[ignore = "requires prepared UHID access and Linux hid-playstation; run in isolation"]
    fn gui_uhid_creation_services_and_cleans_up_real_controllers() {
        fn owned_nodes() -> Vec<std::path::PathBuf> {
            let prefix = format!(
                "HID_PHYS=virtualgamepad/uhid/dualsense/p{:x}-i",
                std::process::id()
            );
            std::fs::read_dir("/sys/bus/hid/devices")
                .unwrap()
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    std::fs::read_to_string(path.join("uevent")).is_ok_and(|text| {
                        text.lines().any(|line| {
                            line.strip_prefix(&prefix).is_some_and(|instance| {
                                !instance.is_empty()
                                    && instance.bytes().all(|byte| byte.is_ascii_hexdigit())
                            })
                        })
                    })
                })
                .collect()
        }
        fn wait_for_nodes(count: usize) {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                let nodes = owned_nodes();
                if nodes.len() == count && nodes.iter().all(|path| path.join("input").is_dir()) {
                    return;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "expected {count} bound devices"
                );
                thread::sleep(Duration::from_millis(10));
            }
        }
        assert!(owned_nodes().is_empty());
        let mut app = App::default();
        app.configure_neutral_soak();
        assert!(
            !app.audio_creation.enabled,
            "neutral lifecycle must not join host audio"
        );
        for count in 1..=2 {
            app.create();
            assert!(
                matches!(
                    app.lifecycle_status,
                    Some(ControllerLifecycleStatus::Created { .. })
                ),
                "{:?}",
                app.lifecycle_status
            );
            assert_eq!(app.controllers.len(), count);
            wait_for_nodes(count);
        }
        // Exercise the actual GUI workers through startup and repeated idle polls.
        thread::sleep(Duration::from_secs(1));
        for controller in &app.controllers {
            assert!(worker_failure(&controller.service_worker.as_ref().unwrap().failure).is_none());
        }
        app.remove_controller(0);
        wait_for_nodes(1);
        assert_eq!(app.controllers.len(), 1);
        app.create();
        wait_for_nodes(2);
        // App shutdown joins and closes all remaining workers.
        drop(app);
        wait_for_nodes(0);
    }

    #[test]
    fn controller_ids_use_the_requested_target_and_type_abbreviations() {
        assert_eq!(
            controller_id(9, RealizationId::LINUX_UHID_BLUETOOTH, Kind::WiiRemote),
            "009-HBT-WII"
        );
        assert_eq!(
            controller_id(0, RealizationId::LINUX_UINPUT, Kind::Xbox360),
            "000-UIN-XB360"
        );
        assert_eq!(
            controller_id(7, RealizationId::LINUX_UHID_USB, Kind::DualSense),
            "007-HID-DUALSENSE"
        );
        assert_eq!(
            controller_id(
                1_234,
                RealizationId::LINUX_DUMMY_HCD_USB_HID,
                Kind::SwitchPro
            ),
            "234-USB-SWITCHPRO"
        );
    }

    #[test]
    fn every_visible_target_includes_level_and_permission() {
        for kind in Kind::registered() {
            for target in creation_targets(kind) {
                let metadata = kind.entry().realization_for(target).unwrap();
                let displayed = target_display(kind, target);
                assert!(displayed.starts_with(target.as_str()));
                assert!(displayed.contains(metadata.tier.label()));
                assert!(displayed.contains(metadata.permission.requirement()));
                assert!(!metadata.mechanism().label().is_empty());
            }
        }
    }

    #[test]
    fn creation_selectors_name_family_and_target_on_keyboard_focus() {
        for (original_kind, original_target) in Kind::registered().into_iter().flat_map(|kind| {
            creation_targets(kind)
                .into_iter()
                .map(move |target| (kind, target))
        }) {
            let context = egui::Context::default();
            let mut kind = original_kind;
            let mut target = original_target;
            let mut labels = std::collections::BTreeSet::new();
            for frame in 0..17 {
                let output = context.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(240.0, 600.0),
                        )),
                        events: if frame == 0 {
                            vec![]
                        } else {
                            vec![egui::Event::Key {
                                key: egui::Key::Tab,
                                physical_key: None,
                                pressed: frame % 2 == 1,
                                repeat: false,
                                modifiers: egui::Modifiers::NONE,
                            }]
                        },
                        ..Default::default()
                    },
                    |context| {
                        egui::CentralPanel::default().show(context, |ui| {
                            let family = draw_kind_selector(ui, &mut kind);
                            draw_target_selector(ui, &mut target, kind, family.rect.width());
                            let _ = ui.button("Adjacent control");
                        });
                    },
                );
                labels.extend(
                    output
                        .platform_output
                        .events
                        .iter()
                        .filter_map(|event| event.widget_info().label.clone()),
                );
            }
            assert!(
                labels.contains(&format!("Controller family: {}", original_kind.label())),
                "{labels:?}"
            );
            assert!(
                labels.contains(&format!(
                    "Controller target: {}",
                    target_display(original_kind, original_target)
                )),
                "{labels:?}"
            );
            assert!(labels.contains("Adjacent control"), "{labels:?}");
            assert!(kind == original_kind);
            assert_eq!(target, original_target);
        }
    }

    #[test]
    fn target_help_preserves_provider_details_and_status() {
        assert!(target_help(RealizationId::LINUX_UINPUT).is_none());
        assert!(target_help(RealizationId::LINUX_UHID_USB).is_none());

        let audio = target_help(RealizationId::LINUX_USBIP_USB_AUDIO).unwrap();
        assert!(audio.title.contains("USB/IP"));
        assert!(audio.title.contains("work in progress"));
        assert!(audio.body.contains("second computer"));
        assert!(audio.body.contains("Unlike UHID"));
        assert!(audio.body.contains("#115"));

        let dummy = target_help(RealizationId::LINUX_DUMMY_HCD_USB_HID).unwrap();
        assert!(dummy.title.contains("dummy_hcd"));
        assert!(dummy.title.contains("Experimental"));
        assert!(dummy.body.contains("USB gadget test path"));

        assert_eq!(
            controller_id(9, RealizationId::LINUX_USBIP_USB_AUDIO, Kind::DualSense),
            "009-UIP-DUALSENSE"
        );
    }

    #[test]
    fn focused_information_dismisses_when_tab_moves_to_the_next_control() {
        let context = egui::Context::default();
        let mut shown = [false; 5];
        let mut adjacent_focused = false;
        for (frame, visible) in shown.iter_mut().enumerate() {
            let _ = context.run(
                egui::RawInput {
                    events: if frame == 0 {
                        vec![]
                    } else {
                        vec![egui::Event::Key {
                            key: egui::Key::Tab,
                            physical_key: None,
                            pressed: frame % 2 == 1,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }]
                    },
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                        let response = ui.button("!");
                        show_information(&response, "Synthetic details", |ui| {
                            *visible = true;
                            ui.label("Test-owned explanation");
                        });
                        adjacent_focused |= ui.button("Adjacent control").has_focus();
                    });
                },
            );
        }
        assert_eq!(shown, [false, true, true, false, false]);
        assert!(adjacent_focused);
    }

    #[test]
    fn target_help_is_readable_with_keyboard_focus_without_pointer_input() {
        let context = egui::Context::default();
        let mut target = RealizationId::LINUX_DUMMY_HCD_USB_HID;
        let mut explained = false;
        let mut identified = false;
        let mut adjacent_focused = false;
        for frame in 0..7 {
            let output = context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(800.0, 600.0),
                    )),
                    events: if frame == 0 {
                        vec![]
                    } else {
                        vec![egui::Event::Key {
                            key: egui::Key::Tab,
                            physical_key: None,
                            pressed: frame % 2 == 1,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }]
                    },
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                        draw_target_selector(ui, &mut target, Kind::Xbox360, 220.0);
                        adjacent_focused |= ui.button("Adjacent control").has_focus();
                    });
                },
            );
            explained |= output.shapes.iter().any(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) => text
                    .galley
                    .job
                    .text
                    .contains("complete controller request semantics"),
                _ => false,
            });
            identified |= output.platform_output.events.iter().any(|event| {
                event.widget_info().label.as_deref() == Some("Controller realization details")
            });
        }
        assert!(
            explained,
            "keyboard users must see the unavailable transport reason without hovering"
        );
        assert!(
            identified,
            "the symbol button must identify its information"
        );
        assert!(adjacent_focused, "Tab must leave the information control");
    }

    #[test]
    fn target_help_button_stays_inside_narrow_selector_row() {
        for mut target in [
            RealizationId::LINUX_UHID_BLUETOOTH,
            RealizationId::LINUX_UINPUT,
            RealizationId::LINUX_UHID_USB,
            RealizationId::LINUX_USBIP_USB_AUDIO,
            RealizationId::LINUX_DUMMY_HCD_USB_HID,
        ] {
            let kind = if target == RealizationId::LINUX_UHID_BLUETOOTH {
                Kind::WiiRemote
            } else {
                Kind::Xbox360
            };
            let context = egui::Context::default();
            let mut rect = egui::Rect::NOTHING;
            let mut help_rect = None;
            let mut type_selector_rect = egui::Rect::NOTHING;
            let mut sidebar_right = 0.0;
            let _ = context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(260.0, 120.0),
                    )),
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(SIDEBAR_WIDTH);
                                ui.set_min_width(SIDEBAR_WIDTH);
                                ui.set_max_width(SIDEBAR_WIDTH);
                                sidebar_right = ui.max_rect().right();
                                egui::Grid::new("target_selector_alignment_test")
                                    .num_columns(2)
                                    .show(ui, |ui| {
                                        ui.label("Type");
                                        type_selector_rect =
                                            egui::ComboBox::from_id_salt("target_alignment_type")
                                                .selected_text("Xbox 360")
                                                .width(ui.available_width())
                                                .show_ui(ui, |_| {})
                                                .response
                                                .rect;
                                        ui.end_row();
                                        ui.label("Target");
                                        (rect, help_rect) = draw_target_selector(
                                            ui,
                                            &mut target,
                                            kind,
                                            type_selector_rect.width(),
                                        );
                                        ui.end_row();
                                    });
                            });
                        });
                    });
                },
            );
            assert!(
                rect.right() <= sidebar_right + 1.0,
                "{target}: row={rect:?}, sidebar_right={sidebar_right}, type={type_selector_rect:?}"
            );
            assert!(
                (rect.left() - type_selector_rect.left()).abs() <= 1.0,
                "selector columns diverged: {rect:?}, {type_selector_rect:?}"
            );
            if target_help(target).is_some() {
                let help = help_rect.expect("USB targets show a help indicator");
                assert!(
                    (help.right() - rect.right()).abs() <= 1.0,
                    "{help:?} {rect:?}"
                );
            } else {
                assert!(help_rect.is_none(), "basic provider unexpectedly has help");
            }
        }
    }

    #[test]
    fn state_dump_reports_program_state_without_a_live_controller() {
        let dump = App::default().state_dump();
        assert!(dump.starts_with("virtualgamepad demo state dump"));
        assert!(dump.contains("Backend health: healthy"));
        assert!(dump.contains("Controller count: 0"));
        assert!(dump.contains("GUI diagnostic log:"));
    }

    #[derive(Default)]
    struct FakeService {
        refreshed: usize,
        serviced: usize,
        closed: usize,
        fail: bool,
        audio_fail: bool,
        audio_cycles: usize,
        deadline: Option<Duration>,
        progress: Option<mpsc::Sender<usize>>,
        desired: Vec<bool>,
        committed: Vec<Vec<bool>>,
    }
    impl ServicedController for FakeService {
        fn audio_cycle(
            &mut self,
            _: &mut audio_lab::Activity,
            _: &mut audio_lab::AudioRouter,
            _: Option<audio_lab::Action>,
        ) -> Result<(), String> {
            self.audio_cycles += 1;
            if self.audio_fail {
                Err("Audio backend/worker: injected PCM failure".into())
            } else {
                Ok(())
            }
        }
        fn neutralize(&mut self) -> Result<(), String> {
            if self.closed != 0 {
                return Err("closed".into());
            }
            self.desired.push(false);
            Ok(())
        }
        fn commit_edits(&mut self) -> Result<(), String> {
            self.committed.push(self.desired.clone());
            Ok(())
        }
        fn refresh(&mut self) -> Result<(), String> {
            self.refreshed += 1;
            Ok(())
        }
        fn service(
            &mut self,
            log: &mut Vec<String>,
            indicators: &mut ReverseIndicators,
        ) -> Result<(), String> {
            self.serviced += 1;
            log.push(format!("event {}", self.serviced));
            indicators.led = Some([1, 2, 3]);
            if let Some(progress) = &self.progress {
                let _ = progress.send(self.serviced);
            }
            if self.fail {
                Err("injected service failure".into())
            } else {
                Ok(())
            }
        }
        fn deadline(&self) -> Option<Duration> {
            self.deadline
        }
        fn close(&mut self) {
            self.closed += 1;
        }
    }

    #[test]
    fn close_log_does_not_report_success_when_cleanup_errors_are_retained() {
        let clean = close_log("synthetic", None);
        assert!(clean.success);
        let failed = close_log(
            "synthetic",
            Some("initiating failure; audio cleanup failure"),
        );
        assert!(!failed.success);
        assert!(
            failed
                .message
                .contains("initiating failure; audio cleanup failure")
        );
    }

    #[test]
    fn lifecycle_actions_preserve_failure_and_stop_priority_at_arbitrary_positions() {
        for count in [1, 8, 64] {
            for index in 0..count {
                let failed = || Some((index, "initiating failure".into()));
                assert_eq!(
                    lifecycle_action(count, true, failed(), Some(index), Some(index)),
                    Some(LifecycleAction::StopAll)
                );
                assert_eq!(
                    lifecycle_action(count, false, failed(), Some(index), Some(index)),
                    Some(LifecycleAction::Failed(index, "initiating failure".into()))
                );
                assert_eq!(
                    lifecycle_action(count, false, None, Some(index), Some(index)),
                    Some(LifecycleAction::Remove(index))
                );
                assert_eq!(
                    lifecycle_action(count, false, None, None, Some(index)),
                    Some(LifecycleAction::Recreate(index))
                );
            }
            assert_eq!(
                lifecycle_action(count, false, None, None, Some(count)),
                None
            );
        }
    }

    #[test]
    fn failed_wii_entries_are_retained_only_where_eeprom_save_is_available() {
        for (target, retain) in [
            (RealizationId::LINUX_UINPUT, false),
            (RealizationId::LINUX_UHID_BLUETOOTH, true),
        ] {
            for index in [0, 7, 64, 129] {
                let mut app = App::default();
                app.controllers = (0..130)
                    .map(|position| {
                        let kind = if position == index {
                            Kind::WiiRemote
                        } else {
                            Kind::Xbox360
                        };
                        let mut options = app.creation_options();
                        options.id = u64::try_from(position).unwrap();
                        options.target = target;
                        let name = format!("Synthetic controller {position}");
                        NamedController {
                            kind,
                            options,
                            name: name.clone(),
                            name_draft: name,
                            name_error: None,
                            view: editor::neutral_view(kind),
                            edits: EditProgress::default(),
                            indicators: ReverseIndicators::default(),
                            output_log: Vec::new(),
                            service_worker: None,
                            closed_controller: None,
                            wii_binding: None,
                            service_metrics: ServiceMetrics::default(),
                            audio_view: None,
                            input_ui: InputUiState::default(),
                        }
                    })
                    .collect();
                app.selected_controller = Some(index);
                app.close_failed_controller(index, "synthetic provider failure".into());
                let expected: Vec<_> = (0..130_u64)
                    .filter(|id| retain || *id != u64::try_from(index).unwrap())
                    .collect();
                assert_eq!(
                    app.controllers
                        .iter()
                        .map(|c| c.options.id)
                        .collect::<Vec<_>>(),
                    expected
                );
                assert_eq!(
                    app.selected_controller,
                    Some(if retain { index } else { index.min(128) })
                );
                assert!(
                    matches!(&app.lifecycle_status, Some(ControllerLifecycleStatus::ClosedAfterFailure { error, .. }) if error == "synthetic provider failure")
                );
                if retain {
                    // Repeated terminal handling keeps the save entry; explicit
                    // removal still uses the ordinary selection/cleanup path.
                    app.close_failed_controller(index, "synthetic provider failure".into());
                    assert_eq!(app.controllers.len(), 130);
                    app.remove_controller(index);
                    assert_eq!(app.controllers.len(), 129);
                    assert_eq!(app.selected_controller, Some(index.min(128)));
                }
            }
        }
    }

    #[test]
    fn terminal_retention_closes_once_survives_repeated_save_attempts_and_keeps_siblings_running() {
        for failed in [false, true] {
            let sibling = spawn_service_worker(FakeService::default());
            let mut worker = Some(spawn_service_worker(FakeService {
                fail: failed,
                ..FakeService::default()
            }));
            if failed {
                worker
                    .as_ref()
                    .unwrap()
                    .failure
                    .recv_timeout(Duration::from_secs(1))
                    .unwrap();
            }
            let mut terminal = None;
            retain_terminal(&mut worker, &mut terminal);
            assert!(worker.is_none());
            assert_eq!(terminal.as_ref().unwrap().closed, 1);
            let serviced = terminal.as_ref().unwrap().serviced;
            for _ in 0..3 {
                retain_terminal(&mut worker, &mut terminal);
                assert_eq!(terminal.as_ref().unwrap().closed, 1);
                assert_eq!(terminal.as_ref().unwrap().serviced, serviced);
            }
            assert_eq!(sibling.failure.try_recv(), Err(mpsc::TryRecvError::Empty));
            assert_eq!(sibling.stop().unwrap().closed, 1);
            drop(terminal);
        }
    }

    #[test]
    fn pcm_failure_closes_only_its_worker_and_keeps_terminal_category() {
        let sibling = spawn_service_worker(FakeService::default());
        let failed = spawn_service_worker(FakeService {
            audio_fail: true,
            ..FakeService::default()
        });
        let error = failed.failure.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(error.starts_with("Audio backend/worker:"));
        let state = failed.stop().unwrap();
        assert_eq!(
            (state.serviced, state.audio_cycles, state.closed),
            (1, 1, 1)
        );
        assert_eq!(sibling.failure.try_recv(), Err(mpsc::TryRecvError::Empty));
        let sibling = sibling.stop().unwrap();
        assert_eq!(sibling.closed, 1);
    }

    fn fake_edit(pressed: bool) -> Command<FakeService> {
        Box::new(move |controller| {
            controller.desired.push(pressed);
            Ok(())
        })
    }

    #[test]
    fn release_input_uses_acknowledged_queue_and_preserves_prior_press() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let mut progress = EditProgress::default();
        let mut controller = FakeService::default();
        progress.submit(&sender, vec![fake_edit(true)]).unwrap();
        assert!(progress.submit(&sender, vec![release_inputs()]).is_err());
        let (seq, edits) = receiver.try_recv().unwrap();
        controller.apply(edits).unwrap();
        assert!(progress.observe(seq));
        progress.submit(&sender, vec![release_inputs()]).unwrap();
        let (seq, edits) = receiver.try_recv().unwrap();
        controller.apply(edits).unwrap();
        assert!(progress.observe(seq));
        assert_eq!(controller.committed, vec![vec![true], vec![true, false]]);
        controller.close();
        assert!(controller.apply(vec![release_inputs()]).is_err());
    }

    #[test]
    fn unexpected_worker_exit_is_visible_without_a_failure_message() {
        let (sender, receiver) = mpsc::channel();
        assert_eq!(worker_failure(&receiver), None);
        sender.send("injected failure".into()).unwrap();
        assert_eq!(
            worker_failure(&receiver).as_deref(),
            Some("injected failure")
        );
        drop(sender);
        assert_eq!(
            worker_failure(&receiver).as_deref(),
            Some("controller worker exited unexpectedly")
        );
    }

    #[test]
    fn edit_progress_preserves_order_and_rejects_full_disconnected_or_stale_updates() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let mut progress = EditProgress::default();
        progress.submit(&sender, vec![fake_edit(true)]).unwrap();
        assert!(!progress.ready());
        assert!(!progress.observe(0));
        assert!(progress.submit(&sender, vec![fake_edit(false)]).is_err());
        let (first, edits) = receiver.try_recv().unwrap();
        let mut controller = FakeService::default();
        controller.apply(edits).unwrap();
        assert!(progress.observe(first));
        progress.submit(&sender, vec![fake_edit(false)]).unwrap();
        let (second, edits) = receiver.try_recv().unwrap();
        controller.apply(edits).unwrap();
        assert!(progress.observe(second));
        assert_eq!(controller.committed, vec![vec![true], vec![true, false]]);

        sender.try_send((99, vec![fake_edit(true)])).unwrap();
        assert!(progress.submit(&sender, vec![fake_edit(true)]).is_err());
        assert_eq!(progress.submitted, second);
        drop(receiver);
        assert!(progress.submit(&sender, vec![fake_edit(false)]).is_err());
        progress.submitted = u64::MAX;
        progress.applied = u64::MAX;
        assert!(progress.submit(&sender, vec![fake_edit(false)]).is_err());
    }

    #[test]
    fn rejected_edit_batch_cannot_commit_partial_state_or_run_following_edits() {
        let mut controller = FakeService::default();
        let edits: Vec<Command<FakeService>> = vec![
            fake_edit(true),
            Box::new(|_| Err("invalid native value".into())),
            fake_edit(false),
        ];
        assert!(controller.apply(edits).is_err());
        assert_eq!(controller.desired, vec![true]);
        assert!(controller.committed.is_empty());
        let oversized = (0..=editor::EDIT_LIMIT).map(|_| fake_edit(false)).collect();
        assert!(controller.apply(oversized).is_err());
        assert_eq!(controller.desired, vec![true]);
    }

    #[test]
    fn edit_failure_closes_worker_without_display_consumption() {
        let worker = spawn_service_worker(FakeService::default());
        worker
            .edits
            .try_send((1, vec![Box::new(|_| Err("edit rejected".into()))]))
            .unwrap();
        assert_eq!(
            worker.failure.recv_timeout(Duration::from_secs(2)).unwrap(),
            "edit rejected"
        );
        let controller = worker.stop().unwrap();
        assert_eq!(controller.closed, 1);
        assert!(controller.committed.is_empty());
    }

    #[test]
    fn stop_discards_queued_input_before_another_service_cycle() {
        let worker = spawn_service_worker(FakeService::default());
        let (entered, waiting) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        worker
            .edits
            .try_send((
                1,
                vec![Box::new(move |c| {
                    entered.send(()).unwrap();
                    resume.recv_timeout(Duration::from_secs(2)).unwrap();
                    c.desired.push(true);
                    Ok(())
                })],
            ))
            .unwrap();
        waiting.recv_timeout(Duration::from_secs(2)).unwrap();
        worker.edits.try_send((2, vec![fake_edit(false)])).unwrap();
        worker.stop.send(()).unwrap();
        release.send(()).unwrap();
        let controller = worker.stop().unwrap();
        assert_eq!(controller.desired, vec![true]);
        assert_eq!(controller.closed, 1);
    }

    #[test]
    fn independent_service_cycles_preserve_motion_cadence_and_short_deadlines() {
        let mut controller = FakeService {
            deadline: Some(Duration::from_micros(500)),
            ..Default::default()
        };
        let mut next_motion = Duration::ZERO;
        let mut logs = Vec::new();
        let mut indicators = ReverseIndicators::default();
        for now in [0, 500, 1000, 3500, 4000] {
            let delay = service_cycle(
                &mut controller,
                Duration::from_micros(now),
                &mut next_motion,
                &mut logs,
                &mut indicators,
            )
            .unwrap();
            assert_eq!(delay, Duration::from_micros(500));
        }
        assert_eq!(controller.serviced, 5);
        assert_eq!(controller.refreshed, 2);
        controller.deadline = Some(Duration::ZERO);
        assert_eq!(
            service_cycle(
                &mut controller,
                Duration::from_micros(4001),
                &mut next_motion,
                &mut logs,
                &mut indicators
            )
            .unwrap(),
            Duration::ZERO
        );
        assert_eq!(controller.refreshed, 2);
    }

    #[test]
    fn display_backlog_is_bounded_and_retains_latest_indicators() {
        let mut display = WorkerDisplay::default();
        let indicators = ReverseIndicators {
            led: Some([1, 2, 3]),
            ..Default::default()
        };
        for n in 0..1000 {
            publish_display(&mut display, vec![n.to_string()], &indicators);
        }
        assert_eq!(display.logs.len(), OUTPUT_LOG_LIMIT);
        assert_eq!(display.logs.first().unwrap(), "800");
        assert_eq!(display.logs.last().unwrap(), "999");
        assert_eq!(display.indicators.led, Some([1, 2, 3]));
    }

    #[test]
    fn service_gap_history_retains_only_the_latest_bounded_window() {
        let mut metrics = ServiceMetrics::default();
        let start = Instant::now();
        for sample in 0..(SERVICE_GAP_HISTORY_LIMIT + 100) {
            metrics.record(start + Duration::from_millis(sample as u64 * 4));
        }
        let history = metrics.gap_history.lock().unwrap();
        assert_eq!(history.len(), SERVICE_GAP_HISTORY_LIMIT);
        assert_eq!(
            history.front().unwrap().0,
            start + Duration::from_millis(400)
        );
        assert_eq!(
            history.back().unwrap().0,
            start + Duration::from_millis((SERVICE_GAP_HISTORY_LIMIT + 99) as u64 * 4)
        );
    }

    #[test]
    fn service_gap_percentiles_refresh_on_a_bounded_ui_cadence() {
        let mut metrics = ServiceMetrics::default();
        let start = Instant::now();
        for sample in 0..10 {
            metrics.record(start + Duration::from_millis(sample * 4));
        }
        let mut cache = ServiceGapPercentileCache::default();
        cache.get(7, &metrics, 0, start);
        assert_eq!(cache.updated_at, Some(start));
        cache.get(7, &metrics, 0, start + Duration::from_millis(100));
        assert_eq!(cache.updated_at, Some(start));
        cache.get(7, &metrics, 0, start + SERVICE_GAP_PERCENTILE_REFRESH);
        assert_eq!(
            cache.updated_at,
            Some(start + SERVICE_GAP_PERCENTILE_REFRESH)
        );
        cache.get(8, &metrics, 0, start + Duration::from_millis(300));
        assert_eq!(cache.controller_id, Some(8));
        cache.get(8, &metrics, 10, start + Duration::from_millis(301));
        assert_eq!(cache.period_seconds, 10);
    }

    #[test]
    fn worker_services_without_ui_and_stops_while_display_is_locked() {
        let (sender, receiver) = mpsc::channel();
        let controller = FakeService {
            progress: Some(sender),
            ..Default::default()
        };
        let worker = spawn_service_worker(controller);
        let display = Arc::clone(&worker.display);
        let guard = display.lock().unwrap();
        for _ in 0..3 {
            receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        }
        let state = worker.stop().unwrap();
        assert!(state.serviced >= 3);
        assert_eq!(state.closed, 1);
        drop(guard);
    }

    #[test]
    fn stalled_discovery_does_not_block_service_removal_or_shutdown() {
        let (discovery_started_tx, discovery_started) = mpsc::sync_channel(1);
        let mut discovery = host_audio::Discovery::with_runner(move |_, generation, expected| {
            discovery_started_tx.send(()).unwrap();
            while generation.load(std::sync::atomic::Ordering::Acquire) == expected {
                thread::sleep(Duration::from_millis(1));
            }
            Err("cancelled fake discovery".into())
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            discovery.poll(audio_lab::HostBackend::PipeWire);
            if discovery_started.try_recv().is_ok() {
                break;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
        let (sender, receiver) = mpsc::channel();
        let worker = spawn_service_worker(FakeService {
            progress: Some(sender),
            ..Default::default()
        });
        for _ in 0..3 {
            receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        }
        assert_eq!(worker.stop().unwrap().closed, 1);
        assert!(
            discovery.result.is_none(),
            "discovery is still stalled during controller removal"
        );
        let before = Instant::now();
        drop(discovery);
        assert!(
            before.elapsed() < Duration::from_secs(2),
            "shutdown cancels discovery"
        );
    }

    #[test]
    fn removing_one_worker_preserves_another_workers_service() {
        let first = FakeService::default();
        let (sender, receiver) = mpsc::channel();
        let second = FakeService {
            progress: Some(sender),
            ..Default::default()
        };
        let first_worker = spawn_service_worker(first);
        let second_worker = spawn_service_worker(second);
        receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        let first = first_worker.stop().unwrap();
        let count = receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        loop {
            if receiver.recv_timeout(Duration::from_secs(2)).unwrap() > count {
                break;
            }
        }
        assert_eq!(first.closed, 1);
        let second = second_worker.stop().unwrap();
        assert_eq!(second.closed, 1);
    }

    #[test]
    fn worker_failure_closes_without_waiting_for_ui_consumption() {
        let controller = FakeService {
            fail: true,
            ..Default::default()
        };
        let worker = spawn_service_worker(controller);
        assert_eq!(
            worker.failure.recv_timeout(Duration::from_secs(2)).unwrap(),
            "injected service failure"
        );
        let state = worker.stop().unwrap();
        assert_eq!(state.serviced, 1);
        assert_eq!(state.closed, 1);
    }

    #[test]
    fn repaint_respects_immediate_and_sub_frame_service_deadlines() {
        for count in [1, 8, 300] {
            for deadline in [
                Duration::ZERO,
                Duration::from_micros(500),
                Duration::from_millis(3),
            ] {
                assert_eq!(service_repaint_interval(count, Some(deadline)), deadline);
            }
            assert_eq!(
                service_repaint_interval(count, Some(Duration::from_secs(1))),
                Duration::from_millis(16)
            );
            assert_eq!(
                service_repaint_interval(count, None),
                Duration::from_millis(16)
            );
        }
        assert_eq!(service_repaint_interval(0, None), Duration::from_millis(50));
    }

    #[test]
    fn motion_worker_uses_the_advertised_250_hz_interval() {
        assert_eq!(motion_worker_interval(), Duration::from_millis(4));
    }

    #[test]
    fn live_controllers_poll_reverse_output_at_the_usb_cadence() {
        assert_eq!(repaint_interval(0), Duration::from_millis(50));
        assert_eq!(repaint_interval(1), Duration::from_millis(16));
        assert_eq!(repaint_interval(8), Duration::from_millis(16));
    }

    #[test]
    fn sidebar_budget_reserves_space_for_list_and_footer_without_overlap() {
        let layout = sidebar_layout_budget(500.0, 50.0, 74.0, 3.0);
        assert!((layout.diagnostic_log - 74.0).abs() < 0.001);
        assert!((layout.footer - 124.0).abs() < 0.001);
        assert!((layout.controller_list - 362.0).abs() < 0.001);
        assert!(
            (layout.controller_list + CONTROLLER_LIST_FRAME_VERTICAL_MARGIN + layout.footer + 6.0
                - 500.0)
                .abs()
                < 0.001
        );

        let constrained = sidebar_layout_budget(90.0, 50.0, 74.0, 3.0);
        assert!((constrained.diagnostic_log - 74.0).abs() < 0.001);
        assert!((constrained.controller_list - CONTROLLER_LIST_MIN_HEIGHT).abs() < 0.001);
    }

    #[test]
    fn name_and_count_fields_identify_their_purpose_on_keyboard_focus() {
        let context = egui::Context::default();
        let mut name = String::new();
        let mut rename = "Existing controller".to_owned();
        let mut count = 1;
        let mut period = 0;
        let mut labels = std::collections::BTreeSet::new();
        for frame in 0..21 {
            let output = context.run(
                egui::RawInput {
                    events: if frame == 0 {
                        vec![]
                    } else {
                        vec![egui::Event::Key {
                            key: egui::Key::Tab,
                            physical_key: None,
                            pressed: frame % 2 == 1,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }]
                    },
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                        draw_name_field(ui, &mut name, [180.0, 22.0], Some("Automatic name"));
                        draw_name_field(ui, &mut rename, [180.0, 22.0], None);
                        create_count_spinbox(ui, &mut count);
                        draw_gap_period(ui, &mut period);
                        let _ = ui.button("Adjacent control");
                    });
                },
            );
            labels.extend(
                output
                    .platform_output
                    .events
                    .iter()
                    .filter_map(|event| event.widget_info().label.clone()),
            );
        }
        for label in [
            "Optional controller name",
            "Controller name",
            "Controller count",
            "Gap measurement period (seconds)",
            "Adjacent control",
        ] {
            assert!(labels.contains(label), "missing {label}: {labels:?}");
        }
        assert!(name.is_empty());
        assert_eq!(rename, "Existing controller");
        assert_eq!(count, 1);
        assert_eq!(period, 0);
    }

    #[test]
    fn named_name_field_preserves_keyboard_edit_metadata() {
        let context = egui::Context::default();
        let mut draft = String::new();
        let mut edited = false;
        for frame in 0..5 {
            let events = match frame {
                1 | 2 => vec![egui::Event::Key {
                    key: egui::Key::Tab,
                    physical_key: None,
                    pressed: frame == 1,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                3 => vec![egui::Event::Text("Example controller".into())],
                _ => vec![],
            };
            let output = context.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                        draw_name_field(ui, &mut draft, [180.0, 22.0], Some("Automatic name"));
                    });
                },
            );
            edited |= output.platform_output.events.iter().any(|event| {
                let info = event.widget_info();
                info.label.as_deref() == Some("Optional controller name")
                    && info.current_text_value.as_deref() == Some("Example controller")
                    && info.prev_text_value.as_deref() == Some("")
                    && info.hint_text.as_deref() == Some("Automatic name")
            });
        }
        assert_eq!(draft, "Example controller");
        assert!(
            edited,
            "purpose labels must preserve edit value/history/hint metadata"
        );
    }

    #[test]
    fn output_indicator_status_is_readable_from_keyboard_focus() {
        let context = egui::Context::default();
        let mut visible = false;
        let mut named = false;
        let mut adjacent = false;
        for frame in 0..9 {
            let output = context.run(
                egui::RawInput {
                    events: if frame == 0 {
                        vec![]
                    } else {
                        vec![egui::Event::Key {
                            key: egui::Key::Tab,
                            physical_key: None,
                            pressed: frame % 2 == 1,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }]
                    },
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                        draw_feedback_indicator(ui, "Motors", Color32::DARK_GRAY, "Rumble unknown");
                        adjacent |= ui.button("Adjacent control").has_focus();
                    });
                },
            );
            visible |= output.shapes.iter().any(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) => text.galley.job.text == "Rumble unknown",
                _ => false,
            });
            named |= output
                .platform_output
                .events
                .iter()
                .any(|event| event.widget_info().label.as_deref() == Some("Motors status"));
        }
        assert!(named, "read-only output must identify the focused status");
        assert!(visible, "status text must not require pointer hover");
        assert!(adjacent, "reading output must not trap Tab");
    }

    #[test]
    fn long_diagnostic_is_readable_on_keyboard_focus_and_tab_moves_on() {
        let context = egui::Context::default();
        let message =
            "Complete diagnostic with a technical reason and cleanup outcome. ".repeat(12);
        let mut explained = false;
        let mut named = false;
        let mut adjacent = false;
        for frame in 0..13 {
            let mut adjacent_this_frame = false;
            let output = context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 800.0),
                    )),
                    events: if frame == 0 {
                        vec![]
                    } else {
                        vec![egui::Event::Key {
                            key: egui::Key::Tab,
                            physical_key: None,
                            pressed: frame % 2 == 1,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }]
                    },
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                        ui.set_width(200.0);
                        egui::ScrollArea::vertical()
                            .max_height(70.0)
                            .show(ui, |ui| {
                                draw_diagnostic_entry(ui, &message, Color32::RED);
                            });
                        adjacent_this_frame = ui.button("Adjacent control").has_focus();
                        adjacent |= adjacent_this_frame;
                    });
                },
            );
            named |=
                output.platform_output.events.iter().any(|event| {
                    event.widget_info().label.as_deref() == Some("Diagnostic details")
                });
            let fully_visible = output.shapes.iter().any(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) => {
                    text.galley.job.text == message
                        && text.galley.rect.height() > 70.0
                        && shape
                            .clip_rect
                            .contains_rect(text.galley.rect.translate(text.pos.to_vec2()))
                }
                _ => false,
            });
            explained |= fully_visible;
            if adjacent_this_frame {
                assert!(
                    !fully_visible,
                    "diagnostic popup must dismiss after focus moves on"
                );
            }
        }
        assert!(named, "log entry must be a named keyboard focus target");
        assert!(
            explained,
            "complete message must escape the clipped log viewport"
        );
        assert!(adjacent, "read-only diagnostic must not trap Tab");
    }

    #[test]
    fn diagnostic_log_has_room_for_five_lines() {
        assert!((diagnostic_log_height(14.0) - 74.0).abs() < 0.001);
        assert!((diagnostic_log_scroll_height(74.0) - 70.0).abs() < 0.001);
        assert!(diagnostic_log_scroll_height(2.0).abs() < 0.001);
    }

    #[test]
    fn diagnostic_log_bottom_aligns_without_expanding_short_content() {
        assert!((diagnostic_log_top_padding(70.0, 14.0, 4, 3.0) - 5.0).abs() < 0.001);
        assert!(diagnostic_log_top_padding(70.0, 14.0, 5, 3.0).abs() < 0.001);
        assert!(diagnostic_log_top_padding(70.0, 14.0, 9, 3.0).abs() < 0.001);
    }

    #[test]
    fn advanced_options_are_available_for_every_target() {
        for target in [
            RealizationId::LINUX_UINPUT,
            RealizationId::LINUX_UHID_USB,
            RealizationId::LINUX_DUMMY_HCD_USB_HID,
        ] {
            assert!(advanced_options_available(target));
        }
    }

    #[test]
    #[allow(clippy::too_many_lines)] // One egui frame mirrors the full sidebar layout being measured.
    fn advanced_options_use_their_own_scroll_area_and_expand_with_space() {
        for (screen_height, should_scroll_inside_advanced) in [(600.0, true), (900.0, false)] {
            let context = egui::Context::default();
            let mut sidebar_viewport_height = 0.0;
            let mut sidebar_content_height = 0.0;
            let mut advanced_layout = None;
            let mut audio_creation = audio_lab::CreationAudio::default();
            let mut family = (
                SteamController2026Options::default(),
                sony_device_data::Selections::default(),
                switch_pro_spi::Settings::default(),
            );
            let mut wii = (
                WiiRemoteRevision::Original,
                wii_import::Imports::default(),
                WiiRemoteOptions::default(),
            );
            let _ = context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600.0, screen_height),
                    )),
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                        let output =
                            egui::ScrollArea::both()
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.horizontal_top(|ui| {
                                        ui.vertical(|ui| {
                                            ui.set_width(SIDEBAR_WIDTH);
                                            ui.heading("Add Controller");
                                            ui.separator();
                                            for _ in 0..4 {
                                                ui.add_sized(
                                                    [SIDEBAR_WIDTH, CONTROLLER_ROW_HEIGHT],
                                                    egui::Label::new("Creation option"),
                                                );
                                            }
                                            ui.add_sized(
                                                [SIDEBAR_WIDTH, CONTROLLER_ROW_HEIGHT],
                                                egui::Button::new("Create"),
                                            );
                                            ui.add_sized(
                                                [SIDEBAR_WIDTH, CONTROLLER_ROW_HEIGHT],
                                                egui::Button::new("Advanced options"),
                                            );
                                            advanced_layout = Some(draw_advanced_options(
                                                ui,
                                                1,
                                                audio_lab::default_creation_target(),
                                                Kind::DualSense,
                                                &mut audio_creation,
                                                (&mut family.0, &mut family.1, &mut family.2),
                                                (&mut wii.0, &mut wii.1, &mut wii.2),
                                            ));
                                            ui.add_sized(
                                                [SIDEBAR_WIDTH, 1.0],
                                                egui::Separator::default(),
                                            );
                                            ui.add_sized(
                                                [SIDEBAR_WIDTH, CONTROLLER_ROW_HEIGHT],
                                                egui::Label::new("Controller labels"),
                                            );
                                            ui.allocate_space(Vec2::new(
                                                SIDEBAR_WIDTH,
                                                CONTROLLER_LIST_MIN_HEIGHT
                                                    + CONTROLLER_LIST_FRAME_VERTICAL_MARGIN,
                                            ));
                                            let footer_height = (CONTROLLER_ROW_HEIGHT * 2.0)
                                                + 1.0
                                                + HEALTH_BOTTOM_PADDING
                                                + diagnostic_log_height(
                                                    ui.text_style_height(&egui::TextStyle::Body),
                                                );
                                            ui.allocate_space(Vec2::new(
                                                SIDEBAR_WIDTH,
                                                footer_height,
                                            ));
                                        });
                                        ui.vertical(|ui| {
                                            ui.set_min_width(360.0);
                                            ui.label("Controller panel");
                                        });
                                    });
                                });
                        sidebar_viewport_height = output.inner_rect.height();
                        sidebar_content_height = output.content_size.y;
                    });
                },
            );
            let advanced_layout = advanced_layout.expect("advanced menu was drawn");
            assert!(
                sidebar_content_height <= sidebar_viewport_height + 1.0,
                "screen height: {screen_height}; sidebar content: {sidebar_content_height}; viewport: {sidebar_viewport_height}; advanced: {advanced_layout:?}"
            );
            assert!(advanced_layout.panel_rect.width() <= SIDEBAR_WIDTH + 1.0);
            assert!(advanced_layout.viewport_rect.height() >= ADVANCED_OPTIONS_BODY_HEIGHT);
            assert_eq!(
                advanced_layout.content_height > advanced_layout.viewport_rect.height(),
                should_scroll_inside_advanced,
                "screen height: {screen_height}; layout: {advanced_layout:?}"
            );
        }
    }

    #[test]
    fn dualsense_motion_refresh_is_available_for_uhid_and_dummy_hcd() {
        assert!(dualsense_motion_target(RealizationId::LINUX_UHID_USB));
        assert!(dualsense_motion_target(
            RealizationId::LINUX_DUMMY_HCD_USB_HID
        ));
        assert!(!dualsense_motion_target(RealizationId::LINUX_UINPUT));
        assert!(dualsense_motion_target(
            RealizationId::LINUX_USBIP_USB_AUDIO
        ));
        assert!(motion_refresh_target(RealizationId::LINUX_USBIP_USB_AUDIO));
        assert_eq!(
            dualsense_motion_target_label(RealizationId::LINUX_USBIP_USB_AUDIO),
            "USB/IP HID motion report"
        );
        assert_eq!(
            dualsense_motion_target_label(RealizationId::LINUX_UHID_USB),
            "UHID motion report"
        );
        assert_eq!(
            dualsense_motion_target_label(RealizationId::LINUX_DUMMY_HCD_USB_HID),
            "DummyHcd USB motion report"
        );
    }

    #[test]
    fn motion_refresh_has_the_same_target_contract_for_all_imu_controllers() {
        assert!(motion_refresh_target(RealizationId::LINUX_UHID_USB));
        assert!(motion_refresh_target(
            RealizationId::LINUX_DUMMY_HCD_USB_HID
        ));
        assert!(!motion_refresh_target(RealizationId::LINUX_UINPUT));
    }

    #[test]
    fn provider_failure_status_names_the_closed_controller() {
        assert_eq!(
            status_after_runtime_failure("DualSense 0", "provider closed".into()),
            ControllerLifecycleStatus::ClosedAfterFailure {
                name: "DualSense 0".into(),
                error: "provider closed".into(),
            }
        );
    }

    #[test]
    fn reverse_output_logs_identify_the_controller_context() {
        let mut logs = vec!["ForceFeedback".to_owned(), "HidOutput".to_owned()];
        label_output_logs("DualSense 1 · 007-HID-DUALSENSE", &mut logs);
        assert_eq!(
            logs,
            vec![
                "DualSense 1 · 007-HID-DUALSENSE: ForceFeedback",
                "DualSense 1 · 007-HID-DUALSENSE: HidOutput"
            ]
        );
    }

    #[test]
    fn battery_controls_require_an_exposed_supported_battery() {
        assert!(!battery_controls_are_visible(false, false));
        assert!(!battery_controls_are_visible(false, true));
        assert!(!battery_controls_are_visible(true, false));
        assert!(battery_controls_are_visible(true, true));
    }

    #[test]
    fn battery_percentage_keyboard_controls_are_named_editable_and_disabled_safely() {
        for editable in [true, false] {
            let context = egui::Context::default();
            let mut percentage = 50_u8;
            let mut labels = std::collections::BTreeSet::new();
            let mut changes = Vec::new();
            let mut adjacent = false;
            let key = |key, pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            let frames = [
                vec![],
                vec![key(egui::Key::Tab, true)],
                vec![key(egui::Key::Tab, false)],
                vec![key(egui::Key::ArrowRight, true)],
                vec![key(egui::Key::ArrowRight, false), key(egui::Key::Tab, true)],
                vec![key(egui::Key::Tab, false)],
                vec![key(egui::Key::ArrowUp, true)],
                vec![key(egui::Key::ArrowUp, false), key(egui::Key::Tab, true)],
                vec![key(egui::Key::Tab, false)],
            ];
            for keys in frames {
                let mut did_edit = false;
                let output = context.run(
                    egui::RawInput {
                        events: keys,
                        ..Default::default()
                    },
                    |context| {
                        egui::CentralPanel::default().show(context, |ui| {
                            ui.horizontal(|ui| {
                                did_edit |=
                                    draw_battery_percentage_controls(ui, &mut percentage, editable);
                                adjacent |= ui.button("Adjacent control").has_focus();
                            });
                        });
                    },
                );
                changes.push(did_edit);
                labels.extend(
                    output
                        .platform_output
                        .events
                        .iter()
                        .filter_map(|event| event.widget_info().label.clone()),
                );
            }
            assert!(adjacent, "Tab must leave the battery controls");
            if editable {
                assert!(
                    labels.contains("Battery level"),
                    "slider name missing: {labels:?}"
                );
                assert!(
                    labels.contains("Battery percentage"),
                    "entry name missing: {labels:?}"
                );
                assert_eq!(
                    percentage, 52,
                    "both arrow adjustments must apply exactly once"
                );
                assert_eq!(
                    changes,
                    [false, false, false, true, false, false, true, false, false]
                );
            } else {
                assert_eq!(percentage, 50);
                assert!(changes.iter().all(|did_edit| !did_edit));
                assert!(!labels.contains("Battery level"));
                assert!(!labels.contains("Battery percentage"));
            }
        }
    }

    #[test]
    fn numeric_focus_handles_arrows_on_the_first_frame_after_tab() {
        let context = egui::Context::default();
        let mut percentage = 50_u8;
        let mut values = Vec::new();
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
            vec![
                event(egui::Key::Tab, false),
                event(egui::Key::ArrowRight, true),
            ],
            vec![
                event(egui::Key::ArrowRight, false),
                event(egui::Key::Tab, true),
            ],
            vec![
                event(egui::Key::Tab, false),
                event(egui::Key::ArrowUp, true),
            ],
            vec![
                event(egui::Key::ArrowUp, false),
                event(egui::Key::Tab, true),
            ],
            vec![event(egui::Key::Tab, false)],
        ];
        for keys in frames {
            let _ = context.run(
                egui::RawInput {
                    events: keys,
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                        ui.horizontal(|ui| {
                            draw_battery_percentage_controls(ui, &mut percentage, true);
                            adjacent |= ui.button("Adjacent control").has_focus();
                        });
                    });
                },
            );
            values.push(percentage);
        }
        assert_eq!(values, [50, 50, 51, 51, 52, 52, 52]);
        assert!(adjacent);
    }

    #[test]
    fn sized_battery_slider_uses_native_left_aligned_rail() {
        let ctx = egui::Context::default();
        let mut value = 50_u8;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let slot_left = ui.cursor().left();
                let response = ui.add_sized(
                    [120.0, NAME_INPUT_HEIGHT],
                    egui::Slider::new(&mut value, 0..=100).show_value(false),
                );
                assert!((response.rect.left() - slot_left).abs() < f32::EPSILON);
                assert!((response.rect.width() - ui.spacing().slider_width).abs() < f32::EPSILON);
            });
        });
    }

    #[test]
    fn battery_card_reserves_a_stable_content_footprint() {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let card = card(ui, "Battery", |ui| {
                    ui.set_min_width(BATTERY_CARD_CONTENT_WIDTH);
                    ui.set_min_height(NAME_INPUT_HEIGHT);
                });
                assert!(card.response.rect.width() >= BATTERY_CARD_CONTENT_WIDTH);
                assert!(card.response.rect.height() >= NAME_INPUT_HEIGHT);
            });
        });
    }

    #[test]
    fn service_gap_tail_percentiles_cover_the_requested_observation_window() {
        let start = Instant::now();
        let mut metrics = ServiceMetrics::default();
        metrics.record(start);
        let mut elapsed = 0;
        for milliseconds in 1..=10 {
            elapsed += milliseconds;
            metrics.record(start + Duration::from_millis(elapsed));
        }
        assert_eq!(
            service_gap_percentiles(&metrics, 0),
            Some([
                Duration::from_millis(9),
                Duration::from_millis(10),
                Duration::from_millis(10)
            ])
        );
        assert_eq!(
            service_gap_percentiles(&metrics, 1),
            Some([
                Duration::from_millis(9),
                Duration::from_millis(10),
                Duration::from_millis(10)
            ])
        );
        assert_eq!(format_gap(Duration::from_micros(1_250)), "1.25 ms");
    }

    #[test]
    fn controller_metrics_keep_rendering_while_worker_display_is_locked() {
        let context = egui::Context::default();
        let worker_display = Mutex::new(WorkerDisplay::default());
        let _worker_lock = worker_display.lock().unwrap();
        let cached = ServiceMetrics {
            cycles: 42,
            ..ServiceMetrics::default()
        };
        let mut polling_period_seconds = 0;
        let mut gap_percentiles = ServiceGapPercentileCache::default();
        let mut previous_height: Option<f32> = None;

        for frame in 0..5 {
            let mut metrics_rect = egui::Rect::NOTHING;
            let output = context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(720.0, 240.0),
                    )),
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                        metrics_rect = draw_controller_metrics(
                            ui,
                            1,
                            &cached,
                            &mut polling_period_seconds,
                            &mut gap_percentiles,
                        );
                    });
                },
            );

            assert!(metrics_rect.height() > 0.0);
            assert!(!output.shapes.is_empty());
            if let Some(previous_height) = previous_height.filter(|_| frame > 1) {
                assert!(
                    (metrics_rect.height() - previous_height).abs() < f32::EPSILON,
                    "metrics panel changed height: {previous_height} -> {}",
                    metrics_rect.height()
                );
            }
            previous_height = Some(metrics_rect.height());
        }
    }

    #[test]
    fn controller_subsections_keep_audio_and_recreation_after_statistics() {
        let context = egui::Context::default();
        let mut sections = None;
        let _ = context.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(500.0, 240.0),
                )),
                ..Default::default()
            },
            |context| {
                egui::CentralPanel::default().show(context, |ui| {
                    sections = Some(draw_controller_subsections(
                        ui,
                        true,
                        |_| {},
                        |_| {},
                        |_| {},
                    ));
                });
            },
        );

        assert!(sections.expect("controller subsections should render"));
    }

    #[test]
    fn cached_audio_snapshot_survives_a_busy_worker_frame() {
        let mut cached = Some("live audio".to_owned());
        let worker_audio = Mutex::new(Some("new audio".to_owned()));
        let held = worker_audio.lock().unwrap();
        let busy = worker_audio.try_lock();
        update_cached_snapshot(&mut cached, busy.as_ref().ok().map(|audio| &**audio));
        assert_eq!(cached.as_deref(), Some("live audio"));
        drop(held);

        let available = worker_audio.try_lock();
        update_cached_snapshot(&mut cached, available.as_ref().ok().map(|audio| &**audio));
        assert_eq!(cached.as_deref(), Some("new audio"));

        drop(available);
        *worker_audio.lock().unwrap() = None;
        let no_audio = worker_audio.try_lock();
        update_cached_snapshot(&mut cached, no_audio.as_ref().ok().map(|audio| &**audio));
        assert!(cached.is_none());
    }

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

    #[test]
    fn only_an_open_backend_reports_healthy() {
        assert!(backend_status_is_healthy(ControllerStatus::Open));
        assert!(!backend_status_is_healthy(ControllerStatus::NotOpen));
        assert!(!backend_status_is_healthy(ControllerStatus::Closed));
        assert!(!backend_status_is_healthy(ControllerStatus::Failed));
    }

    #[test]
    fn effect_upload_is_not_playback_and_stop_clears_activity() {
        use virtualgamepad::{ForceFeedbackEffect, ForceFeedbackEvent, RumbleEffect};
        let mut indicators = ReverseIndicators::default();
        let effect = RumbleEffect {
            id: 0,
            strong: 1,
            weak: 2,
            length_ms: 100,
            delay_ms: 0,
            trigger_button: 0,
            trigger_interval_ms: 0,
        };
        indicators.apply_force_feedback(ForceFeedbackEvent::Uploaded {
            request_id: 7,
            effect: ForceFeedbackEffect::Rumble(effect),
            status: 0,
        });
        assert!(!indicators.rumble_active);
        assert!(indicators.rumble_until.is_none());
        indicators.apply_force_feedback(ForceFeedbackEvent::Playback {
            effect,
            repetitions: 1,
        });
        assert!(indicators.rumble_until.is_some());
        indicators.apply_force_feedback(ForceFeedbackEvent::Playback {
            effect,
            repetitions: 0,
        });
        assert!(!indicators.rumble_active);
        assert!(indicators.rumble_until.is_none());
    }

    #[test]
    fn reverse_indicators_start_unknown_until_host_output_is_observed() {
        let mut indicators = ReverseIndicators::default();
        assert!(indicators.led.is_none());
        assert!(indicators.mute_led.is_none());
        assert!(!indicators.rumble_seen);

        indicators.apply_hid_output(None, None, None, Some(false));
        assert_eq!(indicators.mute_led, Some(DualSenseMuteLed::Off));
        assert!(!indicators.rumble_seen);

        indicators.apply_hid_output(Some(0), Some(0), None, None);
        assert!(indicators.rumble_seen);
        assert!(!indicators.rumble_active);
    }

    #[test]
    fn dualsense_led_state_preserves_partial_updates_and_pulse() {
        let mut indicators = ReverseIndicators::default();
        indicators.apply_dualsense_led_output(
            Some(DualSenseMuteLed::Pulse),
            Some(0x15),
            Some(true),
            0xa5,
        );
        assert_eq!(indicators.mute_led, Some(DualSenseMuteLed::Pulse));
        assert_eq!(indicators.player_leds, Some(0x15));
        assert_eq!(indicators.player_led_instant, Some(true));
        assert_eq!(indicators.led_brightness, Some(0xa5));
        indicators.apply_dualsense_led_output(None, None, None, 0x03);
        assert_eq!(indicators.mute_led, Some(DualSenseMuteLed::Pulse));
        assert_eq!(indicators.player_leds, Some(0x15));
        assert_eq!(indicators.player_led_instant, Some(true));
        assert_eq!(indicators.led_brightness, Some(3));
    }

    #[test]
    fn ds4_rgb_indicator_updates_and_survives_rumble_only_output() {
        let mut indicators = ReverseIndicators::default();
        indicators.apply_hid_output(Some(0), Some(0), Some([32, 64, 128]), None);
        assert_eq!(indicators.led, Some([32, 64, 128]));
        indicators.apply_hid_output(Some(64), Some(128), None, None);
        assert_eq!(indicators.led, Some([32, 64, 128]));
        assert!(indicators.rumble_active);
    }

    #[test]
    fn partial_hid_updates_preserve_unmentioned_motors() {
        let mut indicators = ReverseIndicators::default();
        indicators.apply_hid_output(Some(64), Some(128), None, None);
        let started = indicators.rumble_started;
        indicators.apply_hid_output(None, None, Some([1, 2, 3]), Some(true));
        assert!(
            indicators.rumble_active,
            "LED-only update must preserve rumble"
        );
        assert_eq!(indicators.rumble_started, started);
        indicators.apply_hid_output(Some(0), None, None, None);
        assert!(indicators.rumble_active, "left motor remains active");
        indicators.apply_hid_output(None, Some(0), None, None);
        assert!(!indicators.rumble_active);
        assert_eq!(indicators.led, Some([1, 2, 3]));
        assert_eq!(indicators.mute_led, Some(DualSenseMuteLed::On));
    }

    #[test]
    fn ds4_blink_indicator_preserves_absent_updates_and_accepts_zero() {
        let mut indicators = ReverseIndicators::default();
        assert_eq!(indicators.ds4_blink, None);
        indicators.apply_ds4_blink(Some([6, 7]));
        indicators.apply_ds4_blink(None);
        assert_eq!(indicators.ds4_blink, Some([6, 7]));
        indicators.apply_ds4_blink(Some([0, 0]));
        assert_eq!(indicators.ds4_blink, Some([0, 0]));
    }

    #[test]
    fn rumble_only_dualsense_output_preserves_prior_led_indicators() {
        let mut indicators = ReverseIndicators {
            led: Some([0x11, 0x22, 0x33]),
            mute_led: Some(DualSenseMuteLed::On),
            ..ReverseIndicators::default()
        };
        indicators.apply_hid_output(Some(0x40), Some(0x20), None, None);
        assert_eq!(indicators.led, Some([0x11, 0x22, 0x33]));
        assert_eq!(indicators.mute_led, Some(DualSenseMuteLed::On));
        assert!(indicators.rumble_active);
    }
}
