use super::*;

#[allow(clippy::too_many_lines)] // Retain the owned ALSA child and controller through bounded drain.
pub(super) fn public_sample_exchange(
    controller: &mut impl PublicSampleController,
    family: &str,
    playback_channels: usize,
    microphone_channels: usize,
) -> bool {
    use std::io::Read;
    use std::os::fd::OwnedFd;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    struct OwnedHost {
        child: Child,
        reaped: bool,
    }
    impl Drop for OwnedHost {
        fn drop(&mut self) {
            if !self.reaped {
                // The unreaped group leader reserves this process identity.
                // ALSA grandchildren inherit the dedicated process group.
                let _ = Command::new("/usr/bin/kill")
                    .args(["-KILL", "--", &format!("-{}", self.child.id())])
                    .status();
                let _ = self.child.kill();
                self.child.wait().expect("owned ALSA helper must be reaped");
            }
        }
    }
    let audio = controller.sample_audio();
    let card = audio.endpoints()[0].host().alsa_pcm().unwrap().0.to_owned();
    let instance = std::env::var("VIRTUALGAMEPAD_PUBLIC_USB_MARKER_INSTANCE").unwrap();
    // Bridge metrics are cached at 100 ms intervals. Record the pretrial
    // snapshot separately: prior lifecycle clients must not be mistaken
    // for marker-trial graph loss.
    #[cfg(feature = "experimental")]
    let graph_dropped_before =
        crate::experimental::audio_instrumentation(audio).native_microphone_dropped_frames();
    let native_playback = audio.endpoints()[0]
        .caller()
        .and_then(crate::AudioEndpointSelector::pipewire_node)
        .map(str::to_owned);
    let native_microphone = audio.endpoints()[1]
        .caller()
        .and_then(crate::AudioEndpointSelector::pipewire_node)
        .map(str::to_owned);
    let script = concat!(
        "__name__='captured_validator'\n",
        include_str!("../../../../scripts/validate-usb-audio-live.py"),
        "\n__name__='__main__'\n",
        include_str!("../../../../scripts/validate-usb-public-samples.py")
    );
    let (mut output, child_output) = UnixStream::pair().unwrap();
    output
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut command = Command::new("python3");
    command.args([
        "-I",
        "-c",
        script,
        "--family",
        family,
        "--card-id",
        &card,
        "--instance",
        &instance,
    ]);
    if let Some(node) = &native_playback {
        command.args(["--playback-node", node]);
    }
    if let Some(node) = &native_microphone {
        command.args(["--microphone-node", node]);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::from(OwnedFd::from(child_output)))
        .process_group(0);
    let child = spawn_public_host(command);
    let mut host = OwnedHost {
        child,
        reaped: false,
    };
    let mut ready = [0];
    output.read_exact(&mut ready).unwrap();
    assert_eq!(ready, [b'R']);
    let mut playback = vec![0; 256 * playback_channels];
    let mut seen = vec![0_u8; 144_000];
    let mut microphone_produced = 0;
    let mut invalid = 0;
    let deadline = std::time::Instant::now()
        + Duration::from_secs(if native_playback.is_some() { 24 } else { 14 });
    let mut status = None;
    let mut drain_until = None;
    let mut previous_cycle = std::time::Instant::now();
    let mut largest_delays = [[0_u64; 8]; 8];
    let mut maximum_service_us = 0;
    let mut maximum_read_us = 0;
    let mut previous_sleep_us = 0;
    let mut previous_write_us = 0;
    let timer_slack = std::fs::read_to_string("/proc/thread-self/timerslack_ns");
    let scheduling = std::fs::read_to_string("/proc/thread-self/sched")
        .map(|text| text.chars().take(2048).collect::<String>());
    println!(
        "public_usb_caller_scheduling family={family} timer_slack={timer_slack:?} sched={scheduling:?}"
    );
    loop {
        let cycle = std::time::Instant::now();
        let interval_us =
            u64::try_from(cycle.duration_since(previous_cycle).as_micros()).unwrap();
        previous_cycle = cycle;
        controller.service_input();
        let service_us = u64::try_from(cycle.elapsed().as_micros()).unwrap();
        maximum_service_us = maximum_service_us.max(service_us);
        let audio = controller.sample_audio();
        if native_playback.is_none() {
            let read_begin = std::time::Instant::now();
            let observation = audio.read_playback(&mut playback).unwrap();
            maximum_read_us =
                maximum_read_us.max(u64::try_from(read_begin.elapsed().as_micros()).unwrap());
            for frame in playback[..observation.frames * playback_channels]
                .chunks_exact(playback_channels)
            {
                if !record_public_playback(&mut seen, frame, 96_000) {
                    invalid += 1;
                }
            }
        }
        if status.is_none() && native_microphone.is_none() {
            let credit_begin = std::time::Instant::now();
            let consumed =
                usize::try_from(audio.microphone_consumed_frames().unwrap().unwrap()).unwrap();
            let credit_us = u64::try_from(credit_begin.elapsed().as_micros()).unwrap();
            if interval_us > largest_delays[0][0] {
                largest_delays[0] = [
                    interval_us,
                    service_us,
                    credit_us,
                    u64::try_from(consumed).unwrap(),
                    u64::try_from(microphone_produced).unwrap(),
                    audio.underrun_frames(),
                    previous_sleep_us,
                    previous_write_us,
                ];
                largest_delays.sort_unstable_by_key(|entry| entry[0]);
            }
            let available = public_microphone_credit(
                consumed,
                usize::try_from(audio.underrun_frames()).unwrap(),
                microphone_produced,
            );
            if available > 0 {
                let write_begin = std::time::Instant::now();
                let samples: Vec<_> = (microphone_produced..microphone_produced + available)
                    .flat_map(|frame| public_marker(frame, microphone_channels))
                    .collect();
                microphone_produced += audio.write_microphone(&samples).unwrap();
                previous_write_us = u64::try_from(write_begin.elapsed().as_micros()).unwrap();
            } else {
                previous_write_us = 0;
            }
        }
        if status.is_none() {
            if let Some(finished) = host.child.try_wait().unwrap() {
                host.reaped = true;
                status = Some(finished);
                drain_until = Some(std::time::Instant::now() + Duration::from_secs(2));
            }
        } else if native_playback.is_some() || seen.iter().all(|count| *count == 1) {
            break;
        }
        if drain_until.is_some_and(|until| std::time::Instant::now() >= until) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "public sample exchange exceeded its deadline"
        );
        let sleep_begin = std::time::Instant::now();
        thread::sleep(Duration::from_millis(1));
        previous_sleep_us = u64::try_from(sleep_begin.elapsed().as_micros()).unwrap();
    }
    println!(
        "public_usb_host_exit family={family} playback={:?} microphone={:?} status={:?}",
        native_playback.as_ref().map(|_| "NativeClient"),
        native_microphone.as_ref().map(|_| "NativeClient"),
        status
    );
    let mut receipt = Vec::new();
    output.take(8193).read_to_end(&mut receipt).unwrap();
    assert!(receipt.len() <= 8192);
    let receipt = String::from_utf8(receipt).unwrap();
    let audio = controller.sample_audio();
    let microphone_consumed =
        public_sample_microphone_counter(native_microphone.is_some(), || {
            audio.microphone_consumed_frames()
        })
        .unwrap();
    let microphone_dropped =
        public_sample_microphone_counter(native_microphone.is_some(), || {
            audio.dropped_microphone_frames()
        })
        .unwrap();
    println!(
        "public_usb_sample_counters family={family} microphone_consumed={microphone_consumed:?} microphone_dropped={microphone_dropped:?} underrun={} playback_dropped={} maximum_service_us={maximum_service_us} maximum_read_us={:?} largest_cycle_delays_interval_service_credit_consumed_produced_silence_sleep_write={largest_delays:?}",
        audio.underrun_frames(),
        audio.dropped_playback_frames(),
        native_playback.is_none().then_some(maximum_read_us)
    );
    #[cfg(feature = "experimental")]
    if native_microphone.is_some() {
        let instrumentation = crate::experimental::audio_instrumentation(audio);
        println!(
            "public_usb_native_worker_progress family={family} progress={:?}",
            instrumentation.usb_microphone_progress()
        );
        println!(
            "public_usb_native_silence_trace family={family} trace={:?}",
            instrumentation.native_microphone_silence_trace()
        );
        println!(
            "public_usb_native_host_clock_progress family={family} interval_us_host_frames={:?}",
            instrumentation.native_microphone_host_clock_progress()
        );
        println!(
            "public_usb_native_graph_loss_trace family={family} trace={:?}",
            instrumentation.native_microphone_graph_loss_trace()
        );
        println!(
            "public_usb_native_microphone_counters family={family} graph_dropped={:?} cached_graph_dropped_before={graph_dropped_before:?} cached_trial_graph_drop_delta={:?} graph_loss_empty_corrupted_overflow={:?} queue_frames={:?} bridge_schedule_us={:?} stream_timings={:?}",
            instrumentation.native_microphone_dropped_frames(),
            public_counter_delta(
                graph_dropped_before,
                instrumentation.native_microphone_dropped_frames(),
            ),
            instrumentation.native_microphone_graph_loss_frames(),
            instrumentation.native_microphone_queue_frames(),
            instrumentation.native_bridge_scheduling_us(),
            instrumentation.stream_timings()
        );
    }
    println!("public_usb_sample_capture family={family} receipt={receipt}");
    let (missing, duplicate) = seen.iter().fold((0, 0), |(missing, duplicate), count| {
        (
            missing + usize::from(*count == 0),
            duplicate + usize::from(*count > 1),
        )
    });
    let passed = if native_playback.is_some() {
        println!(
            "public_usb_native_playback_marker_scope family={family} measured_frames=144000 receipt=owned_host_capture"
        );
        public_native_playback_passed(
            status.unwrap().success(),
            microphone_produced,
            native_microphone.is_some(),
            controller.sample_audio().last_error().is_none(),
        )
    } else {
        println!(
            "public_usb_sample_playback family={family} measured_frames=144000 missing={missing} duplicate={duplicate} invalid={invalid} microphone_produced={microphone_produced}"
        );
        public_exchange_passed(
            status.unwrap().success(),
            (missing, duplicate, invalid),
            microphone_produced,
            native_microphone.is_some(),
            controller.sample_audio().last_error().is_none(),
        )
    };
    if native_microphone.is_some() {
        println!("public_usb_native_microphone_exchange family={family} passed={passed}");
    } else {
        println!("public_usb_sample_exchange family={family} passed={passed}");
    }
    passed
}

