use super::{assert_direction_latency, marker_deficits, marker_frame_errors, marker_source};
use gr_audio_contract::{AudioAccess, AudioExposure, AudioOptions, AudioProfile, SampleDirection};
use gr_audio_linux::Session;
use std::time::{Duration, Instant};

pub(super) fn latency_graph_source_to_library_samples() {
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };
    let seconds: u64 = std::env::var("VIRTUALGAMEPAD_AUDIO_TRIAL_SECONDS")
        .ok()
        .map_or(8, |s| s.parse().expect("integer trial duration"));
    assert!((8..=62).contains(&seconds));
    let blocks = usize::try_from(seconds * 48000 / 128).unwrap();
    let mut session = Session::open(
        &closure_profile(),
        AudioOptions::new(AudioExposure::Emulated),
        1403,
    )
    .unwrap();
    let channels = session.endpoints()[0].format.channels().len();
    let stamps: Arc<Vec<AtomicU64>> = Arc::new((0..blocks).map(|_| AtomicU64::new(0)).collect());
    let started = Instant::now();
    let source = marker_source::Source::start(
        session.endpoints()[0].host_node.clone(),
        stamps.clone(),
        started,
        channels,
    );
    let observations = marker_source::Observations::for_trial(blocks);
    let mut buffer = [0; 4096];
    let mut queue_gaps = 0_u64;
    let mut expected_position = None;
    let mut position_gaps = 0_u64;
    while started.elapsed() < Duration::from_secs(seconds + 5)
        && observations.counts[blocks - 1].load(Ordering::Acquire) < 128
    {
        let read = session.read_playback(&mut buffer).unwrap();
        if read.frames > 0 {
            queue_gaps += u64::from(read.discontinuity);
            if expected_position.is_some_and(|position| position != read.first_frame) {
                position_gaps += 1;
            }
            expected_position = Some(read.first_frame + read.frames as u64);
        }
        let now = u64::try_from(started.elapsed().as_nanos()).unwrap();
        observations.record_samples(&buffer[..read.frames * channels], channels, &stamps, now);
        std::thread::sleep(Duration::from_micros(500));
    }
    let (mut latencies, counts, invalid) = observations.snapshot(&stamps);
    let missing: Vec<_> = counts
        .iter()
        .enumerate()
        .filter(|(i, n)| stamps[*i].load(Ordering::Acquire) > 2_000_000_000 && **n != 128)
        .take(12)
        .collect();
    eprintln!(
        "first incomplete graph markers: {missing:?}; queue_gaps={queue_gaps} position_gaps={position_gaps}; clocks: {:?}",
        session.timings()
    );
    let generated = source.generated_frames();
    eprintln!(
        "marker_producer_frames={generated} planned_frames={} consumer_frames={} drain_seconds=5",
        blocks * 128,
        counts.iter().sum::<usize>()
    );
    drop(source);
    session.close();
    assert!(session.error().is_none());
    assert_eq!(
        generated,
        (blocks * 128) as u64,
        "producer did not submit every planned marker"
    );
    assert_graph_trial_latency(
        "graph_source_to_library",
        &mut latencies,
        invalid,
        Some(session.dropped_playback_frames()),
        &stamps,
        &counts,
    );
}

/// Localize graph delivery independently of Session and the library PCM queue.

pub(super) fn latency_graph_direct_control() {
    use std::sync::{Arc, atomic::AtomicU64};
    let blocks = usize::try_from(trial_seconds() * 48_000 / 128).unwrap();
    let stamps: Arc<Vec<AtomicU64>> = Arc::new((0..blocks).map(|_| AtomicU64::new(0)).collect());
    let observations = marker_source::Observations::for_trial(blocks);
    let started = Instant::now();
    let target = format!("virtualgamepad.direct-control.{}", std::process::id());
    let sink = marker_source::direct_sink(
        target.clone(),
        stamps.clone(),
        started,
        2,
        observations.clone(),
    );
    let source = marker_source::Source::start(target, stamps.clone(), started, 2);
    while observations.counts[blocks - 1].load(std::sync::atomic::Ordering::Acquire) < 128
        && started.elapsed() < Duration::from_secs(trial_seconds() + 5)
    {
        std::thread::sleep(Duration::from_millis(1));
    }
    let generated = source.generated_frames();
    eprintln!(
        "direct_control process_stats=(calls,buffers,empty,max_measured_gap_ns) source={:?} capture={:?}; queue return status unobserved by Rust RAII binding",
        source.process_accounting(),
        sink.process_accounting()
    );
    drop(source);
    drop(sink);
    eprintln!(
        "direct_control ready_buffers={} coalesced_callbacks={}",
        observations.ready_buffers().0,
        observations.ready_buffers().1
    );
    let (mut latencies, counts, invalid) = observations.snapshot(&stamps);
    eprintln!(
        "direct_control producer_frames={generated} planned_frames={} consumer_frames={} queue=absent",
        blocks * 128,
        counts.iter().sum::<usize>()
    );
    let deficits = marker_deficits(&counts, &stamps);
    eprintln!(
        "direct_control deficit_blocks={} first_16=(marker,missing_frames,producer_ns) {:?}",
        deficits.len(),
        &deficits[..deficits.len().min(16)]
    );
    assert_eq!(generated, (blocks * 128) as u64);
    assert_graph_trial_latency(
        "direct_graph_control",
        &mut latencies,
        invalid,
        None,
        &stamps,
        &counts,
    );
}

