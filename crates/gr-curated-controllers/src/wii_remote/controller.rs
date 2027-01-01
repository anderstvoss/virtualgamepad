use super::{
    BLUETOOTH, RuntimeState, UINPUT, WiiRemoteButton, WiiRemoteIdentity, WiiRemoteOptions,
};
use crate::{
    CreationOptions,
    common::{self, uhid_drain},
};
use gr_controller_contract::{CommitError, ControlError, ControllerSurface, DigitalControlUpdate};
use gr_realization_api::{
    NativeControllerRealization, ProviderError, RawReverseEvent, RealizationTarget,
};

// Serviced init and hotplug commands arrive in bursts. Leave room for
// scheduling gaps within a burst, without waiting for periodic MotionPlus polling.
const COMMAND_QUIET: std::time::Duration = std::time::Duration::from_millis(100);

pub struct WiiRemoteController {
    identity: WiiRemoteIdentity,
    pub(super) live: common::topology::LiveTopology<super::codec::WiiProtocol>,
    pub(super) session: Box<Storage>,
    pub(super) native: Option<super::native::Nodes>,
    drain_uhid_on_close: bool,
    close_drain: Option<uhid_drain::Outcome>,
}
/// Create a Remote with optional caller-owned EEPROM and compatibility settings.
///
/// # Errors
///
/// Returns [`ProviderError::Unsupported`] when the revision lacks identity
/// evidence, the target is not uinput or Bluetooth UHID, or uinput is asked to
/// carry EEPROM or extension calibration; [`ProviderError::Preflight`] with
/// `UnsupportedPlatform` off Linux; and [`ProviderError::Open`] from identity
/// generation, session creation, protocol preparation or companion node setup.
pub fn create_wii_remote(
    options: CreationOptions,
    family: WiiRemoteOptions,
) -> Result<WiiRemoteController, ProviderError> {
    create(options, family, None, WiiRemoteIdentity::generate)
}

pub(super) fn create(
    options: CreationOptions,
    family: WiiRemoteOptions,
    provider: Option<std::sync::Arc<dyn gr_realization_api::NativeProviderFactory>>,
    generate_identity: impl FnOnce() -> Result<WiiRemoteIdentity, ProviderError>,
) -> Result<WiiRemoteController, ProviderError> {
    use super::{
        definition::Configured,
        realizations::{self, Role},
    };
    let target = options.target;
    let drain_uhid_on_close =
        provider.is_none() && target == RealizationTarget::LINUX_UHID_BLUETOOTH;
    let WiiRemoteOptions {
        revision,
        eeprom_image: image,
        identity,
        compat,
    } = family;
    if !revision.has_identity_evidence()
        || !matches!(
            target,
            RealizationTarget::LINUX_UINPUT | RealizationTarget::LINUX_UHID_BLUETOOTH
        )
    {
        return Err(ProviderError::Unsupported {
            reason: "Wii revision/target lacks source-backed identity".into(),
        });
    }
    if target == RealizationTarget::LINUX_UINPUT
        && (!image.bytes().is_empty() || image.has_extension_calibration())
    {
        return Err(ProviderError::Unsupported {
            reason: "uinput has no EEPROM or extension calibration address channel".into(),
        });
    }
    if provider.is_none() {
        common::require_linux_platform(target)?;
    }
    let identity = identity.map_or_else(generate_identity, Ok)?;
    let state = RuntimeState::new(revision);
    let driver = Configured {
        image,
        options: compat,
        revision,
        role: Role::Core,
        provider: provider.clone(),
    };
    let session = if target == RealizationTarget::LINUX_UINPUT {
        common::create(
            driver,
            realizations::specification(Role::Core, revision),
            options,
        )
    } else {
        let mut realization = realizations::hid(revision);
        let NativeControllerRealization::Uhid(spec) = &mut realization else {
            unreachable!("Wii Bluetooth realization must use UHID");
        };
        spec.unique_id = common::address_label(identity.bytes());
        common::create_with_hid_uniq(driver, realization, options)
    }?;
    let session = session.require_protocol(|| {
        let mut protocol = super::codec::WiiProtocol::default();
        protocol.state = state.clone();
        protocol
    })?;
    let native = if target == RealizationTarget::LINUX_UINPUT {
        Some(super::native::Nodes::new(
            provider,
            revision,
            session.selection(),
            session.association().clone(),
            &state,
        )?)
    } else {
        None
    };
    let live = common::topology::LiveTopology::new(
        &super::topology::MAXIMUM,
        super::topology::current(state.extension(), state.motion_plus_attached()),
        None,
    )
    .map_err(|e| ProviderError::Open {
        reason: e.to_string(),
    })?;
    let storage = if native.is_some() {
        Storage::Native(session)
    } else {
        Storage::Hid(
            common::resources::ResourceSession::new(session).map_err(|e| ProviderError::Open {
                reason: e.to_string(),
            })?,
        )
    };
    Ok(WiiRemoteController {
        identity,
        session: Box::new(storage),
        live,
        native,
        drain_uhid_on_close,
        close_drain: None,
    })
}
impl WiiRemoteController {
    /// Resolved identity for caller-owned restoration, including on uinput.
    #[must_use]
    pub const fn identity(&self) -> WiiRemoteIdentity {
        self.identity
    }

