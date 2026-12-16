//! Unprivileged controller-side sample pump for the compiled USB audio profiles.
//! PCM never traverses the privileged broker connection. Queue capacity is spare
//! room for bounded stalls, not a target steady-state fill level.
use gr_audio_contract::{
    AudioError, AudioExposure,
    queue::{PcmConsumer, PcmObserver, PcmProducer, PcmRead, pcm_queue},
};
use gr_curated_controllers::audio;
use gr_usbip::{
    pcm_ipc::{Direction, Format, Receiver, Sender},
    profile::ControllerId,
};
use std::{
    io,
    os::unix::net::UnixStream,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

// Spare playback capacity absorbs a bounded caller scheduling pause. The
// consumer reads immediately when scheduled, so this is not an operating fill.
const PLAYBACK_CAPACITY_FRAMES: usize = 4096;
const MICROPHONE_CAPACITY_FRAMES: usize = 1024;
const BLOCK_FRAMES: usize = 128;

struct PumpExit {
    result: io::Result<()>,
    // Preserve channel ownership until coordinated worker shutdown is acknowledged.
    channels: (Receiver, Sender),
}

/// Effective scheduling read on the client pump thread at startup. Kernel
/// priority is the Linux /proc value, not the requested realtime priority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientPumpScheduling {
    pub policy: u32,
    pub kernel_priority: i32,
}
fn parse_pump_scheduling(text: &str) -> Option<ClientPumpScheduling> {
    let mut policy = None;
    let mut priority = None;
    for line in text.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        match name.trim() {
            "policy" if policy.is_none() => policy = Some(value.trim().parse().ok()?),
            "prio" if priority.is_none() => priority = Some(value.trim().parse().ok()?),
            "policy" | "prio" => return None,
            _ => {}
        }
    }
    Some(ClientPumpScheduling {
        policy: policy?,
        kernel_priority: priority?,
    })
}
#[derive(Default)]
struct PumpTiming {
    maximum_interval_us: AtomicU64,
    scheduling: OnceLock<Option<ClientPumpScheduling>>,
}
impl PumpTiming {
    fn observe_interval(&self, interval: Duration) {
        self.maximum_interval_us.fetch_max(
            u64::try_from(interval.as_micros()).unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
    }
}
struct PumpControl<'a> {
    stop: &'a AtomicBool,
    timing: &'a PumpTiming,
}

