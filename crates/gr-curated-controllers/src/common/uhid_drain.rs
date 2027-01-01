use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub(crate) const LIMIT: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Complete,
    Active,
    Quiet,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Completed,
    TimedOut,
    ServiceFailed(String),
}

impl Outcome {
    pub(crate) fn failure(&self, timeout: &'static str) -> Option<&str> {
        match self {
            Self::Completed => None,
            Self::TimedOut => Some(timeout),
            Self::ServiceFailed(message) => Some(message),
        }
    }
}

pub(crate) fn run(
    mut inspect: impl FnMut() -> State,
    mut service: impl FnMut() -> Result<bool, String>,
    mut elapsed: impl FnMut() -> Duration,
    mut sleep: impl FnMut(Duration),
    quiet: Duration,
) -> Outcome {
    let mut quiet_since = None;
    while elapsed() < LIMIT {
        let state = inspect();
        if state == State::Complete {
            return Outcome::Completed;
        }
        let active = match service() {
            Ok(active) => active,
            Err(error) => return Outcome::ServiceFailed(error),
        };
        let now = elapsed();
        if state == State::Active {
            quiet_since = None;
        } else if active {
            quiet_since = Some(now);
        } else if now.saturating_sub(*quiet_since.get_or_insert(now)) >= quiet
            && inspect() != State::Active
        {
            return Outcome::Completed;
        }
        let remaining = LIMIT.saturating_sub(now);
        if !remaining.is_zero() {
            sleep(remaining.min(POLL_INTERVAL));
        }
    }
    Outcome::TimedOut
}

#[derive(Clone, Copy)]
pub(crate) enum Device<'a> {
    Pending,
    Gone,
    Visible(&'a Path),
}

pub(crate) struct OwnedDevice<'a> {
    physical_path: &'a str,
    device: Option<PathBuf>,
}

impl<'a> OwnedDevice<'a> {
    pub(crate) fn new(physical_path: &'a str) -> Self {
        Self {
            physical_path,
            device: None,
        }
    }

    pub(crate) fn inspect(&mut self) -> Device<'_> {
        self.inspect_in(Path::new("/sys/bus/hid/devices"))
    }

    pub(crate) fn inspect_in(&mut self, devices: &Path) -> Device<'_> {
        if self.device.is_none() {
            self.device = children(devices)
                .find(|path| matches_physical_path(path, self.physical_path) == Some(true));
        }
        let Some(device) = &self.device else {
            // The asynchronous HID add worker may not have published the device yet.
            return Device::Pending;
        };
        match matches_physical_path(device, self.physical_path) {
            Some(true) => Device::Visible(device),
            Some(false) => Device::Gone,
            None if matches!(device.try_exists(), Ok(false)) => Device::Gone,
            None => Device::Pending,
        }
    }
}

pub(crate) fn children(path: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
}

/// Linux exposes the driver link before calling probe, even for a rejected match.
/// An input name belongs to the owned device and does not require an evdev handler.
pub(crate) fn has_registered_input(device: &Path) -> bool {
    children(&device.join("input")).any(|input| input.join("name").is_file())
}

fn matches_physical_path(path: &Path, physical_path: &str) -> Option<bool> {
    fs::read_to_string(path.join("uevent")).ok().map(|uevent| {
        uevent
            .lines()
            .any(|line| line.strip_prefix("HID_PHYS=") == Some(physical_path))
    })
}