pub(super) fn latency_graph_native_playback() {
    native_graph_latency(SampleDirection::HostToController);
}

pub(super) fn latency_graph_native_microphone() {
    native_graph_latency(SampleDirection::ControllerToHost);
}

fn native_graph_latency(direction: SampleDirection) {
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };
    let seconds = trial_seconds();
    let blocks = usize::try_from(seconds * 48000 / 128).unwrap();
    let mut session = Session::open(
        &closure_profile(),
        AudioOptions::new(AudioExposure::Emulated)
            .with_playback_access(AudioAccess::NativeClient)
            .with_microphone_access(AudioAccess::NativeClient),
        1404,
    )
    .unwrap();
    let endpoint = session
        .endpoints()
        .iter()
        .find(|e| e.direction == direction)
        .unwrap();
    let channels = endpoint.format.channels().len();
    let (source_node, capture_node) = if direction == SampleDirection::HostToController {
        (
            endpoint.host_node.clone(),
            endpoint.caller_node.clone().unwrap(),
        )
    } else {
        (
            endpoint.caller_node.clone().unwrap(),
            endpoint.host_node.clone(),
        )
    };
    let stamps: Arc<Vec<AtomicU64>> = Arc::new((0..blocks).map(|_| AtomicU64::new(0)).collect());
    let observations = marker_source::Observations::for_trial(blocks);
    let started = Instant::now();
    let capture = marker_source::capture(
        capture_node,
        stamps.clone(),
        started,
        channels,
        observations.clone(),
    );
    let source = marker_source::Source::start(source_node, stamps.clone(), started, channels);
    while started.elapsed() < Duration::from_secs(seconds + 5)
        && observations.counts[blocks - 1].load(Ordering::Acquire) < 128
    {
        std::thread::sleep(Duration::from_millis(1));
    }
    let generated = source.generated_frames();
    drop(source);
    drop(capture);
    let (mut latencies, counts, invalid) = observations.snapshot(&stamps);
    eprintln!(
        "marker_producer_frames={generated} planned_frames={} consumer_frames={} drain_seconds=5",
        blocks * 128,
        counts.iter().sum::<usize>()
    );
    assert_eq!(
        generated,
        (blocks * 128) as u64,
        "producer did not submit every planned marker"
    );
    eprintln!(
        "native_graph_timings={:?} underrun_frames={}",
        session.timings(),
        session.underrun_frames()
    );
    session.close();
    assert!(session.error().is_none());
    assert!(!session.failed());
    assert_graph_trial_latency(
        if direction == SampleDirection::HostToController {
            "graph_native_playback"
        } else {
            "graph_native_microphone"
        },
        &mut latencies,
        invalid,
        Some(session.dropped_playback_frames()),
        &stamps,
        &counts,
    );
}

fn assert_graph_trial_latency(
    label: &str,
    latencies: &mut [u64],
    invalid: usize,
    dropped: Option<u64>,
    stamps: &[std::sync::atomic::AtomicU64],
    counts: &[usize],
) {
    let window =
        marker_source::trial_window(stamps, counts).expect("complete steady production window");
    eprintln!(
        "{label} warmup_frames=96000 measured_frames={} producer_ns={} drain_excluded=true",
        window.frames, window.producer_ns
    );
    assert_direction_latency(
        label,
        latencies,
        invalid,
        dropped,
        window.frames,
        (window.missing, window.duplicate),
    );
}

fn trial_seconds() -> u64 {
    let seconds = std::env::var("VIRTUALGAMEPAD_AUDIO_TRIAL_SECONDS")
        .ok()
        .map_or(8, |s| s.parse().expect("integer trial duration"));
    assert!((8..=62).contains(&seconds));
    seconds
}
fn closure_profile() -> AudioProfile {
    use gr_curated_controllers::audio;
    match std::env::var("VIRTUALGAMEPAD_AUDIO_FAMILY")
        .as_deref()
        .unwrap_or("dualsense")
    {
        "dualsense" => audio::dualsense(AudioExposure::Emulated),
        "dualshock4" => audio::dualshock4(AudioExposure::Emulated),
        "xbox360" => audio::xbox360(AudioExposure::Emulated),
        _ => panic!("unknown compiled acceptance profile"),
    }
    .unwrap()
}