    #[must_use]
    pub fn current_topology(&self) -> &'static gr_controller_contract::InputTopology {
        self.live.current_topology()
    }
    #[must_use]
    pub fn topology_generation(&self) -> u64 {
        self.live.topology_generation()
    }
    /// Attachment edits are transactional; an accepted status edge retains its bytes.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError::UnsupportedControl`] for invalid extension values or a
    /// failed companion preparation,
    /// [`ControlError::UnavailableInRealization`] or
    /// [`ControlError::UnsupportedControl`] from a rejected topology transition, and
    /// [`ControlError::Closed`] after close. The previous topology is retained on
    /// failure.
    pub fn attach(
        &mut self,
        extension: super::WiiExtension,
        motion_plus: bool,
    ) -> Result<(), ControlError> {
        super::extensions::validate(&extension)?;
        if self.session.is_closed() {
            return Err(ControlError::Closed);
        }
        if std::mem::discriminant(&extension)
            == std::mem::discriminant(self.runtime_state().extension())
            && motion_plus == self.runtime_state().motion_plus_attached()
        {
            return self.session.update_state(|state| {
                state.inputs.extension = extension;
                Ok(())
            });
        }
        let mut candidate = self.runtime_state().clone();
        candidate.project_attachment(extension.clone(), motion_plus)?;
        let prepared = if let Some(nodes) = &self.native {
            nodes
                .prepare(&candidate)
                .map_err(|_| ControlError::UnsupportedControl {
                    control: "failed to prepare Wii companion; old topology retained",
                })?
        } else {
            Vec::new()
        };
        let shape = super::topology::current(&extension, motion_plus);
        let next = extension.clone();
        let native = self.native.is_some();
        let now = self.session.now();
        self.live.change_owned(
            &mut self.session,
            shape,
            |state| {
                state.inputs.extension = extension;
                state.motion_plus_attached = motion_plus;
                state.inputs.motion_plus = super::WiiMotionPlusInputs::default();
                Ok(())
            },
            |protocol| {
                if native {
                    protocol.install_attachment(next, motion_plus)
                } else {
                    protocol.change_attachment(next, motion_plus, now)
                }
            },
        )?;
        if let Some(nodes) = &mut self.native {
            nodes.install(prepared, &candidate);
        }
        Ok(())
    }
    #[must_use]
    pub fn resource_dirty(&self) -> bool {
        match self.session.as_ref() {
            Storage::Hid(resource) => resource.resource_dirty(),
            Storage::Native(_) => false,
        }
    }
    /// # Errors
    ///
    /// Returns [`ControlError::UnsupportedControl`] when the session has no HID memory
    /// channel (uinput) or when the session is not closed yet; keep the snapshot only
    /// after terminal close.
    pub fn resolve_resource(
        &mut self,
        choice: super::WiiResourceDisposition,
    ) -> Result<Option<&super::WiiEepromImage>, ControlError> {
        let Storage::Hid(resource) = self.session.as_mut() else {
            return Err(ControlError::UnsupportedControl {
                control: "EEPROM unavailable in uinput: no addressed memory channel",
            });
        };
        resource.resolve(match choice {
            super::WiiResourceDisposition::KeepSnapshot => {
                common::resources::Disposition::KeepSnapshot
            }
            super::WiiResourceDisposition::Discard => common::resources::Disposition::Discard,
        })
    }
    #[must_use]
    pub(super) fn runtime_state(&self) -> &RuntimeState {
        self.session.state()
    }
    #[must_use]
    pub fn inputs(&self) -> &super::WiiRemoteInputs {
        &self.session.state().inputs
    }
    #[must_use]
    pub fn status(&self) -> super::WiiRemoteStatus {
        super::WiiRemoteStatus {
            revision: self.runtime_state().revision,
            motion_plus_attached: self.runtime_state().motion_plus_attached,
            battery: self.battery(),
            topology_generation: self.topology_generation(),
        }
    }
    #[must_use]
    pub fn surface(&self) -> &'static ControllerSurface {
        if self.session.selection().target == RealizationTarget::LINUX_UINPUT {
            &UINPUT
        } else {
            &BLUETOOTH
        }
    }
    #[must_use]
    pub fn association(&self) -> &crate::ControllerAssociation {
        self.native
            .as_ref()
            .map_or_else(|| self.session.association(), |nodes| &nodes.association)
    }
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.session.is_closed()
    }
    /// Edit an isolated native input candidate as one transaction.
    /// Only the final candidate is validated. Rejection preserves accepted input,
    /// clocks, dirty work and queued reports. An unchanged edit adds no dirty work.
    /// Keep external side effects outside the closure. Call `commit()` to deliver.
    ///
    /// # Errors
    /// Returns the closure's error, a validation error, or `ControlError::Closed`.
    pub fn edit_inputs(
        &mut self,
        edit: impl FnOnce(&mut super::WiiRemoteInputs) -> Result<(), ControlError>,
    ) -> Result<(), ControlError> {
        self.session.edit_inputs(|state| edit(&mut state.inputs))
    }
    /// Apply this family's native input snapshot without changing attachment or identity.
    /// To clear attached inputs, call `neutralize()` or clone `inputs()` and
    /// neutralize the clone. Default inputs have no extension and are rejected
    /// when an extension is attached.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError::Closed`] after close, or a validation error such as
    /// [`ControlError::UnsupportedControl`] when the snapshot does not match the
    /// attached extension.
    pub fn set_inputs(&mut self, state: super::WiiRemoteInputs) -> Result<(), ControlError> {
        self.edit_inputs(|current| {
            *current = state;
            Ok(())
        })
    }
    /// # Errors
    ///
    /// Returns [`ControlError::Closed`] after close, or a validation error such as
    /// [`ControlError::UnsupportedControl`].
    pub fn set_button(
        &mut self,
        button: WiiRemoteButton,
        pressed: bool,
    ) -> Result<(), ControlError> {
        self.edit_inputs(|state| {
            state.set_button(button, pressed);
            Ok(())
        })
    }
    /// # Errors
    ///
    /// Returns [`ControlError::UnsupportedControl`] when a value exceeds 1023, or
    /// [`ControlError::Closed`] after close.
    pub fn set_accelerometer(&mut self, values: [u16; 3]) -> Result<(), ControlError> {
        self.edit_inputs(|s| s.set_accelerometer(values))
    }
    /// # Errors
    ///
    /// Returns [`ControlError::Closed`] after close. Point coordinates are validated
    /// when each [`WiiIrPoint`](super::WiiIrPoint) is constructed.
    pub fn set_ir(&mut self, points: [Option<super::WiiIrPoint>; 4]) -> Result<(), ControlError> {
        self.edit_inputs(|s| {
            s.set_ir(points);
            Ok(())
        })
    }
    /// Current raw battery metadata, retained after close.
    #[must_use]
    pub fn battery(&self) -> super::WiiRemoteBattery {
        self.session.protocol().battery
    }
    /// Update native battery metadata. Call `commit()` to service pending work.
    /// Future status reports carry this value; accepted queued reports retain
    /// their original bytes.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError::Closed`] after close; a rejected protocol update
    /// surfaces as [`ControlError::UnsupportedControl`].
    pub fn set_battery(&mut self, battery: super::WiiRemoteBattery) -> Result<(), ControlError> {
        if self.session.is_closed() {
            return Err(ControlError::Closed);
        }
        if battery == self.battery() {
            return Ok(());
        }
        self.live.change_owned(
            &mut self.session,
            self.live.current_topology(),
            |_| Ok(()),
            |protocol| {
                protocol.battery = battery;
                Ok(())
            },
        )?;
        Ok(())
    }
    /// # Errors
    ///
    /// Returns [`ControlError::UnsupportedControl`] when the extension kind differs
    /// from the attached kind (use [`attach`](Self::attach)) or its values fail
    /// validation, and [`ControlError::Closed`] after close.
    pub fn set_extension(&mut self, value: super::WiiExtension) -> Result<(), ControlError> {
        self.edit_inputs(|state| {
            if std::mem::discriminant(&value) != std::mem::discriminant(state.extension()) {
                return Err(ControlError::UnsupportedControl {
                    control: "use attach to change extension kind",
                });
            }
            super::extensions::validate(&value)?;
            state.extension = value;
            Ok(())
        })
    }
    /// # Errors
    ///
    /// Returns [`ControlError::UnsupportedControl`] when `MotionPlus` is absent or a
    /// gyroscope value exceeds 16383, and [`ControlError::Closed`] after close.
    pub fn set_motion_plus(
        &mut self,
        gyroscope: [u16; 3],
        slow: [bool; 3],
    ) -> Result<(), ControlError> {
        let attached = self.runtime_state().motion_plus_attached;
        self.edit_inputs(|state| {
            if !attached || gyroscope.iter().any(|v| *v > 16383) {
                return Err(ControlError::UnsupportedControl {
                    control: "MotionPlus absent or raw value outside fourteen bits",
                });
            }
            state.motion_plus.gyroscope = gyroscope;
            state.motion_plus.slow = slow;
            Ok(())
        })
    }
    /// # Errors
    ///
    /// Returns [`ControlError::UnavailableInRealization`] when the selected backend
    /// retains no output state for this target.
    pub fn host_outputs(&self) -> Result<super::WiiRemoteOutputs, ControlError> {
        self.session.retained_outputs()
    }

    crate::host_output::journal_reads!(session, super::WiiRemoteHostCommand);
    /// # Errors
    ///
    /// Returns [`ControlError::UnsupportedControl`] because this family uses native
    /// Wii Remote buttons rather than digital updates, or [`ControlError::Closed`]
    /// after close.
    pub fn set_digital(&mut self, update: DigitalControlUpdate) -> Result<(), ControlError> {
        self.session.apply_digital(update)
    }
    /// # Errors
    ///
    /// Returns [`ControlError::Closed`] after close.
    pub fn neutralize(&mut self) -> Result<(), ControlError> {
        self.session.neutralize()
    }
    /// # Errors
    ///
    /// Returns [`CommitError::Closed`] after close, [`CommitError::Backend`] when the
    /// driver cannot encode the state or the target rejects the frame, and any
    /// [`CommitError`] from companion node commits.
    pub fn commit(&mut self) -> Result<(), CommitError> {
        if let Err(error) = self.session.commit() {
            if self.session.is_closed() || self.session.fatal_native_write() {
                self.session.fail_output_journal();
                self.close();
            }
            return Err(error);
        }
        if let Some(nodes) = &mut self.native {
            nodes.commit(self.session.state())?;
        }
        Ok(())
    }
    /// # Errors
    ///
    /// Returns any [`ProviderError`] from the session or companion drain, and closes
    /// the session when the drain fails.
    pub fn service(
        &mut self,
        callback: &mut dyn FnMut(RawReverseEvent),
    ) -> Result<(), ProviderError> {
        let result = self
            .session
            .drain(callback)
            .and_then(|()| match &mut self.native {
                Some(nodes) => nodes.service(callback),
                None => Ok(()),
            });
        if result.is_err() {
            self.session.fail_output_journal();
            self.close();
        }
        result
    }
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.session.is_dirty()
            || self
                .native
                .as_ref()
                .is_some_and(super::native::Nodes::dirty)
    }
    pub fn diagnostics(&mut self) -> gr_realization_api::ProviderDiagnostics {
        let mut diagnostics = self.session.diagnostics();
        if let Some(message) = self
            .close_drain
            .as_ref()
            .and_then(|outcome| outcome.failure("Wii UHID command drain timed out before destroy"))
        {
            let error = diagnostics.last_error.get_or_insert_with(String::new);
            if !error.is_empty() {
                error.push_str("; ");
            }
            error.push_str(message);
        }
        diagnostics
    }
    #[must_use]
    pub fn next_service_in(&self) -> Option<std::time::Duration> {
        self.session.next_service_in()
    }
    /// Whether the HID readiness descriptor should also be watched for writability.
    #[must_use]
    pub fn wants_write(&self) -> bool {
        self.session.wants_write()
    }
    /// Service on this source and at `next_service_in`, including while input is idle.
    #[must_use]
    pub fn readiness(&self) -> Option<gr_hid::Readiness> {
        self.session.readiness()
    }
    /// Optional output observations lost to bounded storage, separate from retained intent.
    #[must_use]
    pub fn dropped_output_events(&self) -> u64 {
        self.session.dropped_observations()
    }
    /// Keep answering Wii Bluetooth UHID commands until the driver goes quiet,
    /// for up to two seconds before requesting destruction.
    pub fn close(&mut self) {
        if let Some(path) = self
            .association()
            .requested_physical_path
            .as_ref()
            .filter(|_| self.drain_uhid_on_close && !self.session.is_closed())
            .cloned()
        {
            let mut device = uhid_drain::OwnedDevice::new(&path);
            let start = std::time::Instant::now();
            self.drain_commands(
                || wii_state(device.inspect()),
                || start.elapsed(),
                std::thread::sleep,
            );
        }
        self.session.close();
        if let Some(nodes) = &mut self.native {
            nodes.close();
        }
    }

    pub(super) fn drain_commands(
        &mut self,
        inspect: impl FnMut() -> uhid_drain::State,
        elapsed: impl FnMut() -> std::time::Duration,
        sleep: impl FnMut(std::time::Duration),
    ) {
        self.close_drain = Some(uhid_drain::run(
            inspect,
            || {
                self.session
                    .service_hid()
                    .map(|output| output || self.session.wants_write())
                    .map_err(|error| format!("Wii UHID command drain failed: {error}"))
            },
            elapsed,
            sleep,
            COMMAND_QUIET,
        ));
    }
}