/// Separate from the worker control client and kernel-facing attachment owner.
/// The application thread never needs to poll these anonymous IPC sockets.
pub struct SampleStreams {
    playback: PcmConsumer,
    microphone: PcmProducer,
    playback_loss: PcmObserver,
    microphone_loss: PcmObserver,
    timing: Arc<PumpTiming>,
    stop: Arc<AtomicBool>,
    failure: Arc<Mutex<Option<String>>>,
    pump: Option<JoinHandle<PumpExit>>,
}
impl SampleStreams {
    /// Create the client sample queues and start the PCM pump thread for `profile`
    /// and `generation`.
    ///
    /// # Errors
    ///
    /// Returns [`io::ErrorKind::Other`] when
    /// [`gr_curated_controllers::audio::for_controller`] rejects `profile` as
    /// [`AudioError::Unsupported`] (unknown or non-audio family),
    /// [`io::ErrorKind::InvalidData`] from [`Format::new`] when `generation` is zero
    /// or the family has no compiled USB profile or broker tag, and the
    /// [`io::Error`] from configuring
    /// either non-blocking PCM endpoint or spawning the pump thread. The fixed
    /// 4096/1024-frame queues cannot fail capacity validation.
    pub fn new(
        profile: ControllerId,
        generation: u64,
        playback: UnixStream,
        microphone: UnixStream,
    ) -> io::Result<Self> {
        let definition =
            audio::for_controller(profile, AudioExposure::Emulated).map_err(io::Error::other)?;
        let playback_format = definition.streams()[0].format();
        let microphone_format = definition.streams()[1].format();
        let (playback_writer, playback_reader) =
            pcm_queue(playback_format, PLAYBACK_CAPACITY_FRAMES).map_err(io::Error::other)?;
        let (microphone_writer, microphone_reader) =
            pcm_queue(microphone_format, MICROPHONE_CAPACITY_FRAMES).map_err(io::Error::other)?;
        let playback_loss = playback_writer.observer();
        let microphone_loss = microphone_writer.observer();
        let mut playback_socket = Receiver::new(
            playback,
            Format::new(profile, Direction::Playback, generation)?,
        )?;
        let mut microphone_socket = Sender::new(
            microphone,
            Format::new(profile, Direction::Microphone, generation)?,
        )?;
        let stop = Arc::new(AtomicBool::new(false));
        let failure = Arc::new(Mutex::new(None));
        let thread_stop = stop.clone();
        let thread_failure = failure.clone();
        let timing = Arc::new(PumpTiming::default());
        let thread_timing = timing.clone();
        let playback_channels = playback_format.channels().len();
        let microphone_channels = microphone_format.channels().len();
        let pump = thread::Builder::new()
            .name("controller-audio-client".into())
            .spawn(move || {
                let result = run_pump(
                    &mut playback_socket,
                    &mut microphone_socket,
                    playback_writer,
                    microphone_reader,
                    playback_channels,
                    microphone_channels,
                    &PumpControl {
                        stop: &thread_stop,
                        timing: &thread_timing,
                    },
                );
                if let Err(error) = &result {
                    *thread_failure
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) =
                        Some(error.to_string());
                }
                PumpExit {
                    result,
                    channels: (playback_socket, microphone_socket),
                }
            })?;
        Ok(Self {
            playback: playback_reader,
            microphone: microphone_writer,
            playback_loss,
            microphone_loss,
            timing,
            stop,
            failure,
            pump: Some(pump),
        })
    }

    /// Read complete playback frames from the local client queue.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Closed`] after the playback queue is closed and
    /// [`AudioError::InvalidSampleBuffer`] when `dest.len()` is not a whole number
    /// of interleaved frames.
    pub fn read_playback(&mut self, dest: &mut [i16]) -> Result<PcmRead, AudioError> {
        self.playback.read(dest)
    }
    /// Returns complete frames accepted, never silently consumes an unaccepted suffix.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Closed`] after the microphone queue is closed,
    /// [`AudioError::InvalidSampleBuffer`] when `samples.len()` is not a whole
    /// number of frames, and [`AudioError::InvalidRequirement`] if the queue's
    /// frame clock overflows.
    pub fn write_microphone(&mut self, samples: &[i16]) -> Result<usize, AudioError> {
        let accepted = self.microphone.push(samples)?;
        if let (true, Some(pump)) = (accepted != 0, &self.pump) {
            pump.thread().unpark();
        }
        Ok(accepted)
    }
    /// Discard queued playback frames at the next queue read.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Closed`] after the playback queue is closed and
    /// [`AudioError::InvalidRequirement`] if its generation counter is exhausted.
    pub fn flush_playback(&mut self) -> Result<(), AudioError> {
        self.playback.flush()
    }
    /// Local accepted microphone frames not yet consumed by the IPC pump. This
    /// snapshot excludes a pending framed socket packet and the worker queue.
    #[must_use]
    pub fn queued_microphone_frames(&self) -> usize {
        self.microphone.queued_frames()
    }

    /// Maximum interval between client PCM pump iterations, including its
    /// intended park. A scheduling observation, not an audio latency measurement.
    #[must_use]
    pub fn maximum_pump_interval_us(&self) -> u64 {
        self.timing.maximum_interval_us.load(Ordering::Acquire)
    }
    /// Effective client-pump thread scheduling captured before the pump loop.
    /// Unreadable /proc or an unstarted pump returns None.
    #[must_use]
    pub fn pump_scheduling(&self) -> Option<ClientPumpScheduling> {
        self.timing.scheduling.get().copied().flatten()
    }

    /// Discard queued microphone frames at the next queue read.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Closed`] after the microphone queue is closed and
    /// [`AudioError::InvalidRequirement`] if its generation counter is exhausted.
    pub fn flush_microphone(&mut self) -> Result<(), AudioError> {
        self.microphone.flush()
    }
    #[must_use]
    pub fn dropped_playback_frames(&self) -> u64 {
        self.playback_loss.discarded_frames()
    }
    /// Local client queue, excluding the worker and the USB/graph endpoint.
    #[must_use]
    pub fn playback_accounting(&self) -> gr_audio_contract::queue::PcmQueueAccounting {
        self.playback_loss.accounting()
    }
    /// Local client queue, excluding framed sends in flight and worker consumption.
    #[must_use]
    pub fn microphone_accounting(&self) -> gr_audio_contract::queue::PcmQueueAccounting {
        self.microphone_loss.accounting()
    }
    #[must_use]
    pub fn last_error(&self) -> Option<String> {
        self.failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.stop.load(Ordering::Acquire) || self.pump.as_ref().is_none_or(JoinHandle::is_finished)
    }
    /// Close the client pump and wait for the worker shutdown acknowledgement.
    ///
    /// # Errors
    ///
    /// Passes through the pump thread's [`io::Error`]: [`io::ErrorKind::BrokenPipe`],
    /// [`io::ErrorKind::TimedOut`], [`io::ErrorKind::InvalidData`],
    /// [`io::ErrorKind::UnexpectedEof`], [`io::ErrorKind::WriteZero`] are reported
    /// by the PCM channels, socket I/O errors pass through, and
    /// [`io::ErrorKind::Other`] covers a panicked pump thread, mapped
    /// [`AudioError::Closed`] or [`AudioError::InvalidRequirement`] queue failures
    /// and partial microphone packet acceptance. The no-op worker closure cannot
    /// add an error.
    pub fn close(&mut self) -> io::Result<()> {
        self.close_with(|| Ok(()))
    }
    /// Stop local sample production, acknowledge worker shutdown, then release
    /// the PCM channels. The callback runs once, after the pump has joined, even
    /// if the pump failed. Both initiating and acknowledgement errors survive.
    /// This prevents a normal controller close from appearing as worker IPC loss.
    ///
    /// # Errors
    ///
    /// Returns the pump thread's [`io::Error`] when it failed or panicked
    /// ([`io::ErrorKind::Other`] for a join panic and internal queue/partial-packet
    /// failures, or the PCM channel kinds [`io::ErrorKind::BrokenPipe`],
    /// [`io::ErrorKind::TimedOut`], [`io::ErrorKind::InvalidData`],
    /// [`io::ErrorKind::UnexpectedEof`], [`io::ErrorKind::WriteZero`] or socket
    /// I/O), or passes through `close_worker`'s [`io::Error`]. If both fail, both
    /// causes are combined into one [`io::ErrorKind::Other`] error; an already
    /// closed stream returns `Ok(())` without invoking `close_worker`.
    pub fn close_with(&mut self, close_worker: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
        let Some(pump) = self.pump.take() else {
            return Ok(());
        };
        self.stop.store(true, Ordering::Release);
        pump.thread().unpark();
        let exit = pump
            .join()
            .map_err(|_| io::Error::other("PCM client pump panicked"));
        self.playback.close();
        self.microphone.close();
        let worker = close_worker();
        let local = match exit {
            Ok(PumpExit { result, channels }) => {
                drop(channels);
                result
            }
            Err(error) => Err(error),
        };
        match (local, worker) {
            (Ok(()), outcome) | (outcome, Ok(())) => outcome,
            (Err(local), Err(worker)) => Err(io::Error::other(format!(
                "PCM client pump: {local}; worker close: {worker}"
            ))),
        }
    }
}
fn run_pump(
    playback_socket: &mut Receiver,
    microphone_socket: &mut Sender,
    mut playback_writer: PcmProducer,
    mut microphone_reader: PcmConsumer,
    playback_channels: usize,
    microphone_channels: usize,
    control: &PumpControl<'_>,
) -> io::Result<()> {
    // Ordinary-thread startup only: never read /proc in an audio callback.
    let scheduling = std::fs::read_to_string("/proc/thread-self/sched")
        .ok()
        .and_then(|text| parse_pump_scheduling(&text));
    let _ = control.timing.scheduling.set(scheduling);
    let started = Instant::now();
    let mut previous = started;
    let mut playback_samples = [0_i16; BLOCK_FRAMES * 4];
    let mut microphone_samples = [0_i16; BLOCK_FRAMES * 4];
    let mut pending = None::<PcmRead>;
    let mut next_playback = 0_u64;
    while !control.stop.load(Ordering::Acquire) {
        let observed = Instant::now();
        control
            .timing
            .observe_interval(observed.duration_since(previous));
        previous = observed;
        let now = u64::try_from(observed.duration_since(started).as_micros())
            .map_err(io::Error::other)?;
        if let Some(block) = playback_socket.receive(&mut playback_samples, now)? {
            if block.first_frame > next_playback {
                playback_writer
                    .discard(block.first_frame - next_playback)
                    .map_err(io::Error::other)?;
            }
            let samples = &playback_samples[..block.frames * playback_channels];
            let accepted = playback_writer.push(samples).map_err(io::Error::other)?;
            if accepted < block.frames {
                playback_writer
                    .discard(u64::try_from(block.frames - accepted).map_err(io::Error::other)?)
                    .map_err(io::Error::other)?;
            }
            next_playback = block.first_frame + block.frames as u64;
        }
        pump_microphone(
            microphone_socket,
            &mut microphone_reader,
            &mut microphone_samples,
            microphone_channels,
            &mut pending,
            now,
        )?;
        thread::park_timeout(Duration::from_micros(500));
    }
    Ok(())
}
// Bound catch-up by the existing local queue capacity. A wake-up may represent
// several coalesced writes; sleeping after one packet leaves accepted audio
// stranded in the queue even when the socket has room. Keep playback and stop
// checks responsive, and retain the pending packet under socket backpressure.
fn pump_microphone(
    socket: &mut Sender,
    reader: &mut PcmConsumer,
    samples: &mut [i16],
    channels: usize,
    pending: &mut Option<PcmRead>,
    now: u64,
) -> io::Result<()> {
    socket.pump(now)?;
    for _ in 0..MICROPHONE_CAPACITY_FRAMES.div_ceil(BLOCK_FRAMES) {
        if pending.is_none() {
            let read = reader
                .read(&mut samples[..BLOCK_FRAMES * channels])
                .map_err(io::Error::other)?;
            if read.frames == 0 {
                break;
            }
            *pending = Some(read);
        }
        let read = pending.expect("pending microphone packet");
        let accepted = socket.send(
            &samples[..read.frames * channels],
            read.first_frame,
            read.discontinuity,
            now,
        )?;
        if accepted == 0 {
            break;
        }
        if accepted != read.frames {
            return Err(io::Error::other("partial microphone packet acceptance"));
        }
        *pending = None;
    }
    Ok(())
}
impl Drop for SampleStreams {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn microphone_pump_drains_coalesced_writes_within_existing_capacity() {
        for profile in [
            gr_usbip::profile::ids::DUALSENSE,
            gr_usbip::profile::ids::DUALSHOCK4,
            gr_usbip::profile::ids::XBOX360,
        ] {
            let format = Format::new(profile, Direction::Microphone, 7).unwrap();
            let channels = format.channels();
            let definition = match profile {
                gr_usbip::profile::ids::DUALSENSE => audio::dualsense(AudioExposure::Emulated),
                gr_usbip::profile::ids::DUALSHOCK4 => audio::dualshock4(AudioExposure::Emulated),
                gr_usbip::profile::ids::XBOX360 => audio::xbox360(AudioExposure::Emulated),
                _ => unreachable!("test covers only compiled profiles"),
            }
            .unwrap();
            let (mut writer, mut reader) =
                pcm_queue(definition.streams()[1].format(), MICROPHONE_CAPACITY_FRAMES).unwrap();
            let samples: Vec<i16> = (0..MICROPHONE_CAPACITY_FRAMES * channels)
                .map(|i| i16::try_from(i).unwrap())
                .collect();
            assert_eq!(writer.push(&samples).unwrap(), MICROPHONE_CAPACITY_FRAMES);
            let (client, worker) = UnixStream::pair().unwrap();
            let mut sender = Sender::new(client, format).unwrap();
            let mut receiver = Receiver::new(worker, format).unwrap();
            let mut block = [0_i16; BLOCK_FRAMES * 4];
            let mut pending = None;
            pump_microphone(
                &mut sender,
                &mut reader,
                &mut block,
                channels,
                &mut pending,
                0,
            )
            .unwrap();
            assert!(pending.is_none());
            assert_eq!(
                reader
                    .read(&mut block[..BLOCK_FRAMES * channels])
                    .unwrap()
                    .frames,
                0
            );
            for offset in (0..MICROPHONE_CAPACITY_FRAMES).step_by(BLOCK_FRAMES) {
                let packet = receiver
                    .receive(&mut block, 0)
                    .unwrap()
                    .expect("queued packet");
                assert_eq!(packet.first_frame, offset as u64);
                assert_eq!(packet.frames, BLOCK_FRAMES);
                assert!(!packet.discontinuity);
                assert_eq!(
                    &block[..BLOCK_FRAMES * channels],
                    &samples[offset * channels..(offset + BLOCK_FRAMES) * channels]
                );
            }
            assert!(receiver.receive(&mut block, 0).unwrap().is_none());
        }
    }

