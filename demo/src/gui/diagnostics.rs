use super::editor::ControllerView;
use super::families::Kind;
use super::input_clusters::card;
use super::service::{SERVICE_GAP_HISTORY_LIMIT, ServiceGapPercentileCache, ServiceMetrics};
use super::{BATTERY_CARD_CONTENT_WIDTH, NAME_INPUT_HEIGHT, ReverseIndicators};
use eframe::egui::{self, Color32, Pos2, Sense, Stroke, Vec2};
use std::time::{Duration, Instant};
use virtualgamepad::{BatteryLevel, DualSenseMuteLed, RealizationId};

pub(super) fn draw_gap_period(ui: &mut egui::Ui, seconds: &mut u32) -> egui::Response {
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

pub(super) fn draw_diagnostic_entry(
    ui: &mut egui::Ui,
    message: &str,
    color: Color32,
) -> egui::Response {
    let response = ui.add(
        egui::Label::new(egui::RichText::new(message).color(color))
            .sense(Sense::focusable_noninteractive()),
    );
    show_readonly_details(ui, &response, "Diagnostic details", message);
    response
}

pub(super) fn draw_controller_metrics(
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

pub(super) fn boxed_metric_output(ui: &mut egui::Ui, value: impl std::fmt::Display) {
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::symmetric(4, 2))
        .show(ui, |ui| {
            ui.monospace(value.to_string());
        });
}

pub(super) fn format_gap(gap: Duration) -> String {
    format!("{:.2} ms", gap.as_secs_f64() * 1000.0)
}

pub(super) fn draw_controller_output_cards(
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

pub(super) fn wide_card<R>(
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

pub(super) fn wide_card_with_heading<R>(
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

pub(super) fn draw_feedback_indicator(
    ui: &mut egui::Ui,
    label: &str,
    color: Color32,
    tooltip: &str,
) {
    ui.label(format!("{label}:"));
    let (rect, response) =
        ui.allocate_exact_size(Vec2::splat(14.0), Sense::focusable_noninteractive());
    ui.painter().circle_filled(rect.center(), 5.0, color);
    show_readonly_details(ui, &response, &format!("{label} status"), tooltip);
}

pub(super) fn draw_battery_emulation(ui: &mut egui::Ui, view: &mut ControllerView, editable: bool) {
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

pub(super) fn draw_battery_percentage_controls(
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

pub(super) const fn battery_controls_are_visible(supported: bool, exposed: bool) -> bool {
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

pub(super) fn draw_reverse_output_log(ui: &mut egui::Ui, output_log: &mut Vec<String>) {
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