pub(super) fn latency_graph_library_microphone() {
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };
    let seconds = trial_seconds();
    let blocks = usize::try_from(seconds * 48000 / 128).unwrap();
    let mut session = Session::open(
        &closure_profile(),
        AudioOptions::new(AudioExposure::Emulated),
        1405,
    )
    .unwrap();
    let channels = session.endpoints()[1].format.channels().len();
    let stamps: Arc<Vec<AtomicU64>> = Arc::new((0..blocks).map(|_| AtomicU64::new(0)).collect());
    let observations = marker_source::Observations::for_trial(blocks);
    let started = Instant::now();
    let capture = marker_source::capture(
        session.endpoints()[1].host_node.clone(),
        stamps.clone(),
        started,
        channels,
        observations.clone(),
    );
    stamps[0].store(1, Ordering::Release);
    let priming = marker_source::block_samples(0, channels);
    while observations.counts[0].load(Ordering::Acquire) < 1024 {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "capture readiness deadline"
        );
        session.write_microphone(&priming).unwrap();
        std::thread::sleep(Duration::from_nanos(128 * 1_000_000_000 / 48000));
    }
    let streaming_started = Instant::now();
    let mut generated = 0_usize;
    // Follow graph consumption instead of a separate wall-clock producer. Keep
    // one graph block available, but do not accumulate spare queue capacity as
    // steady-state latency. The private lab controls the nominal quantum.
    let graph_quantum = std::env::var("VIRTUALGAMEPAD_AUDIO_LAB_QUANTUM")
        .ok()
        .map_or(512, |value| value.parse().expect("integer graph quantum"));
    assert!([128, 256, 512].contains(&graph_quantum));
    for block in 1..blocks {
        let ready_deadline = Instant::now() + Duration::from_secs(1);
        while session.queued_microphone_frames().unwrap() > graph_quantum - 128 {
            assert!(
                Instant::now() < ready_deadline,
                "graph stopped consuming microphone"
            );
            std::thread::sleep(Duration::from_micros(250));
        }
        let samples = marker_source::block_samples(block, channels);
        stamps[block].store(
            u64::try_from(started.elapsed().as_nanos()).unwrap() + 1,
            Ordering::Release,
        );
        let mut offset = 0;
        let deadline = Instant::now() + Duration::from_secs(1);
        while offset < samples.len() {
            assert!(Instant::now() < deadline);
            let accepted = session.write_microphone(&samples[offset..]).unwrap();
            generated += accepted;
            offset += accepted * channels;
            if offset < samples.len() {
                std::thread::sleep(Duration::from_micros(500));
            }
        }
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while observations.counts[blocks - 1].load(Ordering::Acquire) < 128 && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(1));
    }
    let streaming_elapsed = streaming_started.elapsed();
    eprintln!(
        "graph_library_microphone_wall_seconds={:.3} timings={:?}",
        streaming_elapsed.as_secs_f64(),
        session.timings()
    );
    drop(capture);
    let (mut latencies, counts, invalid) = observations.snapshot(&stamps);
    eprintln!(
        "marker_producer_frames={generated} planned_frames={} consumer_frames={} warmup_marker=1 drain_seconds=3",
        (blocks - 1) * 128,
        counts.iter().sum::<usize>()
    );
    assert_eq!(generated, (blocks - 1) * 128);
    session.close();
    assert!(session.error().is_none());
    assert!(!session.failed());
    assert_graph_trial_latency(
        "graph_library_microphone",
        &mut latencies,
        invalid,
        None,
        &stamps,
        &counts,
    );
    assert!(
        streaming_elapsed <= Duration::from_millis(seconds * 1_100),
        "graph delivered microphone frames below 90% of nominal real-time rate"
    );
}

