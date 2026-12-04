use super::super::audio_topology::{AudioTopology, JackDevice};
use super::{HostDevice, InputRoute, OutputRoute, RoutingState};
use eframe::egui;

const AUDIO_DEVICE_SELECTOR_WIDTH: f32 = 135.0;
const JACK_DEVICE_SELECTOR_WIDTH: f32 = 210.0;
const AUDIO_VU_WIDTH: f32 = 120.0;

fn draw_device_selector_sized(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    selected: &mut String,
    devices: &[HostDevice],
    width: f32,
) -> bool {
    let selected_label = devices
        .iter()
        .find(|device| device.id == *selected)
        .map_or("Device unavailable", |device| device.label.as_str());
    let width = width.min(ui.available_width());
    let mut changed = false;
    ui.allocate_ui(egui::vec2(width, ui.spacing().interact_size.y), |ui| {
        egui::ComboBox::from_id_salt(id)
            .selected_text(selected_label)
            .wrap_mode(egui::TextWrapMode::Truncate)
            .width(width)
            .show_ui(ui, |ui| {
                for device in devices {
                    changed |= ui
                        .selectable_value(selected, device.id.clone(), &device.label)
                        .changed();
                }
            });
    });
    changed
}

#[allow(clippy::too_many_lines)]
pub(in super::super) fn draw_output_routes(
    ui: &mut egui::Ui,
    routing: &mut RoutingState,
    devices: &[HostDevice],
    playback_channel_labels: &[String],
) -> bool {
    let mut changed = false;
    let topology = routing_topology(routing);

    for route in routing
        .outputs
        .iter_mut()
        .filter(|route| route.id == "onboard-speaker")
    {
        route.enabled = true;
        changed |= draw_output_route_channels(ui, route, devices, playback_channel_labels);
    }

    if let Some(connector) = routing.jack_connector {
        if routing
            .outputs
            .iter()
            .any(|route| route.id == "onboard-speaker")
        {
            ui.separator();
        }
        let selected_device = routing.jack_connected.then_some(routing.jack_device);
        let mut next_device = selected_device;
        let mut next_manual_control = routing
            .outputs
            .iter()
            .find(|route| route.id == "jack-output")
            .is_some_and(|route| route.manual_channel_control);
        ui.horizontal(|ui| {
            ui.label(format!("{} mm jack", connector.millimeters()));
            let width = JACK_DEVICE_SELECTOR_WIDTH.min(ui.available_width());
            ui.allocate_ui(egui::vec2(width, ui.spacing().interact_size.y), |ui| {
                egui::ComboBox::from_id_salt("jack_device_type")
                    .selected_text(next_device.map_or("Not plugged in", |device| {
                        device.label_for_connector(connector)
                    }))
                    .wrap_mode(egui::TextWrapMode::Truncate)
                    .width(width)
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(&mut next_device, None, "Not plugged in")
                            .changed();
                        for device in JackDevice::ALL {
                            changed |= ui
                                .selectable_value(
                                    &mut next_device,
                                    Some(device),
                                    device.label_for_connector(connector),
                                )
                                .changed();
                        }
                    });
            });
            if next_device.is_some_and(|device| device.output_channels() > 1) {
                changed |= ui
                    .checkbox(&mut next_manual_control, "Override")
                    .on_hover_text(
                        "Allow the paired left and right output channels to use separate devices",
                    )
                    .changed();
            } else {
                next_manual_control = false;
            }
        });
        if next_device != selected_device {
            routing.select_jack_device(next_device, topology);
            changed = true;
        }
        if let Some(route) = routing
            .outputs
            .iter_mut()
            .find(|route| route.id == "jack-output")
            .filter(|route| route.manual_channel_control != next_manual_control)
        {
            route.manual_channel_control = next_manual_control;
            if !next_manual_control {
                for (left, right) in output_stereo_channel_pairs(route, playback_channel_labels) {
                    let selected = route.channel_device_ids[left].clone();
                    route.channel_device_ids[right].clone_from(&selected);
                }
            }
            changed = true;
        }

        if routing.jack_connected {
            for route in routing
                .outputs
                .iter_mut()
                .filter(|route| route.id == "jack-output")
            {
                ui.indent("jack_output_channels", |ui| {
                    changed |=
                        draw_output_route_channels(ui, route, devices, playback_channel_labels);
                });
            }
        }
    }
    changed
}

fn routing_topology(routing: &RoutingState) -> AudioTopology {
    AudioTopology {
        onboard_speaker_channels: routing
            .outputs
            .iter()
            .find(|route| route.id == "onboard-speaker")
            .map_or(0, |route| route.channels),
        onboard_microphone_channels: routing
            .inputs
            .iter()
            .find(|route| route.id == "onboard-microphone")
            .map_or(0, |route| route.target_channels.len()),
        jack: routing.jack_connector,
    }
}

