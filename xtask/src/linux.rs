//! Linux observations use each creation's public association, never a global first device.
mod sdl_sweep;

use crate::Backend;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};
use virtualgamepad::{
    AudioExposure, AudioOptions, CreationOptions, DigitalControlUpdate, InputTopology,
    RealizationId,
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Capture(PathBuf);
impl Capture {
    fn create() -> std::io::Result<(Self, File)> {
        let path = std::env::temp_dir().join(format!(
            "virtualgamepad-acceptance-{}-{}.json",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        Ok((Self(path), file))
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn acceptance_creation_options(target: RealizationId) -> CreationOptions {
    let options = CreationOptions::new(target);
    if target == RealizationId::LINUX_USBIP_USB_AUDIO {
        options.with_audio(AudioOptions::new(AudioExposure::Emulated))
    } else {
        options
    }
}

macro_rules! controllers {
    ($(($variant:ident,$ty:ident,$create:ident,$id:literal $(,$common:ident)?)),+ $(,)?) => {
        pub enum Controller { $($variant(virtualgamepad::$ty),)+ }
        impl Controller {
            fn create(id:&str,target:RealizationId)->Result<Self,String>{
                match id { $($id=>virtualgamepad::$create(acceptance_creation_options(target), Default::default()).map(Self::$variant).map_err(|e|e.to_string()),)+ _=>Err("unmapped compiled family".into()) }
            }
            fn physical_paths(&self)->Vec<String> { match self { $(Self::$variant(c)=>c.association().components().iter().filter_map(|c|c.requested_physical_path().map(str::to_owned)).collect(),)+ } }
            fn usb_host_path(&self) -> Option<&str> {
                let association = match self { $(Self::$variant(c) => c.association(),)+ };
                association.components().iter()
                    .find(|part| part.kind() == virtualgamepad::ComponentKind::Input)
                    .and_then(virtualgamepad::ComponentAssociation::observed_host_path)
            }
            fn topology(&self)->&InputTopology { match self { $(Self::$variant(c)=>c.surface()$(.$common())?.input_topology(),)+ } }
            fn digital(&mut self,update:DigitalControlUpdate)->Result<(),String>{match self {$(Self::$variant(c)=>c.set_digital(update).map_err(|e|e.to_string()),)+}}
            fn commit(&mut self)->Result<(),String>{match self {$(Self::$variant(c)=>c.commit().map_err(|e|e.to_string()),)+}}
            fn service(&mut self)->Result<(),String>{match self {$(Self::$variant(c)=>c.service(&mut |_|{}).map_err(|e|e.to_string()),)+}}
            fn close(&mut self){match self {$(Self::$variant(c)=>c.close(),)+}}
        }
        pub const MAPPED_IDS:&[&str]=&[$($id,)+];
    };
}
controllers! {
    (DualSense,DualSenseController,create_dualsense,"virtualgamepad.dualsense",common),
    (DualShock4,DualShock4Controller,create_dualshock4,"virtualgamepad.dualshock4",common),
    (SwitchPro,SwitchProController,create_switch_pro,"virtualgamepad.switch-pro",common),
    (Xbox360,Xbox360Controller,create_xbox360,"virtualgamepad.xbox360",common),
    (Wii,WiiRemoteController,create_wii_remote,"virtualgamepad.wii-remote"),
    (Steam,SteamController2026Controller,create_steam_controller_2026,"virtualgamepad.steam-controller-2026"),
    (XboxSeries,XboxSeriesController,create_xbox_series,"virtualgamepad.xbox-series"),
}

pub struct Linux {
    pub sdl: bool,
    pub root: PathBuf,
}
pub struct Session {
    controller: Controller,
    physical_paths: Vec<String>,
    usb_attachment: Option<UsbAttachment>,
    consumers: Vec<File>,
    service: crate::PeerService,
    created: Instant,
    phases: BTreeMap<&'static str, u64>,
}

struct UsbAttachment {
    path: PathBuf,
    // Keep the original object open so its identity cannot be reused during this session.
    directory: File,
}

impl UsbAttachment {
    fn open(path: PathBuf) -> std::io::Result<Self> {
        let directory = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(&path)?;
        Ok(Self { path, directory })
    }

    fn is_attached(&self) -> std::io::Result<bool> {
        let original = self.directory.metadata()?;
        match fs::symlink_metadata(&self.path) {
            Ok(current) => Ok((current.dev(), current.ino()) == (original.dev(), original.ino())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn owns(&self, entry: &Path) -> bool {
        entry
            .canonicalize()
            .is_ok_and(|path| path.starts_with(&self.path))
    }
}

fn owned_hid_child(device: &Path, physical_paths: &[String]) -> bool {
    device.canonicalize().is_ok_and(|path| {
        path.ancestors()
            .filter_map(|ancestor| fs::read_to_string(ancestor.join("uevent")).ok())
            .find_map(|properties| {
                properties.lines().find_map(|line| {
                    line.strip_prefix("HID_PHYS=")
                        .map(|phys| physical_paths.iter().any(|label| label == phys))
                })
            })
            .unwrap_or(false)
    })
}

fn matching_nodes(
    physical_paths: &[String],
    usb_attachment: Option<&UsbAttachment>,
    include_hid_children: bool,
) -> Result<BTreeSet<PathBuf>, String> {
    if physical_paths.is_empty() && usb_attachment.is_none() {
        return Err("no creation-owned node selector for this realization".into());
    }
    if let Some(attachment) = usb_attachment {
        if !attachment
            .is_attached()
            .map_err(|error| error.kind().to_string())?
        {
            return Ok(BTreeSet::new());
        }
    }
    let mut result = BTreeSet::new();
    for (class, prefix) in [("input", "event"), ("hidraw", "hidraw")] {
        let Ok(entries) = fs::read_dir(format!("/sys/class/{class}")) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with(prefix) {
                continue;
            }
            let device = entry.path().join("device");
            let owned_by_usb = usb_attachment.is_some_and(|attachment| attachment.owns(&device));
            let phys = fs::read_to_string(device.join("phys"))
                .ok()
                .map(|s| s.trim().to_owned())
                .or_else(|| {
                    fs::read_to_string(device.join("uevent"))
                        .ok()?
                        .lines()
                        .find_map(|s| s.strip_prefix("HID_PHYS=").map(str::to_owned))
                });
            if owned_by_usb
                || phys.is_some_and(|phys| physical_paths.contains(&phys))
                || (include_hid_children
                    && class == "input"
                    && owned_hid_child(&device, physical_paths))
            {
                result.insert(PathBuf::from(if class == "input" {
                    format!("/dev/input/{name}")
                } else {
                    format!("/dev/{name}")
                }));
            }
        }
    }
    Ok(result)
}
fn retry_consumer_open<T>(
    mut open: impl FnMut() -> std::io::Result<T>,
    mut wait: impl FnMut() -> bool,
) -> std::io::Result<T> {
    loop {
        match open() {
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::NotFound
                ) && wait() => {}
            result => return result,
        }
    }
}

fn evdev_capabilities(node: &Path) -> Option<Value> {
    if !node.starts_with("/dev/input") {
        return None;
    }
    let device = Path::new("/sys/class/input")
        .join(node.file_name()?)
        .join("device");
    let read = |name: &str| {
        fs::read_to_string(device.join(name))
            .ok()
            .map(|s| s.trim().to_owned())
    };
    Some(json!({
        "name": read("name"),
        "bus": read("id/bustype"),
        "vendor": read("id/vendor"),
        "product": read("id/product"),
        "properties": read("properties"),
        "keys": read("capabilities/key"),
        "absolute_axes": read("capabilities/abs"),
        "misc": read("capabilities/msc"),
        "force_feedback": read("capabilities/ff"),
    }))
}
fn bound_driver(node: &Path) -> Option<String> {
    let name = node.file_name()?;
    let class = if node.starts_with("/dev/input") {
        "input"
    } else {
        "hidraw"
    };
    let path = fs::canonicalize(
        Path::new("/sys/class")
            .join(class)
            .join(name)
            .join("device"),
    )
    .ok()?;
    path.ancestors().find_map(|p| {
        fs::read_link(p.join("driver"))
            .ok()?
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
    })
}
fn steam_sample(
    sample: i16,
    target: virtualgamepad::RealizationId,
) -> virtualgamepad::SteamController2026Inputs {
    use virtualgamepad::SteamController2026Button as B;
    const BUTTONS: [B; 22] = [
        B::A,
        B::B,
        B::X,
        B::Y,
        B::Qam,
        B::RightStick,
        B::Menu,
        B::R4,
        B::R5,
        B::RightShoulder,
        B::Down,
        B::Right,
        B::Left,
        B::Up,
        B::View,
        B::LeftStick,
        B::Steam,
        B::L4,
        B::L5,
        B::LeftShoulder,
        B::RightTrigger,
        B::LeftTrigger,
    ];
    let mut state = virtualgamepad::SteamController2026Inputs::default();
    let wired = target == virtualgamepad::RealizationId::LINUX_UHID_USB;
    if wired {
        state.motion.timestamp_us = u32::from(u16::from_ne_bytes(sample.to_ne_bytes())) * 10_000;
        state.motion.accelerometer = [sample % 250 * 100, 500, 1000];
        state.motion.gyroscope = [sample % 250 * 30, -250, 100];
    }
    let value = if sample % 20 < 10 { 10000 } else { -10000 };
    state.sticks = [[value, -value], [-value, value]];
    state.triggers = [value.max(0), (-value).max(0)];
    for (index, button) in BUTTONS.into_iter().enumerate() {
        state.set_button(
            button,
            usize::try_from(sample / 6).ok() == Some(index) && sample % 6 < 4,
        );
    }
    for (index, pad) in state.pads.iter_mut().enumerate() {
        pad.touch = (sample % 20 < 10) == (index == 0);
        pad.position = [value + sample % 10 * 100, -value + sample % 10 * 60];
        pad.pressure = if wired && pad.touch { 1000 } else { 0 };
        pad.click = pad.touch && sample % 5 < 2;
    }
    if wired {
        state.stick_touch = [value > 0, value < 0];
        state.grip_touch = [value < 0, value > 0];
    }
    state
}
fn drive_steam_sample(
    steam: &mut virtualgamepad::SteamController2026Controller,
    sample: i16,
) -> Result<(), String> {
    steam
        .set_inputs(steam_sample(sample, steam.surface().target()))
        .map_err(|error| error.to_string())?;
    steam.commit().map_err(|error| error.to_string())
}
fn xbox_series_sample(sample: i16) -> virtualgamepad::XboxSeriesInputs {
    use virtualgamepad::XboxSeriesButton as B;
    const BUTTONS: [B; 16] = [
        B::A,
        B::B,
        B::X,
        B::Y,
        B::LeftShoulder,
        B::RightShoulder,
        B::View,
        B::Menu,
        B::Guide,
        B::Share,
        B::LeftStickPress,
        B::RightStickPress,
        B::DpadUp,
        B::DpadDown,
        B::DpadLeft,
        B::DpadRight,
    ];
    let mut state = virtualgamepad::XboxSeriesInputs::default();
    if let Some(button) = usize::try_from(sample / 4)
        .ok()
        .and_then(|index| BUTTONS.get(index))
    {
        state.set_button(*button, sample % 4 < 3);
    }
    let axis = match sample {
        8..=12 => i16::MIN,
        16..=20 => i16::MAX,
        _ => 0,
    };
    state.sticks = [[axis; 2]; 2];
    if (24..=28).contains(&sample) {
        state
            .set_triggers(1023, 1023)
            .expect("Xbox Series trigger maximum");
    }
    state
}

#[derive(Default)]
struct ProbeScript {
    next_ms: Option<u64>,
    sample: i16,
}
impl ProbeScript {
    fn advance(&mut self, now_ms: u64, ready: bool) -> Option<i16> {
        if !ready {
            return None;
        }
        let next = *self.next_ms.get_or_insert(now_ms + 10);
        if now_ms < next {
            return None;
        }
        self.next_ms = Some(now_ms + 10);
        self.sample += 1;
        Some(self.sample)
    }
}
fn probe_ready(text: &str) -> bool {
    text.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .any(|record| record["record_type"] == "mapping_ready")
}
#[derive(Default)]
struct XboxProbeFeedback {
    evdev: Option<virtualgamepad::RumblePlayback>,
    bluetooth: Option<virtualgamepad::XboxSeriesBluetoothRumble>,
    reports: Vec<Value>,
}
fn independent_trigger_reports(reports: &[Value]) -> bool {
    [
        [15, 25, 0, 25, 50, 255, 0, 235],
        [15, 0, 50, 25, 50, 255, 0, 235],
    ]
    .iter()
    .all(|bytes| {
        reports
            .iter()
            .any(|report| report["report_id"] == 3 && report["bytes"] == json!(bytes))
    })
}
fn series_nodes_ready(nodes: &BTreeSet<PathBuf>, bluetooth: bool) -> bool {
    probe_node(nodes, false).is_some() && (!bluetooth || probe_node(nodes, true).is_some())
}
fn probe_node(nodes: &BTreeSet<PathBuf>, hidraw: bool) -> Option<&PathBuf> {
    nodes
        .iter()
        .find(|node| node.starts_with("/dev/input") != hidraw)
}
fn xbox_hidapi() -> bool {
    std::env::var("VIRTUALGAMEPAD_XBOX_HIDAPI").as_deref() == Ok("1")
}

fn elapsed_ns(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX)
}
fn sdl_failure_diagnostic(record: &Value, elapsed: u64, node_present: bool) -> String {
    json!({"failure":"SDL sweep failed", "step":record["failure_detail"]["step"],
        "last_event":record["failure_detail"]["last_event"],
        "expected_event":record["failure_detail"]["expected_event"],
        "elapsed_since_creation_ns":elapsed,"node_present":node_present,
        "control_masks":record["observations"]["controls"],
        "probe_error":record["error"],"sensors":record["sensors"]})
    .to_string()
}

fn wait_child(
    child: &mut Child,
    controller: &mut Controller,
    peers: &mut [&mut Session],
    capture: &Path,
) -> Result<XboxProbeFeedback, String> {
    let start = Instant::now();
    let deadline = start + Duration::from_secs(30);
    let mut script = ProbeScript::default();
    let mut ready = false;
    let mut feedback = XboxProbeFeedback::default();
    loop {
        for peer in peers.iter_mut() {
            peer.service.service(|| peer.controller.service());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() {
                    Ok(feedback)
                } else {
                    Err(format!("SDL probe exited {status}"))
                };
            }
            Ok(None) => {}
            Err(error) => return Err(error.to_string()),
        }
        ready = ready || fs::read_to_string(capture).is_ok_and(|text| probe_ready(&text));
        let sample = script.advance(
            u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            ready,
        );
        let service = if let Controller::XboxSeries(series) = &mut *controller {
            series
                .service(&mut |event| {
                    if let virtualgamepad::XboxSeriesOutputEvent::HidOutput { report_id, bytes } =
                        event
                    {
                        feedback
                            .reports
                            .push(json!({"report_id":report_id,"bytes":bytes}));
                    }
                })
                .map_err(|error| error.to_string())
        } else {
            controller.service()
        };
        let result = service.and_then(|()| match (&mut *controller, sample) {
            (Controller::Steam(steam), Some(sample)) => drive_steam_sample(steam, sample),
            (Controller::XboxSeries(series), Some(sample)) if sample <= 64 => {
                series
                    .set_inputs(xbox_series_sample(sample))
                    .map_err(|error| error.to_string())?;
                series.commit().map_err(|error| error.to_string())
            }
            (controller, Some(sample)) => sdl_sweep::drive(controller, sample),
            _ => Ok(()),
        });
        if let Err(error) = result {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        if let Controller::XboxSeries(series) = controller {
            if let Ok(outputs) = series.host_outputs() {
                let playback = outputs.evdev_rumble.filter(|playback| {
                    playback.repetitions > 0 && (playback.strong != 0 || playback.weak != 0)
                });
                feedback.evdev = playback.or(feedback.evdev);
                let bluetooth = outputs
                    .bluetooth_rumble
                    .filter(|playback| playback.strong != 0 || playback.weak != 0);
                feedback.bluetooth = bluetooth.or(feedback.bluetooth);
            }
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("SDL probe timeout".into());
        }
        thread::sleep(Duration::from_millis(1));
    }
}
fn is_bluetooth_timing_family(controller: &Controller) -> bool {
    let target = match controller {
        Controller::DualSense(c) => c.surface().common().target(),
        Controller::DualShock4(c) => c.surface().common().target(),
        Controller::SwitchPro(c) => c.surface().common().target(),
        _ => return false,
    };
    target == RealizationId::LINUX_UHID_BLUETOOTH
}

fn is_udev_joystick(node: &Path) -> bool {
    let Some(name) = node.file_name() else {
        return false;
    };
    let Ok(device) = fs::read_to_string(Path::new("/sys/class/input").join(name).join("dev"))
    else {
        return false;
    };
    let data = Path::new("/run/udev/data").join(format!("c{}", device.trim()));
    fs::read_to_string(data).is_ok_and(|properties| {
        properties
            .lines()
            .any(|line| line == "E:ID_INPUT_JOYSTICK=1")
    })
}

fn timing_joystick(
    nodes: &BTreeSet<PathBuf>,
    is_joystick: impl Fn(&Path) -> bool,
) -> Option<&PathBuf> {
    let mut candidates = nodes
        .iter()
        .filter(|node| node.starts_with("/dev/input") && is_joystick(node));
    let node = candidates.next()?;
    candidates.next().is_none().then_some(node)
}

fn usb_timing_consumer(nodes: &BTreeSet<PathBuf>) -> Option<&PathBuf> {
    // USB/IP SDL timing uses evdev. Hidraw and auxiliary input nodes are
    // recorded for attachment ownership but are not SDL open prerequisites.
    probe_node(nodes, false)
}

fn is_wii_core(node: &Path) -> bool {
    evdev_capabilities(node)
        .is_some_and(|capabilities| capabilities["name"] == "Nintendo Wii Remote")
}

const CONSUMER_TIMEOUT: Duration = Duration::from_secs(2);

fn service_waiting_peers(peers: &mut [&mut Session]) {
    for peer in peers {
        peer.service.service(|| peer.controller.service());
    }
}

fn session_nodes(s: &Session) -> Result<BTreeSet<PathBuf>, std::io::Error> {
    matching_nodes(&s.physical_paths, s.usb_attachment.as_ref(), true)
        .map_err(std::io::Error::other)
}

fn open_session_consumers(s: &mut Session, peers: &mut [&mut Session]) -> Result<Value, String> {
    let started = Instant::now();
    let deadline = started + CONSUMER_TIMEOUT;
    let series_bt = matches!(&s.controller, Controller::XboxSeries(c)
                    if c.surface().target() == RealizationId::LINUX_UHID_BLUETOOTH);
    let raw_only_ready = matches!(&s.controller, Controller::Steam(c)
                    if c.surface().target() == RealizationId::LINUX_UHID_USB);
    let bluetooth_timing = is_bluetooth_timing_family(&s.controller);
    let wii = matches!(s.controller, Controller::Wii(_));
    let needs_primary = bluetooth_timing || wii || s.usb_attachment.is_some();
    let evdev_only = needs_primary || series_bt;
    let mut attempts = 0_u64;
    let mut permission_denied = 0_u64;
    let mut first_open = None;
    s.phases
        .insert("consumer_open_attempt_ns", elapsed_ns(s.created));
    let consumers = retry_consumer_open(
        || {
            service_waiting_peers(peers);
            s.controller.service().map_err(std::io::Error::other)?;
            let nodes = session_nodes(s)?;
            let selected = if bluetooth_timing {
                timing_joystick(&nodes, is_udev_joystick)
            } else if wii {
                // Wii sensor and IR opens can synchronously request HID I/O.
                // The runner services this device on the thread doing the open.
                timing_joystick(&nodes, is_wii_core)
            } else if s.usb_attachment.is_some() {
                usb_timing_consumer(&nodes)
            } else {
                None
            };
            if (!raw_only_ready && probe_node(&nodes, false).is_none())
                || ((series_bt || raw_only_ready) && probe_node(&nodes, true).is_none())
            {
                return Err(std::io::ErrorKind::NotFound.into());
            }
            let candidates = nodes.iter().filter(|node| {
                if needs_primary {
                    Some(*node) == selected
                } else {
                    !series_bt || node.starts_with("/dev/input")
                }
            });
            attempts += 1;
            let opened = open_inventory(candidates, |node| {
                let file = open_owned_consumer(node)?;
                first_open.get_or_insert_with(|| elapsed_ns(s.created));
                Ok(file)
            });
            if opened
                .as_ref()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
            {
                permission_denied += 1;
            }
            let opened = opened?;
            if session_nodes(s)? != nodes {
                return Err(std::io::ErrorKind::NotFound.into());
            }
            Ok(opened)
        },
        || {
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(1));
            true
        },
    )
    .map_err(|e| e.to_string())?;
    if let Some(first_open) = first_open {
        s.phases.insert("consumer_first_open_ns", first_open);
    }
    s.consumers = consumers;
    let consumer = if evdev_only {
        "harness evdev"
    } else {
        "harness evdev/hidraw"
    };
    Ok(json!({
        "consumer": consumer,
        "nodes_opened": s.consumers.len(),
        "access": [{"attempts": attempts, "permission_denied": permission_denied}],
        "readiness_wait_ns": elapsed_ns(started),
        "phases_since_create_ns": s.phases
    }))
}

fn open_inventory<T, N>(
    candidates: impl Iterator<Item = N>,
    open: impl FnMut(N) -> std::io::Result<T>,
) -> std::io::Result<Vec<T>> {
    let opened = candidates.map(open).collect::<std::io::Result<Vec<_>>>()?;
    if opened.is_empty() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    Ok(opened)
}

fn open_owned_consumer(node: &Path) -> std::io::Result<File> {
    let class = if node.starts_with("/dev/input") {
        "input"
    } else {
        "hidraw"
    };
    let name = node.file_name().ok_or(std::io::ErrorKind::NotFound)?;
    let entry = Path::new("/sys/class").join(class).join(name);
    let before = entry.canonicalize()?;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(node)?;
    let dev = file.metadata()?.rdev();
    let device_number = format!("{}:{}", libc::major(dev), libc::minor(dev));
    if entry.canonicalize()? != before
        || fs::read_to_string(entry.join("dev"))?.trim() != device_number
    {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    Ok(file)
}

#[derive(Clone, Copy)]
enum SdlNode {
    EvdevJoystick,
    WiiCore,
    Hidraw,
}

fn sdl_node(
    nodes: &BTreeSet<PathBuf>,
    backend: SdlNode,
    is_joystick: impl Fn(&Path) -> bool,
    is_wii_core: impl Fn(&Path) -> bool,
) -> Option<&PathBuf> {
    let mut selected = nodes.iter().filter(|node| {
        let evdev = node.starts_with("/dev/input");
        match backend {
            SdlNode::EvdevJoystick => evdev && is_joystick(node),
            SdlNode::WiiCore => evdev && is_wii_core(node),
            SdlNode::Hidraw => !evdev,
        }
    });
    let node = selected.next()?;
    selected.next().is_none().then_some(node)
}

fn wait_for_sdl_node(
    s: &mut Session,
    peers: &mut [&mut Session],
    backend: SdlNode,
) -> Result<PathBuf, String> {
    let deadline = Instant::now() + CONSUMER_TIMEOUT;
    retry_consumer_open(
        || {
            service_waiting_peers(peers);
            s.controller.service().map_err(std::io::Error::other)?;
            let nodes = session_nodes(s)?;
            let node =
                sdl_node(&nodes, backend, is_udev_joystick, is_wii_core).ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        "no unique owned node for requested SDL backend",
                    )
                })?;
            drop(open_owned_consumer(node)?);
            if !session_nodes(s)?.contains(node) {
                return Err(std::io::ErrorKind::NotFound.into());
            }
            Ok(node.clone())
        },
        || {
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(1));
            true
        },
    )
    .map_err(|error| format!("SDL node readiness: {error}"))
}

fn observe_sdl(root: &Path, s: &mut Session, peers: &mut [&mut Session]) -> Result<Value, String> {
    let steam_hid = matches!(&s.controller, Controller::Steam(c)
        if c.surface().target() == RealizationId::LINUX_UHID_USB);
    let series = matches!(&s.controller, Controller::XboxSeries(_));
    let series_hidapi = matches!(&s.controller, Controller::XboxSeries(c)
        if c.surface().target() == RealizationId::LINUX_UHID_BLUETOOTH)
        && xbox_hidapi();
    let wii_hid = matches!(&s.controller, Controller::Wii(c)
        if c.surface().target() == RealizationId::LINUX_UHID_BLUETOOTH);
    let backend = if steam_hid || series_hidapi || wii_hid {
        SdlNode::Hidraw
    } else if matches!(&s.controller, Controller::Wii(_)) {
        SdlNode::WiiCore
    } else {
        SdlNode::EvdevJoystick
    };
    let node = wait_for_sdl_node(s, peers, backend)?;
    let (capture, file) = Capture::create().map_err(|e| e.to_string())?;
    if series_hidapi && bound_driver(&node).as_deref() != Some("microsoft") {
        return Err("Xbox HIDAPI acceptance requires stock microsoft binding".into());
    }
    let mut command = Command::new("bash");
    let sweep = sdl_sweep::profile(&s.controller);
    command
        .arg(root.join("scripts/run-sdl3-gamepad-probe.sh"))
        .arg(&node)
        .arg(if steam_hid || series || sweep.is_some() {
            "1800"
        } else {
            "100"
        });
    if let Some(profile) = sweep {
        command.arg(profile);
    }
    command.env(
        "SDL_JOYSTICK_HIDAPI",
        if matches!(backend, SdlNode::Hidraw) {
            "1"
        } else {
            "0"
        },
    );
    if wii_hid {
        command
            .env("SDL_JOYSTICK_HIDAPI_WII", "1")
            .env("SDL_HIDAPI_ENUMERATE_ONLY_CONTROLLERS", "0");
    }
    if series {
        command
            .arg(if series_hidapi {
                "--gamepad-trigger-rumble-script"
            } else {
                "--gamepad-rumble-script"
            })
            .arg("--reopen");
        command.env("SDL_JOYSTICK_HIDAPI", if series_hidapi { "1" } else { "0" });
    }
    let mut child = command
        .stdout(Stdio::from(file))
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let status = wait_child(&mut child, &mut s.controller, peers, &capture.0);
    let text = fs::read_to_string(&capture.0).map_err(|e| e.to_string())?;
    let record = text.lines().filter_map(|line|serde_json::from_str::<Value>(line).ok()).find(|r|r["consumer"]=="SDL").unwrap_or_else(||json!({"failure_detail":{"step":"probe-process/no-final-record","last_event":null,"expected_event":"SDL final observation"}}));
    if steam_hid && status.is_err() {
        return Err(format!("SDL probe failed: {}", record["error"]));
    }
    let feedback = status
        .map_err(|_| sdl_failure_diagnostic(&record, elapsed_ns(s.created), node.exists()))?;
    if record["observations"]["opened"]["value"] != true {
        return Err(sdl_failure_diagnostic(
            &record,
            elapsed_ns(s.created),
            node.exists(),
        ));
    }
    let mut result = json!({"consumer":"SDL","timestamp_scope":"probe completion upper bound; discovery may occur earlier","observation":record});
    if series {
        record_series_sdl(&mut result, series_hidapi, &node, &feedback, &text)?;
    }

    Ok(result)
}

fn record_series_sdl(
    result: &mut Value,
    series_hidapi: bool,
    node: &Path,
    feedback: &XboxProbeFeedback,
    text: &str,
) -> Result<(), String> {
    if series_hidapi && !independent_trigger_reports(&feedback.reports) {
        return Err("independent Xbox trigger command reports not received".into());
    }
    result["hid_output_reports"] = json!(feedback.reports);
    result["bound_driver_after"] = json!(bound_driver(node));
    result["trigger_submissions"] = json!(
        text.lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|r| r["record_type"] == "trigger_rumble_submission")
            .collect::<Vec<_>>()
    );
    if series_hidapi && bound_driver(node).as_deref() != Some("microsoft") {
        return Err("Xbox binding changed during HIDAPI acceptance".into());
    }
    result["accepted_evdev_rumble"] = feedback.evdev.map_or(Value::Null, |playback| {
        json!({
            "strong":playback.strong, "weak":playback.weak, "repetitions":playback.repetitions
        })
    });
    result["accepted_bluetooth_rumble"] = feedback.bluetooth.map_or(Value::Null, |effect| {
        json!({
            "mask":effect.motor_mask, "strong":effect.strong, "weak":effect.weak,
            "left_trigger":effect.left_trigger, "right_trigger":effect.right_trigger
        })
    });
    Ok(())
}