    #[test]
    fn microphone_pump_retains_packet_on_backpressure_and_terminal_error() {
        let profile = gr_usbip::profile::ids::XBOX360;
        let format = Format::new(profile, Direction::Microphone, 7).unwrap();
        let channels = format.channels();
        let definition = match profile {
            gr_usbip::profile::ids::DUALSENSE => audio::dualsense(AudioExposure::Emulated),
            gr_usbip::profile::ids::DUALSHOCK4 => audio::dualshock4(AudioExposure::Emulated),
            gr_usbip::profile::ids::XBOX360 => audio::xbox360(AudioExposure::Emulated),
            _ => unreachable!("test covers only compiled profiles"),
        }
        .unwrap();
        let (mut writer, mut reader) =
            pcm_queue(definition.streams()[1].format(), MICROPHONE_CAPACITY_FRAMES).unwrap();
        let (client, worker) = UnixStream::pair().unwrap();
        let mut sender = Sender::new(client, format).unwrap();
        let samples = vec![17_i16; BLOCK_FRAMES * channels];
        let mut blocked = false;
        for i in 0..4096 {
            if sender
                .send(&samples, i * BLOCK_FRAMES as u64, false, 0)
                .unwrap()
                == 0
            {
                blocked = true;
                break;
            }
        }
        assert!(blocked, "socket did not reach bounded backpressure");
        assert_eq!(writer.push(&samples).unwrap(), BLOCK_FRAMES);
        let mut block = [0_i16; BLOCK_FRAMES * 4];
        let mut pending = None;
        for _ in 0..2 {
            pump_microphone(
                &mut sender,
                &mut reader,
                &mut block,
                channels,
                &mut pending,
                0,
            )
            .unwrap();
            assert_eq!(pending.unwrap().first_frame, 0);
            assert_eq!(pending.unwrap().frames, BLOCK_FRAMES);
            assert_eq!(&block[..samples.len()], samples);
        }
        assert_eq!(
            reader.read(&mut [0_i16; BLOCK_FRAMES * 4]).unwrap().frames,
            0
        );
        drop(worker);
        assert!(
            pump_microphone(
                &mut sender,
                &mut reader,
                &mut block,
                channels,
                &mut pending,
                0
            )
            .is_err()
        );
        assert_eq!(pending.unwrap().frames, BLOCK_FRAMES);
    }

