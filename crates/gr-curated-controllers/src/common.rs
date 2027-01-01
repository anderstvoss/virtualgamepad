mod feedback;
pub(crate) mod host_output_journal;
pub(crate) mod resources;
mod snapshot;
pub(crate) use snapshot::{SnapshotProtocol, logical_input};
mod session;
#[cfg(test)]
pub(crate) mod session_tests;
pub(crate) mod topology;
pub(crate) mod uhid_drain;
use crate::CreationOptions;
use gr_controller_contract::{
    CommitError, ControlError, DpadDirection, FaceButton, PreparedRealization,
    TargetAwareControllerDriver, prepare_realization,
};
use gr_controller_runtime::{ControllerRuntime, FrameSink};
use gr_controller_wire::STANDARD_GAMEPAD_DESCRIPTOR;
use gr_provider_linux_dummy_hcd::LinuxDummyHcdProvider;
use gr_provider_linux_uhid::LinuxUhidProvider;
use gr_provider_linux_uinput::LinuxUinputProvider;
use gr_realization_api::{
    NativeControllerRealization, NativeDeviceIdentity, NativeHidRealization, NativeProviderSession,
    ProviderError, ProviderFrame, ProviderOpenRequest, ProviderReverseEvent, RawReverseEvent,
    RealizationTarget,
};
pub use session::WorkerBridge;
pub(crate) use session::{ControllerSession, HidDriver, ProtocolSession, creation_identity};

pub(crate) const CONVENTIONAL_RUMBLE: [gr_controller_contract::OutputSurface; 1] =
    [gr_controller_contract::OutputSurface {
        name: "conventional-rumble",
        event_type: 21,
        event_code: 0x50,
    }];
pub(crate) const FEEDBACK_RESTRICTION: gr_controller_contract::TargetRestriction =
    gr_controller_contract::TargetRestriction {
        feature: "automatic force-feedback trigger",
        reason: "curated evdev policy accepts 64 replayable rumble effects but does not implement button-triggered playback",
    };

pub(crate) const USBIP_JOURNAL_RESTRICTION: gr_controller_contract::TargetRestriction =
    gr_controller_contract::TargetRestriction {
        feature: "host output journal",
        reason: "the USB/IP worker control protocol carries retained snapshots only, without ordered replay",
    };
pub(crate) const DUMMY_JOURNAL_RESTRICTION: gr_controller_contract::TargetRestriction =
    gr_controller_contract::TargetRestriction {
        feature: "host output journal",
        reason: "the legacy gadget path does not provide controller-owned reverse command acceptance",
    };

pub(crate) const EV_SYN: u16 = 0;
pub(crate) const EV_KEY: u16 = 1;
pub(crate) const EV_ABS: u16 = 3;
pub(crate) const EV_FF: u16 = 21;
pub(crate) const SYN_REPORT: u16 = 0;

