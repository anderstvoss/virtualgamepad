//! Observe one synthetic controller's host-output journal as JSON Lines.
//! Usage: `host_output_monitor FAMILY REALIZATION [--identity 12_HEX_DIGITS] [--wav PATH]`
//! Close cleanly by pressing Enter or ending stdin. Keep stdout and WAVs private:
//! native reports can contain identifiers and other device data.

mod support {
    pub mod host_output_wav;
}

use serde_json::{Value, json};
use std::{
    error::Error,
    io::{self, BufRead, Write},
    path::PathBuf,
    sync::mpsc,
    thread,
    time::Duration,
};
use support::host_output_wav::SpeakerWav;
use virtualgamepad::{
    CreationOptions, DualSenseHostCommand, DualSenseIdentity, DualSenseOptions, DualShock4Identity,
    DualShock4Options, DualShock4Rumble, ForceFeedbackEvent, HostHidReport, HostOutputCommand,
    HostOutputCursor, HostOutputDiagnostic, HostOutputEntry, HostOutputKind, HostOutputRead,
    RealizationId, SwitchProHostCommand, SwitchProIdentity, SwitchProOptions, WiiRemoteHostCommand,
    WiiRemoteHostOperation, WiiRemoteIdentity, WiiRemoteOptions, WiiRemoteRumble,
    XboxSeriesIdentity, XboxSeriesOptions, XboxSeriesRumble, create_dualsense, create_dualshock4,
    create_switch_pro, create_wii_remote, create_xbox_series, create_xbox360,
};

const BATCH: usize = 16;
type MonitorResult<T> = Result<T, Box<dyn Error>>;

fn parse_identity(value: &str) -> MonitorResult<[u8; 6]> {
    if value.len() != 12 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("identity must contain 12 hexadecimal digits".into());
    }
    let mut bytes = [0; 6];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[2 * index..2 * index + 2], 16)?;
    }
    Ok(bytes)
}

fn write_line(output: &mut impl Write, value: &Value) -> MonitorResult<()> {
    serde_json::to_writer(&mut *output, value)?;
    writeln!(output)?;
    Ok(())
}

fn report_fields(report: &HostHidReport) -> Value {
    json!({
        "submission": format!("{:?}", report.submission),
        "report_type": format!("{:?}", report.report_type),
        "report_id": report.report_id,
        "wire": report.wire(),
    })
}

fn record_json<C>(
    entry: HostOutputEntry<C>,
    decode: &mut impl FnMut(&C, &HostHidReport) -> MonitorResult<Value>,
) -> MonitorResult<Value> {
    let (status, report, decoded) = match entry.kind {
        HostOutputKind::Accepted(HostOutputCommand::Hid { command, report }) => (
            "accepted",
            report_fields(&report),
            decode(&command, &report)?,
        ),
        HostOutputKind::Accepted(HostOutputCommand::ForceFeedback(command)) => {
            let playback = command.playback_event().and_then(|event| match event {
                ForceFeedbackEvent::Playback {
                    effect,
                    repetitions,
                } => Some(json!({
                    "effect_id": effect.id, "strong": effect.strong,
                    "weak": effect.weak, "repetitions": repetitions,
                })),
                _ => None,
            });
            (
                "accepted",
                Value::Null,
                json!({"force_feedback": format!("{command:?}"), "playback": playback}),
            )
        }
        HostOutputKind::Diagnostic(diagnostic) => {
            let report = match &diagnostic {
                HostOutputDiagnostic::HidRejected { report, .. } => report.as_ref(),
                HostOutputDiagnostic::HidPartRejected { report, .. } => Some(report),
                _ => None,
            };
            (
                "diagnostic",
                report.map_or(Value::Null, report_fields),
                json!({
                    "diagnostic": format!("{diagnostic:?}"),
                }),
            )
        }
        HostOutputKind::Accepted(_) => return Err("unrecognized accepted journal command".into()),
    };
    Ok(json!({
        "status": status,
        "epoch": format!("{:?}", entry.position.epoch),
        "sequence": entry.position.sequence,
        "retained_revision": entry.retained_revision_after,
        "report": report,
        "decoded": decoded,
    }))
}