pub(super) fn wii_state(device: uhid_drain::Device<'_>) -> uhid_drain::State {
    use uhid_drain::{Device, State};
    match device {
        Device::Gone => State::Complete,
        Device::Pending => State::Quiet,
        Device::Visible(path) => {
            let driver_link = path.join("driver");
            match std::fs::read_link(&driver_link) {
                // Wii initialization and hotplug commands can follow input registration.
                Ok(driver) if driver.ends_with("wiimote") => State::Quiet,
                // Check that input registered under the same driver we inspected.
                Ok(driver)
                    if uhid_drain::has_registered_input(path)
                        && std::fs::read_link(driver_link)
                            .is_ok_and(|current| current == driver) =>
                {
                    State::Complete
                }
                Ok(_) => State::Active,
                Err(_) => State::Quiet,
            }
        }
    }
}

// The typed resource wrapper is opt-in; ordinary families retain their layout.
pub(super) enum Storage {
    Hid(
        common::resources::ResourceSession<
            super::definition::Configured,
            common::resources::Resolution<super::WiiEepromImage>,
            super::codec::WiiProtocol,
            std::convert::Infallible,
        >,
    ),
    Native(common::ProtocolSession<super::definition::Configured>),
}
impl std::ops::Deref for Storage {
    type Target = common::ProtocolSession<super::definition::Configured>;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Hid(r) => &r.session,
            Self::Native(s) => s,
        }
    }
}
impl std::ops::DerefMut for Storage {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::Hid(r) => &mut r.session,
            Self::Native(s) => s,
        }
    }
}

