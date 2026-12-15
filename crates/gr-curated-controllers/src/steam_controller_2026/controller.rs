use super::{SteamController2026Definition, SteamController2026Inputs, descriptor};
use crate::{CreationOptions, common};
use gr_controller_contract::ControlError;
use gr_realization_api::{
    NativeControllerRealization, ProviderDiagnostics, ProviderError, RealizationTarget,
};

/// A live Steam Controller 2026 realization.
pub struct SteamController2026Controller {
    session: Box<common::ControllerSession<SteamController2026Definition>>,
    identity: SteamController2026Identity,
}

/// Creation settings for a Steam Controller 2026.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SteamController2026Options {
    identity: Option<SteamController2026Identity>,
    steam_client_compat: bool,
    haptic_streaming: bool,
    lizard_mode: bool,
}

impl Default for SteamController2026Options {
    fn default() -> Self {
        Self {
            identity: None,
            steam_client_compat: true,
            haptic_streaming: false,
            lizard_mode: false,
        }
    }
}

impl SteamController2026Options {
    #[must_use]
    pub fn with_identity(mut self, identity: SteamController2026Identity) -> Self {
        self.identity = Some(identity);
        self
    }

    #[must_use]
    pub const fn identity(&self) -> Option<&SteamController2026Identity> {
        self.identity.as_ref()
    }

    /// Replay the firmware-scoped Steam client attribute and setting profile on wired UHID.
    /// Defaults to true. Uinput has no HID feature channel.
    #[must_use]
    pub fn with_steam_client_compat(mut self, enabled: bool) -> Self {
        self.steam_client_compat = enabled;
        self
    }

    #[must_use]
    pub const fn steam_client_compat(&self) -> bool {
        self.steam_client_compat
    }

    /// Enable captured wired 8-kHz s16le internal PCM requests and bounded compat buffering.
    /// Defaults to false. Uinput has no HID stream channel.
    #[must_use]
    pub fn with_haptic_streaming(mut self, enabled: bool) -> Self {
        self.haptic_streaming = enabled;
        self
    }

    #[must_use]
    pub const fn haptic_streaming(&self) -> bool {
        self.haptic_streaming
    }

    /// Emit captured wired mouse and keyboard mappings. Defaults to false.
    /// Setting 9 gates the mouse separately. Initially unknown host intent is treated
    /// as enabled after opting in. Uinput has no composite HID desktop channel.
    #[must_use]
    pub fn with_lizard_mode(mut self, enabled: bool) -> Self {
        self.lizard_mode = enabled;
        self
    }

    #[must_use]
    pub const fn lizard_mode(&self) -> bool {
        self.lizard_mode
    }
}

/// Caller-restorable identity for a Steam Controller 2026.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamController2026Identity {
    serial: String,
}

impl SteamController2026Identity {
    /// # Errors
    ///
    /// Returns [`ProviderError::Open`] unless the serial is 1–21 printable ASCII
    /// bytes.
    pub fn from_serial(serial: impl Into<String>) -> Result<Self, ProviderError> {
        let serial = serial.into();
        // hid-steam v7.3-rc1 hid-steam.c:399,414,667–685 allows 21 bytes
        // plus NUL. SDL Triton e0232c5 InitDevice:453–471 does not query
        // the feature serial. Printable ASCII is the virtual identity policy.
        if !(1..=21).contains(&serial.len())
            || !serial.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
        {
            return Err(ProviderError::Open {
                reason: "unit serial must contain 1–21 printable ASCII bytes".into(),
            });
        }
        Ok(Self { serial })
    }

    /// # Errors
    ///
    /// Returns [`ProviderError::Open`] when the synthetic serial counter space is
    /// exhausted.
    pub fn generate() -> Result<Self, ProviderError> {
        Ok(Self {
            serial: default_serial()?,
        })
    }

    #[must_use]
    pub fn serial(&self) -> &str {
        &self.serial
    }
}

/// Create a controller with a fresh identity unless the caller supplies one.
/// # Errors
///
/// Returns [`ProviderError::Unsupported`] for a target other than uinput or wired
/// UHID, [`ProviderError::Preflight`] with `UnsupportedPlatform` off Linux, and
/// [`ProviderError::Open`] from identity generation, provider setup or the
/// initial commit. Provider setup errors pass through from
/// `common::create_with_hid_uniq`.
pub fn create_steam_controller_2026(
    options: CreationOptions,
    family: SteamController2026Options,
) -> Result<SteamController2026Controller, ProviderError> {
    create(
        options,
        family,
        common::require_linux_platform,
        common::create_with_hid_uniq,
    )
}