#[cfg(feature = "test-support")]
pub(crate) fn injected<D: HidDriver>(
    driver: D,
    session: Box<dyn NativeProviderSession>,
) -> Result<ControllerSession<D>, ProviderError> {
    injected_native(driver, RealizationTarget::LINUX_UINPUT, session)
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn injected_native<D: HidDriver>(
    driver: D,
    target: RealizationTarget,
    session: Box<dyn NativeProviderSession>,
) -> Result<ControllerSession<D>, ProviderError> {
    let prepared = prepare_realization(&driver, target).map_err(|error| ProviderError::Open {
        reason: error.to_string(),
    })?;
    let journal = ControllerSession::<D>::native_journal(target)?;
    ControllerRuntime::new(
        driver,
        ProviderSessionSink {
            session,
            closed: false,
            close_error: None,
            fatal_write: false,
        },
        prepared,
    )
    .map_err(|error| ProviderError::Open {
        reason: error.to_string(),
    })
    .map(|runtime| ControllerSession::native(runtime, journal))
}

pub(crate) const fn face_index(button: FaceButton) -> usize {
    match button {
        FaceButton::South => 0,
        FaceButton::East => 1,
        FaceButton::West => 2,
        FaceButton::North => 3,
    }
}

pub(crate) const fn dpad_index(direction: DpadDirection) -> usize {
    match direction {
        DpadDirection::Up => 0,
        DpadDirection::Down => 1,
        DpadDirection::Left => 2,
        DpadDirection::Right => 3,
    }
}

// HID hats use clockwise directions from up; neutral and opposing pairs
// encode as 8. Validation of opposing directions remains a separate policy.
pub(crate) const fn hid_hat([up, down, left, right]: [bool; 4]) -> u8 {
    match (up, down, left, right) {
        (true, false, false, false) => 0,
        (true, false, false, true) => 1,
        (false, false, false, true) => 2,
        (false, true, false, true) => 3,
        (false, true, false, false) => 4,
        (false, true, true, false) => 5,
        (false, false, true, false) => 6,
        (true, false, true, false) => 7,
        _ => 8,
    }
}

// Shared Sony input fields. The family encoders retain their byte offsets,
// additional button bits, clocks, contact count/sequence and battery policy.
pub(crate) fn pack_face_hat(face: [bool; 4], dpad: [bool; 4]) -> u8 {
    hid_hat(dpad)
        | (u8::from(face[2]) << 4)
        | (u8::from(face[0]) << 5)
        | (u8::from(face[1]) << 6)
        | (u8::from(face[3]) << 7)
}

pub(crate) fn pack_buttons(buttons: &[bool], triggers: [bool; 2]) -> u8 {
    u8::from(buttons[0])
        | (u8::from(buttons[1]) << 1)
        | (u8::from(triggers[0]) << 2)
        | (u8::from(triggers[1]) << 3)
        | (u8::from(buttons[2]) << 4)
        | (u8::from(buttons[3]) << 5)
        | (u8::from(buttons[6]) << 6)
        | (u8::from(buttons[7]) << 7)
}

pub(crate) fn encode_motion(bytes: &mut [u8], gyroscope: [i16; 3], accelerometer: [i16; 3]) {
    // OpenPuck / hid-playstation: gyro wire order is X, Z, -Y. Wrapping
    // negation preserves the native signed extreme at the encoder boundary.
    for (offset, value) in [gyroscope[0], gyroscope[2], gyroscope[1].wrapping_neg()]
        .into_iter()
        .chain(accelerometer)
        .enumerate()
    {
        bytes[offset * 2..offset * 2 + 2].copy_from_slice(&value.to_le_bytes());
    }
}

pub(crate) fn pack_contact(bytes: &mut [u8], contact: Option<(u8, u16, u16)>) {
    match contact {
        Some((id, x, y)) => {
            let [x_lo, x_hi] = x.to_le_bytes();
            let [y_lo, y_hi] = y.to_le_bytes();
            bytes[0] = id & 0x7f;
            bytes[1] = x_lo;
            bytes[2] = (x_hi & 0x0f) | ((y_lo & 0x0f) << 4);
            bytes[3] = (y_hi << 4) | (y_lo >> 4);
        }
        None => bytes[0] = 0x80,
    }
}

pub(crate) fn validate_hat([up, down, left, right]: [bool; 4]) -> Result<(), ControlError> {
    if (up && down) || (left && right) {
        return Err(ControlError::UnsupportedControl {
            control: "opposing D-pad directions on a hat",
        });
    }
    Ok(())
}

pub(crate) fn validate_touch_ids(ids: impl IntoIterator<Item = u8>) -> Result<(), ControlError> {
    for id in ids {
        if id > 127 {
            return Err(ControlError::ValueOutOfRange {
                control: "touch contact ID",
                value: u32::from(id),
                maximum: 127,
            });
        }
    }
    Ok(())
}

pub(crate) fn require_input_target(
    selected_target: RealizationTarget,
    available_in: gr_realization_api::RealizationTargetSet,
) -> Result<(), ControlError> {
    if available_in.contains(selected_target) {
        Ok(())
    } else {
        Err(ControlError::UnavailableInRealization {
            selected_target,
            available_in,
        })
    }
}

pub(crate) struct ProviderSessionSink {
    session: Box<dyn NativeProviderSession>,
    closed: bool,
    close_error: Option<String>,
    fatal_write: bool,
}

impl FrameSink for ProviderSessionSink {
    type Frame = ProviderFrame;

    fn send(&mut self, frame: ProviderFrame) -> Result<(), CommitError> {
        let result = self.session.send(frame);
        self.fatal_write = result
            .as_ref()
            .is_err_and(|error| !matches!(error, ProviderError::WouldBlock));
        result.map_err(|error| CommitError::Backend {
            reason: error.to_string(),
        })
    }
}

impl ProviderSessionSink {
    pub(crate) fn drain(
        &mut self,
        callback: &mut dyn FnMut(RawReverseEvent),
    ) -> Result<(), ProviderError> {
        struct Delivery<'a>(&'a mut dyn FnMut(RawReverseEvent));
        impl gr_realization_api::ProviderReverseEventSink for Delivery<'_> {
            fn push(&mut self, event: ProviderReverseEvent) {
                self.0(event.event);
            }
        }
        if self.closed {
            return Err(ProviderError::Closed);
        }
        match self.session.drain_reverse_events(&mut Delivery(callback)) {
            Err(ProviderError::WouldBlock) => Ok(()),
            result => result,
        }
    }

    pub(crate) fn reply(&mut self, frame: ProviderFrame) -> Result<(), ProviderError> {
        self.session.send(frame)
    }

    pub(crate) fn diagnostics(&self) -> gr_realization_api::ProviderDiagnostics {
        let mut diagnostics = self.session.diagnostics();
        if self.closed {
            diagnostics.state = gr_realization_api::ProviderState::Closed;
        }
        if let Some(error) = &self.close_error {
            diagnostics.last_error = Some(format!("cleanup failed: {error}"));
        }
        diagnostics
    }

    pub(crate) fn close(&mut self) {
        if !self.closed {
            self.closed = true;
            self.close_error = self.session.close().err().map(|error| error.to_string());
        }
    }
}

