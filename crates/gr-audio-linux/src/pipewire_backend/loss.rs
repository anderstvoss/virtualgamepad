use super::backend;
use gr_audio_contract::{AudioError, queue::PcmProducer};
use pipewire::spa;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

// libspa 0.10 exposes CORRUPTED but omits SPA_CHUNK_FLAG_EMPTY (1 << 1).
const SPA_CHUNK_FLAG_EMPTY: i32 = 1 << 1;

/// Reason for rejecting graph input frames before queue admission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputLossReason {
    Empty,
    Corrupted,
    QueueOverflow,
}
/// One immutable entry in a preallocated, append-only callback loss ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputLossEvent {
    pub reason: InputLossReason,
    /// Input media position, including earlier rejected buffers; not producer identity.
    pub first_frame: u64,
    pub frames: u64,
    /// Raw graph clock observation, unavailable when the stream clock could not be read.
    pub graph_ticks: Option<u64>,
}
/// The first 64 rejected ranges for an input, with explicit subsequent event omission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputLossTrace {
    pub endpoint: String,
    pub received_frames: u64,
    pub events: Vec<InputLossEvent>,
    pub omitted_events: u64,
}
const LOSS_EVENTS: usize = 64;
#[derive(Default)]
struct LossSlot {
    reason: AtomicU64,
    first_frame: AtomicU64,
    frames: AtomicU64,
    graph_ticks: AtomicU64,
    clock_available: AtomicBool,
}
pub(super) struct InputLoss {
    empty: AtomicU64,
    corrupted: AtomicU64,
    overflow: AtomicU64,
    received: AtomicU64,
    published: AtomicUsize,
    omitted: AtomicU64,
    events: [LossSlot; LOSS_EVENTS],
}
impl Default for InputLoss {
    fn default() -> Self {
        Self {
            empty: AtomicU64::new(0),
            corrupted: AtomicU64::new(0),
            overflow: AtomicU64::new(0),
            received: AtomicU64::new(0),
            published: AtomicUsize::new(0),
            omitted: AtomicU64::new(0),
            events: std::array::from_fn(|_| LossSlot::default()),
        }
    }
}
impl InputLoss {
    // One process callback owns each endpoint. Slots are never rewritten, and
    // release publication makes their immutable fields visible to observers.
    fn record(&self, reason: InputLossReason, first_frame: u64, frames: u64, ticks: Option<u64>) {
        if frames == 0 {
            return;
        }
        let index = self.published.load(Ordering::Relaxed);
        let Some(slot) = self.events.get(index) else {
            self.omitted.fetch_add(1, Ordering::Relaxed);
            return;
        };
        let code = match reason {
            InputLossReason::Empty => 1,
            InputLossReason::Corrupted => 2,
            InputLossReason::QueueOverflow => 3,
        };
        slot.reason.store(code, Ordering::Relaxed);
        slot.first_frame.store(first_frame, Ordering::Relaxed);
        slot.frames.store(frames, Ordering::Relaxed);
        slot.graph_ticks
            .store(ticks.unwrap_or(0), Ordering::Relaxed);
        slot.clock_available
            .store(ticks.is_some(), Ordering::Relaxed);
        self.published.store(index + 1, Ordering::Release);
    }
    pub(super) fn trace(&self, endpoint: String) -> InputLossTrace {
        let count = self.published.load(Ordering::Acquire);
        let events = self.events[..count]
            .iter()
            .map(|slot| InputLossEvent {
                reason: match slot.reason.load(Ordering::Relaxed) {
                    1 => InputLossReason::Empty,
                    2 => InputLossReason::Corrupted,
                    3 => InputLossReason::QueueOverflow,
                    _ => unreachable!("published loss reason"),
                },
                first_frame: slot.first_frame.load(Ordering::Relaxed),
                frames: slot.frames.load(Ordering::Relaxed),
                graph_ticks: slot
                    .clock_available
                    .load(Ordering::Relaxed)
                    .then(|| slot.graph_ticks.load(Ordering::Relaxed)),
            })
            .collect();
        InputLossTrace {
            endpoint,
            received_frames: self.received.load(Ordering::Relaxed),
            events,
            omitted_events: self.omitted.load(Ordering::Relaxed),
        }
    }

    pub(super) fn frames(&self) -> (u64, u64, u64) {
        (
            self.empty.load(Ordering::Relaxed),
            self.corrupted.load(Ordering::Relaxed),
            self.overflow.load(Ordering::Relaxed),
        )
    }
}

pub(super) fn record_source_silence(total: &AtomicU64, direction: &AtomicU64, frames: usize) {
    let frames = frames as u64;
    if frames != 0 {
        total.fetch_add(frames, Ordering::Relaxed);
        direction.fetch_add(frames, Ordering::Relaxed);
    }
}

