//! Private USB/IP controller and PCM ownership. The privileged broker only
//! selects compiled profiles; this process receives unprivileged session fds.
use crate::{AudioAccess, AudioError, AudioOptions, ControllerError};
use gr_audio_worker::{client::Control, client_pcm::SampleStreams};
use gr_curated_controllers::{
    DualSenseSessionState, DualShock4SessionState, WorkerBridge, Xbox360SessionState,
    usb_personality::{outputs::WorkerOutputs, state::NativeState},
};
use gr_privileged_broker::{audio_client::Client, audio_launch::Profile};
use gr_realization_api::{ProviderDiagnostics, ProviderError, ProviderState, RawReverseEvent};
use gr_usbip::profile::ControllerId;
use std::{
    fs, io,
    marker::PhantomData,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

pub(crate) struct Session<S> {
    control: Arc<Mutex<Control>>,
    broker: Client,
    host_path: PathBuf,
    state: fn(&S) -> NativeState,
    retained: ProviderDiagnostics,
    microphone_silence: Arc<AtomicU64>,
    dropped_outputs: u64,
    _state: PhantomData<S>,
}

/// One root-bridge observation: protocol errors terminate the client and retain
/// the initiating error; only delivered events increment observation accounting.
pub(crate) fn worker_output(
    control: &mut Control,
    retained: &mut ProviderDiagnostics,
) -> Result<Option<RawReverseEvent>, ProviderError> {
    if control.is_closed() && retained.state == ProviderState::Failed {
        if let Some(reason) = &retained.last_error {
            return Err(ProviderError::Read {
                reason: reason.clone(),
            });
        }
    }
    control
        .output()
        .inspect(|event| {
            if event.is_some() {
                retained.reverse_events_drained += 1;
            }
        })
        .map_err(|error| {
            retained.state = ProviderState::Failed;
            retained.last_error = Some(error.to_string());
            ProviderError::Read {
                reason: error.to_string(),
            }
        })
}

impl<S: Send> WorkerBridge<S> for Session<S> {
    fn observed_host_path(&self) -> Option<&Path> {
        Some(&self.host_path)
    }

    fn update(&mut self, state: &S) -> Result<(), ProviderError> {
        let mut control = self
            .control
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        control.update(&(self.state)(state)).map_err(|error| {
            self.retained.write_failures += 1;
            if control.is_closed() {
                self.retained.state = ProviderState::Failed;
            }
            self.retained.last_error = Some(error.to_string());
            ProviderError::Write {
                reason: error.to_string(),
            }
        })?;
        self.retained.frames_sent += 1;
        Ok(())
    }
    fn output(&mut self) -> Result<Option<RawReverseEvent>, ProviderError> {
        worker_output(
            &mut self
                .control
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            &mut self.retained,
        )
    }
    fn refresh_outputs(&mut self) -> Result<(), ProviderError> {
        self.control
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .refresh_outputs()
            .map_err(|error| {
                let reason = error.to_string();
                self.retained.state = ProviderState::Failed;
                self.retained.last_error = Some(reason.clone());
                ProviderError::Read { reason }
            })
    }
    fn retained_outputs(&self) -> Option<WorkerOutputs> {
        self.control
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retained_outputs()
            .cloned()
    }
    fn diagnostics(&mut self) -> ProviderDiagnostics {
        if self.retained.state == ProviderState::Open {
            let mut control = self
                .control
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let result = match control.terminal_error() {
                Some(reason) => Err(io::Error::other(reason)),
                None => control.diagnostics(),
            };
            match result {
                Ok(counters) => {
                    self.dropped_outputs = counters[0];
                    self.microphone_silence
                        .store(counters[2], Ordering::Release);
                }
                Err(error) => {
                    self.retained.state = ProviderState::Failed;
                    self.retained.last_error = Some(error.to_string());
                }
            }
        }
        self.retained.clone()
    }
    fn dropped_output_events(&self) -> u64 {
        self.dropped_outputs
    }
    fn close(&mut self) -> Result<(), ProviderError> {
        if self.retained.state == ProviderState::Closed {
            return Ok(());
        }
        let control = {
            let mut control = self
                .control
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // The PCM owner can close the shared control first. Preserve its
            // initiating failure in controller diagnostics as well.
            if let Some(reason) = control.terminal_error() {
                if self.retained.state != ProviderState::Failed {
                    self.retained.last_error = Some(reason.to_owned());
                }
            }
            control.close()
        };
        let broker = self.broker.close();
        finish_close(&mut self.retained, control, broker)
    }
}

// Preserve the initiating failure and both independently attempted cleanup results.
fn finish_close(
    retained: &mut ProviderDiagnostics,
    control: io::Result<()>,
    broker: io::Result<()>,
) -> Result<(), ProviderError> {
    retained.state = ProviderState::Closed;
    let failures: Vec<_> = [("worker", control), ("broker", broker)]
        .into_iter()
        .filter_map(|(stage, result)| result.err().map(|error| format!("{stage}: {error}")))
        .collect();
    if failures.is_empty() {
        return Ok(());
    }
    let cleanup = format!("cleanup failed: {}", failures.join("; "));
    retained.last_error = Some(match retained.last_error.take() {
        Some(original) => format!("{original}; {cleanup}"),
        None => cleanup.clone(),
    });
    Err(ProviderError::Read { reason: cleanup })
}

fn io_open(error: &io::Error) -> ControllerError {
    ControllerError::Open {
        reason: error.to_string(),
    }
}

fn product_name(profile: Profile) -> &'static str {
    match profile {
        Profile::DualSense => "Virtualgamepad DualSense emulated audio",
        Profile::DualShock4 => "Virtualgamepad DS4 emulated audio",
        Profile::Xbox360 => "Virtualgamepad Xbox 360 HID emulated audio",
    }
}

