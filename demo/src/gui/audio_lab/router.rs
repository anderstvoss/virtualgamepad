use super::super::audio_topology::{AudioTopology, JackConnector, JackDevice};
use super::HostBackend;
use std::collections::HashMap;

#[derive(Default)]
pub(in super::super) struct AudioRouter {
    pub(super) config: Option<(RoutingState, bool, bool)>,
    pub(super) outputs: HashMap<String, Vec<RoutedOutputPort>>,
    pub(super) inputs: HashMap<String, Vec<RoutedInputPort>>,
    pub(super) last_error: Option<String>,
}

pub(super) struct RoutedOutputPort {
    device_channels: Vec<usize>,
    port: super::super::host_audio::OutputPort,
}

pub(super) struct RoutedInputPort {
    device_channels: Vec<usize>,
    port: super::super::host_audio::InputPort,
}

pub(super) trait HostSampleRouter {
    fn output(&self, id: &str, samples: &[i16], channels: usize) -> bool;
    fn input(&self, id: &str, channels: usize) -> Option<Vec<i16>>;
}

impl HostSampleRouter for AudioRouter {
    fn output(&self, id: &str, samples: &[i16], channels: usize) -> bool {
        self.output(id, samples, channels)
    }

    fn input(&self, id: &str, channels: usize) -> Option<Vec<i16>> {
        self.input(id, channels)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct OutputDeviceGroup {
    pub(super) device_id: String,
    pub(super) channels: Vec<usize>,
}

pub(super) fn group_device_channels(count: usize, ids: &[String]) -> Vec<OutputDeviceGroup> {
    let mut groups: Vec<OutputDeviceGroup> = Vec::new();
    for channel in 0..count {
        let device_id = ids
            .get(channel)
            .cloned()
            .unwrap_or_else(|| "default".into());
        if let Some(group) = groups.iter_mut().find(|group| group.device_id == device_id) {
            group.channels.push(channel);
        } else {
            groups.push(OutputDeviceGroup {
                device_id,
                channels: vec![channel],
            });
        }
    }
    groups
}

pub(super) fn output_device_groups(route: &OutputRoute) -> Vec<OutputDeviceGroup> {
    group_device_channels(route.channels, &route.channel_device_ids)
}

pub(super) fn input_device_groups(route: &InputRoute) -> Vec<OutputDeviceGroup> {
    group_device_channels(route.source_channels, &route.channel_device_ids)
}

pub(super) fn collect_input_channels(
    channels: usize,
    groups: &[(Vec<usize>, Vec<i16>)],
) -> Option<Vec<i16>> {
    if channels == 0 {
        return None;
    }
    let frames = groups.iter().find_map(|(device_channels, samples)| {
        (!device_channels.is_empty()).then_some(samples.len() / device_channels.len())
    })?;
    let mut combined = vec![0; frames * channels];
    let mut copied = false;
    for (device_channels, samples) in groups {
        if device_channels.is_empty() {
            continue;
        }
        let group_frames = (samples.len() / device_channels.len()).min(frames);
        for frame in 0..group_frames {
            for (source_channel, destination_channel) in device_channels.iter().copied().enumerate()
            {
                if destination_channel < channels {
                    combined[frame * channels + destination_channel] =
                        samples[frame * device_channels.len() + source_channel];
                    copied = true;
                }
            }
        }
    }
    copied.then_some(combined)
}

pub(super) fn select_output_channels(
    samples: &[i16],
    source_channels: usize,
    channels: &[usize],
) -> Vec<i16> {
    if source_channels == 0 || channels.is_empty() {
        return Vec::new();
    }
    let frames = samples.len() / source_channels;
    let mut selected = Vec::with_capacity(frames * channels.len());
    for frame in 0..frames {
        for &channel in channels {
            selected.push(
                samples
                    .get(frame * source_channels + channel)
                    .copied()
                    .unwrap_or_default(),
            );
        }
    }
    selected
}

impl AudioRouter {
    pub(super) fn configure(
        &mut self,
        routing: &RoutingState,
        sample_playback: bool,
        sample_capture: bool,
    ) -> Option<String> {
        let config = (routing.configuration(), sample_playback, sample_capture);
        if self.config.as_ref() == Some(&config) {
            return self.last_error.clone();
        }
        self.outputs.clear();
        self.inputs.clear();
        self.config = Some(config);
        if !routing.backend.compiled() {
            self.last_error = Some(format!(
                "{} host routing is not built",
                routing.backend.label()
            ));
            return self.last_error.clone();
        }
        let (allow_playback, allow_capture, mut errors) =
            sample_route_ownership(routing, sample_playback, sample_capture);
        for output in routing
            .outputs
            .iter()
            .filter(|route| route.enabled && allow_playback)
        {
            let mut ports = Vec::new();
            for group in output_device_groups(output) {
                match super::super::host_audio::OutputPort::open(
                    routing.backend,
                    &group.device_id,
                    group.channels.len(),
                ) {
                    Ok(port) => ports.push(RoutedOutputPort {
                        device_channels: group.channels,
                        port,
                    }),
                    Err(error) => errors.push(format!(
                        "{} channels {:?}: {error}",
                        output.label, group.channels
                    )),
                }
            }
            if !ports.is_empty() {
                self.outputs.insert(output.id.clone(), ports);
            }
        }
        for input in routing
            .inputs
            .iter()
            .filter(|route| route.connected && route.enabled && allow_capture)
        {
            let mut ports = Vec::new();
            for group in input_device_groups(input) {
                match super::super::host_audio::InputPort::open(
                    routing.backend,
                    &group.device_id,
                    group.channels.len(),
                ) {
                    Ok(port) => ports.push(RoutedInputPort {
                        device_channels: group.channels,
                        port,
                    }),
                    Err(error) => errors.push(format!(
                        "{} channels {:?}: {error}",
                        input.label, group.channels
                    )),
                }
            }
            if !ports.is_empty() {
                self.inputs.insert(input.id.clone(), ports);
            }
        }
        self.last_error = (!errors.is_empty()).then(|| errors.join("; "));
        self.last_error.clone()
    }

    fn output(&self, id: &str, samples: &[i16], channels: usize) -> bool {
        self.outputs.get(id).is_some_and(|ports| {
            ports.iter().fold(true, |written, route| {
                let selected = select_output_channels(samples, channels, &route.device_channels);
                route.port.write(&selected) && written
            })
        })
    }

    fn input(&self, id: &str, channels: usize) -> Option<Vec<i16>> {
        let ports = self.inputs.get(id)?;
        let mut blocks = Vec::with_capacity(ports.len());
        for route in ports {
            if let Some(samples) = route.port.read_newest() {
                blocks.push((route.device_channels.clone(), samples));
            }
        }
        collect_input_channels(channels, &blocks)
    }

    pub(super) fn error(&self) -> Option<String> {
        let mut errors: Vec<_> =
            self.outputs
                .iter()
                .flat_map(|(id, ports)| {
                    let id = id.clone();
                    ports.iter().filter_map(move |route| {
                        route.port.error().map(|error| {
                            format!("{id} channels {:?}: {error}", route.device_channels)
                        })
                    })
                })
                .chain(self.inputs.iter().flat_map(|(id, ports)| {
                    let id = id.clone();
                    ports.iter().filter_map(move |route| {
                        route.port.error().map(|error| {
                            format!("{id} channels {:?}: {error}", route.device_channels)
                        })
                    })
                }))
                .collect();
        let dropped: u64 = self
            .outputs
            .values()
            .flat_map(|ports| ports.iter())
            .map(|route| route.port.dropped_packets())
            .sum();
        if dropped > 0 {
            errors.push(format!("host playback dropped {dropped} audio blocks"));
        }
        (!errors.is_empty()).then(|| errors.join("; "))
    }

    pub(super) fn reset(&mut self) {
        self.config = None;
    }
}

pub(super) fn sample_route_ownership(
    routing: &RoutingState,
    sample_playback: bool,
    sample_capture: bool,
) -> (bool, bool, Vec<String>) {
    let playback = sample_playback;
    let capture = sample_capture;
    let mut errors = Vec::new();
    if !playback && routing.outputs.iter().any(|route| route.enabled) {
        errors.push(
            "controller owns playback as a native client; sample-based host routing is unavailable"
                .into(),
        );
    }
    if !capture && routing.inputs.iter().any(|route| route.enabled) {
        errors.push(
            "controller owns microphone capture as a native client; sample-based host routing is unavailable"
                .into(),
        );
    }
    (playback, capture, errors)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in super::super) struct InputRoute {
    pub id: String,
    pub label: String,
    pub connected: bool,
    pub enabled: bool,
    pub channel_device_ids: Vec<String>,
    pub manual_channel_control: bool,
    pub source_channels: usize,
    pub target_channels: Vec<Option<usize>>,
    pub peak: Vec<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in super::super) struct OutputRoute {
    pub id: String,
    pub label: String,
    pub channels: usize,
    pub enabled: bool,
    pub channel_device_ids: Vec<String>,
    pub manual_channel_control: bool,
    pub source_channels: Vec<Option<usize>>,
    pub peak: Vec<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in super::super) struct RoutingState {
    pub backend: HostBackend,
    pub jack_connector: Option<JackConnector>,
    pub outputs: Vec<OutputRoute>,
    pub inputs: Vec<InputRoute>,
    pub jack_connected: bool,
    pub jack_device: JackDevice,
}

impl RoutingState {
    pub(super) fn configuration(&self) -> Self {
        let mut config = self.clone();
        // Meter observations change each cycle without changing host streams.
        for route in &mut config.outputs {
            route.peak.clear();
        }
        for route in &mut config.inputs {
            route.peak.clear();
        }
        config
    }

    pub(super) fn for_topology(topology: AudioTopology, backend: HostBackend) -> Self {
        let mut state = Self {
            backend,
            jack_connector: topology.jack,
            outputs: Vec::new(),
            inputs: Vec::new(),
            jack_connected: false,
            jack_device: JackDevice::Headset,
        };
        if topology.onboard_speaker_channels > 0 {
            state.outputs.push(OutputRoute {
                id: "onboard-speaker".into(),
                label: "Built-in speaker".into(),
                channels: topology.onboard_speaker_channels,
                enabled: true,
                channel_device_ids: vec!["default".into(); topology.onboard_speaker_channels],
                manual_channel_control: false,
                source_channels: vec![None; topology.onboard_speaker_channels],
                peak: vec![0; topology.onboard_speaker_channels],
            });
        }
        if topology.onboard_microphone_channels > 0 {
            state.inputs.push(InputRoute {
                id: "onboard-microphone".into(),
                label: "Built-in microphone".into(),
                connected: true,
                enabled: false,
                channel_device_ids: vec!["default".into(); topology.onboard_microphone_channels],
                manual_channel_control: false,
                source_channels: topology.onboard_microphone_channels,
                target_channels: (0..topology.onboard_microphone_channels)
                    .map(Some)
                    .collect(),
                peak: vec![0; topology.onboard_microphone_channels],
            });
        }
        state.set_jack_connected(false, topology);
        state
    }

    pub(super) fn set_jack_connected(&mut self, connected: bool, topology: AudioTopology) {
        self.jack_connected = connected;
        self.outputs.retain(|output| output.id != "jack-output");
        self.inputs.retain(|input| input.id != "jack-microphone");
        if let Some(connector) = topology
            .jack
            .filter(|_| connected && self.jack_device.output_channels() > 0)
        {
            let channels = self.jack_device.output_channels();
            self.outputs.push(OutputRoute {
                id: "jack-output".into(),
                label: format!("{} output", self.jack_device.label_for_connector(connector)),
                channels,
                enabled: true,
                channel_device_ids: vec!["default".into(); channels],
                manual_channel_control: false,
                source_channels: (0..channels).map(Some).collect(),
                peak: vec![0; channels],
            });
        }
        if let Some(connector) = topology.jack {
            let microphone_connected = connected && self.jack_device.input_channels() > 0;
            let channels = if microphone_connected {
                self.jack_device.input_channels()
            } else {
                JackDevice::Headset.input_channels()
            };
            let label = if microphone_connected && self.jack_device == JackDevice::Microphone {
                "Jack microphone".to_owned()
            } else if microphone_connected {
                format!(
                    "{} microphone",
                    self.jack_device.label_for_connector(connector)
                )
            } else {
                format!(
                    "{} microphone",
                    JackDevice::Headset.label_for_connector(connector)
                )
            };
            self.inputs.push(InputRoute {
                id: "jack-microphone".into(),
                label,
                connected: microphone_connected,
                enabled: false,
                channel_device_ids: vec!["default".into(); channels],
                manual_channel_control: false,
                source_channels: channels,
                target_channels: vec![Some(0)],
                peak: vec![0; channels],
            });
        }
        if topology.jack.is_none() {
            self.jack_connected = false;
        }
    }

    pub(super) fn set_jack_device(&mut self, device: JackDevice, topology: AudioTopology) {
        self.jack_device = device;
        self.set_jack_connected(self.jack_connected, topology);
    }

    pub(super) fn select_jack_device(
        &mut self,
        device: Option<JackDevice>,
        topology: AudioTopology,
    ) {
        match device {
            Some(device) => {
                self.set_jack_device(device, topology);
                self.set_jack_connected(true, topology);
            }
            None => self.set_jack_connected(false, topology),
        }
    }
}