    #[test]
    fn pump_scheduling_parser_requires_unique_actual_policy_and_kernel_priority() {
        assert_eq!(
            parse_pump_scheduling("owned-client-task\npolicy : 2\nprio : 79\nse.exec_start : 10"),
            Some(ClientPumpScheduling {
                policy: 2,
                kernel_priority: 79
            })
        );
        for text in [
            "",
            "policy: 2",
            "prio: 79",
            "policy: bad\nprio: 79",
            "policy: -1\nprio: 79",
            "policy: 2\nprio: bad",
            "policy: 2\npolicy: 2\nprio: 79",
            "policy: 2\nprio: 79\nprio: 79",
        ] {
            assert_eq!(parse_pump_scheduling(text), None);
        }
    }

    #[test]
    fn client_pump_interval_preserves_maximum_and_unavailable_scheduling() {
        let timing = PumpTiming::default();
        assert_eq!(timing.scheduling.get(), None);
        for micros in [0, 500, 15_300, 600] {
            timing.observe_interval(Duration::from_micros(micros));
        }
        assert_eq!(timing.maximum_interval_us.load(Ordering::Acquire), 15_300);
        timing.scheduling.set(None).unwrap();
        assert_eq!(timing.scheduling.get(), Some(&None));
    }

    fn drain_until_blocked(peer: &mut UnixStream) {
        use std::io::Read;
        peer.set_nonblocking(true).unwrap();
        for _ in 0..64 {
            match peer.read(&mut [0; 4096]) {
                Ok(0) => panic!("PCM channel ended before worker acknowledgement"),
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return,
                Err(error) => panic!("unexpected PCM channel state: {error}"),
            }
        }
        panic!("unbounded queued PCM during shutdown");
    }