fn drain<C>(
    cursor: &mut HostOutputCursor,
    mut read: impl FnMut(HostOutputCursor) -> MonitorResult<HostOutputRead<C>>,
    output: &mut impl Write,
    decode: &mut impl FnMut(&C, &HostHidReport) -> MonitorResult<Value>,
) -> MonitorResult<bool> {
    loop {
        let batch = read(*cursor)?;
        let epoch = format!("{:?}", cursor.epoch);
        *cursor = batch.next_cursor;
        if let Some(gap) = batch.gap {
            write_line(
                output,
                &json!({
                    "status": "gap", "epoch": epoch,
                    "first_missing": gap.first_missing, "first_available": gap.first_available,
                }),
            )?;
        }
        for entry in batch.records {
            write_line(output, &record_json(entry, decode)?)?;
        }
        if cursor.next_sequence == batch.next_sequence {
            if let Some(terminal) = batch.terminal {
                write_line(
                    output,
                    &json!({
                        "status": "terminal", "epoch": epoch,
                        "reason": format!("{:?}", terminal.reason), "high_water": terminal.high_water,
                        "potentially_incomplete": terminal.potentially_incomplete,
                        "evicted_records": batch.counters.evicted_records,
                        "unstored_positions": batch.counters.unstored_positions,
                        "accepted_commands": batch.counters.accepted_commands,
                    }),
                )?;
                return Ok(true);
            }
            return Ok(false);
        }
    }
}

fn dualsense(command: &DualSenseHostCommand) -> Value {
    let (right, left) = command.trigger_effects();
    json!({
        "flags": [command.valid_flag0, command.valid_flag1, command.valid_flag2],
        "right_motor": command.right_motor, "left_motor": command.left_motor,
        "right_trigger": format!("{right:?}"), "left_trigger": format!("{left:?}"),
    })
}

fn switch_pro(command: &SwitchProHostCommand) -> Value {
    json!({
        "rumble": command.rumble().map(|rumble| format!("{:?}", rumble.decode())),
    })
}

fn dualshock4(report: &HostHidReport) -> Value {
    report.decode_payload(DualShock4Rumble::decode).map_or(
        Value::Null,
        |rumble| json!({"flags": rumble.valid_flags, "strong": rumble.strong, "weak": rumble.weak}),
    )
}

fn xbox_series(report: &HostHidReport) -> Value {
    match report.decode_payload(XboxSeriesRumble::decode) {
        Some(XboxSeriesRumble::Bluetooth(rumble)) => json!({
            "mask": rumble.motor_mask, "strong": rumble.strong, "weak": rumble.weak,
            "left_trigger": rumble.left_trigger, "right_trigger": rumble.right_trigger,
            "duration": rumble.duration, "delay": rumble.delay, "repeat": rumble.repeat,
        }),
        _ => Value::Null,
    }
}

fn wii(
    command: &WiiRemoteHostCommand,
    report: &HostHidReport,
    wav: Option<&mut SpeakerWav>,
) -> MonitorResult<Value> {
    let operation = match command.operation {
        WiiRemoteHostOperation::SpeakerData {
            configuration,
            disposition,
            enabled,
            muted,
            length,
            samples,
            sample_count,
        } => {
            if let Some(wav) = wav {
                wav.write(
                    configuration,
                    disposition,
                    &samples[..usize::from(sample_count)],
                )?;
            }
            json!({"speaker": "data", "enabled": enabled, "muted": muted,
                   "disposition": format!("{disposition:?}"), "length": length,
                   "sample_count": sample_count, "divisor": configuration.divisor,
                   "format": format!("{:?}", configuration.format),
                   "rate_hz": configuration.sample_rate_hz, "volume": configuration.volume})
        }
        WiiRemoteHostOperation::SpeakerEnable { enabled } => {
            json!({"speaker": "enable", "enabled": enabled})
        }
        WiiRemoteHostOperation::SpeakerMute { muted } => json!({"speaker": "mute", "muted": muted}),
        WiiRemoteHostOperation::SpeakerConfiguration { configuration } => json!({
            "speaker": "configuration", "divisor": configuration.divisor,
            "format": format!("{:?}", configuration.format),
            "rate_hz": configuration.sample_rate_hz, "volume": configuration.volume,
        }),
        other => json!({"operation": format!("{other:?}")}),
    };
    let rumble = report
        .decode_payload(WiiRemoteRumble::decode)
        .map(|decoded| decoded.enabled);
    Ok(json!({"rumble": rumble, "operation": operation}))
}

