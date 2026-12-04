//! JSON-lines bridge to the public controller API. Only typed output summaries leave the process.
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use virtualgamepad::{
    ControllerStatus, CreationOptions, DigitalControlUpdate, DpadDirection, DualSenseAxis,
    DualSenseControl, DualSenseController, DualSenseHostCommand, DualSenseIdentity,
    DualSenseOptions, DualSenseTrigger, DualShock4Controller, DualShock4Identity,
    DualShock4Options, FaceButton, HostForceFeedbackCommand, HostOutputCommand, HostOutputCursor,
    HostOutputKind, HostOutputRead, HostOutputReadError, RealizationId, SwitchProAxis,
    SwitchProControl, SwitchProController, SwitchProIdentity, SwitchProOptions, WiiRemoteButton,
    WiiRemoteController, WiiRemoteHostCommand, WiiRemoteOptions, XboxSeriesBluetoothRumble,
    XboxSeriesButton, XboxSeriesController, XboxSeriesInputs, XboxSeriesOptions, create_dualsense,
    create_dualshock4, create_switch_pro, create_wii_remote, create_xbox_series,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

macro_rules! each_pad {
    ($value:expr, $pad:ident => $body:expr) => {
        match $value {
            Pad::Xbox($pad) => $body,
            Pad::Sony($pad) => $body,
            Pad::Ds4($pad) => $body,
            Pad::Switch($pad) => $body,
            Pad::Wii($pad) => $body,
        }
    };
}

enum Pad {
    Xbox(Box<XboxSeriesController>),
    Sony(Box<DualSenseController>),
    Ds4(Box<DualShock4Controller>),
    Switch(Box<SwitchProController>),
    Wii(Box<WiiRemoteController>),
}

impl Pad {
    fn create(family: &str, realization: &str, identity: Option<[u8; 6]>) -> Result<Self> {
        let target = match realization {
            "uinput" => RealizationId::LINUX_UINPUT,
            "bluetooth" => RealizationId::LINUX_UHID_BLUETOOTH,
            "usb" => RealizationId::LINUX_UHID_USB,
            _ => return Err("unsupported realization".into()),
        };
        if identity.is_some()
            && (!matches!(family, "dualsense" | "dualshock4" | "switch-pro")
                || realization == "uinput")
        {
            return Err("stable identity requires a supported native HID family".into());
        }
        let options = CreationOptions::new(target);
        Ok(match family {
            "xbox-series" => Self::Xbox(Box::new(create_xbox_series(
                options,
                XboxSeriesOptions::default(),
            )?)),
            "dualsense" => {
                let mut family_options = DualSenseOptions::default();
                if let Some(identity) = identity {
                    family_options =
                        family_options.with_identity(DualSenseIdentity::from_bytes(identity)?);
                }
                Self::Sony(Box::new(create_dualsense(options, family_options)?))
            }
            "dualshock4" => {
                let mut family_options = DualShock4Options::default();
                if let Some(identity) = identity {
                    family_options =
                        family_options.with_identity(DualShock4Identity::from_bytes(identity)?);
                }
                Self::Ds4(Box::new(create_dualshock4(options, family_options)?))
            }
            "switch-pro" => {
                let mut family_options = SwitchProOptions::default();
                if let Some(identity) = identity {
                    family_options =
                        family_options.with_identity(SwitchProIdentity::from_bytes(identity)?);
                }
                Self::Switch(Box::new(create_switch_pro(options, family_options)?))
            }
            "wii-remote" => Self::Wii(Box::new(create_wii_remote(
                options,
                WiiRemoteOptions::default(),
            )?)),
            _ => return Err("unsupported controller family".into()),
        })
    }

    fn set(&mut self, controls: &Value) -> Result<()> {
        let controls = controls.as_object().ok_or("controls must be an object")?;
        if controls.len() != 1 {
            return Err("set requires exactly one control".into());
        }
        let (key, value) = controls.iter().next().ok_or("missing control")?;
        if matches!(self, Self::Wii(_)) {
            self.native_button(key, value.as_bool().ok_or("button value must be boolean")?)?;
        } else if let Some(update) = value.as_bool().and_then(|pressed| digital(key, pressed)) {
            each_pad!(self, pad => pad.set_digital(update))?;
        } else if matches!(key.as_str(), "LX" | "LY" | "RX" | "RY" | "LT" | "RT") {
            self.axis(
                key,
                value
                    .as_i64()
                    .ok_or("axis value must be an integer percent")?,
            )?;
        } else {
            self.native_button(key, value.as_bool().ok_or("button value must be boolean")?)?;
        }
        each_pad!(self, pad => pad.commit())?;
        Ok(())
    }

    fn axis(&mut self, key: &str, value: i64) -> Result<()> {
        let trigger = matches!(key, "LT" | "RT");
        if !(-100..=100).contains(&value) || (trigger && value < 0) {
            return Err("axis percentage is out of range".into());
        }
        let signed = if value < 0 {
            value * 32768 / 100
        } else {
            value * 32767 / 100
        };
        let signed = i16::try_from(signed)?;
        let byte = if value < 0 {
            128 + value * 128 / 100
        } else {
            128 + value * 127 / 100
        };
        let byte = u8::try_from(byte)?;
        let right = key.starts_with('R');
        let y_axis = key.ends_with('Y');
        match self {
            Self::Xbox(pad) => {
                let mut state = XboxSeriesInputs::default();
                if trigger {
                    let level = u16::try_from((value * 1023 + 50) / 100)?;
                    let (left, right) = split_axis(right, level, 0);
                    state.set_triggers(left, right)?;
                } else {
                    state.sticks[usize::from(right)][usize::from(y_axis)] = signed;
                }
                pad.set_inputs(state)?;
            }
            Self::Sony(pad) if trigger => {
                let level = u8::try_from((value * 255 + 50) / 100)?;
                let (left, right) = split_axis(right, level, 0);
                pad.set_triggers(DualSenseTrigger::new(left), DualSenseTrigger::new(right))?;
            }
            Self::Sony(pad) => {
                let (x, y) = split_axis(y_axis, DualSenseAxis::new(byte), DualSenseAxis::new(128));
                if right {
                    pad.set_right_stick(x, y)?;
                } else {
                    pad.set_left_stick(x, y)?;
                }
            }
            Self::Switch(pad) if trigger => {
                pad.set_native(
                    if right {
                        SwitchProControl::Zr
                    } else {
                        SwitchProControl::Zl
                    },
                    value > 0,
                )?;
            }
            Self::Switch(pad) => {
                let (x, y) = split_axis(y_axis, SwitchProAxis::new(signed), SwitchProAxis::new(0));
                if right {
                    pad.set_right_stick(x, y)?;
                } else {
                    pad.set_left_stick(x, y)?;
                }
            }
            Self::Ds4(_) => return Err("DualShock 4 row only checks listing".into()),
            Self::Wii(_) => return Err("Wii uinput has no stick or trigger".into()),
        }
        Ok(())
    }

    fn native_button(&mut self, key: &str, pressed: bool) -> Result<()> {
        match self {
            Self::Xbox(pad) => pad.set_button(
                match key {
                    "LB" => XboxSeriesButton::LeftShoulder,
                    "RB" => XboxSeriesButton::RightShoulder,
                    "View" => XboxSeriesButton::View,
                    "Menu" => XboxSeriesButton::Menu,
                    "Guide" => XboxSeriesButton::Guide,
                    "Share" => XboxSeriesButton::Share,
                    "L3" => XboxSeriesButton::LeftStickPress,
                    "R3" => XboxSeriesButton::RightStickPress,
                    _ => return Err("unknown Xbox Series button".into()),
                },
                pressed,
            )?,
            Self::Sony(pad) => pad.set_native(
                match key {
                    "Guide" => DualSenseControl::PlayStation,
                    "L1" => DualSenseControl::L1,
                    "R1" => DualSenseControl::R1,
                    "Create" => DualSenseControl::Create,
                    "Options" => DualSenseControl::Options,
                    "L3" => DualSenseControl::LeftStickPress,
                    "R3" => DualSenseControl::RightStickPress,
                    "Mic" => DualSenseControl::MicrophoneMute,
                    "Touch" => DualSenseControl::TouchpadClick,
                    _ => return Err("unknown DualSense button".into()),
                },
                pressed,
            )?,
            Self::Switch(pad) => pad.set_native(
                match key {
                    "Guide" => SwitchProControl::Home,
                    "L" => SwitchProControl::L,
                    "R" => SwitchProControl::R,
                    "-" => SwitchProControl::Minus,
                    "+" => SwitchProControl::Plus,
                    "L3" => SwitchProControl::LeftStickPress,
                    "R3" => SwitchProControl::RightStickPress,
                    "Capture" => SwitchProControl::Capture,
                    _ => return Err("unknown Switch Pro button".into()),
                },
                pressed,
            )?,
            Self::Ds4(_) => return Err("DualShock 4 row only checks listing".into()),
            Self::Wii(pad) => pad.set_button(
                match key {
                    "A" => WiiRemoteButton::A,
                    "B" => WiiRemoteButton::B,
                    "1" => WiiRemoteButton::One,
                    "2" => WiiRemoteButton::Two,
                    "+" => WiiRemoteButton::Plus,
                    "-" => WiiRemoteButton::Minus,
                    "Guide" => WiiRemoteButton::Home,
                    "up" => WiiRemoteButton::Up,
                    "right" => WiiRemoteButton::Right,
                    "down" => WiiRemoteButton::Down,
                    "left" => WiiRemoteButton::Left,
                    _ => return Err("unknown Wii button".into()),
                },
                pressed,
            )?,
        }
        Ok(())
    }

    fn journal(&self, cursor: &mut HostOutputCursor, started: Instant) -> Result<()> {
        macro_rules! emit {
            ($pad:ident, $summarize:expr) => {
                emit_journal(
                    read_batch(|capacity| $pad.read_host_output(*cursor, capacity))
                        .map_err(|error| format!("host output journal read failed: {error:?}"))?,
                    cursor,
                    started,
                    $summarize,
                )
            };
        }
        match self {
            Self::Xbox(pad) => emit!(pad, |r: XboxSeriesBluetoothRumble| Some(
                r.strong > 0 || r.weak > 0 || r.left_trigger > 0 || r.right_trigger > 0
            )),
            Self::Sony(pad) => emit!(pad, |r: DualSenseHostCommand| {
                motors(r.left_motor, r.right_motor)
            }),
            Self::Ds4(_) => Ok(()),
            Self::Switch(pad) => emit!(pad, |_| None),
            Self::Wii(pad) => emit!(pad, |r: WiiRemoteHostCommand| Some(r.rumble)),
        }
    }
}

fn read_batch<T>(
    read: impl Fn(usize) -> std::result::Result<T, HostOutputReadError>,
) -> std::result::Result<T, HostOutputReadError> {
    match read(32) {
        Err(HostOutputReadError::InvalidBatch { maximum, .. }) if maximum > 0 => read(maximum),
        result => result,
    }
}

fn motors(left: Option<u8>, right: Option<u8>) -> Option<bool> {
    (left.is_some() || right.is_some()).then(|| left.unwrap_or(0) > 0 || right.unwrap_or(0) > 0)
}

fn split_axis<T: Copy>(right: bool, value: T, neutral: T) -> (T, T) {
    if right {
        (neutral, value)
    } else {
        (value, neutral)
    }
}

fn digital(key: &str, pressed: bool) -> Option<DigitalControlUpdate> {
    let button = match key {
        "south" => FaceButton::South,
        "east" => FaceButton::East,
        "west" => FaceButton::West,
        "north" => FaceButton::North,
        _ => {
            let direction = match key {
                "up" => DpadDirection::Up,
                "down" => DpadDirection::Down,
                "left" => DpadDirection::Left,
                "right" => DpadDirection::Right,
                _ => return None,
            };
            return Some(DigitalControlUpdate::Dpad { direction, pressed });
        }
    };
    Some(DigitalControlUpdate::FaceButton { button, pressed })
}

fn emit_journal<C>(
    read: HostOutputRead<C>,
    cursor: &mut HostOutputCursor,
    started: Instant,
    summarize: impl Fn(C) -> Option<bool>,
) -> Result<()> {
    *cursor = read.next_cursor;
    if read.gap.is_some() {
        emit(&json!({"event":"output","kind":"gap","t_ns":ns(started)}))?;
    }
    for entry in read.records {
        let (kind, pulse) = match entry.kind {
            HostOutputKind::Accepted(HostOutputCommand::Hid { command, .. }) => {
                ("hid", summarize(command))
            }
            HostOutputKind::Accepted(HostOutputCommand::ForceFeedback(command)) => (
                "force-feedback",
                match command {
                    HostForceFeedbackCommand::Play {
                        effect,
                        repetitions,
                    } => Some(repetitions > 0 && (effect.strong > 0 || effect.weak > 0)),
                    HostForceFeedbackCommand::Stop { .. } => Some(false),
                    _ => None,
                },
            ),
            _ => ("diagnostic", None),
        };
        emit(
            &json!({"event":"output","kind":kind,"pulse":pulse,"t_ns":ns(started),
                     "position":entry.position.sequence,"revision":entry.retained_revision_after}),
        )?;
    }
    Ok(())
}

fn ns(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

fn emit(value: &Value) -> io::Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{value}")?;
    out.flush()
}

struct Session {
    pad: Pad,
    cursor: Option<HostOutputCursor>,
    closed: bool,
}

impl Session {
    fn close(&mut self) -> Result<Value> {
        each_pad!(&mut self.pad, pad => pad.close());
        self.closed = true;
        let info = each_pad!(&mut self.pad, pad => pad.diagnostics());
        if info.status() != ControllerStatus::Closed || info.last_error().is_some() {
            return Err("provider reported an unsuccessful close".into());
        }
        Ok(json!({"closed":true}))
    }
}

fn command(session: &mut Option<Session>, request: &Value) -> Result<Value> {
    let operation = request["command"].as_str().ok_or("missing command")?;
    if operation == "create" {
        if session.is_some() {
            return Err("use a fresh probe process for each row".into());
        }
        let pad = Pad::create(
            request["family"].as_str().ok_or("missing family")?,
            request["realization"]
                .as_str()
                .ok_or("missing realization")?,
            if request["identity"].is_null() {
                None
            } else {
                Some(
                    serde_json::from_value(request["identity"].clone())
                        .map_err(|_| "invalid DualSense identity")?,
                )
            },
        )?;
        let cursor = each_pad!(&pad, pad => pad.host_output_cursor()).ok();
        let labels: Vec<_> = each_pad!(&pad, pad => pad.association())
            .components()
            .iter()
            .filter_map(|part| part.requested_physical_path().map(str::to_owned))
            .collect();
        *session = Some(Session {
            pad,
            cursor,
            closed: false,
        });
        return Ok(json!({"owned_labels":labels,"journal":cursor.is_some()}));
    }
    if operation == "quit" {
        if let Some(session) = session {
            session.close()?;
        }
        return Ok(json!({}));
    }
    let session = session.as_mut().ok_or("create a controller first")?;
    if operation == "close" {
        return session.close();
    }
    if session.closed {
        return Err("controller is closed".into());
    }
    match operation {
        "set" => session.pad.set(&request["controls"])?,
        "neutral" => {
            each_pad!(&mut session.pad, pad => pad.neutralize())?;
            each_pad!(&mut session.pad, pad => pad.commit())?;
        }
        "mark" => {
            let info = each_pad!(&mut session.pad, pad => pad.diagnostics());
            return Ok(
                json!({"label":request["label"].as_str().ok_or("missing mark label")?,
                             "status":format!("{:?}",info.status())}),
            );
        }
        _ => return Err("unknown command".into()),
    }
    Ok(json!({}))
}

pub fn run() -> std::result::Result<(), String> {
    execute().map_err(|error| error.to_string())
}

fn execute() -> Result<()> {
    let started = Instant::now();
    let (send, receive) = mpsc::sync_channel(16);
    thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    let mut session: Option<Session> = None;
    loop {
        if let Some(session) = &mut session {
            if !session.closed {
                each_pad!(&mut session.pad, pad => pad.service(&mut |_| {}))?;
                if let Some(cursor) = &mut session.cursor {
                    session.pad.journal(cursor, started)?;
                }
            }
        }
        let request: Value = match receive.recv_timeout(Duration::from_millis(2)) {
            Ok(line) => serde_json::from_str(&line?)?,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let Some(seq) = request["seq"].as_u64() else {
            return Err("command requires an unsigned integer seq".into());
        };
        match command(&mut session, &request) {
            Ok(detail) => {
                emit(&json!({"seq":seq,"committed":true,"t_ns":ns(started),"detail":detail}))?;
            }
            Err(error) => emit(
                &json!({"seq":seq,"committed":false,"t_ns":ns(started),"error":error.to_string()}),
            )?,
        }
        if request["command"] == "quit" {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{HostOutputReadError, read_batch};

    #[test]
    fn journal_obeys_the_controllers_batch_limit() {
        let result = read_batch(|requested| {
            if requested > 16 {
                Err(HostOutputReadError::InvalidBatch {
                    requested,
                    maximum: 16,
                })
            } else {
                Ok(requested)
            }
        });
        assert_eq!(result, Ok(16));
    }
}
