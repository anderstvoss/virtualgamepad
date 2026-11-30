use gr_realization_api::ProviderError;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

const LIMIT: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(2);

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Completed,
    TimedOut,
    ServiceFailed(String),
}

impl Outcome {
    pub(super) fn failure(&self) -> Option<&str> {
        match self {
            Self::Completed => None,
            Self::TimedOut => Some("Nintendo UHID probe drain timed out before destroy"),
            Self::ServiceFailed(message) => Some(message),
        }
    }
}

pub(super) fn run(
    mut finished: impl FnMut() -> bool,
    mut service: impl FnMut() -> Result<(), ProviderError>,
    mut elapsed: impl FnMut() -> Duration,
    mut sleep: impl FnMut(Duration),
) -> Outcome {
    while elapsed() < LIMIT {
        if finished() {
            return Outcome::Completed;
        }
        if let Err(error) = service() {
            return Outcome::ServiceFailed(format!("Nintendo UHID probe drain failed: {error}"));
        }
        let remaining = LIMIT.saturating_sub(elapsed());
        if !remaining.is_zero() {
            sleep(remaining.min(POLL_INTERVAL));
        }
    }
    Outcome::TimedOut
}

pub(super) struct Probe<'a> {
    physical_path: &'a str,
    device: Option<PathBuf>,
}

impl<'a> Probe<'a> {
    pub(super) fn new(physical_path: &'a str) -> Self {
        Self {
            physical_path,
            device: None,
        }
    }

    pub(super) fn finished(&mut self) -> bool {
        self.finished_in(Path::new("/sys/bus/hid/devices"))
    }

    fn finished_in(&mut self, devices: &Path) -> bool {
        if self.device.is_none() {
            self.device = children(devices)
                .find(|path| matches_physical_path(path, self.physical_path) == Some(true));
        }
        let Some(device) = &self.device else {
            // The asynchronous HID add worker may not have published the device yet.
            return false;
        };
        match matches_physical_path(device, self.physical_path) {
            Some(true) => {}
            Some(false) => return true,
            None => return device.try_exists().is_ok_and(|exists| !exists),
        }
        // hid-nintendo registers its gamepad and IMU after its synchronous
        // handshake, SPI reads and LED commands. The driver link or hidraw
        // alone can appear before those requests have been answered.
        fs::read_link(device.join("driver")).is_ok_and(|driver| driver.ends_with("nintendo"))
            && children(&device.join("hidraw")).any(|node| is_node(&node, "hidraw"))
            && children(&device.join("input"))
                .filter(|input| children(input).any(|node| is_node(&node, "event")))
                .take(2)
                .count()
                == 2
    }
}

fn children(path: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
}

fn is_node(path: &Path, prefix: &str) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with(prefix))
        && path.join("dev").is_file()
}

fn matches_physical_path(path: &Path, physical_path: &str) -> Option<bool> {
    fs::read_to_string(path.join("uevent")).ok().map(|uevent| {
        uevent
            .lines()
            .any(|line| line.strip_prefix("HID_PHYS=") == Some(physical_path))
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn completion_requires_both_owned_evdev_nodes_or_disappearance() {
        let root =
            std::env::temp_dir().join(format!("vg-switch-probe-test-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let _fixture = Fixture(root.clone());

        let owned = root.join("owned");
        let foreign = root.join("foreign");
        for (device, label) in [(&owned, "owned-switch"), (&foreign, "other-switch")] {
            fs::create_dir(device).unwrap();
            fs::write(device.join("uevent"), format!("HID_PHYS={label}\n")).unwrap();
            std::os::unix::fs::symlink("../nintendo", device.join("driver")).unwrap();
            for node in ["hidraw/hidraw0", "input/input0/event0"] {
                fs::create_dir_all(device.join(node)).unwrap();
                fs::write(device.join(node).join("dev"), "").unwrap();
            }
        }
        let mut probe = Probe::new("owned-switch");
        let mut other_probe = Probe::new("other-switch");
        let second_node = foreign.join("input/input1/event1");
        fs::create_dir_all(&second_node).unwrap();
        fs::write(second_node.join("dev"), "").unwrap();
        assert!(!probe.finished_in(&root));
        assert!(other_probe.finished_in(&root));

        fs::rename(&owned, root.join("old")).unwrap();
        assert!(probe.finished_in(&root));
    }
}