impl Drop for ProviderSessionSink {
    fn drop(&mut self) {
        self.close();
    }
}

fn instance_suffix(process: u32, instance: u64) -> String {
    // UHID phys/uniq fields are 64 bytes including the terminating NUL.
    format!("p{process:x}-i{instance:x}")
}

fn next_instance_suffix() -> Result<String, ProviderError> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let instance = NEXT
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
            value.checked_add(1)
        })
        .map_err(|_| ProviderError::Open {
            reason: "UHID instance identity space exhausted".into(),
        })?;
    Ok(instance_suffix(std::process::id(), instance))
}

pub(crate) fn create<D>(
    driver: D,
    realization: NativeControllerRealization,
    options: CreationOptions,
) -> Result<ControllerSession<D>, ProviderError>
where
    D: HidDriver,
{
    create_restored(driver, realization, options, None)
}

pub(crate) fn require_linux_platform(target: RealizationTarget) -> Result<(), ProviderError> {
    if cfg!(target_os = "linux") {
        Ok(())
    } else {
        Err(ProviderError::Preflight(
            gr_realization_api::ProviderPreflightError::UnsupportedPlatform { target },
        ))
    }
}

pub(crate) const fn is_local_unicast(address: [u8; 6]) -> bool {
    address[0] & 3 == 2
}