fn sound_card_id(bus_id: &str, profile: Profile) -> io::Result<(String, PathBuf)> {
    let device = fs::canonicalize(Path::new("/sys/bus/usb/devices").join(bus_id))?;
    if !device
        .components()
        .any(|part| part.as_os_str() == "vhci_hcd.0")
    {
        return Err(io::Error::other("audio device is not owned by VHCI"));
    }
    if fs::read_to_string(device.join("manufacturer"))?.trim() != "Virtualgamepad"
        || fs::read_to_string(device.join("product"))?.trim() != product_name(profile)
    {
        return Err(io::Error::other(
            "USB audio device does not match the compiled profile",
        ));
    }
    let mut found = None;
    for entry in fs::read_dir("/sys/class/sound")? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name
            .strip_prefix("card")
            .is_none_or(|n| n.parse::<u32>().is_err())
        {
            continue;
        }
        let ancestry = fs::canonicalize(entry.path().join("device"))?;
        if ancestry.starts_with(&device) {
            let id = fs::read_to_string(entry.path().join("id"))?
                .trim()
                .to_owned();
            if id.is_empty() || found.replace(id).is_some() {
                return Err(io::Error::other("USB session has ambiguous ALSA cards"));
            }
        }
    }
    found
        .map(|id| (id, device))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "USB audio card has not enumerated"))
}