    #[test]
    fn coordinated_close_keeps_channels_until_acknowledgement_and_is_idempotent() {
        use std::io::Read;
        for profile in [
            gr_usbip::profile::ids::DUALSENSE,
            gr_usbip::profile::ids::DUALSHOCK4,
            gr_usbip::profile::ids::XBOX360,
        ] {
            for worker_failure in [false, true] {
                let (mut playback, client_playback) = UnixStream::pair().unwrap();
                let (mut microphone, client_microphone) = UnixStream::pair().unwrap();
                let mut client =
                    SampleStreams::new(profile, 7, client_playback, client_microphone).unwrap();
                let mut acknowledgements = 0;
                let result = client.close_with(|| {
                    drain_until_blocked(&mut playback);
                    drain_until_blocked(&mut microphone);
                    acknowledgements += 1;
                    if worker_failure {
                        Err(io::Error::other("worker close failure"))
                    } else {
                        Ok(())
                    }
                });
                assert_eq!(result.is_err(), worker_failure);
                if let Err(error) = result {
                    assert_eq!(error.to_string(), "worker close failure");
                }
                assert_eq!(acknowledgements, 1);
                assert_eq!(playback.read(&mut [0]).unwrap(), 0);
                assert_eq!(microphone.read(&mut [0]).unwrap(), 0);
                assert!(client.is_closed());
                client
                    .close_with(|| {
                        panic!("repeated close must not request another acknowledgement")
                    })
                    .unwrap();
                client.close().unwrap();
            }
        }
    }