struct MonitorArgs {
    family: String,
    target: RealizationId,
    identity: Option<[u8; 6]>,
    wav: Option<SpeakerWav>,
}

fn parse_args() -> MonitorResult<MonitorArgs> {
    let mut args = std::env::args().skip(1);
    let family = args.next().ok_or("expected controller family")?;
    let target = match args.next().as_deref() {
        Some("linux.uhid.usb") => RealizationId::LINUX_UHID_USB,
        Some("linux.uhid.bluetooth") => RealizationId::LINUX_UHID_BLUETOOTH,
        Some("linux.uinput") => RealizationId::LINUX_UINPUT,
        _ => return Err("expected linux.uhid.usb, linux.uhid.bluetooth or linux.uinput".into()),
    };
    let mut identity = None;
    let mut wav = None;
    while let Some(option) = args.next() {
        let value = args.next().ok_or("expected option value")?;
        match option.as_str() {
            "--identity" if identity.is_none() && family != "xbox360" => {
                identity = Some(parse_identity(&value)?);
            }
            "--wav" if wav.is_none() && family == "wii" => {
                wav = Some(SpeakerWav::new(PathBuf::from(value)));
            }
            _ => return Err(format!("unsupported or repeated option: {option}").into()),
        }
    }

    Ok(MonitorArgs {
        family,
        target,
        identity,
        wav,
    })
}

fn stop_on_stdin() -> mpsc::Receiver<io::Result<usize>> {
    let (notify, stop) = mpsc::channel();
    thread::spawn(move || {
        let result = io::stdin().lock().read_line(&mut String::new());
        let _ = notify.send(result);
    });
    stop
}