pub(super) fn ingest(
    tx: &mut PcmProducer,
    scratch: &mut [i16],
    channels: usize,
    bytes: &[u8],
    flags: i32,
    loss: &InputLoss,
    graph_ticks: Option<u64>,
) -> Result<(), AudioError> {
    if !bytes.len().is_multiple_of(channels * 2) {
        return Err(AudioError::InvalidRequirement);
    }
    let frames = u64::try_from(bytes.len() / (channels * 2)).map_err(backend)?;
    let first_frame = loss.received.load(Ordering::Relaxed);
    let end = first_frame
        .checked_add(frames)
        .ok_or(AudioError::InvalidRequirement)?;
    loss.received.store(end, Ordering::Relaxed);
    if flags & spa::buffer::ChunkFlags::CORRUPTED.bits() != 0 {
        let frames = u64::try_from(bytes.len() / (channels * 2)).map_err(backend)?;
        tx.discard(frames)?;
        loss.corrupted.fetch_add(frames, Ordering::Relaxed);
        loss.record(InputLossReason::Corrupted, first_frame, frames, graph_ticks);
        return Ok(());
    }
    // EMPTY means the host supplied no sample content. Account for its media
    // time as loss, so callers observe a gap instead of fabricated silence that
    // looks like accepted controller audio.
    let empty = flags & SPA_CHUNK_FLAG_EMPTY != 0;
    if empty {
        let frames = u64::try_from(bytes.len() / (channels * 2)).map_err(backend)?;
        tx.discard(frames)?;
        loss.empty.fetch_add(frames, Ordering::Relaxed);
        loss.record(InputLossReason::Empty, first_frame, frames, graph_ticks);
        return Ok(());
    }
    let mut position = first_frame;
    for packet in bytes.chunks(scratch.len() / channels * channels * 2) {
        let count = packet.len() / 2;
        for (sample, pair) in scratch[..count].iter_mut().zip(packet.chunks_exact(2)) {
            *sample = i16::from_le_bytes([pair[0], pair[1]]);
        }
        let n = tx.push(&scratch[..count])?;
        let discarded = u64::try_from(count / channels - n).map_err(backend)?;
        tx.discard(discarded)?;
        loss.overflow.fetch_add(discarded, Ordering::Relaxed);
        loss.record(
            InputLossReason::QueueOverflow,
            position + n as u64,
            discarded,
            graph_ticks,
        );
        position += (count / channels) as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_audio_contract::{AudioChannel as C, PcmFormat, queue::pcm_queue};
    use std::{sync::Arc, thread};

    #[test]
    fn corrupted_and_empty_chunks_report_loss_without_fabricating_samples() {
        let format = PcmFormat::new(48_000, &[C::AudibleLeft, C::AudibleRight]).unwrap();
        let (mut tx, mut rx) = pcm_queue(&format, 4).unwrap();
        let mut scratch = [0; 16];
        let loss = InputLoss::default();
        ingest(
            &mut tx,
            &mut scratch,
            2,
            &[1, 0, 2, 0],
            spa::buffer::ChunkFlags::CORRUPTED.bits(),
            &loss,
            None,
        )
        .unwrap();
        ingest(
            &mut tx,
            &mut scratch,
            2,
            &[99, 99, 99, 99],
            SPA_CHUNK_FLAG_EMPTY,
            &loss,
            None,
        )
        .unwrap();
        ingest(&mut tx, &mut scratch, 2, &[3, 0, 4, 0], 0, &loss, None).unwrap();
        let mut samples = [42; 2];
        let read = rx.read(&mut samples).unwrap();
        assert_eq!(samples, [3, 4]);
        assert_eq!(read.first_frame, 2);
        assert!(read.discontinuity);
        assert_eq!(rx.discarded_frames(), 2);
        assert_eq!(loss.frames(), (1, 1, 0));
        assert!(ingest(&mut tx, &mut scratch, 2, &[0; 3], 0, &loss, None).is_err());
    }
    #[test]
    fn input_loss_reasons_reconcile_without_double_counting_flags_or_overflow() {
        let format = PcmFormat::new(48_000, &[C::Microphone]).unwrap();
        let (mut tx, rx) = pcm_queue(&format, 4).unwrap();
        let loss = InputLoss::default();
        let mut scratch = [0; 16];
        ingest(&mut tx, &mut scratch, 1, &[1; 12], 0, &loss, None).unwrap();
        ingest(
            &mut tx,
            &mut scratch,
            1,
            &[0; 4],
            SPA_CHUNK_FLAG_EMPTY | spa::buffer::ChunkFlags::CORRUPTED.bits(),
            &loss,
            None,
        )
        .unwrap();
        ingest(
            &mut tx,
            &mut scratch,
            1,
            &[0; 6],
            SPA_CHUNK_FLAG_EMPTY,
            &loss,
            None,
        )
        .unwrap();
        assert_eq!(loss.frames(), (3, 2, 2));
        assert_eq!(rx.discarded_frames(), 7);
        assert!(ingest(&mut tx, &mut scratch, 1, &[0; 3], 0, &loss, None).is_err());
        assert_eq!(loss.frames(), (3, 2, 2));
    }

    #[test]
    fn input_loss_ledger_tracks_media_positions_and_unknown_clocks() {
        let format = PcmFormat::new(48_000, &[C::Microphone]).unwrap();
        let (mut tx, rx) = pcm_queue(&format, 4).unwrap();
        let loss = InputLoss::default();
        let mut scratch = [0; 32];
        ingest(&mut tx, &mut scratch, 1, &[1; 4], 0, &loss, Some(10)).unwrap();
        ingest(
            &mut tx,
            &mut scratch,
            1,
            &[0; 6],
            SPA_CHUNK_FLAG_EMPTY,
            &loss,
            None,
        )
        .unwrap();
        ingest(
            &mut tx,
            &mut scratch,
            1,
            &[0; 2],
            spa::buffer::ChunkFlags::CORRUPTED.bits(),
            &loss,
            Some(15),
        )
        .unwrap();
        ingest(&mut tx, &mut scratch, 1, &[1; 20], 0, &loss, Some(16)).unwrap();
        let trace = loss.trace("synthetic.input".into());
        assert_eq!(trace.received_frames, 16);
        assert_eq!(trace.omitted_events, 0);
        assert_eq!(
            trace.events,
            vec![
                InputLossEvent {
                    reason: InputLossReason::Empty,
                    first_frame: 2,
                    frames: 3,
                    graph_ticks: None
                },
                InputLossEvent {
                    reason: InputLossReason::Corrupted,
                    first_frame: 5,
                    frames: 1,
                    graph_ticks: Some(15)
                },
                InputLossEvent {
                    reason: InputLossReason::QueueOverflow,
                    first_frame: 8,
                    frames: 8,
                    graph_ticks: Some(16)
                },
            ]
        );
        assert_eq!(loss.frames(), (3, 1, 8));
        assert_eq!(rx.discarded_frames(), 12);
        assert!(ingest(&mut tx, &mut scratch, 1, &[0; 3], 0, &loss, None).is_err());
        assert_eq!(loss.trace("synthetic.input".into()), trace);
    }

    #[test]
    fn input_loss_ledger_is_bounded_and_preserves_omitted_counts() {
        let format = PcmFormat::new(48_000, &[C::Microphone]).unwrap();
        let (mut tx, rx) = pcm_queue(&format, 4).unwrap();
        let loss = InputLoss::default();
        let mut scratch = [0; 16];
        for frame in 0..70 {
            ingest(
                &mut tx,
                &mut scratch,
                1,
                &[0; 2],
                SPA_CHUNK_FLAG_EMPTY,
                &loss,
                Some(frame),
            )
            .unwrap();
        }
        let trace = loss.trace("synthetic.input".into());
        assert_eq!(trace.events.len(), LOSS_EVENTS);
        assert_eq!(trace.received_frames, 70);
        assert_eq!(trace.omitted_events, 6);
        assert_eq!(trace.events.last().unwrap().first_frame, 63);
        assert_eq!(rx.discarded_frames(), 70);
        loss.received.store(u64::MAX, Ordering::Relaxed);
        assert!(
            ingest(
                &mut tx,
                &mut scratch,
                1,
                &[0; 2],
                SPA_CHUNK_FLAG_EMPTY,
                &loss,
                None
            )
            .is_err()
        );
        assert_eq!(loss.trace("synthetic.input".into()).omitted_events, 6);
    }

    #[test]
    fn input_loss_publication_never_exposes_partial_or_rewritten_entries() {
        let loss = Arc::new(InputLoss::default());
        let writer = loss.clone();
        let task = thread::spawn(move || {
            for frame in 0..1000 {
                writer.record(InputLossReason::Empty, frame, 1, Some(frame + 10));
            }
        });
        while !task.is_finished() {
            let trace = loss.trace("synthetic.input".into());
            for (index, event) in trace.events.iter().enumerate() {
                assert_eq!(event.first_frame, index as u64);
                assert_eq!(event.frames, 1);
                assert_eq!(event.graph_ticks, Some(index as u64 + 10));
                assert_eq!(event.reason, InputLossReason::Empty);
            }
        }
        task.join().unwrap();
        let trace = loss.trace("synthetic.input".into());
        assert_eq!(trace.events.len(), LOSS_EVENTS);
        assert_eq!(trace.omitted_events, 936);
        assert_eq!(trace.events[0].first_frame, 0);
    }
}