    #[test]
    fn coordinated_close_retains_initiating_pump_and_worker_cleanup_failures() {
        let (playback, client_playback) = UnixStream::pair().unwrap();
        let (_microphone, client_microphone) = UnixStream::pair().unwrap();
        let mut client = SampleStreams::new(
            gr_usbip::profile::ids::DUALSHOCK4,
            9,
            client_playback,
            client_microphone,
        )
        .unwrap();
        drop(playback);
        let deadline = Instant::now() + Duration::from_secs(2);
        while !client.is_closed() {
            assert!(
                Instant::now() < deadline,
                "pump must terminate after peer loss"
            );
            thread::sleep(Duration::from_millis(1));
        }
        let initiating = client.last_error().unwrap();
        let mut called = false;
        let error = client
            .close_with(|| {
                called = true;
                Err(io::Error::other("worker close failure"))
            })
            .unwrap_err()
            .to_string();
        assert!(called);
        assert!(error.contains(&initiating));
        assert!(error.contains("worker close failure"));
        assert_eq!(client.last_error().as_deref(), Some(initiating.as_str()));
        client.close_with(|| panic!("already closed")).unwrap();
    }

    #[test]
    fn all_compiled_profiles_transfer_both_directions_and_close_terminally() {
        for profile in [
            gr_usbip::profile::ids::DUALSENSE,
            gr_usbip::profile::ids::DUALSHOCK4,
            gr_usbip::profile::ids::XBOX360,
        ] {
            let (worker_playback, client_playback) = UnixStream::pair().unwrap();
            let (worker_microphone, client_microphone) = UnixStream::pair().unwrap();
            let mut client =
                SampleStreams::new(profile, 7, client_playback, client_microphone).unwrap();
            let mut output = Sender::new(
                worker_playback,
                Format::new(profile, Direction::Playback, 7).unwrap(),
            )
            .unwrap();
            let mut input = Receiver::new(
                worker_microphone,
                Format::new(profile, Direction::Microphone, 7).unwrap(),
            )
            .unwrap();
            let out_channels = Format::new(profile, Direction::Playback, 7)
                .unwrap()
                .channels();
            let in_channels = Format::new(profile, Direction::Microphone, 7)
                .unwrap()
                .channels();
            let playback = vec![23_i16; 8 * out_channels];
            assert_eq!(output.send(&playback, 0, false, 0).unwrap(), 8);
            let deadline = Instant::now() + Duration::from_secs(2);
            let mut readback = vec![0_i16; 128 * out_channels];
            loop {
                let read = client.read_playback(&mut readback).unwrap();
                if read.frames == 8 {
                    assert_eq!(read.first_frame, 0);
                    assert!(!read.discontinuity);
                    assert_eq!(&readback[..playback.len()], playback);
                    break;
                }
                assert!(Instant::now() < deadline, "playback delivery stalled");
                thread::sleep(Duration::from_millis(1));
            }
            let microphone = vec![-41_i16; 8 * in_channels];
            assert_eq!(client.write_microphone(&[]).unwrap(), 0);
            assert_eq!(client.write_microphone(&microphone).unwrap(), 8);
            let mut captured = vec![0_i16; 128 * in_channels];
            loop {
                if let Some(read) = input.receive(&mut captured, 0).unwrap() {
                    assert_eq!(read.frames, 8);
                    assert_eq!(read.first_frame, 0);
                    assert_eq!(&captured[..microphone.len()], microphone);
                    break;
                }
                assert!(Instant::now() < deadline, "microphone delivery stalled");
                thread::sleep(Duration::from_millis(1));
            }
            client.close().unwrap();
            client.close().unwrap();
            assert!(client.is_closed());
            assert_eq!(client.last_error(), None);
            assert_eq!(client.read_playback(&mut readback), Err(AudioError::Closed));
            assert_eq!(
                client.write_microphone(&microphone),
                Err(AudioError::Closed)
            );
        }
    }