pub(crate) fn validate_address(address: [u8; 6], family: &str) -> Result<[u8; 6], ProviderError> {
    if is_local_unicast(address) {
        Ok(address)
    } else {
        Err(ProviderError::Open {
            reason: format!("{family} identity must be a locally administered unicast address"),
        })
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn test_address(tag: u32) -> [u8; 6] {
    let [first, second, third, fourth] = tag.to_be_bytes();
    [2, first, second, third, fourth, 0]
}

pub(crate) fn address_label([first, second, third, fourth, fifth, sixth]: [u8; 6]) -> String {
    format!("{first:02x}:{second:02x}:{third:02x}:{fourth:02x}:{fifth:02x}:{sixth:02x}")
}

fn creation_labels(
    physical_path: &str,
    unique_id: &str,
    restored: bool,
) -> Result<(String, String), ProviderError> {
    let suffix = next_instance_suffix()?;
    let input_lab_path = input_lab_physical_path(physical_path, input_lab_enabled());
    let physical_path = input_lab_path.as_deref().unwrap_or(physical_path);
    let unique_id = if restored {
        unique_id.to_owned()
    } else {
        format!("{unique_id}-{suffix}")
    };
    Ok((physical_label(physical_path, &suffix)?, unique_id))
}

pub(crate) fn input_lab_enabled() -> bool {
    std::env::var_os("VIRTUALGAMEPAD_INPUT_LAB").as_deref() == Some(std::ffi::OsStr::new("1"))
}

fn physical_label(base: &str, suffix: &str) -> Result<String, ProviderError> {
    let label = format!("{base}/{suffix}");
    if base.starts_with("virtualgamepad/input-lab/") && label.len() > 63 {
        return Err(ProviderError::Open {
            reason: "input-lab physical label exceeds 63 bytes".into(),
        });
    }
    Ok(label)
}

fn input_lab_uinput_root(controller: &str, enabled: bool) -> Option<&'static str> {
    if !enabled {
        return None;
    }
    match controller {
        "virtualgamepad.dualsense" => Some("virtualgamepad/input-lab/uinput/dualsense"),
        "virtualgamepad.dualshock4" => Some("virtualgamepad/input-lab/uinput/dualshock4"),
        _ => None,
    }
}

pub(crate) fn input_lab_uinput_labels(
    controller: &str,
    enabled: bool,
) -> Result<Option<[String; 2]>, ProviderError> {
    let Some(base) = input_lab_uinput_root(controller, enabled) else {
        return Ok(None);
    };
    Ok(Some([
        physical_label(base, &next_instance_suffix()?)?,
        physical_label(base, &next_instance_suffix()?)?,
    ]))
}

fn input_lab_physical_path(physical_path: &str, enabled: bool) -> Option<String> {
    if !enabled {
        return None;
    }
    match physical_path {
        "virtualgamepad/uhid/dualsense" => Some("virtualgamepad/input-lab/uhid/dualsense".into()),
        "virtualgamepad/uhid/dualshock4" => Some("virtualgamepad/input-lab/uhid/dualshock4".into()),
        "virtualgamepad/uhid/xbox-series" => {
            Some("virtualgamepad/input-lab/uhid/xbox-series".into())
        }
        _ => None,
    }
}

fn steam_lab_root(
    controller: &str,
    target: RealizationTarget,
    enabled: bool,
) -> Option<&'static str> {
    if !enabled || controller != "virtualgamepad.steam-controller-2026" {
        return None;
    }
    match target {
        RealizationTarget::LINUX_UHID_USB => {
            Some("virtualgamepad/input-lab/uhid/steam-controller-2026")
        }
        RealizationTarget::LINUX_UINPUT => {
            Some("virtualgamepad/input-lab/uinput/steam-controller-2026")
        }
        _ => None,
    }
}

pub(crate) fn create_restored<D: HidDriver>(
    driver: D,
    realization: NativeControllerRealization,
    options: CreationOptions,
    restored: Option<[u8; 6]>,
) -> Result<ControllerSession<D>, ProviderError> {
    if restored.is_some()
        && !matches!(
            options.target,
            RealizationTarget::LINUX_UHID_USB | RealizationTarget::LINUX_UHID_BLUETOOTH
        )
    {
        return Err(ProviderError::Unsupported {
            reason: "identity restoration requires an explicitly selected UHID realization".into(),
        });
    }
    create_labeled(driver, realization, options, restored, restored.is_some())
}

/// Create using the prepared family uniq verbatim while allocating a fresh physical path.
pub(crate) fn create_with_hid_uniq<D: HidDriver>(
    driver: D,
    realization: NativeControllerRealization,
    options: CreationOptions,
) -> Result<ControllerSession<D>, ProviderError> {
    create_labeled(driver, realization, options, None, true)
}

fn create_labeled<D: HidDriver>(
    driver: D,
    mut realization: NativeControllerRealization,
    options: CreationOptions,
    restored: Option<[u8; 6]>,
    preserve_uniq: bool,
) -> Result<ControllerSession<D>, ProviderError> {
    let prepared: PreparedRealization =
        prepare_realization(&driver, options.target).map_err(|error| {
            ProviderError::Unsupported {
                reason: error.to_string(),
            }
        })?;
    if let NativeControllerRealization::Uhid(specification) = &mut realization {
        // The selected, declared realization owns the bus. Family builders may
        // share descriptor/identity defaults; callers must not patch bus bytes.
        specification.bus_type = match options.target {
            RealizationTarget::LINUX_UHID_USB => 0x03,
            RealizationTarget::LINUX_UHID_BLUETOOTH => 0x05,
            _ => {
                return Err(ProviderError::Unsupported {
                    reason: "HID specification requires a UHID realization".into(),
                });
            }
        };
        specification.target = options.target;
        if let Some(base) = steam_lab_root(
            driver.controller_id().as_str(),
            options.target,
            input_lab_enabled(),
        ) {
            specification.physical_path = base.into();
        }

        (specification.physical_path, specification.unique_id) = creation_labels(
            &specification.physical_path,
            &specification.unique_id,
            preserve_uniq,
        )?;
    }
    if let NativeControllerRealization::Evdev(specification) = &mut realization {
        let base = steam_lab_root(
            driver.controller_id().as_str(),
            options.target,
            input_lab_enabled(),
        )
        .unwrap_or("virtualgamepad/uinput");
        specification.physical_path = Some(creation_labels(base, "", false)?.0);
    }
    let request = ProviderOpenRequest {
        session: options.session,
        selection: prepared.selection(),
        requirements: prepared.entry().provider_requirements,
        realization,
    };
    if matches!(&request.realization, NativeControllerRealization::Uhid(_)) {
        return ControllerSession::hid(driver, request, restored);
    }
    let journal = ControllerSession::<D>::native_journal(options.target)?;
    let mut association = crate::ControllerAssociation::requested(&request.realization);
    let session = driver.open_native(request, &mut association)?;
    association.observed_host_path = session.host_path();
    ControllerRuntime::new(
        driver,
        ProviderSessionSink {
            session,
            closed: false,
            close_error: None,
            fatal_write: false,
        },
        prepared,
    )
    .map_err(|error| ProviderError::Open {
        reason: error.to_string(),
    })
    .map(|runtime| ControllerSession::native(runtime, journal).with_association(association))
}

