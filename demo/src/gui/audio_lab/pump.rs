use super::super::audio_topology::{AudioTopology, ControllerFamily};
use super::router::HostSampleRouter;
#[cfg(test)]
use super::AudioRouter;
use super::{default_host_backend, host_devices, HostBackend, HostDevice, RoutingState};
use virtualgamepad::{AudioError, ControllerAudio, PcmFormat, SampleDirection};

#[derive(Clone, Debug)]
pub(in super::super) enum Action {
    FlushPlayback,
    FlushMicrophone,
    Tone(bool),
    Routing(RoutingState),
    RetryRouting,
    RetryDiscovery,
}
#[derive(Clone, Debug)]
pub(in super::super) struct Activity {
    pub playback_frames: u64,
    pub microphone_frames: u64,
    pub discontinuities: u64,
    pub first_playback_frame: Option<u64>,
    pub peak: u16,
    pub microphone_peak: u16,
    pub tone: bool,
    pub routing: RoutingState,
    pub playback_devices: Vec<HostDevice>,
    pub capture_devices: Vec<HostDevice>,
    pub routing_error: Option<String>,
    pub(super) initialized: bool,
    pub(super) pending: Vec<i16>,
    pub(super) accepted_samples: usize,
}
impl Default for Activity {
    fn default() -> Self {
        Self::empty(default_host_backend())
    }
}
impl Activity {
    pub(in super::super) fn initialize_for_family(
        &mut self,
        family: ControllerFamily,
        backend: HostBackend,
    ) {
        if !self.initialized {
            *self = Self::for_family(family, backend);
        }
    }

    fn empty(backend: HostBackend) -> Self {
        Self {
            playback_frames: 0,
            microphone_frames: 0,
            discontinuities: 0,
            first_playback_frame: None,
            peak: 0,
            microphone_peak: 0,
            tone: false,
            routing: RoutingState::for_topology(
                AudioTopology::for_family(ControllerFamily::SwitchPro),
                backend,
            ),
            playback_devices: Vec::new(),
            capture_devices: Vec::new(),
            routing_error: None,
            initialized: false,
            pending: Vec::new(),
            accepted_samples: 0,
        }
    }