fn create(
    options: CreationOptions,
    mut family: SteamController2026Options,
    validate_platform: impl FnOnce(RealizationTarget) -> Result<(), ProviderError>,
    open: impl FnOnce(
        SteamController2026Definition,
        NativeControllerRealization,
        CreationOptions,
    )
        -> Result<common::ControllerSession<SteamController2026Definition>, ProviderError>,
) -> Result<SteamController2026Controller, ProviderError> {
    let realization = match options.target {
        RealizationTarget::LINUX_UINPUT => super::evdev::realization(),
        RealizationTarget::LINUX_UHID_USB => wired_realization(),
        _ => {
            return Err(ProviderError::Unsupported {
                reason: "Steam Controller 2026 supports wired UHID and reduced uinput".into(),
            });
        }
    };
    validate_platform(options.target)?;
    let identity = family
        .identity
        .take()
        .map_or_else(SteamController2026Identity::generate, Ok)?;
    let mut realization = realization;
    if let NativeControllerRealization::Uhid(specification) = &mut realization {
        specification.unique_id.clone_from(&identity.serial);
    }
    let mut session = open(
        SteamController2026Definition::new(identity.serial.clone(), &family),
        realization,
        options,
    )?;
    session.commit().map_err(|error| ProviderError::Open {
        reason: error.to_string(),
    })?;
    Ok(SteamController2026Controller {
        session: Box::new(session),
        identity,
    })
}

// Eight PID digits, eleven counter digits, a synthetic prefix and separator:
// 1 + 8 + 1 + 11 = 21 printable ASCII bytes, even at the largest PID.
const MAX_SERIAL_COUNTER: u64 = (1_u64 << 44) - 1;

fn allocate_serial(pid: u32, next: &std::sync::atomic::AtomicU64) -> Result<String, ProviderError> {
    use std::sync::atomic::Ordering;
    let counter = next
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
            (value <= MAX_SERIAL_COUNTER).then(|| value + 1)
        })
        .map_err(|_| ProviderError::Open {
            reason: "synthetic serial identity space exhausted".into(),
        })?;
    Ok(format!("v{pid:x}-{counter:x}"))
}

fn default_serial() -> Result<String, ProviderError> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    allocate_serial(std::process::id(), &NEXT)
}

fn wired_realization() -> NativeControllerRealization {
    let mut realization = common::hid_realization(
        "Steam Controller 2026",
        descriptor::VENDOR_ID,
        descriptor::PRODUCT_ID,
    );
    let NativeControllerRealization::Uhid(specification) = &mut realization else {
        unreachable!("common::hid_realization constructs UHID")
    };
    // No device version or firmware value is established by the physical
    // report-descriptor capture; preserve the neutral UHID version value.
    specification.identity.version = 0;
    specification.descriptor = descriptor::WIRED_REPORT_DESCRIPTOR.to_vec();
    specification.numbered_input_reports = true;
    specification.numbered_output_reports = true;
    specification.numbered_feature_reports = true;
    realization
}

impl SteamController2026Controller {
    /// Resolved identity for caller-owned restoration, including on uinput.
    #[must_use]
    pub const fn identity(&self) -> &SteamController2026Identity {
        &self.identity
    }

