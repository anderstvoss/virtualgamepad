use crate::common::uhid_drain::{self, Device, OwnedDevice, has_registered_input};
use gr_realization_api::ProviderError;
#[cfg(all(test, target_os = "linux"))]
use std::path::{Path, PathBuf};
use std::{fs, time::Duration};
pub(super) use uhid_drain::Outcome;

const UNBOUND_QUIET: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Complete,
    Probing,
    Unbound,
}

pub(super) fn run(
    mut inspect: impl FnMut() -> State,
    mut service: impl FnMut() -> Result<bool, ProviderError>,
    elapsed: impl FnMut() -> Duration,
    sleep: impl FnMut(Duration),
) -> Outcome {
    uhid_drain::run(
        || match inspect() {
            State::Complete => uhid_drain::State::Complete,
            State::Probing => uhid_drain::State::Active,
            State::Unbound => uhid_drain::State::Quiet,
        },
        || service().map_err(|error| format!("Nintendo UHID probe drain failed: {error}")),
        elapsed,
        sleep,
        UNBOUND_QUIET,
    )
}

pub(super) struct Probe<'a>(OwnedDevice<'a>);

impl<'a> Probe<'a> {
    pub(super) fn new(physical_path: &'a str) -> Self {
        Self(OwnedDevice::new(physical_path))
    }

    pub(super) fn state(&mut self) -> State {
        Self::inspect(self.0.inspect())
    }

    #[cfg(all(test, target_os = "linux"))]
    fn state_in(&mut self, devices: &Path) -> State {
        Self::inspect(self.0.inspect_in(devices))
    }

    fn inspect(device: Device<'_>) -> State {
        let device = match device {
            Device::Visible(device) => device,
            Device::Gone => return State::Complete,
            Device::Pending => return State::Unbound,
        };
        match fs::read_link(device.join("driver")) {
            // Nintendo registers input after its synchronous HID exchanges.
            // A fallback driver must also show progress beyond its provisional link.
            Ok(_) if has_registered_input(device) => State::Complete,
            Ok(_) => State::Probing,
            Err(_) => State::Unbound,
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::super::{
        SwitchProController, SwitchProDefinition, SwitchProSpiImage, tests::fixture_identity,
    };
    use super::*;
    use crate::{RealizationTarget, common::session_tests::snapshot_session};
    use gr_realization_api::{ProviderFrame, RawReverseEvent};
    use std::cell::Cell;

    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn transient_generic_probe_does_not_skip_nintendo_replies() {
        for (target, request, expected_reply) in [
            (
                RealizationTarget::LINUX_UHID_USB,
                RawReverseEvent::HidOutput {
                    report_id: Some(0x80),
                    bytes: vec![0x02],
                },
                0x81,
            ),
            (
                RealizationTarget::LINUX_UHID_BLUETOOTH,
                RawReverseEvent::HidOutput {
                    report_id: Some(0x01),
                    bytes: vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0x02],
                },
                0x21,
            ),
        ] {
            let root =
                std::env::temp_dir().join(format!("vg-switch-reprobe-test-{}", std::process::id()));
            fs::create_dir(&root).unwrap();
            let _fixture = Fixture(root.clone());
            let device = root.join("owned");
            fs::create_dir(&device).unwrap();
            fs::write(device.join("uevent"), "HID_PHYS=owned-switch\n").unwrap();
            let driver = device.join("driver");
            std::os::unix::fs::symlink("../hid-generic", &driver).unwrap();

            let (session, record) =
                snapshot_session(SwitchProDefinition::default(), target, [true, true, false]);
            let mut controller = SwitchProController::from_session(
                session,
                fixture_identity(),
                SwitchProSpiImage::default(),
            );
            let mut probe = Probe::new("owned-switch");
            let now = Cell::new(Duration::ZERO);
            let mut request = Some(request);
            controller.drain_probe(
                || probe.state_in(&root),
                || now.get(),
                |wait| {
                    now.set(now.get() + wait);
                    let mut io = record.lock().unwrap();
                    assert_eq!(io.destroys, 0);
                    if let Some(request) = request.take() {
                        fs::remove_file(&driver).unwrap();
                        std::os::unix::fs::symlink("../nintendo", &driver).unwrap();
                        io.events.push_back(request);
                    } else if io.sent.iter().any(|frame| matches!(
                        frame, ProviderFrame::HidInput { report_id: Some(id), .. } if *id == expected_reply
                    )) {
                        let input = device.join("input/input0");
                        fs::create_dir_all(&input).unwrap();
                        fs::write(input.join("name"), "test input").unwrap();
                    }
                },
            );
            assert_eq!(controller.3, Some(Outcome::Completed));
            assert_eq!(now.get(), Duration::from_millis(4));
            controller.close();
            controller.close();
            drop(controller);
            let io = record.lock().unwrap();
            assert_eq!(io.destroys, 1);
            assert!(io.events.is_empty());
            assert!(io.sent.iter().any(|frame| matches!(
                frame, ProviderFrame::HidInput { report_id: Some(id), bytes }
                    if *id == expected_reply && bytes[if *id == 0x81 { 0 } else { 13 }] == 0x02
            )));
        }
    }

    #[test]
    fn completion_requires_owned_registered_input_or_device_removal() {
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
        assert_eq!(probe.state_in(&root), State::Probing);

        let input = owned.join("input/input0");
        fs::create_dir_all(&input).unwrap();
        fs::write(input.join("name"), "test input").unwrap();
        assert_eq!(probe.state_in(&root), State::Complete);
        fs::remove_file(input.join("name")).unwrap();
        fs::remove_file(owned.join("driver")).unwrap();
        assert_eq!(probe.state_in(&root), State::Unbound);
        std::os::unix::fs::symlink("../hid-generic", owned.join("driver")).unwrap();
        assert_eq!(probe.state_in(&root), State::Probing);
        fs::write(input.join("name"), "test input").unwrap();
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
                    State::Probing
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