    #[test]
    fn slow_sample_reader_loses_bounded_frames_with_an_observable_gap() {
        let profile = gr_usbip::profile::ids::DUALSHOCK4;
        let (worker_playback, client_playback) = UnixStream::pair().unwrap();
        let (_worker_microphone, client_microphone) = UnixStream::pair().unwrap();
        let mut client =
            SampleStreams::new(profile, 9, client_playback, client_microphone).unwrap();
        let mut sender = Sender::new(
            worker_playback,
            Format::new(profile, Direction::Playback, 9).unwrap(),
        )
        .unwrap();
        let samples = [71_i16; 128 * 2];
        let deadline = Instant::now() + Duration::from_secs(2);
        for packet in 0..40_u64 {
            loop {
                if sender.send(&samples, packet * 128, false, 0).unwrap() == 128 {
                    break;
                }
                assert!(Instant::now() < deadline, "bounded PCM sender stalled");
                thread::sleep(Duration::from_millis(1));
            }
        }
        while client.dropped_playback_frames() == 0 {
            assert!(
                Instant::now() < deadline,
                "slow consumer did not report overflow"
            );
            thread::sleep(Duration::from_millis(1));
        }
        assert!(client.dropped_playback_frames() <= 40 * 128);
        let mut output = [0_i16; 128 * 2];
        let mut saw_gap = false;
        loop {
            let read = client.read_playback(&mut output).unwrap();
            if read.discontinuity {
                saw_gap = true;
                break;
            }
            if Instant::now() >= deadline {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        assert!(saw_gap, "reported loss must surface as a position gap");
        client.close().unwrap();
    }

    #[test]
    fn bounded_playback_reader_pause_preserves_order_without_prefill() {
        let profile = gr_usbip::profile::ids::DUALSHOCK4;
        let (worker_playback, client_playback) = UnixStream::pair().unwrap();
        let (_worker_microphone, client_microphone) = UnixStream::pair().unwrap();
        let mut client =
            SampleStreams::new(profile, 13, client_playback, client_microphone).unwrap();
        let mut sender = Sender::new(
            worker_playback,
            Format::new(profile, Direction::Playback, 13).unwrap(),
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut block = [0_i16; 128 * 2];
        for packet in 0..24_u64 {
            block.fill(i16::try_from(packet).unwrap());
            loop {
                if sender.send(&block, packet * 128, false, 0).unwrap() == 128 {
                    break;
                }
                assert!(Instant::now() < deadline, "bounded PCM sender stalled");
                thread::sleep(Duration::from_millis(1));
            }
        }
        let mut output = [0_i16; 128 * 2];
        for packet in 0..24_u64 {
            loop {
                let read = client.read_playback(&mut output).unwrap();
                if read.frames == 128 {
                    assert_eq!(read.first_frame, packet * 128);
                    assert!(!read.discontinuity);
                    assert!(
                        output
                            .iter()
                            .all(|sample| *sample == i16::try_from(packet).unwrap())
                    );
                    break;
                }
                assert!(Instant::now() < deadline, "queued PCM delivery stalled");
                thread::sleep(Duration::from_millis(1));
            }
        }
        assert_eq!(client.dropped_playback_frames(), 0);
        client.close().unwrap();
    }

    #[test]
    fn worker_channel_death_terminates_both_sample_handles_and_retains_cause() {
        let (worker_playback, client_playback) = UnixStream::pair().unwrap();
        let (_worker_microphone, client_microphone) = UnixStream::pair().unwrap();
        let mut client = SampleStreams::new(
            gr_usbip::profile::ids::XBOX360,
            11,
            client_playback,
            client_microphone,
        )
        .unwrap();
        drop(worker_playback);
        let deadline = Instant::now() + Duration::from_secs(2);
        while !client.is_closed() {
            assert!(
                Instant::now() < deadline,
                "worker loss did not close the sample pump"
            );
            thread::sleep(Duration::from_millis(1));
        }
        assert!(client.last_error().is_some());
        assert_eq!(client.read_playback(&mut [0; 256]), Err(AudioError::Closed));
        assert_eq!(client.write_microphone(&[0]), Err(AudioError::Closed));
        client.close().unwrap_err();
        assert!(client.last_error().is_some());
    }
}
