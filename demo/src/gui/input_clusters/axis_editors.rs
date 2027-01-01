use super::{InputEvent, InputUiState, apply_scale, axis_pad, card, hold_card};
use crate::gui::native_editor::MotionView;
use eframe::egui;
use virtualgamepad::{ExtraAxisInput, InputAxisRange, InputControlId, InputScale};

pub(in crate::gui) fn draw_motion(
    ui: &mut egui::Ui,
    input: &MotionView,
    gyroscope: [i32; 3],
    accelerometer: [i32; 3],
    state: &mut InputUiState,
    events: &mut Vec<InputEvent>,
) {
    hold_card(ui, input.title, input.id, state, |ui, state, released| {
        ui.small("Simulated motion: Hold keeps values; otherwise release resets.")
                .on_hover_text("The sliders inject virtual sensor values. Releasing a keyboard adjustment or leaving the slider resets momentary input to the demo's neutral value; this does not model a physical controller's resting sensor readings.");
        let gyro_sensor = input.gyroscope.unwrap_or(input.accelerometer);
        let mut gyro = unscale_vector(gyroscope, gyro_sensor.scale);
        let mut accel = unscale_vector(accelerometer, input.accelerometer.scale);
        let mut changed = false;
        let hold = state.held(input.id);
        let mut interaction_finished = false;
        if let Some(sensor) = input.gyroscope {
            if !sensor.enabled {
                ui.label("needs MotionPlus");
            }
            ui.add_enabled_ui(sensor.enabled, |ui| {
                for (label, value) in ["Gyro X", "Gyro Y", "Gyro Z"].into_iter().zip(&mut gyro) {
                    let response = ui.add(
                        egui::Slider::new(
                            value,
                            gyro_sensor.range.minimum..=gyro_sensor.range.maximum,
                        )
                        .text(label),
                    );
                    changed |= response.changed();
                    interaction_finished |= momentary_axis_interaction_finished(ui, &response);
                }
            });
        }
        for (label, value) in ["Accel X", "Accel Y", "Accel Z"]
            .into_iter()
            .zip(&mut accel)
        {
            let response = ui.add(
                egui::Slider::new(
                    value,
                    input.accelerometer.range.minimum..=input.accelerometer.range.maximum,
                )
                .text(label),
            );
            changed |= response.changed();
            interaction_finished |= momentary_axis_interaction_finished(ui, &response);
        }
        if motion_should_neutralize(released, hold, interaction_finished) {
            gyro = [gyro_sensor.range.neutral; 3];
            accel = [input.accelerometer.range.neutral; 3];
            changed = true;
        }
        if changed {
            events.push(InputEvent::Motion {
                id: input.id,
                gyroscope: scale_vector(gyro, gyro_sensor.scale, gyro_sensor.range),
                accelerometer: scale_vector(
                    accel,
                    input.accelerometer.scale,
                    input.accelerometer.range,
                ),
            });
        }
    });
}

pub(super) fn momentary_axis_interaction_finished(
    ui: &egui::Ui,
    response: &egui::Response,
) -> bool {
    // egui's lost_focus edge can be consumed before the next draw when a
    // containing view surrenders focus. Retain our own previous-frame evidence.
    let focused = response.has_focus() && ui.is_enabled();
    let lost_focus = ui.data_mut(|data| {
        let id = response.id.with("momentary-axis-keyboard-focus");
        let previous = data.get_temp::<bool>(id).unwrap_or(false);
        data.insert_temp(id, focused);
        previous && !focused
    });
    lost_focus
        || response.drag_stopped()
        || response.clicked()
        || response.lost_focus()
        || (response.has_focus()
            && ui.input(|input| {
                input.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::ArrowLeft
                                | egui::Key::ArrowRight
                                | egui::Key::ArrowUp
                                | egui::Key::ArrowDown,
                            pressed: false,
                            ..
                        }
                    )
                })
            }))
}

pub(super) fn emit_axis_slider(
    ui: &egui::Ui,
    response: &egui::Response,
    id: InputControlId,
    range: InputAxisRange,
    value: i32,
    held: bool,
    events: &mut Vec<InputEvent>,
) {
    let finished = momentary_axis_interaction_finished(ui, response);
    if response.changed() {
        events.push(InputEvent::Axis1 { id, value });
    }
    if !held && finished {
        events.push(InputEvent::Axis1 {
            id,
            value: range.neutral,
        });
    }
}

pub(super) fn motion_should_neutralize(
    released: bool,
    hold: bool,
    interaction_finished: bool,
) -> bool {
    released || (!hold && interaction_finished)
}

pub(in crate::gui) fn draw_extra_axis(
    ui: &mut egui::Ui,
    input: &ExtraAxisInput,
    value: (i32, i32),
    events: &mut Vec<InputEvent>,
) {
    match *input {
        ExtraAxisInput::OneDimensional { id, title, range } => {
            card(ui, title, |ui| {
                let mut next = value.0;
                let response = ui.add(egui::Slider::new(&mut next, range.minimum..=range.maximum));
                response.widget_info(|| {
                    egui::WidgetInfo::slider(ui.is_enabled(), f64::from(next), title)
                });
                if response.changed() {
                    events.push(InputEvent::Axis1 { id, value: next });
                }
                let reset = ui.button("Reset");
                reset.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        ui.is_enabled(),
                        format!("Reset {title}"),
                    )
                });
                if reset.clicked() {
                    events.push(InputEvent::Axis1 {
                        id,
                        value: range.neutral,
                    });
                }
            });
        }
        ExtraAxisInput::TwoDimensional { id, title, x, y } => {
            card(ui, title, |ui| {
                let (next, changed) = axis_pad(ui, title, value, x, y, false);
                if changed {
                    events.push(InputEvent::Axis2 {
                        id,
                        x: next.0,
                        y: next.1,
                    });
                }
            });
        }
    }
}

fn scale_vector(values: [i32; 3], scales: [InputScale; 3], range: InputAxisRange) -> [i32; 3] {
    std::array::from_fn(|index| apply_scale(values[index], scales[index], range))
}

fn unscale_vector(values: [i32; 3], scales: [InputScale; 3]) -> [i32; 3] {
    std::array::from_fn(|index| {
        let scale = scales[index];
        if scale.numerator == 0 {
            0
        } else {
            let value = i64::from(values[index]) * i64::from(scale.denominator)
                / i64::from(scale.numerator);
            i32::try_from(value).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
        }
    })
}
