use gr_realization_api::ProviderError;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

const LIMIT: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(2);
const UNBOUND_QUIET: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Complete,
    NintendoProbing,
    Unbound,
}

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
    mut inspect: impl FnMut() -> State,
    mut service: impl FnMut() -> Result<bool, ProviderError>,
    mut elapsed: impl FnMut() -> Duration,
    mut sleep: impl FnMut(Duration),
) -> Outcome {
    let mut unbound_since = None;
    while elapsed() < LIMIT {
        let state = inspect();
        if state == State::Complete {
            return Outcome::Completed;
        }
        let output = match service() {
            Ok(output) => output,
            Err(error) => {
                return Outcome::ServiceFailed(format!(
                    "Nintendo UHID probe drain failed: {error}"
                ));
            }
        };
        let now = elapsed();
        if state == State::NintendoProbing {
            unbound_since = None;
        } else if output {
            unbound_since = Some(now);
        } else if now.saturating_sub(*unbound_since.get_or_insert(now)) >= UNBOUND_QUIET
            && inspect() != State::NintendoProbing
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

    pub(super) fn state(&mut self) -> State {
        self.state_in(Path::new("/sys/bus/hid/devices"))
    }

    fn state_in(&mut self, devices: &Path) -> State {
        if self.device.is_none() {
            self.device = children(devices)
                .find(|path| matches_physical_path(path, self.physical_path) == Some(true));
        }
        let Some(device) = &self.device else {
            // The asynchronous HID add worker may not have published the device yet.
            return State::Unbound;
        };
        match matches_physical_path(device, self.physical_path) {
            Some(true) => {}
            Some(false) => return State::Complete,
            None if matches!(device.try_exists(), Ok(false)) => return State::Complete,
            None => return State::Unbound,
        }
        match fs::read_link(device.join("driver")) {
            Ok(driver) if !driver.ends_with("nintendo") => State::Complete,
            // Nintendo registers input after the synchronous HID exchanges.
            // An evdev handler and the number of registered devices are immaterial.
            Ok(_) if children(&device.join("input")).any(|input| input.join("name").is_file()) => {
                State::Complete
            }
            Ok(_) => State::NintendoProbing,
            Err(_) => State::Unbound,
        }
    }
}

fn children(path: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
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
    use std::cell::Cell;

    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn completion_requires_owned_registered_input_or_a_terminal_binding() {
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
            fs::create_dir_all(device.join("hidraw/hidraw0")).unwrap();
        }
        let mut probe = Probe::new("owned-switch");
        let input = foreign.join("input/input0");
        fs::create_dir_all(&input).unwrap();
        fs::write(input.join("name"), "test input").unwrap();
        assert_eq!(probe.state_in(&root), State::NintendoProbing);

        let input = owned.join("input/input0");
        fs::create_dir_all(&input).unwrap();
        fs::write(input.join("name"), "test input").unwrap();
        assert_eq!(probe.state_in(&root), State::Complete);
        fs::remove_file(input.join("name")).unwrap();
        fs::remove_file(owned.join("driver")).unwrap();
        assert_eq!(probe.state_in(&root), State::Unbound);
        std::os::unix::fs::symlink("../hid-generic", owned.join("driver")).unwrap();
        assert_eq!(probe.state_in(&root), State::Complete);
        fs::rename(&owned, root.join("old")).unwrap();
        assert_eq!(probe.state_in(&root), State::Complete);
        assert_eq!(Probe::new("missing").state_in(&root), State::Unbound);
    }

    #[test]
    fn unbound_quiet_window_restarts_when_a_host_output_arrives() {
        let now = Cell::new(Duration::ZERO);
        let output_at = Duration::from_millis(90);
        let result = run(
            || State::Unbound,
            || Ok(now.get() == output_at),
            || now.get(),
            |wait| now.set(now.get() + wait),
        );
        assert_eq!(result, Outcome::Completed);
        assert_eq!(now.get(), output_at + UNBOUND_QUIET);
    }

    #[test]
    fn appearing_nintendo_probe_prevents_the_unbound_quiet_exit() {
        let now = Cell::new(Duration::ZERO);
        let rechecked = Cell::new(false);
        let ready_at = Duration::from_millis(240);
        let result = run(
            || {
                if now.get() >= ready_at {
                    return State::Complete;
                }
                if now.get() < UNBOUND_QUIET
                    || (now.get() == UNBOUND_QUIET && !rechecked.replace(true))
                {
                    State::Unbound
                } else {
                    State::NintendoProbing
                }
            },
            || Ok(false),
            || now.get(),
            |wait| now.set(now.get() + wait),
        );
        assert_eq!(result, Outcome::Completed);
        assert_eq!(now.get(), ready_at);
    }
}