    pub fn for_family(family: ControllerFamily, backend: HostBackend) -> Self {
        Self {
            playback_frames: 0,
            microphone_frames: 0,
            discontinuities: 0,
            first_playback_frame: None,
            peak: 0,
            microphone_peak: 0,
            tone: false,
            routing: RoutingState::for_topology(AudioTopology::for_family(family), backend),
            playback_devices: host_devices(backend).to_vec(),
            capture_devices: host_devices(backend).to_vec(),
            routing_error: None,
            initialized: true,
            pending: Vec::new(),
            accepted_samples: 0,
        }
    }
}
// Per cycle: one read and one write, each at most 512 complete frames.
pub(super) const FRAMES: usize = 512;
pub(super) struct ReadObservation {
    pub(super) first_frame: u64,
    pub(super) frames: usize,
    pub(super) discontinuity: bool,
}
pub(super) trait SampleIo {
    fn read(&mut self, samples: &mut [i16]) -> Result<ReadObservation, AudioError>;
    fn write(&mut self, samples: &[i16]) -> Result<usize, AudioError>;
    fn flush(&mut self, direction: SampleDirection) -> Result<(), AudioError>;
}
impl SampleIo for ControllerAudio {
    fn read(&mut self, samples: &mut [i16]) -> Result<ReadObservation, AudioError> {
        self.read_playback(samples).map(|read| ReadObservation {
            first_frame: read.first_frame,
            frames: read.frames,
            discontinuity: read.discontinuity,
        })
    }
    fn write(&mut self, samples: &[i16]) -> Result<usize, AudioError> {
        self.write_microphone(samples)
    }
    fn flush(&mut self, direction: SampleDirection) -> Result<(), AudioError> {
        match direction {
            SampleDirection::HostToController => self.flush_playback(),
            SampleDirection::ControllerToHost => self.flush_microphone(),
            _ => Err(AudioError::Unsupported),
        }
    }
}
impl Activity {
    pub(super) fn apply<I: SampleIo>(
        &mut self,
        io: &mut I,
        action: Action,
    ) -> Result<(), AudioError> {
        match action {
            Action::FlushPlayback => io.flush(SampleDirection::HostToController),
            Action::FlushMicrophone => {
                io.flush(SampleDirection::ControllerToHost)?;
                self.pending.clear();
                self.accepted_samples = 0;
                Ok(())
            }
            Action::Tone(enabled) => {
                // Stop discards unaccepted samples and queued microphone audio.
                if !enabled {
                    io.flush(SampleDirection::ControllerToHost)?;
                }
                self.tone = enabled;
                self.pending.clear();
                self.accepted_samples = 0;
                Ok(())
            }
            Action::Routing(routing) => {
                self.routing = routing;
                Ok(())
            }
            Action::RetryRouting | Action::RetryDiscovery => Ok(()),
        }
    }
    #[allow(clippy::too_many_lines)]
    pub(super) fn tick<I: SampleIo, R: HostSampleRouter>(
        &mut self,
        io: &mut I,
        router: &R,
        playback: Option<&PcmFormat>,
        microphone: Option<&PcmFormat>,
    ) -> Result<(), AudioError> {
        // Values are the most recent serviced batch, never stale maxima.
        self.peak = 0;
        self.microphone_peak = 0;
        if let Some(format) = playback {
            let channels = format.channels().len();
            let mut buffer = vec![0; FRAMES * channels];
            let read = io.read(&mut buffer)?;
            if read.frames != 0 {
                self.first_playback_frame = Some(read.first_frame);
            }
            self.playback_frames = self.playback_frames.saturating_add(read.frames as u64);
            self.discontinuities = self
                .discontinuities
                .saturating_add(u64::from(read.discontinuity));
            self.peak = buffer[..read.frames * channels]
                .iter()
                .map(|n| n.unsigned_abs())
                .max()
                .unwrap_or(0);
            let source = &buffer[..read.frames * channels];
            for route in &mut self.routing.outputs {
                if !route.enabled {
                    route.peak.fill(0);
                    continue;
                }
                let mut samples = vec![0; read.frames * route.channels];
                let mappings: Vec<_> = route
                    .source_channels
                    .iter()
                    .enumerate()
                    .map(
                        |(destination, source)| super::super::audio_topology::ChannelRoute {
                            source: *source,
                            destination,
                        },
                    )
                    .collect();
                super::super::audio_topology::apply_channel_routes(
                    source,
                    channels,
                    &mut samples,
                    route.channels,
                    &mappings,
                );
                route.peak = (0..route.channels)
                    .map(|channel| {
                        samples
                            .iter()
                            .skip(channel)
                            .step_by(route.channels)
                            .map(|sample| sample.unsigned_abs())
                            .max()
                            .unwrap_or(0)
                    })
                    .collect();
                if !samples.is_empty() {
                    let _ = router.output(&route.id, &samples, route.channels);
                }
            }
        }
        if let Some(format) = microphone {
            let channels = format.channels().len();
            let mut microphone_samples = Vec::<i16>::new();
            let mut has_input = false;
            for route in &mut self.routing.inputs {
                if !route.enabled {
                    route.peak.fill(0);
                    continue;
                }
                let Some(source) = router.input(&route.id, route.source_channels) else {
                    continue;
                };
                let source_channels = route.source_channels.clamp(1, 32);
                let samples = (source.len() / source_channels).min(FRAMES) * channels;
                microphone_samples.resize(microphone_samples.len().max(samples), 0);
                let mappings: Vec<_> = route
                    .target_channels
                    .iter()
                    .copied()
                    .enumerate()
                    .map(
                        |(source, destination)| super::super::audio_topology::ChannelRoute {
                            source: destination.map(|_| source),
                            destination: destination.unwrap_or(0),
                        },
                    )
                    .collect();
                route.peak = super::super::audio_topology::mix_channel_routes(
                    &source,
                    source_channels,
                    &mut microphone_samples,
                    channels,
                    &mappings,
                );
                has_input |= route
                    .target_channels
                    .iter()
                    .flatten()
                    .any(|destination| *destination < channels);
            }
            if self.tone {
                microphone_samples.resize(FRAMES * channels, 0);
                for frame in 0..FRAMES {
                    let position = self.microphone_frames.saturating_add(frame as u64);
                    let sample =
                        if (position.saturating_mul(880) / u64::from(format.sample_rate_hz())) % 2
                            == 0
                        {
                            1024
                        } else {
                            -1024
                        };
                    for channel in 0..channels {
                        let destination = &mut microphone_samples[frame * channels + channel];
                        *destination = destination.saturating_add(sample);
                    }
                }
                has_input = true;
            }
            if self.pending.is_empty() && has_input {
                self.pending = microphone_samples;
            }
            if !self.pending.is_empty() {
                let frames = io.write(&self.pending[self.accepted_samples..])?;
                let accepted_end = self.accepted_samples + frames * channels;
                self.microphone_peak = self.pending[self.accepted_samples..accepted_end]
                    .iter()
                    .map(|sample| sample.unsigned_abs())
                    .max()
                    .unwrap_or(0);
                self.microphone_frames = self.microphone_frames.saturating_add(frames as u64);
                self.accepted_samples = accepted_end;
                if self.accepted_samples == self.pending.len() {
                    self.pending.clear();
                    self.accepted_samples = 0;
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn tick_without_routes<I: SampleIo>(
        &mut self,
        io: &mut I,
        playback: Option<&PcmFormat>,
        microphone: Option<&PcmFormat>,
    ) -> Result<(), AudioError> {
        self.tick(io, &AudioRouter::default(), playback, microphone)
    }
}