    #[must_use]
    pub fn surface(&self) -> &'static gr_controller_contract::ControllerSurface {
        if self.session.selection().target == RealizationTarget::LINUX_UINPUT {
            &super::definition::UINPUT
        } else {
            &super::definition::WIRED
        }
    }

    #[must_use]
    pub fn association(&self) -> &crate::ControllerAssociation {
        self.session.association()
    }

    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.session.is_closed()
    }

    /// # Errors
    ///
    /// Returns [`ControlError::Closed`] after close, or any error from the driver's
    /// `apply_digital` and `validate_state`, including
    /// [`ControlError::UnsupportedControl`] and
    /// [`ControlError::UnavailableInRealization`].
    pub fn set_digital(
        &mut self,
        update: gr_controller_contract::DigitalControlUpdate,
    ) -> Result<(), ControlError> {
        self.session.apply_digital(update)
    }

    /// # Errors
    ///
    /// Returns [`ControlError::UnavailableInRealization`] when the selected backend
    /// retains no output state for this target.
    pub fn host_outputs(&self) -> Result<super::SteamController2026Outputs, ControlError> {
        self.session.retained_outputs()
    }

    #[must_use]
    pub fn readiness(&self) -> Option<gr_hid::Readiness> {
        self.session.readiness()
    }

    /// Time until the next required service call. Continue watching readiness.
    #[must_use]
    pub fn next_service_in(&self) -> Option<std::time::Duration> {
        self.session.next_service_in()
    }

    /// Whether the readiness descriptor also needs write interest.
    #[must_use]
    pub fn wants_write(&self) -> bool {
        self.session.wants_write()
    }

    /// Whether edited input or queued input is pending delivery.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.session.is_dirty()
    }

    /// Cumulative optional output observations evicted by bounded queues.
    #[must_use]
    pub fn dropped_output_events(&self) -> u64 {
        self.session.dropped_observations()
    }

    #[must_use]
    pub fn inputs(&self) -> &SteamController2026Inputs {
        self.session.state()
    }

    /// Live wired protocol metadata, retained after close. Reduced uinput has
    /// no HID feature channel and returns an all-unknown status view.
    #[must_use]
    pub fn status(&self) -> super::SteamController2026Status {
        self.session.optional_protocol().map_or_else(
            super::SteamController2026Status::default,
            super::codec::SteamHidProtocol::status,
        )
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
        edit: impl FnOnce(&mut SteamController2026Inputs) -> Result<(), ControlError>,
    ) -> Result<(), ControlError> {
        self.session.edit_inputs(edit)
    }
    /// # Errors
    ///
    /// Returns [`ControlError::Closed`] after close, or a validation error from the
    /// driver: [`ControlError::ValueOutOfRange`] for a negative native trigger
    /// word, [`ControlError::UnavailableInRealization`] for uinput motion, touch
    /// or pad pressure, or [`ControlError::UnsupportedControl`] when the snapshot
    /// cannot be represented.
    pub fn set_inputs(&mut self, state: SteamController2026Inputs) -> Result<(), ControlError> {
        self.edit_inputs(|current| {
            *current = state;
            Ok(())
        })
    }

    /// # Errors
    ///
    /// Returns [`ControlError::Closed`] after close, or a validation error from the
    /// driver such as [`ControlError::UnsupportedControl`].
    pub fn set_button(
        &mut self,
        button: super::SteamController2026Button,
        pressed: bool,
    ) -> Result<(), ControlError> {
        self.edit_inputs(|state| {
            state.set_button(button, pressed);
            Ok(())
        })
    }

    /// # Errors
    ///
    /// Returns [`ControlError::Closed`] after close; otherwise the neutral edit is
    /// validated like any other input edit.
    pub fn neutralize(&mut self) -> Result<(), ControlError> {
        self.session.neutralize()
    }

    /// # Errors
    ///
    /// Returns [`gr_controller_contract::CommitError::Closed`] after close,
    /// [`gr_controller_contract::CommitError::Backend`] when the driver cannot
    /// encode the current state or the target rejects the frame, and closes the
    /// session after a fatal native write.
    pub fn commit(&mut self) -> Result<(), gr_controller_contract::CommitError> {
        if let Err(error) = self.session.commit() {
            if self.session.is_closed() || self.session.fatal_native_write() {
                self.close();
            }
            return Err(error);
        }
        Ok(())
    }

    /// # Errors
    ///
    /// Returns any [`ProviderError`] from the session drain, including
    /// [`ProviderError::Closed`] and [`ProviderError::Read`], and closes the session
    /// when the drain fails.
    pub fn service(
        &mut self,
        callback: &mut dyn FnMut(gr_realization_api::RawReverseEvent),
    ) -> Result<(), ProviderError> {
        self.session.drain(callback).inspect_err(|_| self.close())
    }

    crate::host_output::journal_reads!(session, super::SteamController2026HostCommand);

    pub fn diagnostics(&mut self) -> ProviderDiagnostics {
        self.session.diagnostics()
    }

    pub fn close(&mut self) {
        self.session.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::common::session_tests::{Fake, Record};
    use gr_realization_api::{
        NativeProviderFactory, NativeProviderSession, ProviderCapabilities, ProviderFrame,
        ProviderOpenRequest, ProviderPreflightError, RawReverseEvent, RealizationSessionId,
    };
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Factory {
        request: Mutex<Option<ProviderOpenRequest>>,
        record: Arc<Mutex<Record>>,
    }

    impl NativeProviderFactory for Factory {
        fn capabilities(&self) -> ProviderCapabilities {
            gr_provider_linux_uhid::LinuxUhidProvider::default().capabilities()
        }

        fn preflight(&self, _: &ProviderOpenRequest) -> Result<(), ProviderPreflightError> {
            Ok(())
        }

        fn open(
            &self,
            request: ProviderOpenRequest,
        ) -> Result<Box<dyn NativeProviderSession>, ProviderError> {
            assert!(self.request.lock().unwrap().replace(request).is_none());
            Ok(Box::new(Fake(self.record.clone())))
        }
    }

    fn create_wired(
        family: SteamController2026Options,
        factory: &Arc<Factory>,
    ) -> SteamController2026Controller {
        create(
            CreationOptions {
                target: RealizationTarget::LINUX_UHID_USB,
                session: RealizationSessionId(7),
            },
            family,
            |_| Ok(()),
            |mut driver, spec, options| {
                driver.provider = Some(factory.clone());
                common::create_with_hid_uniq(driver, spec, options)
            },
        )
        .unwrap()
    }

    #[test]
    fn stream_journal_survives_host_restart_and_controller_close() {
        use crate::host_output::{HostOutputKind, HostOutputReadError, StreamCloseReason};
        use gr_hid::Lifecycle;

        let factory = Arc::new(Factory::default());
        let options = SteamController2026Options::default().with_haptic_streaming(true);
        let mut controller = create_wired(options.clone(), &factory);
        let cursor = controller.host_output_cursor().unwrap();
        let service = |controller: &mut SteamController2026Controller, event| {
            factory.record.lock().unwrap().events.push_back(event);
            controller.service(&mut |_| {}).unwrap();
        };
        let start = RawReverseEvent::HidLifecycle(Lifecycle::Start {
            numbered_input: true,
            numbered_output: true,
            numbered_feature: true,
        });
        let write = |id, bytes| RawReverseEvent::HidOutput {
            report_id: Some(id),
            bytes,
        };
        service(&mut controller, start.clone());
        service(&mut controller, write(0x86, vec![2, 2, 0]));
        service(&mut controller, write(0x87, vec![0, 1, 2]));
        assert_eq!(
            controller.host_outputs().unwrap().streaming.received_bytes[0],
            2
        );

        service(
            &mut controller,
            RawReverseEvent::HidLifecycle(Lifecycle::Stop),
        );
        service(&mut controller, start);
        let outputs = controller.host_outputs().unwrap();
        assert_eq!(outputs.streaming.configured, [false; 4]);
        assert_eq!(outputs.streaming.buffered_bytes, [0; 4]);

        service(&mut controller, write(0x86, vec![2, 2, 0]));
        service(&mut controller, write(0x87, vec![0, 1, 2]));
        let before = controller.read_host_output(cursor, 64).unwrap();
        assert_eq!(before.counters.accepted_commands, 4);
        assert!(before.terminal.is_none());
        assert!(
            before
                .records
                .iter()
                .all(|entry| entry.position.epoch == cursor.epoch)
        );
        assert!(before.records.iter().any(|entry| matches!(
            entry.kind,
            HostOutputKind::Diagnostic(crate::host_output::HostOutputDiagnostic::HidLifecycle(
                Lifecycle::Stop
            ))
        )));

        controller.close();
        controller.close();
        let after = controller.read_host_output(cursor, 64).unwrap();
        assert_eq!(after.records, before.records);
        assert_eq!(
            after.terminal.unwrap().reason,
            StreamCloseReason::OrderlyClose
        );
        assert_eq!(factory.record.lock().unwrap().destroys, 1);
        assert!(
            controller
                .service(&mut |_| panic!("closed callback"))
                .is_err()
        );

        let mut recreated = create_wired(options, &Arc::new(Factory::default()));
        assert!(matches!(
            recreated.read_host_output(cursor, 1),
            Err(HostOutputReadError::EpochMismatch { .. })
        ));
        assert_eq!(recreated.host_output_cursor().unwrap().next_sequence, 1);
        recreated.close();
    }

    #[test]
    fn stream_journal_requires_opt_in_and_wired_uhid() {
        use crate::common::session_tests::input_validation_session;
        use crate::host_output::HostOutputReadError;
        let factory = Arc::new(Factory::default());
        let mut controller = create_wired(SteamController2026Options::default(), &factory);
        assert_eq!(
            controller.host_output_cursor(),
            Err(HostOutputReadError::Unsupported(
                RealizationTarget::LINUX_UHID_USB
            ))
        );
        controller.close();

        for target in [
            RealizationTarget::LINUX_UINPUT,
            RealizationTarget::LINUX_USBIP_USB_AUDIO,
        ] {
            let session = input_validation_session(
                SteamController2026Definition::new(
                    "VGP-FAKE".into(),
                    &SteamController2026Options::default().with_haptic_streaming(true),
                ),
                target,
                [true; 3],
            );
            assert_eq!(
                session.host_output_cursor(),
                Err(HostOutputReadError::Unsupported(target))
            );
        }
    }

    #[test]
    fn input_values_preserve_protocol_metadata_and_source_timestamps() {
        use super::super::{SteamController2026Button as Button, SteamController2026Status};
        use crate::common::session_tests::snapshot_session;
        let neutral = SteamController2026Inputs::default();
        assert_eq!(neutral, neutral.clone());
        assert_eq!(neutral.motion.timestamp_us, 0);
        assert_eq!(neutral.sticks, [[0; 2]; 2]);
        for target in [
            RealizationTarget::LINUX_UINPUT,
            RealizationTarget::LINUX_UHID_USB,
        ] {
            let options = SteamController2026Options::default();
            let identity = SteamController2026Identity::from_serial("TESTOWNERSHIP").unwrap();
            let definition =
                SteamController2026Definition::new(identity.serial().to_owned(), &options);
            let (session, _) = snapshot_session(definition, target, [true; 3]);
            let mut controller = SteamController2026Controller {
                session: Box::new(session),
                identity,
            };
            controller.service(&mut |_| {}).unwrap();
            let status = controller.status();
            if target == RealizationTarget::LINUX_UINPUT {
                assert_eq!(status, SteamController2026Status::default());
            } else {
                // Servicing emitted the initial report before the input edit.
                assert_eq!(status.report_sequence(), Some(1));
                assert_eq!(status.steam_client_compat(), Some(true));
                assert_eq!(status.lizard_mode(), Some(false));
            }
            let outputs = controller.host_outputs().unwrap();
            let identity = controller.identity().clone();
            let mut inputs = neutral.clone();
            inputs.set_button(Button::A, true);
            inputs.triggers = [123, 456];
            if target == RealizationTarget::LINUX_UHID_USB {
                inputs.motion.timestamp_us = u32::MAX;
            }
            controller.set_inputs(inputs.clone()).unwrap();
            assert_eq!(controller.inputs(), &inputs);
            assert_eq!(controller.status(), status);
            controller.commit().unwrap();
            let accepted_status = controller.status();
            controller.edit_inputs(|_| Ok(())).unwrap();
            controller.set_inputs(inputs.clone()).unwrap();
            assert!(!controller.is_dirty());
            assert_eq!(controller.status(), accepted_status);
            assert!(
                controller
                    .edit_inputs(|candidate| {
                        candidate.set_button(Button::B, true);
                        candidate.triggers[1] = -1;
                        Ok(())
                    })
                    .is_err()
            );
            assert_eq!(controller.inputs(), &inputs);
            assert_eq!(controller.status(), accepted_status);
            assert!(!controller.is_dirty());
            controller.neutralize().unwrap();
            assert_eq!(controller.inputs(), &neutral);
            assert_eq!(controller.status(), accepted_status);
            assert_eq!(controller.identity(), &identity);
            assert_eq!(controller.host_outputs().unwrap(), outputs);
            controller.close();
            controller.close();
            assert_eq!(controller.status(), accepted_status);
            assert_eq!(
                controller.set_inputs(neutral.clone()),
                Err(ControlError::Closed)
            );
        }
    }

    #[test]
    fn input_transactions_validate_final_levels_and_preserve_source_timestamps() {
        use crate::common::session_tests::{check_input_transactions, snapshot_session};
        for target in [
            RealizationTarget::LINUX_UINPUT,
            RealizationTarget::LINUX_UHID_USB,
        ] {
            let options = SteamController2026Options::default();
            let identity = SteamController2026Identity::from_serial("TESTVG1B").unwrap();
            let definition =
                SteamController2026Definition::new(identity.serial().to_owned(), &options);
            let (session, io) = snapshot_session(definition, target, [true; 3]);
            let mut controller = SteamController2026Controller {
                session: Box::new(session),
                identity,
            };
            controller.service(&mut |_| {}).unwrap();
            check_input_transactions!(
                controller,
                |state: &mut SteamController2026Inputs| {
                    state.set_button(super::super::SteamController2026Button::A, true);
                    state.triggers = [123, 456];
                    if target == RealizationTarget::LINUX_UHID_USB {
                        state.motion.timestamp_us = 123_456;
                    }
                    Ok(())
                },
                |state: &mut SteamController2026Inputs| {
                    state.triggers[1] = -1;
                    Ok(())
                },
                io.lock().unwrap().sent.len()
            );
        }
    }

    fn check_input_representability(
        edit: impl Fn(&mut SteamController2026Inputs),
        supported_on_uinput: bool,
    ) {
        use super::super::SteamController2026Button as Button;
        use crate::common::session_tests::snapshot_session;
        use gr_realization_api::RealizationTargetSet;

        for target in [
            RealizationTarget::LINUX_UINPUT,
            RealizationTarget::LINUX_UHID_USB,
        ] {
            for dirty in [false, true] {
                for snapshot in [false, true] {
                    let options = SteamController2026Options::default();
                    let identity = SteamController2026Identity::from_serial("TESTVG1C").unwrap();
                    let definition =
                        SteamController2026Definition::new(identity.serial().to_owned(), &options);
                    let (session, io) = snapshot_session(definition, target, [true; 3]);
                    let mut controller = SteamController2026Controller {
                        session: Box::new(session),
                        identity,
                    };
                    controller.service(&mut |_| {}).unwrap();
                    controller.commit().unwrap();
                    if dirty {
                        controller.set_button(Button::A, true).unwrap();
                    }
                    let before = controller.inputs().clone();
                    let outputs = controller.host_outputs().unwrap();
                    let reports = io.lock().unwrap().sent.len();
                    let mut candidate = before.clone();
                    candidate.set_button(Button::B, true);
                    edit(&mut candidate);
                    let result = if snapshot {
                        controller.set_inputs(candidate.clone())
                    } else {
                        controller.edit_inputs(|state| {
                            state.set_button(Button::B, true);
                            edit(state);
                            Ok(())
                        })
                    };
                    if supported_on_uinput || target == RealizationTarget::LINUX_UHID_USB {
                        assert_eq!(result, Ok(()));
                        assert_eq!(controller.inputs(), &candidate);
                        assert!(controller.is_dirty());
                    } else {
                        assert_eq!(
                            result,
                            Err(ControlError::UnavailableInRealization {
                                selected_target: target,
                                available_in: RealizationTargetSet::new(&[
                                    RealizationTarget::LINUX_UHID_USB
                                ]),
                            })
                        );
                        assert_eq!(controller.inputs(), &before);
                        assert_eq!(controller.is_dirty(), dirty);
                    }
                    assert_eq!(io.lock().unwrap().sent.len(), reports);
                    assert_eq!(controller.host_outputs().unwrap(), outputs);
                    let accepted = controller.inputs().clone();
                    controller.close();
                    controller.close();
                    assert_eq!(
                        controller.edit_inputs(|_| panic!("closed edit executed")),
                        Err(ControlError::Closed)
                    );
                    assert_eq!(controller.inputs(), &accepted);
                    assert_eq!(io.lock().unwrap().destroys, 1);
                }
            }
        }
    }

    #[test]
    fn supported_gamepad_levels_remain_available_on_both_realizations() {
        check_input_representability(|_| {}, true);
        for side in 0..2 {
            check_input_representability(|state| state.sticks[side] = [-1234, 5678], true);
            check_input_representability(|state| state.triggers[side] = i16::MAX, true);
            for touch in [false, true] {
                for click in [false, true] {
                    check_input_representability(
                        |state| {
                            state.pads[side].position = [-1234, 5678];
                            state.pads[side].touch = touch;
                            state.pads[side].click = click;
                        },
                        true,
                    );
                }
            }
        }
    }

    #[test]
    fn reduced_uinput_refuses_each_imu_field_contact_and_pressure() {
        for axis in 0..3 {
            for value in [i16::MIN, -1, 1, i16::MAX] {
                check_input_representability(
                    |state| state.motion.accelerometer[axis] = value,
                    false,
                );
                check_input_representability(|state| state.motion.gyroscope[axis] = value, false);
            }
        }
        for axis in 0..4 {
            check_input_representability(|state| state.motion.quaternion[axis] = i16::MAX, false);
        }
        for timestamp in [1, u32::MAX] {
            check_input_representability(|state| state.motion.timestamp_us = timestamp, false);
        }
        for side in 0..2 {
            check_input_representability(|state| state.stick_touch[side] = true, false);
            check_input_representability(|state| state.grip_touch[side] = true, false);
            for pressure in [1, u16::MAX] {
                for touch in [false, true] {
                    check_input_representability(
                        |state| {
                            state.pads[side].pressure = pressure;
                            state.pads[side].touch = touch;
                        },
                        false,
                    );
                }
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn live_creation_rejects_unsupported_platform() {
        for target in [
            RealizationTarget::LINUX_UINPUT,
            RealizationTarget::LINUX_UHID_USB,
        ] {
            assert!(matches!(
                create_steam_controller_2026(
                    CreationOptions { target, session: RealizationSessionId(7) },
                    SteamController2026Options::default(),
                ),
                Err(ProviderError::Preflight(
                    gr_realization_api::ProviderPreflightError::UnsupportedPlatform { target: rejected }
                )) if rejected == target
            ));
        }
    }

    #[test]
    fn wired_uniq_and_serial_restore_together_with_fresh_physical_paths() {
        let first = Arc::new(Factory::default());
        let second = Arc::new(Factory::default());
        let third = Arc::new(Factory::default());
        let mut a = create_wired(SteamController2026Options::default(), &first);
        let mut b = create_wired(SteamController2026Options::default(), &second);
        assert_ne!(a.identity(), b.identity());
        let identity = SteamController2026Identity::from_serial("VGP restored").unwrap();
        let mut restored = create_wired(
            SteamController2026Options::default().with_identity(identity.clone()),
            &third,
        );
        assert_eq!(restored.identity(), &identity);
        for (controller, factory) in [(&a, &first), (&b, &second), (&restored, &third)] {
            let request = factory.request.lock().unwrap();
            let NativeControllerRealization::Uhid(spec) = &request.as_ref().unwrap().realization
            else {
                panic!("wired UHID");
            };
            assert_eq!(spec.unique_id, controller.identity().serial());
            assert_eq!(
                controller.association().requested_unique_id.as_deref(),
                Some(spec.unique_id.as_str())
            );
        }
        let fourth = Arc::new(Factory::default());
        let mut again = create_wired(
            SteamController2026Options::default().with_identity(identity.clone()),
            &fourth,
        );
        assert_eq!(
            restored.association().requested_unique_id,
            again.association().requested_unique_id
        );
        assert_ne!(
            restored.association().requested_physical_path,
            again.association().requested_physical_path
        );

        // steam-c6-feature-serial-get, numbered report 1. The serial itself is synthetic.
        let set = include_str!(
            "../../../../tests/fixtures/protocol-research/steam-c6-feature-serial-get.hex"
        )
        .split_whitespace()
        .map(|byte| u8::from_str_radix(byte, 16).unwrap())
        .collect();
        third.record.lock().unwrap().events.extend([
            RawReverseEvent::HidSetReportRequest {
                request_id: 11,
                report_id: 1,
                report_type: 0,
                bytes: set,
            },
            RawReverseEvent::HidGetReportRequest {
                request_id: 12,
                report_id: 1,
                report_type: 0,
            },
        ]);
        a.close();
        a.close();
        assert_eq!(first.record.lock().unwrap().destroys, 1);
        for _ in 0..3 {
            restored.service(&mut |_| {}).unwrap();
        }
        let record = third.record.lock().unwrap();
        assert!(record.events.is_empty());
        assert!(record.sent.iter().any(|frame| matches!(
            frame,
            ProviderFrame::HidSetReportReply {
                request_id: 11,
                status: 0
            }
        )));
        assert!(record.sent.iter().any(|frame| matches!(frame,
            ProviderFrame::HidGetReportReply { request_id: 12, status: 0, bytes }
                if bytes.len() == 64 && bytes[4..].starts_with(identity.serial().as_bytes()))));
        drop(record);
        for (controller, factory) in [
            (&mut b, second),
            (&mut restored, third),
            (&mut again, fourth),
        ] {
            controller.close();
            controller.close();
            assert_eq!(factory.record.lock().unwrap().destroys, 1);
        }
    }

    #[test]
    fn default_options_enable_only_the_steam_feature_profile() {
        let options = SteamController2026Options::default();
        assert!(options.steam_client_compat);
        assert!(!options.haptic_streaming);
        assert!(options.identity().is_none());
    }

    #[test]
    fn wired_uhid_identity_and_descriptor_match_the_physical_capture() {
        let NativeControllerRealization::Uhid(specification) = wired_realization() else {
            panic!("Steam wired realization is UHID")
        };
        assert_eq!(specification.target, RealizationTarget::LINUX_UHID_USB);
        assert_eq!(specification.bus_type, 0x03);
        assert_eq!(
            (
                specification.identity.vendor_id,
                specification.identity.product_id
            ),
            (descriptor::VENDOR_ID, descriptor::PRODUCT_ID)
        );
        assert_eq!(
            specification.descriptor,
            descriptor::WIRED_REPORT_DESCRIPTOR
        );
        assert!(specification.numbered_input_reports);
        assert!(specification.numbered_output_reports);
        assert!(specification.numbered_feature_reports);
    }

    #[test]
    fn virtual_serial_is_validated_without_truncation() {
        let max = "v".repeat(21);
        assert_eq!(
            SteamController2026Identity::from_serial(max.clone())
                .unwrap()
                .serial(),
            max
        );
        for invalid in [String::new(), "v".repeat(22), "x\0y".into(), "é".into()] {
            let result = SteamController2026Identity::from_serial(invalid).and_then(|identity| {
                create(
                    CreationOptions {
                        target: RealizationTarget::LINUX_UHID_USB,
                        session: RealizationSessionId(7),
                    },
                    SteamController2026Options::default().with_identity(identity),
                    |_| Ok(()),
                    |_, _, _| panic!("invalid serial reached provider"),
                )
            });
            assert!(result.is_err());
        }
        assert_ne!(
            SteamController2026Identity::generate().unwrap(),
            SteamController2026Identity::generate().unwrap()
        );
    }

    #[test]
    fn default_serial_encodes_process_and_never_wraps_or_exceeds_the_wire_bound() {
        use std::sync::atomic::AtomicU64;
        let next = AtomicU64::new(0);
        assert_eq!(allocate_serial(0x2a, &next).unwrap(), "v2a-0");
        assert_eq!(allocate_serial(0x2a, &next).unwrap(), "v2a-1");
        assert_eq!(allocate_serial(0x2b, &AtomicU64::new(0)).unwrap(), "v2b-0");
        let last = AtomicU64::new(MAX_SERIAL_COUNTER);
        let serial = allocate_serial(0x7fff_ffff, &last).unwrap();
        assert_eq!(serial, "v7fffffff-fffffffffff");
        assert_eq!(serial.len(), 21);
        assert!(serial.bytes().all(|byte| byte.is_ascii_graphic()));
        assert_eq!(
            SteamController2026Identity::from_serial(serial.clone())
                .unwrap()
                .serial(),
            serial
        );
        assert!(allocate_serial(0x7fff_ffff, &last).is_err());
        assert!(allocate_serial(0x7fff_ffff, &last).is_err());
        let generated = default_serial().unwrap();
        let (process, counter) = generated
            .strip_prefix('v')
            .unwrap()
            .split_once('-')
            .unwrap();
        assert_eq!(
            u32::from_str_radix(process, 16).unwrap(),
            std::process::id()
        );
        assert!(
            counter
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        );
        assert_ne!(generated, default_serial().unwrap());
    }

    #[test]
    fn constructor_refuses_unapproved_transport() {
        assert!(matches!(
            create_steam_controller_2026(
                CreationOptions {
                    target: RealizationTarget::LINUX_UHID_BLUETOOTH,
                    session: gr_realization_api::RealizationSessionId(1)
                },
                SteamController2026Options::default()
            ),
            Err(ProviderError::Unsupported { .. })
        ));
    }
}