pub(super) fn collect_public_marker_case(run: impl FnOnce() -> bool) -> bool {
    // An acceptance-cell panic is a failed receipt, never permission to
    // skip cleanup or to omit independent cells from the matrix.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or(false)
}

pub(super) fn terminal_service_failure_cleans_owned_case_and_preserves_next_receipt() {
    use std::cell::RefCell;
    struct OwnedCase<'a>(&'a RefCell<Vec<&'static str>>);
    impl OwnedCase<'_> {
        fn service(&self) -> Result<(), crate::ControllerError> {
            self.0.borrow_mut().push("service");
            Err(crate::ControllerError::Read {
                reason: "synthetic broken pipe".into(),
            })
        }
    }
    impl Drop for OwnedCase<'_> {
        fn drop(&mut self) {
            self.0.borrow_mut().push("close-owned-case");
        }
    }
    let events = RefCell::new(Vec::new());
    assert!(!collect_public_marker_case(|| {
        let owned = OwnedCase(&events);
        events.borrow_mut().push("create");
        owned.service().unwrap();
        true
    }));
    assert_eq!(*events.borrow(), ["create", "service", "close-owned-case"]);
    assert!(collect_public_marker_case(|| {
        events.borrow_mut().push("next-case");
        true
    }));
    assert!(!collect_public_marker_case(|| false));
    assert_eq!(events.borrow().last(), Some(&"next-case"));
}