pub(crate) fn hid_realization(
    name: &str,
    vendor_id: u16,
    product_id: u16,
) -> NativeControllerRealization {
    NativeControllerRealization::Uhid(NativeHidRealization {
        target: RealizationTarget::LINUX_UHID_USB,
        bus_type: 0x03,
        device_name: name.into(),
        physical_path: "virtualgamepad/uhid".into(),
        unique_id: format!("virtualgamepad-{vendor_id:04x}-{product_id:04x}"),
        identity: NativeDeviceIdentity {
            vendor_id,
            product_id,
            version: 1,
        },
        descriptor: STANDARD_GAMEPAD_DESCRIPTOR.to_vec(),
        numbered_input_reports: false,
        numbered_output_reports: false,
        numbered_feature_reports: false,
    })
}

pub(crate) fn hid_gamepad_frame(
    face: [bool; 4],
    dpad: [bool; 4],
    buttons: &[bool],
    axes: [u8; 6],
) -> ProviderFrame {
    let mut bits = 0_u16;
    for (index, pressed) in face.into_iter().chain(buttons.iter().copied()).enumerate() {
        if pressed && index < 16 {
            bits |= 1 << index;
        }
    }
    let hat = hid_hat(dpad);
    let mut bytes = Vec::with_capacity(9);
    bytes.extend_from_slice(&bits.to_le_bytes());
    bytes.push(hat);
    bytes.extend_from_slice(&axes);
    ProviderFrame::HidInput {
        report_id: None,
        bytes,
    }
}

pub(crate) fn unavailable(target: gr_realization_api::RealizationTarget) -> ControlError {
    ControlError::UnavailableInRealization {
        selected_target: target,
        available_in: gr_realization_api::RealizationTargetSet::EMPTY,
    }
}