fn output_channel_label(route: &OutputRoute, channel: usize, labels: &[String]) -> String {
    route
        .source_channels
        .get(channel)
        .copied()
        .flatten()
        .and_then(|index| labels.get(index))
        .map_or_else(|| "unmapped".to_owned(), Clone::clone)
}

fn output_stereo_channel_pairs(route: &OutputRoute, labels: &[String]) -> Vec<(usize, usize)> {
    super::super::audio_topology::stereo_channel_pairs(labels)
        .into_iter()
        .filter_map(|(left_source, right_source)| {
            let left = route
                .source_channels
                .iter()
                .position(|source| *source == Some(left_source))?;
            let right = route
                .source_channels
                .iter()
                .position(|source| *source == Some(right_source))?;
            Some((left, right))
        })
        .collect()
}

fn draw_output_route_channels(
    ui: &mut egui::Ui,
    route: &mut OutputRoute,
    devices: &[HostDevice],
    labels: &[String],
) -> bool {
    route
        .channel_device_ids
        .resize(route.channels, "default".into());
    let pairs = output_stereo_channel_pairs(route, labels);
    let mut changed = false;

    if !route.manual_channel_control {
        for &(left, right) in &pairs {
            if route.channel_device_ids[left] != route.channel_device_ids[right] {
                let selected = route.channel_device_ids[left].clone();
                route.channel_device_ids[right].clone_from(&selected);
                changed = true;
            }
        }
    }

    for channel in 0..route.channels {
        let paired_with = pairs.iter().find_map(|&(left, right)| {
            if channel == left {
                Some((right, true))
            } else if channel == right {
                Some((left, false))
            } else {
                None
            }
        });
        let is_leader = paired_with.is_some_and(|(_, leader)| leader);
        let is_secondary = paired_with.is_some_and(|(_, leader)| !leader);
        let source = output_channel_label(route, channel, labels);
        let mut device_changed = false;
        ui.horizontal(|ui| {
            let label = if route.id == "onboard-speaker" {
                format!("Onboard speaker ({source}):")
            } else {
                format!("Channel {} ({source}):", channel + 1)
            };
            ui.add_sized(
                [170.0, ui.spacing().interact_size.y],
                egui::Label::new(label).truncate(),
            );
            ui.add_enabled_ui(route.manual_channel_control || !is_secondary, |ui| {
                device_changed = draw_device_selector_sized(
                    ui,
                    (route.id.as_str(), channel),
                    &mut route.channel_device_ids[channel],
                    devices,
                    AUDIO_DEVICE_SELECTOR_WIDTH,
                );
            });
            let meter_width = ui.available_width().clamp(0.0, AUDIO_VU_WIDTH);
            ui.add_sized(
                [meter_width, ui.spacing().interact_size.y],
                egui::ProgressBar::new(
                    f32::from(route.peak.get(channel).copied().unwrap_or_default())
                        / f32::from(u16::MAX),
                ),
            );
        });
        if device_changed {
            changed = true;
            if !route.manual_channel_control && is_leader {
                if let Some((partner, _)) = paired_with {
                    let selected = route.channel_device_ids[channel].clone();
                    route.channel_device_ids[partner].clone_from(&selected);
                }
            }
        }
    }
    changed
}

pub(in super::super) fn draw_input_routes(
    ui: &mut egui::Ui,
    routing: &mut RoutingState,
    devices: &[HostDevice],
    capture_channel_labels: &[String],
) -> bool {
    let mut changed = false;
    for (index, route) in routing.inputs.iter_mut().enumerate() {
        if index > 0 {
            ui.separator();
        }
        if !route.connected {
            ui.horizontal(|ui| {
                ui.label(&route.label);
                ui.weak("Disconnected");
            });
            continue;
        }
        if route.source_channels == 1 {
            changed |= draw_compact_input_route(ui, route, devices, capture_channel_labels);
        } else {
            changed |= draw_multichannel_input_route(ui, route, devices, capture_channel_labels);
        }
    }
    changed
}

pub(super) fn input_stereo_channel_pairs(
    route: &InputRoute,
    labels: &[String],
) -> Vec<(usize, usize)> {
    if labels.is_empty() {
        return (0..route.source_channels)
            .step_by(2)
            .filter_map(|left| (left + 1 < route.source_channels).then_some((left, left + 1)))
            .collect();
    }
    super::super::audio_topology::stereo_channel_pairs(labels)
        .into_iter()
        .filter_map(|(left_source, right_source)| {
            let left = route
                .target_channels
                .iter()
                .position(|source| *source == Some(left_source))?;
            let right = route
                .target_channels
                .iter()
                .position(|source| *source == Some(right_source))?;
            Some((left, right))
        })
        .collect()
}