impl Backend for Linux {
    type Session = Session;

    fn observes_live_virtual_devices(&self) -> bool {
        true
    }

    fn create(&mut self, family: &str, realization: &str) -> Result<Session, String> {
        let target = gr_curated_controllers::registry::FAMILIES
            .iter()
            .find(|f| f.id.as_str() == family)
            .and_then(|f| {
                (f.manifest)()
                    .entries()
                    .iter()
                    .find(|e| e.target.as_str() == realization)
            })
            .ok_or("undeclared realization")?
            .target;
        let created = Instant::now();
        let controller = Controller::create(family, target)?;
        let phases = BTreeMap::from([("provider_create_returned_ns", elapsed_ns(created))]);
        let physical_paths = controller.physical_paths();
        let usb_attachment = if target == RealizationId::LINUX_USBIP_USB_AUDIO {
            let path = controller
                .usb_host_path()
                .ok_or("broker attachment is missing its verified host path")?;
            Some(UsbAttachment::open(path.into()).map_err(|error| {
                format!("could not hold the broker USB attachment: {}", error.kind())
            })?)
        } else {
            None
        };
        Ok(Session {
            controller,
            physical_paths,
            usb_attachment,
            consumers: Vec::new(),
            service: crate::PeerService::default(),
            created,
            phases,
        })
    }
    fn observe(
        &mut self,
        s: &mut Session,
        stage: &str,
        peers: &mut [&mut Session],
    ) -> Result<Value, String> {
        let bluetooth_timing = is_bluetooth_timing_family(&s.controller);
        match stage {
            "node_present"|"node_gone"=>{
                let deadline=Instant::now()+Duration::from_secs(2);
                loop {
                    for peer in peers.iter_mut() { peer.service.service(|| peer.controller.service()); }
                    let nodes=matching_nodes(&s.physical_paths, s.usb_attachment.as_ref(), bluetooth_timing || stage == "node_gone")?;
                    let usb_attached = s.usb_attachment.as_ref().map(UsbAttachment::is_attached)
                        .transpose().map_err(|error| error.kind().to_string())?;
                    let usb_ready = usb_attached.is_none() || probe_node(&nodes, false).is_some();
                    if stage == "node_present" {
                        if probe_node(&nodes, true).is_some() { s.phases.entry("hidraw_appearance_ns").or_insert_with(|| elapsed_ns(s.created)); }
                        if probe_node(&nodes, false).is_some() { s.phases.entry("input_appearance_ns").or_insert_with(|| elapsed_ns(s.created)); }
                        if nodes.iter().any(|node| bound_driver(node).is_some()) { s.phases.entry("hid_bind_observed_ns").or_insert_with(|| elapsed_ns(s.created)); }
                    }
                    let steam_hid = matches!(&s.controller, Controller::Steam(c)
                        if c.surface().target() == RealizationId::LINUX_UHID_USB);
                    let series_ready = match &s.controller {
                        Controller::XboxSeries(c) => series_nodes_ready(&nodes, c.surface().target() == RealizationId::LINUX_UHID_BLUETOOTH),
                        _ => true,
                    };
                    let bluetooth_ready = !bluetooth_timing
                        || timing_joystick(&nodes, is_udev_joystick).is_some();
                    if stage=="node_present" && !nodes.is_empty() && series_ready && usb_ready && bluetooth_ready
                        && (!steam_hid || nodes.iter().any(|p| !p.starts_with("/dev/input"))) {
                        return Ok(json!({"poll_interval_ns":1_000_000,"phases_since_create_ns":s.phases,"devices":nodes.iter().map(|p| {
                            let driver = bound_driver(p);
                            let mut device = json!({"path":p,"bound_driver":driver,"driver_reason":if driver.is_none(){Some("no bound driver observed")}else{None}});
                            if let Some(capabilities) = matches!(&s.controller, Controller::Steam(_) | Controller::XboxSeries(_))
                                .then(|| evdev_capabilities(p)).flatten() {
                                device["evdev_capabilities"] = capabilities;
                            }
                            device
                        }).collect::<Vec<_>>() }));
                    }
                    if stage=="node_gone" && nodes.is_empty() && usb_attached != Some(true) {return Ok(json!({"poll_interval_ns":1_000_000}));}
                    if Instant::now()>=deadline{return Err(format!("{stage} not observed within two seconds"));}
                    if stage=="node_present"{s.controller.service()?;}
                    thread::sleep(Duration::from_millis(1));
                }
            }
            "consumer_open"=>open_session_consumers(s, peers),
            "first_neutral"=>Err("no validated consumer neutral-report oracle for this family; API commit is not consumer delivery".into()),
            "sdl_ready" if self.sdl => observe_sdl(&self.root, s, peers),
            "sdl_ready" => Err("SDL probe not requested".into()),
            _=>Err("unknown stage".into()),
        }
    }
    fn drive(&mut self, s: &mut Session) -> Result<(), String> {
        let buttons: Vec<_> = s
            .controller
            .topology()
            .face_button_clusters()
            .iter()
            .flat_map(|cluster| cluster.buttons().iter().map(|b| b.button))
            .collect();
        s.controller.commit()?;
        for button in buttons {
            for pressed in [true, false] {
                s.controller
                    .digital(DigitalControlUpdate::FaceButton { button, pressed })?;
                s.controller.commit()?;
                s.controller.service()?;
            }
        }
        Ok(())
    }
    fn close(&mut self, s: &mut Session) {
        s.consumers.clear();
        s.controller.close();
    }
    fn take_service_errors(&mut self, session: &mut Session) -> Vec<String> {
        session.service.take_errors()
    }
    fn resources(&mut self) -> Value {
        fn count(path: &str) -> Option<usize> {
            fs::read_dir(path).ok().map(Iterator::count)
        }
        json!({"fds":count("/proc/self/fd"),"threads":count("/proc/self/task"),"input_nodes":count("/sys/class/input"),"hidraw_nodes":count("/sys/class/hidraw")})
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn missing_node_selector_cannot_report_empty_owned_set() {
        assert_eq!(
            super::matching_nodes(&[], None, false),
            Err("no creation-owned node selector for this realization".into())
        );
    }

    #[test]
    fn explicit_usbip_acceptance_requests_emulated_audio() {
        use super::{AudioExposure, AudioOptions, RealizationId, acceptance_creation_options};

        assert_eq!(
            acceptance_creation_options(RealizationId::LINUX_USBIP_USB_AUDIO).audio(),
            AudioOptions::new(AudioExposure::Emulated)
        );
        assert_eq!(
            acceptance_creation_options(RealizationId::LINUX_UHID_USB).audio(),
            AudioOptions::default()
        );
        assert_eq!(
            acceptance_creation_options(RealizationId::LINUX_UINPUT).audio(),
            AudioOptions::default()
        );
    }

    #[test]
    fn usb_timing_selects_an_evdev_node_even_when_hidraw_sorts_first() {
        let raw = std::path::PathBuf::from("/dev/hidraw9");
        let event = std::path::PathBuf::from("/dev/input/event9");
        let nodes = std::collections::BTreeSet::from([raw, event.clone()]);
        assert_eq!(super::usb_timing_consumer(&nodes), Some(&event));
    }

    #[test]
    fn usb_attachment_excludes_other_ports_and_detects_reuse() -> std::io::Result<()> {
        use std::fs;
        use std::sync::atomic::Ordering;

        let root = std::env::temp_dir().join(format!(
            "vg-usb-ownership-{}-{}",
            std::process::id(),
            super::NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root)?;
        let result = (|| {
            let port = root.join("8-1");
            let sibling = root.join("8-10");
            fs::create_dir(&port)?;
            fs::create_dir(&sibling)?;
            let owned = super::UsbAttachment::open(port.clone())?;
            assert!(owned.is_attached()?);
            assert!(!owned.owns(&sibling));
            let late_event = port.join("input0");
            fs::create_dir(&late_event)?;
            assert!(owned.owns(&late_event));
            fs::rename(&port, root.join("old-port"))?;
            assert!(!owned.is_attached()?);
            fs::create_dir(&port)?;
            assert!(!owned.is_attached()?);
            assert!(sibling.is_dir());
            assert!(
                super::matching_nodes(&[], Some(&owned), false)
                    .expect("validated selector")
                    .is_empty()
            );
            Ok(())
        })();
        fs::remove_dir_all(root)?;
        result
    }

    #[test]
    fn failed_probe_keeps_actionable_diagnostics_without_device_identifiers() {
        let record = serde_json::json!({"path":"private", "guid":"private", "failure_detail":{
            "step":"controls", "last_event":{"type":4,"code":2,"value":0},
            "expected_event":{"down_missing":8,"up_missing":0,"axis_missing":0}}});
        let result = super::sdl_failure_diagnostic(&record, 123, true);
        let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["step"], "controls");
        assert_eq!(parsed["last_event"]["code"], 2);
        assert_eq!(parsed["expected_event"]["down_missing"], 8);
        assert_eq!(parsed["elapsed_since_creation_ns"], 123);
        assert_eq!(parsed["node_present"], true);
        assert!(!result.contains("private"));
    }

    #[test]
    fn trigger_acceptance_requires_both_exact_independent_reports() {
        use serde_json::json;
        let left = json!({"report_id":3,"bytes":[15,25,0,25,50,255,0,235]});
        let right = json!({"report_id":3,"bytes":[15,0,50,25,50,255,0,235]});
        assert!(!super::independent_trigger_reports(&[]));
        assert!(!super::independent_trigger_reports(std::slice::from_ref(
            &left
        )));
        assert!(super::independent_trigger_reports(&[
            left.clone(),
            right.clone()
        ]));
        for invalid in [
            json!({"report_id":1,"bytes":[15,0,50,25,50,255,0,235]}),
            json!({"report_id":3,"bytes":[15,25,50,25,50,255,0,235]}),
            json!({"report_id":3,"bytes":[15,0,50]}),
        ] {
            assert!(!super::independent_trigger_reports(&[
                left.clone(),
                invalid
            ]));
        }
    }

    #[test]
    fn consumer_wait_retries_discovery_and_drops_partial_open_before_retry() {
        use std::{cell::Cell, io::ErrorKind, rc::Rc};

        struct Open(Rc<Cell<usize>>);
        impl Drop for Open {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }

        let dropped = Rc::new(Cell::new(0));
        let next = Cell::new(0);
        let files = super::retry_consumer_open(
            || {
                let attempt = next.get();
                let nodes: &[u8] = if attempt == 0 { &[] } else { &[1, 2] };
                super::open_inventory(nodes.iter().copied(), |node| {
                    if attempt == 1 && node == 2 {
                        return Err(ErrorKind::PermissionDenied.into());
                    }
                    Ok(Open(Rc::clone(&dropped)))
                })
            },
            || {
                assert_eq!(dropped.get(), next.get());
                next.set(next.get() + 1);
                next.get() < 3
            },
        )
        .unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(next.get(), 2);
        drop(files);
        assert_eq!(dropped.get(), 3);
    }

    #[test]
    fn wii_open_waits_for_core_excluding_synchronous_sensor_companions() {
        use std::{collections::BTreeSet, path::PathBuf};

        let raw = PathBuf::from("/dev/hidraw1");
        let accelerometer = PathBuf::from("/dev/input/event10");
        let ir = PathBuf::from("/dev/input/event11");
        let core = PathBuf::from("/dev/input/event18");
        let mut nodes = BTreeSet::from([raw, accelerometer, ir]);
        let is_core = |node: &std::path::Path| node == core;
        assert_eq!(super::timing_joystick(&nodes, is_core), None);
        nodes.insert(core.clone());
        assert_eq!(super::timing_joystick(&nodes, is_core), Some(&core));
    }

    #[test]
    fn series_enumeration_waits_for_input_after_hidraw_and_both_for_bluetooth() {
        use std::{collections::BTreeSet, path::PathBuf};
        let input = PathBuf::from("/dev/input/event999");
        let raw = PathBuf::from("/dev/hidraw999");
        for (nodes, uinput, bluetooth) in [
            (BTreeSet::new(), false, false),
            (BTreeSet::from([raw.clone()]), false, false),
            (BTreeSet::from([input.clone()]), true, false),
            (BTreeSet::from([input, raw]), true, true),
        ] {
            assert_eq!(super::series_nodes_ready(&nodes, false), uinput);
            assert_eq!(super::series_nodes_ready(&nodes, true), bluetooth);
        }
    }

    #[test]
    fn requested_probe_backend_never_falls_back_to_the_other_node_type() {
        use std::{collections::BTreeSet, path::PathBuf};
        let input = PathBuf::from("/dev/input/event999");
        let raw = PathBuf::from("/dev/hidraw999");
        for nodes in [
            BTreeSet::new(),
            BTreeSet::from([input.clone()]),
            BTreeSet::from([raw.clone()]),
            BTreeSet::from([input.clone(), raw.clone()]),
        ] {
            for (hidraw, expected) in [(false, &input), (true, &raw)] {
                assert_eq!(super::probe_node(&nodes, hidraw), nodes.get(expected));
            }
        }
    }

    #[test]
    fn sdl_waits_for_tagged_joystick_and_selects_wii_backend_explicitly() {
        use super::SdlNode;
        use std::{collections::BTreeSet, path::PathBuf};

        let raw = PathBuf::from("/dev/hidraw999");
        let companion = PathBuf::from("/dev/input/event9");
        let gamepad = PathBuf::from("/dev/input/event10");
        let early = BTreeSet::from([raw.clone(), companion.clone()]);
        let settled = BTreeSet::from([raw.clone(), companion, gamepad.clone()]);
        let is_pad = |path: &std::path::Path| path == gamepad;
        let no_tag = |_: &std::path::Path| false;
        assert_eq!(
            super::sdl_node(&early, SdlNode::EvdevJoystick, is_pad, no_tag),
            None
        );
        assert_eq!(
            super::sdl_node(&settled, SdlNode::EvdevJoystick, is_pad, no_tag),
            Some(&gamepad)
        );
        assert_eq!(
            super::sdl_node(&settled, SdlNode::WiiCore, no_tag, is_pad),
            Some(&gamepad)
        );
        assert_eq!(
            super::sdl_node(&settled, SdlNode::Hidraw, no_tag, no_tag),
            Some(&raw)
        );
        assert_eq!(
            super::sdl_node(&settled, SdlNode::EvdevJoystick, |_| true, no_tag),
            None
        );
    }

    #[test]
    fn sony_event_suffix_uses_the_exact_nearest_hid_ancestor() {
        use std::{fs, os::unix::fs::symlink, path::PathBuf};

        struct DirectoryCleanup(PathBuf);
        impl Drop for DirectoryCleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let temp = std::env::temp_dir().join(format!(
            "vg-hid-ancestry-{}-{}",
            std::process::id(),
            super::NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir(&temp).unwrap();
        let _cleanup = DirectoryCleanup(temp.clone());
        let hid = temp.join("hid");
        let event = hid.join("input/input5");
        fs::create_dir_all(&event).unwrap();
        let link = temp.join("device");
        symlink(&event, &link).unwrap();
        let label = "virtualgamepad/uhid/test-alpha";
        fs::write(event.join("phys"), format!("{label}/input0")).unwrap();
        fs::write(hid.join("uevent"), format!("HID_PHYS={label}\n")).unwrap();

        assert!(super::owned_hid_child(&link, &[label.into()]));
        assert!(!super::owned_hid_child(
            &link,
            &["virtualgamepad/uhid/test".into()]
        ));
        fs::write(hid.join("uevent"), format!("HID_PHYS={label}-peer\n")).unwrap();
        fs::write(temp.join("uevent"), format!("HID_PHYS={label}\n")).unwrap();
        assert!(!super::owned_hid_child(&link, &[label.into()]));
    }

    #[test]
    fn bluetooth_timing_waits_for_the_unique_udev_joystick_after_early_companions() {
        use std::{collections::BTreeSet, path::PathBuf};

        let raw = PathBuf::from("/dev/hidraw900");
        let sensor = PathBuf::from("/dev/input/event901");
        let joystick = PathBuf::from("/dev/input/event902");
        let second_joystick = PathBuf::from("/dev/input/event903");
        let all = BTreeSet::from([raw.clone(), sensor.clone(), joystick.clone()]);
        for (nodes, classified, expected) in [
            (BTreeSet::from([raw.clone()]), false, None),
            (BTreeSet::from([raw, sensor]), false, None),
            (all.clone(), false, None),
            (all, true, Some(&joystick)),
            (
                BTreeSet::from([joystick.clone(), second_joystick.clone()]),
                true,
                None,
            ),
        ] {
            let is_joystick = |node: &std::path::Path| {
                classified && (node == joystick || node == second_joystick)
            };
            assert_eq!(super::timing_joystick(&nodes, is_joystick), expected);
        }
    }

    #[test]
    fn steam_samples_use_the_selected_realizations_input_capabilities() {
        use virtualgamepad::{RealizationId, SteamMotionSample};
        for sample in 1..=138 {
            let reduced = super::steam_sample(sample, RealizationId::LINUX_UINPUT);
            let wired = super::steam_sample(sample, RealizationId::LINUX_UHID_USB);
            assert_eq!(reduced.motion, SteamMotionSample::default());
            assert_eq!(reduced.stick_touch, [false; 2]);
            assert_eq!(reduced.grip_touch, [false; 2]);
            assert_eq!(reduced.sticks, wired.sticks);
            assert_eq!(reduced.triggers, wired.triggers);
            assert_ne!(wired.motion, SteamMotionSample::default());
            assert!(wired.stick_touch.iter().any(|contact| *contact));
            assert!(wired.grip_touch.iter().any(|contact| *contact));
            for side in 0..2 {
                assert_eq!(reduced.pads[side].pressure, 0);
                assert_eq!(
                    wired.pads[side].pressure,
                    if wired.pads[side].touch { 1000 } else { 0 }
                );
                assert_eq!(reduced.pads[side].touch, wired.pads[side].touch);
                assert_eq!(reduced.pads[side].click, wired.pads[side].click);
                assert_eq!(reduced.pads[side].position, wired.pads[side].position);
            }
        }
    }

    #[test]
    fn steam_controls_wait_for_consumer_neutral_after_arbitrary_startup_delay() {
        use virtualgamepad::SteamController2026Button as B;
        assert!(
            super::steam_sample(1, virtualgamepad::RealizationId::LINUX_UHID_USB).pressed(B::A)
        );
        assert!(
            !super::steam_sample(4, virtualgamepad::RealizationId::LINUX_UHID_USB).pressed(B::A)
        );
        assert!(
            super::steam_sample(127, virtualgamepad::RealizationId::LINUX_UHID_USB)
                .pressed(B::LeftTrigger)
        );
        for pad in 0..2 {
            assert_ne!(
                super::steam_sample(1, virtualgamepad::RealizationId::LINUX_UHID_USB).pads[pad]
                    .position,
                super::steam_sample(2, virtualgamepad::RealizationId::LINUX_UHID_USB).pads[pad]
                    .position
            );
        }

        for delay in [0, 350, 1500, 5000] {
            let mut script = super::ProbeScript::default();
            assert_eq!(script.advance(delay, false), None);
            assert_eq!(script.advance(delay, true), None);
            for sample in 1..=138 {
                assert_eq!(
                    script.advance(delay + sample * 10, true),
                    Some(i16::try_from(sample).unwrap())
                );
            }
        }
        assert!(!super::probe_ready("{\"consumer\":\"SDL\"}\n{partial"));
        assert!(super::probe_ready("{\"record_type\":\"mapping_ready\"}\n"));
    }
    #[test]
    fn series_consumer_open_recovers_from_delayed_node_and_acl() {
        use std::io::ErrorKind::{NotFound, PermissionDenied, Unsupported};
        let mut results = [Err(NotFound.into()), Err(PermissionDenied.into()), Ok(7)].into_iter();
        let mut waits = 0;
        let opened = super::retry_consumer_open(
            || results.next().unwrap(),
            || {
                waits += 1;
                true
            },
        )
        .unwrap();
        assert_eq!((opened, waits), (7, 2));
        assert_eq!(
            super::retry_consumer_open::<()>(|| Err(PermissionDenied.into()), || false,)
                .unwrap_err()
                .kind(),
            PermissionDenied
        );
        assert_eq!(
            super::retry_consumer_open::<()>(
                || Err(Unsupported.into()),
                || panic!("terminal open error"),
            )
            .unwrap_err()
            .kind(),
            Unsupported
        );
    }

    #[test]
    fn xbox_series_sweep_includes_share_guide_axes_and_neutral() {
        use virtualgamepad::{XboxSeriesButton as B, XboxSeriesInputs, XboxSeriesTrigger};
        assert!(super::xbox_series_sample(32).pressed(B::Guide));
        assert!(!super::xbox_series_sample(32).pressed(B::Share));
        assert!(super::xbox_series_sample(36).pressed(B::Share));
        assert!(!super::xbox_series_sample(36).pressed(B::Guide));
        assert_eq!(super::xbox_series_sample(8).sticks, [[i16::MIN; 2]; 2]);
        assert_eq!(super::xbox_series_sample(16).sticks, [[i16::MAX; 2]; 2]);
        assert_eq!(
            super::xbox_series_sample(24)
                .triggers()
                .map(XboxSeriesTrigger::raw),
            [1023; 2]
        );
        assert_eq!(super::xbox_series_sample(64), XboxSeriesInputs::default());
    }

    #[test]
    fn every_registry_family_has_a_public_constructor_adapter() {
        let mut mapped = super::MAPPED_IDS.to_vec();
        mapped.sort_unstable();
        let mut registry: Vec<_> = gr_curated_controllers::registry::FAMILIES
            .iter()
            .map(|f| f.id.as_str())
            .collect();
        registry.sort_unstable();
        assert_eq!(mapped, registry);
    }
}