#[cfg(test)]
pub(crate) fn fixture_bytes(text: &str) -> Vec<u8> {
    let hex = text.trim();
    assert_eq!(hex.len() % 2, 0);
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_realization_api::{EventReadiness, ProviderDiagnostics, ProviderState};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn all_dpad_patterns_preserve_hid_hat_codes() {
        // Pre-extraction HID hat mapping, mask order: up/down/left/right.
        let expected = [8, 0, 4, 8, 6, 7, 5, 8, 2, 1, 3, 8, 8, 8, 8, 8];
        for (mask, hat) in expected.into_iter().enumerate() {
            let dpad = std::array::from_fn(|bit| mask & (1 << bit) != 0);
            let ProviderFrame::HidInput { bytes, .. } =
                hid_gamepad_frame([false; 4], dpad, &[], [0; 6])
            else {
                unreachable!()
            };
            assert_eq!(bytes[2], hat);
        }
    }

    #[test]
    fn association_transports_requested_labels_without_inventing_host_observation() {
        let mut realization = hid_realization("synthetic", 1, 2);
        let NativeControllerRealization::Uhid(spec) = &mut realization else {
            unreachable!()
        };
        let (physical, unique) = creation_labels("virtual/synthetic", "restored", true).unwrap();
        spec.physical_path = physical.clone();
        spec.unique_id = unique.clone();
        let association = crate::ControllerAssociation::requested(&realization);
        assert_eq!(
            association.requested_physical_path.as_deref(),
            Some(physical.as_str())
        );
        assert_eq!(
            association.requested_unique_id.as_deref(),
            Some(unique.as_str())
        );
        assert_eq!(association.observed_host_path, None);
    }

    #[test]
    fn uinput_lab_labels_are_opt_in_sony_only_distinct_and_bounded() {
        for family in ["dualsense", "dualshock4"] {
            let id = format!("virtualgamepad.{family}");
            assert_eq!(input_lab_uinput_labels(&id, false).unwrap(), None);
            let labels = input_lab_uinput_labels(&id, true).unwrap().unwrap();
            assert_ne!(labels[0], labels[1]);
            for label in labels {
                assert!(label.starts_with(&format!(
                    "virtualgamepad/input-lab/uinput/{family}/p{:x}-i",
                    std::process::id()
                )));
                assert!(label.len() <= 63);
            }
        }
        for id in [
            "virtualgamepad.switch-pro",
            "virtualgamepad.xbox360",
            "virtualgamepad.wii-remote",
            "virtualgamepad.dualsense-edge",
        ] {
            assert_eq!(input_lab_uinput_labels(id, true).unwrap(), None);
        }
        let base = "virtualgamepad/input-lab/uinput/dualshock4";
        let suffix = "p7fffffff-iffffffffffffffff";
        assert!(physical_label(base, suffix).is_err());
        let exact = "x".repeat(63 - base.len() - 1);
        assert_eq!(physical_label(base, &exact).unwrap().len(), 63);
        assert!(physical_label(base, &(exact + "x")).is_err());
    }

    #[test]
    fn input_lab_identity_is_explicit_and_limited_to_sony_uhid_families() {
        assert_eq!(
            input_lab_physical_path("virtualgamepad/uhid/xbox-series", true).as_deref(),
            Some("virtualgamepad/input-lab/uhid/xbox-series")
        );
        assert_eq!(
            input_lab_physical_path("virtualgamepad/uhid/dualsense", true).as_deref(),
            Some("virtualgamepad/input-lab/uhid/dualsense")
        );
        assert_eq!(
            input_lab_physical_path("virtualgamepad/uhid/dualshock4", true).as_deref(),
            Some("virtualgamepad/input-lab/uhid/dualshock4")
        );
        for path in [
            "virtualgamepad/uhid/dualsense",
            "virtualgamepad/uhid/dualshock4",
            "virtualgamepad/uhid/switch-pro",
            "virtualgamepad/uinput",
        ] {
            assert_eq!(input_lab_physical_path(path, false), None);
        }
        assert_eq!(
            input_lab_physical_path("virtualgamepad/uhid/switch-pro", true),
            None
        );
    }

    #[test]
    fn mixed_uhid_buses_keep_independent_transport_labels() {
        let mut labels = Vec::new();
        for target in [
            RealizationTarget::LINUX_UHID_USB,
            RealizationTarget::LINUX_UHID_BLUETOOTH,
        ] {
            let mut realization = hid_realization("synthetic", 1, 2);
            let NativeControllerRealization::Uhid(spec) = &mut realization else {
                unreachable!()
            };
            spec.target = target;
            spec.bus_type = if target == RealizationTarget::LINUX_UHID_USB {
                3
            } else {
                5
            };
            (spec.physical_path, spec.unique_id) =
                creation_labels(&spec.physical_path, &spec.unique_id, false).unwrap();
            labels.push((spec.physical_path.clone(), spec.unique_id.clone()));
            assert_eq!(realization.target(), target);
        }
        assert_ne!(labels[0].0, labels[1].0);
        assert_ne!(labels[0].1, labels[1].1);
    }

    #[test]
    fn restored_identity_keeps_uniq_but_recreates_transport_labels() {
        let (first_path, first_uniq) =
            creation_labels("virtual/controller", "stable-identity", true).unwrap();
        let (second_path, second_uniq) =
            creation_labels("virtual/controller", "stable-identity", true).unwrap();
        assert_ne!(first_path, second_path);
        assert_eq!(first_uniq, "stable-identity");
        assert_eq!(second_uniq, first_uniq);
        let (_, ephemeral_one) = creation_labels("virtual/controller", "fresh", false).unwrap();
        let (_, ephemeral_two) = creation_labels("virtual/controller", "fresh", false).unwrap();
        assert_ne!(ephemeral_one, ephemeral_two);
    }

    #[test]
    fn transport_identity_distinguishes_reused_sessions_and_processes() {
        let longest = instance_suffix(u32::MAX, u64::MAX);
        for prefix in [
            "virtualgamepad/uhid/dualsense/",
            "virtualgamepad-dualsense-",
            "virtualgamepad/uhid/dualshock4/",
            "virtualgamepad/uhid/switch-pro/",
        ] {
            assert!(prefix.len() + longest.len() < 64);
        }
        let first = instance_suffix(10, 0);
        assert_ne!(first, instance_suffix(11, 0));
        assert_ne!(first, instance_suffix(10, 1));
        assert_ne!(
            next_instance_suffix().unwrap(),
            next_instance_suffix().unwrap()
        );
    }

    struct ClosingSession(Arc<AtomicUsize>, bool);

    impl NativeProviderSession for ClosingSession {
        fn send(&mut self, _: ProviderFrame) -> Result<(), ProviderError> {
            Ok(())
        }

        fn drain_reverse_events(
            &mut self,
            _: &mut dyn gr_realization_api::ProviderReverseEventSink,
        ) -> Result<(), ProviderError> {
            Err(ProviderError::WouldBlock)
        }

        fn readiness(&self) -> EventReadiness {
            EventReadiness::NoReverseEvents
        }

        fn diagnostics(&self) -> ProviderDiagnostics {
            ProviderDiagnostics {
                state: ProviderState::Open,
                frames_sent: 0,
                reverse_events_drained: 0,
                write_failures: 0,
                lifecycle_events: 0,
                dropped_writes: 0,
                last_dropped_write: None,
                last_error: None,
            }
        }

        fn close(&mut self) -> Result<(), ProviderError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            if self.1 {
                Err(ProviderError::Closed)
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn provider_session_is_destroyed_once_on_explicit_close_or_drop() {
        let closes = Arc::new(AtomicUsize::new(0));
        let mut sink = ProviderSessionSink {
            session: Box::new(ClosingSession(Arc::clone(&closes), false)),
            closed: false,
            close_error: None,
            fatal_write: false,
        };
        sink.close();
        drop(sink);
        assert_eq!(closes.load(Ordering::SeqCst), 1);

        let dropped = ProviderSessionSink {
            session: Box::new(ClosingSession(Arc::clone(&closes), false)),
            closed: false,
            close_error: None,
            fatal_write: false,
        };
        drop(dropped);
        assert_eq!(closes.load(Ordering::SeqCst), 2);
    }
    #[test]
    fn failed_cleanup_is_terminal_and_not_retried_on_drop() {
        let closes = Arc::new(AtomicUsize::new(0));
        let mut sink = ProviderSessionSink {
            session: Box::new(ClosingSession(closes.clone(), true)),
            closed: false,
            close_error: None,
            fatal_write: false,
        };
        sink.close();
        sink.close();
        assert_eq!(
            sink.diagnostics().state,
            gr_realization_api::ProviderState::Closed
        );
        assert!(
            sink.diagnostics()
                .last_error
                .unwrap()
                .contains("cleanup failed")
        );
        drop(sink);
        assert_eq!(closes.load(Ordering::SeqCst), 1);
    }
}

#[cfg(test)]
mod steam_lab_tests {
    use super::*;
    #[test]
    fn steam_lab_labels_require_opt_in_and_keep_the_length_bound() {
        for target in [
            RealizationTarget::LINUX_UHID_USB,
            RealizationTarget::LINUX_UINPUT,
        ] {
            assert!(
                steam_lab_root("virtualgamepad.steam-controller-2026", target, false).is_none()
            );
            let root =
                steam_lab_root("virtualgamepad.steam-controller-2026", target, true).unwrap();
            assert!(physical_label(root, "p2a-i0").is_ok());
            assert!(physical_label(root, "p7fffffff-iffffffffffffffff").is_err());
        }
        assert!(
            steam_lab_root(
                "virtualgamepad.dualsense",
                RealizationTarget::LINUX_UHID_USB,
                true
            )
            .is_none()
        );
        assert!(
            steam_lab_root(
                "virtualgamepad.steam-controller-2026",
                RealizationTarget::LINUX_UHID_BLUETOOTH,
                true
            )
            .is_none()
        );
    }
}