fn sync_input_stereo_channels(route: &mut InputRoute, pairs: &[(usize, usize)]) -> bool {
    let mut changed = false;
    if !route.manual_channel_control {
        for &(left, right) in pairs {
            if route.channel_device_ids[left] != route.channel_device_ids[right] {
                let selected = route.channel_device_ids[left].clone();
                route.channel_device_ids[right].clone_from(&selected);
                changed = true;
            }
        }
    }
    changed
}

fn draw_compact_input_route(
    ui: &mut egui::Ui,
    route: &mut InputRoute,
    devices: &[HostDevice],
    capture_channel_labels: &[String],
) -> bool {
    let mut changed = false;
    let peak = route.peak.first().copied().unwrap_or_default();
    ui.horizontal(|ui| {
        ui.add_sized(
            [120.0, ui.spacing().interact_size.y],
            egui::Label::new(format!(
                "{} ({}):",
                route.label,
                input_channel_label(route, 0, capture_channel_labels)
            ))
                .truncate(),
        );
        changed |= ui
            .checkbox(&mut route.enabled, "Enabled")
            .on_hover_text(
                "The emulated microphone is always present. Enable this to forward samples from the selected host input to it.",
            )
            .changed();
        changed |= draw_device_selector_sized(
            ui,
            (&route.id, "host-input"),
            &mut route.channel_device_ids[0],
            devices,
            105.0,
        );
        let width = ui.available_width().clamp(0.0, 100.0);
        ui.add_sized(
            [width, ui.spacing().interact_size.y],
            egui::ProgressBar::new(f32::from(peak) / f32::from(u16::MAX)),
        );
    });
    changed
}

fn draw_multichannel_input_route(
    ui: &mut egui::Ui,
    route: &mut InputRoute,
    devices: &[HostDevice],
    capture_channel_labels: &[String],
) -> bool {
    let pairs = input_stereo_channel_pairs(route, capture_channel_labels);
    let mut changed = sync_input_stereo_channels(route, &pairs);
    let was_manual = route.manual_channel_control;
    ui.horizontal(|ui| {
        ui.label(&route.label);
        changed |= ui
            .checkbox(&mut route.enabled, "Enabled")
            .on_hover_text(
                "The emulated microphone is always present. Enable this to forward samples from the selected host input to it.",
            )
            .changed();
        if !pairs.is_empty() {
            changed |= ui
                .checkbox(&mut route.manual_channel_control, "Override")
                .on_hover_text(
                    "Allow paired microphone channels to use separate host input devices",
                )
                .changed();
        }
    });
    if was_manual && !route.manual_channel_control {
        changed |= sync_input_stereo_channels(route, &pairs);
    }
    for channel in 0..route.source_channels {
        let paired_with = pairs.iter().find_map(|&(left, right)| {
            if channel == left {
                Some((right, true))
            } else if channel == right {
                Some((left, false))
            } else {
                None
            }
        });
        let is_leader = paired_with.is_some_and(|(_, leader)| leader);
        let is_secondary = paired_with.is_some_and(|(_, leader)| !leader);
        let mut device_changed = false;
        ui.horizontal(|ui| {
            ui.add_sized(
                [170.0, ui.spacing().interact_size.y],
                egui::Label::new(format!(
                    "Channel {} ({}):",
                    channel + 1,
                    input_channel_label(route, channel, capture_channel_labels)
                ))
                .truncate(),
            );
            ui.add_enabled_ui(route.manual_channel_control || !is_secondary, |ui| {
                device_changed = draw_device_selector_sized(
                    ui,
                    (&route.id, "host-input", channel),
                    &mut route.channel_device_ids[channel],
                    devices,
                    AUDIO_DEVICE_SELECTOR_WIDTH,
                );
            });
            let peak = route.peak.get(channel).copied().unwrap_or_default();
            let width = ui.available_width().clamp(0.0, AUDIO_VU_WIDTH);
            ui.add_sized(
                [width, ui.spacing().interact_size.y],
                egui::ProgressBar::new(f32::from(peak) / f32::from(u16::MAX)),
            );
        });
        if device_changed {
            changed = true;
            if !route.manual_channel_control && is_leader {
                if let Some((partner, _)) = paired_with {
                    let selected = route.channel_device_ids[channel].clone();
                    route.channel_device_ids[partner].clone_from(&selected);
                }
            }
        }
    }
    changed
}

fn input_channel_label<'a>(route: &InputRoute, channel: usize, labels: &'a [String]) -> &'a str {
    route
        .target_channels
        .get(channel)
        .copied()
        .flatten()
        .and_then(|index| labels.get(index))
        .map_or("unmapped", String::as_str)
}