#[allow(clippy::too_many_lines)] // Keep simultaneous streams, clocks and owned drain/teardown in one acceptance scenario.
pub(super) fn latency_graph_duplex() {
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };
    let ownership =
        std::env::var("VIRTUALGAMEPAD_AUDIO_OWNERSHIP").unwrap_or_else(|_| "native-native".into());
    let (playback_access, microphone_access) = match ownership.as_str() {
        "samples-samples" => (AudioAccess::Samples, AudioAccess::Samples),
        "samples-native" => (AudioAccess::Samples, AudioAccess::NativeClient),
        "native-samples" => (AudioAccess::NativeClient, AudioAccess::Samples),
        "native-native" => (AudioAccess::NativeClient, AudioAccess::NativeClient),
        _ => panic!("unknown duplex ownership"),
    };
    let seconds = trial_seconds();
    let blocks = usize::try_from(seconds * 48_000 / 128).unwrap();
    let mut session = Session::open(
        &closure_profile(),
        AudioOptions::new(AudioExposure::Emulated)
            .with_playback_access(playback_access)
            .with_microphone_access(microphone_access),
        1600,
    )
    .unwrap();
    let playback = session.endpoints()[0].clone();
    let microphone = session.endpoints()[1].clone();
    let pch = playback.format.channels().len();
    let mch = microphone.format.channels().len();
    let pstamps: Arc<Vec<AtomicU64>> = Arc::new((0..blocks).map(|_| AtomicU64::new(0)).collect());
    let mstamps: Arc<Vec<AtomicU64>> = Arc::new((0..blocks).map(|_| AtomicU64::new(0)).collect());
    let pobs = marker_source::Observations::for_trial(blocks);
    let mobs = marker_source::Observations::for_trial(blocks);
    let started = Instant::now();
    let pcapture = playback
        .caller_node
        .clone()
        .map(|target| marker_source::capture(target, pstamps.clone(), started, pch, pobs.clone()));
    let mcapture = marker_source::capture(
        microphone.host_node,
        mstamps.clone(),
        started,
        mch,
        mobs.clone(),
    );
    let psource = marker_source::Source::start(playback.host_node, pstamps.clone(), started, pch);
    let msource = microphone
        .caller_node
        .map(|target| marker_source::Source::start(target, mstamps.clone(), started, mch));
    let quantum = std::env::var("VIRTUALGAMEPAD_AUDIO_LAB_QUANTUM")
        .ok()
        .map_or(512, |v| v.parse::<usize>().unwrap());
    assert!([128, 256, 512].contains(&quantum));
    let mut block = 1;
    let mut microphone_generated = 0;
    let priming = marker_source::block_samples(0, mch);
    let mut buffer = vec![0; 4096 * pch];
    while started.elapsed() < Duration::from_secs(seconds + 8) {
        if playback_access == AudioAccess::Samples {
            let read = session.read_playback(&mut buffer).unwrap();
            let bytes: Vec<_> = buffer[..read.frames * pch]
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect();
            pobs.record(
                &bytes,
                pch,
                &pstamps,
                u64::try_from(started.elapsed().as_nanos()).unwrap(),
            );
        }
        if microphone_access == AudioAccess::Samples
            && block < blocks
            && session.queued_microphone_frames().unwrap() <= quantum - 128
        {
            if mobs.counts[0].load(Ordering::Acquire) < 1024 {
                mstamps[0].store(1, Ordering::Release);
                assert_eq!(session.write_microphone(&priming).unwrap(), 128);
            } else {
                let samples = marker_source::block_samples(block, mch);
                mstamps[block].store(
                    u64::try_from(started.elapsed().as_nanos()).unwrap() + 1,
                    Ordering::Release,
                );
                assert_eq!(session.write_microphone(&samples).unwrap(), 128);
                microphone_generated += 128;
                block += 1;
            }
        }
        if pobs.counts[blocks - 1].load(Ordering::Acquire) >= 128
            && mobs.counts[blocks - 1].load(Ordering::Acquire) >= 128
        {
            break;
        }
        std::thread::sleep(Duration::from_micros(250));
    }
    let playback_generated = psource.generated_frames();
    let native_microphone_generated = msource
        .as_ref()
        .map(marker_source::Source::generated_frames);
    drop(psource);
    drop(msource);
    drop(pcapture);
    drop(mcapture);
    let (mut ptimes, pcounts, pinvalid) = pobs.snapshot(&pstamps);
    let (mut mtimes, mcounts, minvalid) = mobs.snapshot(&mstamps);
    eprintln!(
        "duplex ownership={ownership} producer_playback={playback_generated} producer_microphone={native_microphone_generated:?}/{microphone_generated} graph={:?} queue_dropped={} underruns={} client_playback_errors={:?} client_microphone_errors={:?} warmup_seconds=2 drain_limit_seconds=8",
        session.timings(),
        session.dropped_playback_frames(),
        session.underrun_frames(),
        marker_frame_errors(&pcounts, &pstamps),
        marker_frame_errors(&mcounts, &mstamps)
    );
    session.close();
    session.close();
    assert!(session.error().is_none());
    assert_eq!(playback_generated, (blocks * 128) as u64);
    if let Some(generated) = native_microphone_generated {
        assert_eq!(generated, (blocks * 128) as u64);
    } else {
        assert_eq!(microphone_generated, (blocks - 1) * 128);
    }
    assert_graph_trial_latency(
        "duplex_playback",
        &mut ptimes,
        pinvalid,
        Some(session.dropped_playback_frames()),
        &pstamps,
        &pcounts,
    );
    assert_graph_trial_latency(
        "duplex_microphone",
        &mut mtimes,
        minvalid,
        None,
        &mstamps,
        &mcounts,
    );
}