pub(crate) struct Pcm {
    streams: Arc<Mutex<SampleStreams>>,
    error: OnceLock<AudioError>,
    cleanup_error: Option<AudioError>,
    closed: bool,
    access: AudioOptions,
    microphone_silence: Arc<AtomicU64>,
    control: Arc<Mutex<Control>>,
    #[cfg(feature = "audio-pipewire")]
    bridge: Option<crate::usb_audio_bridge::Bridge>,
}
impl Pcm {
    #[cfg_attr(
        not(feature = "audio-pipewire"),
        allow(
            clippy::unnecessary_wraps,
            reason = "PipeWire startup can fail; keep the same constructor and error handling across feature sets"
        )
    )]
    pub(crate) fn new(
        streams: SampleStreams,
        access: AudioOptions,
        profile: &gr_audio_contract::AudioProfile,
        creation: u64,
        microphone_silence: Arc<AtomicU64>,
        control: Arc<Mutex<Control>>,
    ) -> Result<(Self, [Option<String>; 2]), AudioError> {
        let streams = Arc::new(Mutex::new(streams));
        #[cfg(feature = "audio-pipewire")]
        let bridge_result = crate::usb_audio_bridge::Bridge::start(
            streams.clone(),
            control.clone(),
            microphone_silence.clone(),
            profile,
            access,
            creation,
        );
        #[cfg(feature = "audio-pipewire")]
        let (bridge, nodes) = match bridge_result {
            Ok(prepared) => prepared,
            Err(primary) => {
                let cleanup = streams
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .close_with(|| {
                        control
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .close()
                    })
                    .err()
                    .map(|error| AudioError::Backend {
                        reason: error.to_string(),
                    });
                return Err(crate::audio::merge_errors(Some(primary), cleanup)
                    .expect("initiating bridge failure retained"));
            }
        };
        #[cfg(not(feature = "audio-pipewire"))]
        let nodes = {
            let _ = (profile, creation);
            [None, None]
        };
        Ok((
            Self {
                streams,
                error: OnceLock::new(),
                cleanup_error: None,
                closed: false,
                access,
                microphone_silence,
                control,
                #[cfg(feature = "audio-pipewire")]
                bridge,
            },
            nodes,
        ))
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, SampleStreams> {
        self.streams
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    fn inspect_failure(&self) -> bool {
        #[cfg(feature = "audio-pipewire")]
        if let Some(error) = self
            .bridge
            .as_ref()
            .and_then(crate::usb_audio_bridge::Bridge::error)
        {
            let _ = self.error.set(error);
        }
        if let Some(reason) = self.lock().last_error() {
            let _ = self.error.set(AudioError::Backend { reason });
        }
        self.error.get().is_some()
    }
}
fn read_usb_microphone_progress(
    control: &mut Control,
) -> io::Result<crate::audio::AudioUsbMicrophoneProgress> {
    let diagnostics = control.diagnostics()?;
    let consumed_source_frames = control.microphone_consumed_frames()?;
    let (host_frames, silence_frames) = control.microphone_host_frames()?;
    let maximum_pcm_pump_lateness_us = control.maximum_pcm_pump_lateness_us()?;
    Ok(crate::audio::AudioUsbMicrophoneProgress {
        host_frames,
        silence_frames,
        consumed_source_frames,
        completed_capture_frames: diagnostics[5],
        abandoned_capture_frames: diagnostics[6],
        maximum_lateness_us: diagnostics[7],
        maximum_pcm_pump_lateness_us,
        dropped_source_frames: diagnostics[8],
    })
}

impl crate::audio::backend::Backend for Pcm {
    fn timings(&self) -> Vec<crate::audio::AudioStreamTiming> {
        #[cfg(feature = "audio-pipewire")]
        if let Some(bridge) = &self.bridge {
            return bridge.timings();
        }
        Vec::new()
    }
    fn read_playback(&mut self, dest: &mut [i16]) -> Result<crate::AudioRead, AudioError> {
        if self.access.playback_access() != AudioAccess::Samples {
            return Err(AudioError::OwnershipMismatch);
        }
        self.lock()
            .read_playback(dest)
            .map(crate::AudioRead::from_backend)
    }
    fn write_microphone(&mut self, samples: &[i16]) -> Result<usize, AudioError> {
        if self.access.microphone_access() != AudioAccess::Samples {
            return Err(AudioError::OwnershipMismatch);
        }
        self.lock().write_microphone(samples)
    }
    fn flush_playback(&mut self) -> Result<(), AudioError> {
        if self.access.playback_access() != AudioAccess::Samples {
            return Err(AudioError::OwnershipMismatch);
        }
        self.lock().flush_playback()
    }
    fn flush_microphone(&mut self) -> Result<(), AudioError> {
        if self.access.microphone_access() != AudioAccess::Samples {
            return Err(AudioError::OwnershipMismatch);
        }
        self.lock().flush_microphone()
    }
    fn is_closed(&self) -> bool {
        self.closed || self.lock().is_closed()
    }
    fn underrun_frames(&self) -> u64 {
        self.microphone_silence.load(Ordering::Acquire)
    }
    fn dropped_playback_frames(&self) -> u64 {
        self.lock().dropped_playback_frames()
    }
    fn playback_accounting(&self) -> Option<gr_audio_contract::queue::PcmQueueAccounting> {
        if self.access.playback_access() == AudioAccess::NativeClient {
            #[cfg(feature = "audio-pipewire")]
            {
                return self
                    .bridge
                    .as_ref()
                    .and_then(crate::usb_audio_bridge::Bridge::playback_accounting);
            }
            #[cfg(not(feature = "audio-pipewire"))]
            return None;
        }
        Some(self.lock().playback_accounting())
    }
    fn microphone_accounting(&self) -> Option<gr_audio_contract::queue::PcmQueueAccounting> {
        if self.access.microphone_access() == AudioAccess::NativeClient {
            #[cfg(feature = "audio-pipewire")]
            {
                return self
                    .bridge
                    .as_ref()
                    .and_then(crate::usb_audio_bridge::Bridge::microphone_accounting);
            }
            #[cfg(not(feature = "audio-pipewire"))]
            return None;
        }
        Some(self.lock().microphone_accounting())
    }
    fn microphone_callback_rejected_frames(&self) -> Option<u64> {
        #[cfg(feature = "audio-pipewire")]
        if self.access.microphone_access() == AudioAccess::NativeClient {
            return self
                .bridge
                .as_ref()
                .map(crate::usb_audio_bridge::Bridge::graph_input_dropped_frames);
        }
        None
    }
    fn playback_silence_frames(&self) -> Option<u64> {
        #[cfg(feature = "audio-pipewire")]
        if self.access.playback_access() == AudioAccess::NativeClient {
            return self
                .bridge
                .as_ref()
                .map(crate::usb_audio_bridge::Bridge::playback_source_silence_frames);
        }
        None
    }
    fn microphone_silence_frames(&self) -> Option<u64> {
        #[cfg(feature = "audio-pipewire")]
        if self.access.microphone_access() == AudioAccess::NativeClient && self.bridge.is_some() {
            return Some(self.microphone_silence.load(Ordering::Acquire));
        }
        // Sample-mode USB host progress requires a separate queried worker sample.
        None
    }
    fn native_playback_underrun_frames(&self) -> Option<u64> {
        #[cfg(feature = "audio-pipewire")]
        if let Some(bridge) = &self.bridge {
            return Some(bridge.source_underrun_frames());
        }
        None
    }
    fn native_microphone_dropped_frames(&self) -> Option<u64> {
        #[cfg(feature = "audio-pipewire")]
        if let Some(bridge) = &self.bridge {
            return Some(bridge.graph_input_dropped_frames());
        }
        None
    }
    fn native_microphone_graph_loss_frames(&self) -> Option<(u64, u64, u64)> {
        #[cfg(feature = "audio-pipewire")]
        if let Some(bridge) = &self.bridge {
            return Some(bridge.graph_input_loss_frames());
        }
        None
    }
    fn native_microphone_graph_loss_trace(&self) -> Option<Vec<crate::audio::AudioInputLossTrace>> {
        #[cfg(feature = "audio-pipewire")]
        if let Some(bridge) = &self.bridge {
            return Some(bridge.graph_input_loss_trace());
        }
        None
    }
    fn native_microphone_silence_trace(
        &self,
    ) -> Option<crate::audio::AudioNativeMicrophoneSilenceTrace> {
        #[cfg(feature = "audio-pipewire")]
        if let Some(bridge) = &self.bridge {
            return Some(bridge.silence_trace());
        }
        None
    }
    fn usb_microphone_progress(
        &self,
    ) -> Result<Option<crate::audio::AudioUsbMicrophoneProgress>, AudioError> {
        if self.closed {
            return Ok(None);
        }
        let result = read_usb_microphone_progress(
            &mut self
                .control
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
        .map_err(|error| AudioError::Backend {
            reason: error.to_string(),
        });
        if let Err(error) = &result {
            let _ = self.error.set(error.clone());
        }
        result.map(Some)
    }
    fn native_microphone_queue_frames(&self) -> Option<(u64, u64)> {
        #[cfg(feature = "audio-pipewire")]
        if let Some(bridge) = &self.bridge {
            return Some(bridge.graph_input_queue_frames());
        }
        None
    }
    fn native_microphone_host_clock_progress(&self) -> Option<(u64, u64)> {
        #[cfg(feature = "audio-pipewire")]
        if let Some(bridge) = &self.bridge {
            return Some(bridge.host_clock_progress());
        }
        None
    }
    fn native_bridge_scheduling_us(&self) -> Option<(u64, u64)> {
        #[cfg(feature = "audio-pipewire")]
        if let Some(bridge) = &self.bridge {
            return Some(bridge.scheduling_us());
        }
        None
    }
    fn microphone_host_frames(&mut self) -> Result<Option<u64>, AudioError> {
        if self.access.microphone_access() != AudioAccess::Samples {
            return Err(AudioError::OwnershipMismatch);
        }
        let result = (|| -> io::Result<u64> {
            let mut control = self
                .control
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let (host_frames, silence) = control.microphone_host_frames()?;
            self.microphone_silence.store(silence, Ordering::Release);
            Ok(host_frames)
        })()
        .map_err(|error| AudioError::Backend {
            reason: error.to_string(),
        });
        if let Err(error) = &result {
            let _ = self.error.set(error.clone());
        }
        result.map(Some)
    }
    fn dropped_microphone_frames(&mut self) -> Result<Option<u64>, AudioError> {
        let result = self
            .control
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .diagnostics()
            .map(|counters| counters[8])
            .map_err(|error| AudioError::Backend {
                reason: error.to_string(),
            });
        if let Err(error) = &result {
            let _ = self.error.set(error.clone());
        }
        result.map(Some)
    }
    fn error(&self) -> Option<&AudioError> {
        self.inspect_failure();
        self.cleanup_error.as_ref().or_else(|| self.error.get())
    }
    fn failed(&self) -> bool {
        self.cleanup_error.is_some() || self.inspect_failure()
    }
    fn close(&mut self) {
        if self.closed {
            return;
        }
        self.inspect_failure();
        let mut cleanup = Vec::new();
        #[cfg(feature = "audio-pipewire")]
        if let Some(bridge) = &mut self.bridge {
            bridge.close();
            cleanup.extend(bridge.error());
        }
        if let Err(error) = self.lock().close_with(|| {
            self.control
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .close()
        }) {
            cleanup.push(AudioError::Backend {
                reason: error.to_string(),
            });
        }
        self.cleanup_error = crate::audio::merge_errors(self.error.get().cloned(), cleanup);
        self.closed = true;
    }
}
impl Drop for Pcm {
    fn drop(&mut self) {
        crate::audio::backend::Backend::close(self);
    }
}

pub(crate) fn open<S: Send + 'static>(
    profile: Profile,
    id: ControllerId,
    family: u8,
    identity: [u8; 6],
    options: AudioOptions,
    creation: u64,
    to_native: fn(&S) -> NativeState,
) -> Result<(Box<dyn WorkerBridge<S>>, crate::ControllerAudio), ControllerError> {
    let (mut broker, [control, playback, microphone]) =
        Client::open(profile, identity).map_err(|error| io_open(&error))?;
    let prepared = (|| {
        let deadline = Instant::now() + Duration::from_secs(2);
        let (card_id, host_path) = loop {
            match sound_card_id(broker.bus_id(), profile) {
                Ok(id) => break id,
                Err(error)
                    if error.kind() == io::ErrorKind::NotFound && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(io_open(&error)),
            }
        };
        let mut control =
            Control::new(control, broker.generation(), family).map_err(|error| io_open(&error))?;
        control.microphone_host_frames().map_err(|error| ControllerError::Open {
        reason: format!("installed audio worker lacks host-frame progress: {error}; reinstall the matching broker and worker"),
    })?;
        control.refresh_outputs().map_err(|error| ControllerError::Open {
            reason: format!("installed audio worker did not provide retained outputs v1: {error}; reinstall the matching broker and worker"),
        })?;
        let control = Arc::new(Mutex::new(control));
        let microphone_silence = Arc::new(AtomicU64::new(0));
        let streams = SampleStreams::new(id, broker.generation(), playback, microphone)
            .map_err(|error| io_open(&error))?;
        let definition = match id {
            gr_usbip::profile::ids::DUALSENSE => {
                gr_curated_controllers::audio::dualsense(options.exposure())
            }
            gr_usbip::profile::ids::DUALSHOCK4 => {
                gr_curated_controllers::audio::dualshock4(options.exposure())
            }
            gr_usbip::profile::ids::XBOX360 => {
                gr_curated_controllers::audio::xbox360(options.exposure())
            }
            _ => {
                return Err(ControllerError::Unsupported {
                    reason: "unknown compiled audio profile".into(),
                });
            }
        }
        .map_err(|error| ControllerError::Unsupported {
            reason: error.to_string(),
        })?;
        let (pcm, caller_nodes) = Pcm::new(
            streams,
            options,
            &definition,
            creation,
            microphone_silence.clone(),
            control.clone(),
        )
        .map_err(|error| ControllerError::Open {
            reason: error.to_string(),
        })?;
        let audio =
            crate::audio::usb_audio(options, id, &card_id, broker.bus_id(), &caller_nodes, pcm)?;
        Ok((control, microphone_silence, audio, host_path))
    })();
    let (control, microphone_silence, audio, host_path) =
        crate::creation::finish(prepared, || {
            broker
                .close()
                .err()
                .map(|error| error.to_string())
                .into_iter()
                .collect()
        })?;
    let bridge = Session {
        control,
        broker,
        host_path,
        state: to_native,
        retained: ProviderDiagnostics {
            state: ProviderState::Open,
            frames_sent: 0,
            reverse_events_drained: 0,
            write_failures: 0,
            lifecycle_events: 0,
            dropped_writes: 0,
            last_dropped_write: None,
            last_error: None,
        },
        microphone_silence,
        dropped_outputs: 0,
        _state: PhantomData,
    };
    Ok((Box::new(bridge), audio))
}

pub(crate) fn dualsense(state: &DualSenseSessionState) -> NativeState {
    NativeState::DualSense(state.clone())
}
pub(crate) fn dualshock4(state: &DualShock4SessionState) -> NativeState {
    NativeState::DualShock4(state.clone())
}
pub(crate) fn xbox360(state: &Xbox360SessionState) -> NativeState {
    NativeState::Xbox360(state.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_progress_preserves_source_host_completion_and_loss_domains() {
        let (client, mut server) = std::os::unix::net::UnixStream::pair().unwrap();
        let task = std::thread::spawn(move || {
            let counters = [0_u64, 1, 6, 0, 96, 96, 4, 1200, 3];
            for (tag, values) in [
                (3, counters.to_vec()),
                (5, vec![90]),
                (7, vec![96, 6]),
                (6, vec![2_000]),
            ] {
                let (actual, mut body) = gr_privileged_broker::read_message(&mut server).unwrap();
                assert_eq!(actual, tag);
                assert_eq!(body, 7_u64.to_le_bytes());
                for value in values {
                    body.extend(value.to_le_bytes());
                }
                gr_privileged_broker::write_message(&mut server, tag, &body).unwrap();
            }
        });
        let mut control = Control::new(client, 7, 1).unwrap();
        let progress = read_usb_microphone_progress(&mut control).unwrap();
        assert_eq!(
            progress,
            crate::audio::AudioUsbMicrophoneProgress {
                host_frames: 96,
                silence_frames: 6,
                consumed_source_frames: 90,
                completed_capture_frames: 96,
                abandoned_capture_frames: 4,
                dropped_source_frames: 3,
                maximum_lateness_us: 1200,
                maximum_pcm_pump_lateness_us: 2_000,
            }
        );
        task.join().unwrap();
    }

    #[test]
    fn malformed_worker_progress_fails_without_fabricated_counters() {
        let (client, mut server) = std::os::unix::net::UnixStream::pair().unwrap();
        let task = std::thread::spawn(move || {
            let (tag, mut body) = gr_privileged_broker::read_message(&mut server).unwrap();
            assert_eq!(tag, 3);
            body.extend([0; 8]);
            gr_privileged_broker::write_message(&mut server, tag, &body).unwrap();
        });
        let mut control = Control::new(client, 7, 1).unwrap();
        assert!(read_usb_microphone_progress(&mut control).is_err());
        assert!(control.is_closed());
        task.join().unwrap();
    }

    #[test]
    fn pcm_close_acknowledges_worker_before_channels_end_and_repeats_safely() {
        use crate::audio::backend::Backend;
        use std::{io::Read, os::unix::net::UnixStream, thread};
        for (id, family, profile) in [
            (
                gr_usbip::profile::ids::DUALSENSE,
                1,
                gr_curated_controllers::audio::dualsense(crate::AudioExposure::Emulated).unwrap(),
            ),
            (
                gr_usbip::profile::ids::DUALSHOCK4,
                2,
                gr_curated_controllers::audio::dualshock4(crate::AudioExposure::Emulated).unwrap(),
            ),
            (
                gr_usbip::profile::ids::XBOX360,
                3,
                gr_curated_controllers::audio::xbox360(crate::AudioExposure::Emulated).unwrap(),
            ),
        ] {
            let (socket, mut worker) = UnixStream::pair().unwrap();
            let (playback, mut worker_playback) = UnixStream::pair().unwrap();
            let (microphone, mut worker_microphone) = UnixStream::pair().unwrap();
            let control = Arc::new(Mutex::new(Control::new(socket, 7, family).unwrap()));
            let streams = SampleStreams::new(id, 7, playback, microphone).unwrap();
            let task = thread::spawn(move || {
                worker
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                assert_eq!(
                    gr_privileged_broker::read_message(&mut worker).unwrap(),
                    (4, 7_u64.to_le_bytes().to_vec())
                );
                for channel in [&mut worker_playback, &mut worker_microphone] {
                    channel.set_nonblocking(true).unwrap();
                    let mut bounded = false;
                    for _ in 0..64 {
                        match channel.read(&mut [0; 4096]) {
                            Ok(0) => panic!("client ended PCM before graceful worker close"),
                            Ok(_) => {}
                            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                                bounded = true;
                                break;
                            }
                            Err(error) => panic!("unexpected PCM state: {error}"),
                        }
                    }
                    assert!(bounded);
                }
                gr_privileged_broker::write_message(&mut worker, 4, &7_u64.to_le_bytes()).unwrap();
                assert_eq!(worker.read(&mut [0]).unwrap(), 0);
            });
            let options = AudioOptions::new(crate::AudioExposure::Emulated);
            let (mut pcm, nodes) = Pcm::new(
                streams,
                options,
                &profile,
                7,
                Arc::new(AtomicU64::new(0)),
                control.clone(),
            )
            .unwrap();
            assert_eq!(nodes, [None, None]);
            pcm.close();
            pcm.close();
            assert!(pcm.is_closed());
            assert!(pcm.error().is_none());
            assert!(control.lock().unwrap().is_closed());
            control.lock().unwrap().close().unwrap();
            task.join().unwrap();
        }
    }

    #[test]
    fn malformed_worker_pcm_timing_progress_is_terminal_after_valid_counters() {
        for length in [0, 7, 9] {
            let (client, mut server) = std::os::unix::net::UnixStream::pair().unwrap();
            let task = std::thread::spawn(move || {
                for (tag, values) in [(3, vec![0_u64; 9]), (5, vec![0]), (7, vec![0, 0])] {
                    let (actual, mut body) =
                        gr_privileged_broker::read_message(&mut server).unwrap();
                    assert_eq!(actual, tag);
                    assert_eq!(body, 7_u64.to_le_bytes());
                    for value in values {
                        body.extend(value.to_le_bytes());
                    }
                    gr_privileged_broker::write_message(&mut server, tag, &body).unwrap();
                }
                let (tag, mut body) = gr_privileged_broker::read_message(&mut server).unwrap();
                assert_eq!(tag, 6);
                assert_eq!(body, 7_u64.to_le_bytes());
                body.extend(vec![0; length]);
                gr_privileged_broker::write_message(&mut server, tag, &body).unwrap();
            });
            let mut control = Control::new(client, 7, 1).unwrap();
            assert!(read_usb_microphone_progress(&mut control).is_err());
            assert!(control.is_closed());
            task.join().unwrap();
        }
    }

    #[test]
    fn terminal_diagnostic_failure_survives_output_service_and_cleanup() {
        use std::{io::Read, os::unix::net::UnixStream, thread};
        let (client, mut server) = UnixStream::pair().unwrap();
        let task = thread::spawn(move || {
            let (tag, generation) = gr_privileged_broker::read_message(&mut server).unwrap();
            assert_eq!(tag, 3);
            assert_eq!(generation, 7_u64.to_le_bytes());
            let mut wrong_generation = 8_u64.to_le_bytes().to_vec();
            wrong_generation.extend([0; 72]);
            gr_privileged_broker::write_message(&mut server, 3, &wrong_generation).unwrap();
            assert_eq!(
                server.read(&mut [0]).unwrap(),
                0,
                "terminal client must not send another request"
            );
        });
        let mut control = Control::new(client, 7, 1).unwrap();
        let initiating = control.diagnostics().unwrap_err().to_string();
        assert_eq!(initiating, "stale or invalid worker acknowledgement");
        let mut retained = ProviderDiagnostics {
            state: ProviderState::Failed,
            frames_sent: 2,
            reverse_events_drained: 3,
            write_failures: 0,
            lifecycle_events: 0,
            dropped_writes: 0,
            last_dropped_write: None,
            last_error: Some(initiating.clone()),
        };
        for _ in 0..2 {
            assert_eq!(
                worker_output(&mut control, &mut retained),
                Err(ProviderError::Read {
                    reason: initiating.clone()
                })
            );
            assert_eq!(retained.last_error.as_deref(), Some(initiating.as_str()));
            assert_eq!(retained.reverse_events_drained, 3);
        }
        finish_close(
            &mut retained,
            control.close(),
            Err(io::Error::other("broker cleanup failure")),
        )
        .unwrap_err();
        assert_eq!(
            retained.last_error.as_deref(),
            Some(
                "stale or invalid worker acknowledgement; cleanup failed: broker: broker cleanup failure"
            )
        );
        task.join().unwrap();
    }

    #[test]
    fn closure_retains_original_and_each_cleanup_failure() {
        for worker_failed in [false, true] {
            for broker_failed in [false, true] {
                let mut retained = ProviderDiagnostics {
                    state: ProviderState::Failed,
                    frames_sent: 7,
                    reverse_events_drained: 3,
                    write_failures: 1,
                    lifecycle_events: 0,
                    dropped_writes: 0,
                    last_dropped_write: None,
                    last_error: Some("original transport failure".into()),
                };
                let outcome = |failed, reason| {
                    if failed {
                        Err(io::Error::other(reason))
                    } else {
                        Ok(())
                    }
                };
                let result = finish_close(
                    &mut retained,
                    outcome(worker_failed, "worker close failure"),
                    outcome(broker_failed, "broker close failure"),
                );
                assert_eq!(result.is_err(), worker_failed || broker_failed);
                assert_eq!(retained.state, ProviderState::Closed);
                assert_eq!(retained.frames_sent, 7);
                let error = retained.last_error.as_ref().unwrap();
                assert!(error.starts_with("original transport failure"));
                assert_eq!(error.contains("worker close failure"), worker_failed);
                assert_eq!(error.contains("broker close failure"), broker_failed);
                let previous = retained.clone();
                finish_close(&mut retained, Ok(()), Ok(())).unwrap();
                assert_eq!(retained, previous);
            }
        }
    }
}