impl Drop for WiiRemoteController {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
impl crate::common::session_tests::InputFixture for super::RuntimeState {
    type Inputs = super::WiiRemoteInputs;
    fn test_inputs(&self) -> &Self::Inputs {
        &self.inputs
    }
    fn test_inputs_mut(&mut self) -> &mut Self::Inputs {
        &mut self.inputs
    }
    fn test_into_inputs(self) -> Self::Inputs {
        self.inputs
    }
}
#[cfg(test)]
impl crate::common::session_tests::ControllerFixture for WiiRemoteController {
    type State = super::RuntimeState;
    fn test_state(&self) -> &Self::State {
        self.runtime_state()
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn wii_drain_tracks_the_owned_device_beyond_bind_and_input_registration() {
    use std::{fs, os::unix::fs::symlink};
    use uhid_drain::State;

    let root = std::env::temp_dir().join(format!("vg-wii-drain-test-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let owned_path = root.join("owned");
    let mut owned = uhid_drain::OwnedDevice::new("owned-wii");
    let mut inspect = || wii_state(owned.inspect_in(&root));

    assert_eq!(inspect(), State::Quiet);
    fs::create_dir_all(owned_path.join("input/input0")).unwrap();
    fs::write(owned_path.join("uevent"), "HID_PHYS=owned-wii\n").unwrap();
    fs::write(owned_path.join("input/input0/name"), "test input").unwrap();
    assert_eq!(inspect(), State::Quiet);
    symlink("../wiimote", owned_path.join("driver")).unwrap();
    assert_eq!(inspect(), State::Quiet);
    fs::remove_file(owned_path.join("driver")).unwrap();
    fs::remove_file(owned_path.join("input/input0/name")).unwrap();
    symlink("../hid-generic", owned_path.join("driver")).unwrap();
    assert_eq!(inspect(), State::Active);
    fs::write(owned_path.join("input/input0/name"), "test input").unwrap();
    assert_eq!(inspect(), State::Complete);
    fs::remove_dir_all(root.join("owned")).unwrap();
    assert_eq!(inspect(), State::Complete);
    fs::remove_dir(root).unwrap();
}