fn main() -> MonitorResult<()> {
    let MonitorArgs {
        family,
        target,
        identity,
        mut wav,
    } = parse_args()?;
    let stop = stop_on_stdin();
    let mut output = io::stdout().lock();
    let creation = CreationOptions::new(target);
    macro_rules! options {
        ($options:ident, $identity:ident) => {{
            let options = $options::default();
            match identity {
                Some(bytes) => options.with_identity($identity::from_bytes(bytes)?),
                None => options,
            }
        }};
    }
    macro_rules! monitor {
        ($controller:expr, $decode:expr) => {{
            let mut pad = $controller?;
            let mut cursor = pad.host_output_cursor().map_err(|error| format!("journal cursor: {error:?}"))?;
            let mut decode = $decode;
            write_line(&mut output, &json!({
                "status": "ready", "family": family, "realization": target.as_str(),
                "association": format!("{:?}", pad.association()),
            }))?;
            let (result, terminal) = loop {
                if let Err(error) = pad.service(&mut |_| {}) {
                    break (Err(error.into()), false);
                }
                match drain(&mut cursor, |cursor| pad.read_host_output(cursor, BATCH).map_err(|error| format!("journal read: {error:?}").into()), &mut output, &mut decode) {
                    Ok(true) => break (Ok(()), true),
                    Err(error) => break (Err(error), false),
                    Ok(false) => {}
                }
                match stop.recv_timeout(Duration::from_millis(2)) {
                    Ok(result) => break (result.map(|_| ()).map_err(Into::into), false),
                    Err(mpsc::RecvTimeoutError::Disconnected) => break (Ok(()), false),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            };
            pad.close();
            if !terminal {
                drain(&mut cursor, |cursor| pad.read_host_output(cursor, BATCH).map_err(|error| format!("journal read: {error:?}").into()), &mut output, &mut decode)?;
            }
            result
        }};
    }

    let result = match family.as_str() {
        "dualsense" => monitor!(
            create_dualsense(creation, options!(DualSenseOptions, DualSenseIdentity)),
            |command: &DualSenseHostCommand, _: &HostHidReport| Ok(dualsense(command))
        ),
        "dualshock4" => monitor!(
            create_dualshock4(creation, options!(DualShock4Options, DualShock4Identity)),
            |_: &virtualgamepad::DualShock4HostCommand, report: &HostHidReport| Ok(dualshock4(
                report
            ))
        ),
        "switch-pro" => monitor!(
            create_switch_pro(creation, options!(SwitchProOptions, SwitchProIdentity)),
            |command: &SwitchProHostCommand, _: &HostHidReport| Ok(switch_pro(command))
        ),
        "xbox360" => monitor!(
            create_xbox360(creation, virtualgamepad::Xbox360Options::default()),
            |_: &std::convert::Infallible, _: &HostHidReport| unreachable!(
                "Xbox 360 has no admitted native HID output"
            )
        ),
        "xbox-series" => monitor!(
            create_xbox_series(creation, options!(XboxSeriesOptions, XboxSeriesIdentity)),
            |_: &virtualgamepad::XboxSeriesBluetoothRumble, report: &HostHidReport| Ok(
                xbox_series(report)
            )
        ),
        "wii" => monitor!(
            create_wii_remote(creation, options!(WiiRemoteOptions, WiiRemoteIdentity)),
            |command: &WiiRemoteHostCommand, report: &HostHidReport| wii(
                command,
                report,
                wav.as_mut()
            )
        ),
        _ => {
            return Err(
                "expected dualsense, dualshock4, switch-pro, xbox360, xbox-series or wii".into(),
            );
        }
    };
    if let Some(mut wav) = wav {
        wav.finish()?;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_realization_api::{
        EvdevEvent, EventReadiness, NativeProviderSession, ProviderDiagnostics, ProviderError,
        ProviderFrame, ProviderReverseEvent, ProviderReverseEventSink, ProviderState,
        RawReverseEvent, RealizationSessionId,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    struct FakeProvider {
        closes: Arc<AtomicUsize>,
        events: u64,
        limit: u64,
    }

    impl NativeProviderSession for FakeProvider {
        fn send(&mut self, _: ProviderFrame) -> Result<(), ProviderError> {
            Ok(())
        }

        fn drain_reverse_events(
            &mut self,
            output: &mut dyn ProviderReverseEventSink,
        ) -> Result<(), ProviderError> {
            if self.events == self.limit {
                return Ok(());
            }
            self.events += 1;
            let event = if self.events == 1 {
                RawReverseEvent::ForceFeedbackUpload {
                    request_id: 1,
                    effect: virtualgamepad::ForceFeedbackEffect::Rumble(
                        virtualgamepad::RumbleEffect {
                            id: 0,
                            strong: 16_384,
                            weak: 32_768,
                            length_ms: 200,
                            delay_ms: 0,
                            trigger_button: 0,
                            trigger_interval_ms: 0,
                        },
                    ),
                }
            } else {
                RawReverseEvent::Evdev(vec![EvdevEvent {
                    event_type: 21,
                    code: 0,
                    value: 2,
                }])
            };
            output.push(ProviderReverseEvent {
                session: RealizationSessionId(99),
                sequence: self.events,
                event,
            });
            Ok(())
        }

        fn readiness(&self) -> EventReadiness {
            EventReadiness::AlwaysPoll
        }

        fn diagnostics(&self) -> ProviderDiagnostics {
            ProviderDiagnostics {
                state: ProviderState::Open,
                frames_sent: 0,
                reverse_events_drained: self.events,
                write_failures: 0,
                lifecycle_events: 0,
                dropped_writes: 0,
                last_dropped_write: None,
                last_error: None,
            }
        }

        fn close(&mut self) -> Result<(), ProviderError> {
            self.closes.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
    }

    #[test]
    fn overwritten_prefix_advances_once_and_closed_tail_never_replays_commands() {
        let closes = Arc::new(AtomicUsize::new(0));
        let count = 135;
        let mut pad = gr_curated_controllers::dualsense::test_controller(Box::new(FakeProvider {
            closes: closes.clone(),
            events: 0,
            limit: count,
        }))
        .unwrap();
        let mut cursor = pad.host_output_cursor().unwrap();
        assert_eq!(cursor.next_sequence, 1);
        for _ in 0..count {
            pad.service(&mut |_| {}).unwrap();
        }
        pad.close();
        pad.close();
        assert_eq!(closes.load(Ordering::Relaxed), 1);

        let collect = |cursor: &mut HostOutputCursor| {
            let mut output = Vec::new();
            let mut starts = Vec::new();
            assert!(
                drain(
                    cursor,
                    |next| {
                        starts.push(next.next_sequence);
                        let batch = pad.read_host_output(next, 1).unwrap();
                        assert!(batch.records.len() <= 1);
                        Ok(batch)
                    },
                    &mut output,
                    &mut |command, _| Ok(dualsense(command)),
                )
                .unwrap()
            );
            let lines: Vec<Value> = output
                .lines()
                .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
                .collect();
            (starts, lines)
        };
        let (starts, lines) = collect(&mut cursor);
        assert_eq!(
            starts,
            std::iter::once(1).chain(8..=count).collect::<Vec<_>>()
        );
        assert_eq!(cursor.next_sequence, count + 1);
        assert_eq!(lines.len(), 130);
        assert_eq!(lines[0]["status"], "gap");
        assert_eq!(lines[0]["first_missing"], 1);
        assert_eq!(lines[0]["first_available"], 8);
        for (sequence, line) in (8..=count).zip(&lines[1..]) {
            assert_eq!(line["status"], "accepted");
            assert_eq!(line["sequence"], sequence);
            assert_eq!(line["epoch"], lines[0]["epoch"]);
        }
        let terminal = lines.last().unwrap();
        assert_eq!(terminal["status"], "terminal");
        assert_eq!(terminal["high_water"], count);
        assert_eq!(terminal["evicted_records"], 7);
        assert_eq!(terminal["accepted_commands"], count);
        assert_eq!(terminal["unstored_positions"], 0);

        // A second drain reports terminal state only, with no repeated gap or command.
        let (starts, repeated) = collect(&mut cursor);
        assert_eq!(starts, [count + 1]);
        assert_eq!(repeated.as_slice(), std::slice::from_ref(terminal));
        assert_eq!(cursor.next_sequence, count + 1);
    }

    #[test]
    fn fake_provider_preserves_repeats_and_drains_closed_tail() {
        let closes = Arc::new(AtomicUsize::new(0));
        let mut pad = gr_curated_controllers::dualsense::test_controller(Box::new(FakeProvider {
            closes: closes.clone(),
            events: 0,
            limit: 3,
        }))
        .unwrap();
        let mut cursor = pad.host_output_cursor().unwrap();
        pad.service(&mut |_| {}).unwrap();
        let mut jsonl = Vec::new();
        let mut collect =
            |cursor: &mut HostOutputCursor, pad: &gr_curated_controllers::DualSenseController| {
                drain(
                    cursor,
                    |next| Ok(pad.read_host_output(next, 1).unwrap()),
                    &mut jsonl,
                    &mut |command, _| Ok(dualsense(command)),
                )
                .unwrap()
            };
        assert!(!collect(&mut cursor, &pad));
        assert!(!collect(&mut cursor, &pad));
        pad.service(&mut |_| {}).unwrap();
        pad.service(&mut |_| {}).unwrap();
        pad.close();
        pad.close();
        assert!(collect(&mut cursor, &pad));
        assert_eq!(closes.load(Ordering::Relaxed), 1);
        let lines: Vec<Value> = jsonl
            .lines()
            .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
            .collect();
        assert_eq!(lines.len(), 4);
        for (index, line) in lines[..3].iter().enumerate() {
            assert_eq!(line["status"], "accepted");
            assert_eq!(line["sequence"], index + 1);
            assert!(line["report"].is_null());
            if index == 0 {
                assert!(line["decoded"]["playback"].is_null());
            } else {
                assert_eq!(line["decoded"]["playback"]["strong"], 16_384);
                assert_eq!(line["decoded"]["playback"]["weak"], 32_768);
                assert_eq!(line["decoded"]["playback"]["repetitions"], 2);
            }
        }
        assert_eq!(lines[3]["status"], "terminal");
        assert_eq!(lines[3]["high_water"], 3);
    }
}
