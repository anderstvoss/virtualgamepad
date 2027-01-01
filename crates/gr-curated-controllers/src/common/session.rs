//! Curated realization orchestration; HID semantics belong to each controller.
use super::{
    CommitError, ControlError, ControllerRuntime, LinuxUhidProvider, ProviderError, ProviderFrame,
    ProviderOpenRequest, ProviderSessionSink, RawReverseEvent, TargetAwareControllerDriver,
};
use crate::host_output::{
    FamilyJournalLimits, HostOutputCursor, HostOutputRead, HostOutputReadError, Journal,
    StreamCloseReason,
};
use crate::usb_personality::outputs::WorkerOutputs;
use gr_hid::{Limits, Protocol, Runtime};
use gr_provider_linux_uhid::HidTransport;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub(crate) trait HidDriver:
    TargetAwareControllerDriver<Frame = ProviderFrame, State: PartialEq>
{
    type Hid: Protocol<State = Self::State, Output = RawReverseEvent> + Send;
    type HostCommand: Clone + Send;
    const JOURNAL_LIMITS: Option<FamilyJournalLimits> = None;
    fn hid_journal_limits(&self) -> Option<FamilyJournalLimits> {
        Self::JOURNAL_LIMITS
    }
    fn attach_journal(_: &mut Self::Hid, _: Journal<Self::HostCommand>) {}
    const RETRY_NATIVE_REPLIES: bool = true;
    fn neutralize_state(state: &mut Self::State);
    fn validate_input_edit(_: &Self::State, _: &Self::State) -> Result<(), ControlError> {
        Ok(())
    }
    fn transition_inputs(_: &Self::State, _: &mut Self::State) {}

    fn open_native(
        &self,
        request: ProviderOpenRequest,
        _: &mut crate::ControllerAssociation,
    ) -> Result<Box<dyn gr_realization_api::NativeProviderSession>, ProviderError> {
        use gr_realization_api::{NativeProviderFactory, RealizationTarget};
        match request.selection.target {
            RealizationTarget::LINUX_UINPUT => super::LinuxUinputProvider.open(request),
            RealizationTarget::LINUX_DUMMY_HCD_USB_HID => {
                super::LinuxDummyHcdProvider.open(request)
            }
            _ => Err(ProviderError::Unsupported {
                reason: "unknown native realization".into(),
            }),
        }
    }
    fn open_hid(&self, request: ProviderOpenRequest) -> Result<HidTransport, ProviderError> {
        LinuxUhidProvider::for_target(request.selection.target)?.open_transport(request)
    }
    fn hid_identity(&self) -> Result<[u8; 6], ProviderError> {
        Ok([0; 6])
    }
    fn hid_protocol(
        &self,
        session: gr_realization_api::RealizationSessionId,
        identity: [u8; 6],
    ) -> Self::Hid;
    fn hid_protocol_for_target(
        &self,
        session: gr_realization_api::RealizationSessionId,
        identity: [u8; 6],
        _target: gr_realization_api::RealizationTarget,
    ) -> Self::Hid {
        self.hid_protocol(session, identity)
    }
}
/// Implementation interface for a controller-native worker. The application
/// crate owns transport setup; curated controllers keep edit validation and
/// typed output conversion. No socket or protocol type appears here.
pub trait WorkerBridge<S>: Send {
    /// # Errors
    ///
    /// Returns the [`ProviderError`] reported by the application worker, which
    /// typically uses [`ProviderError::Write`] when it cannot submit `state`.
    fn update(&mut self, state: &S) -> Result<(), ProviderError>;
    /// # Errors
    ///
    /// Returns the [`ProviderError`] reported by the worker read, typically
    /// [`ProviderError::Read`] when the worker transport fails.
    fn output(&mut self) -> Result<Option<RawReverseEvent>, ProviderError>;
    fn diagnostics(&mut self) -> gr_realization_api::ProviderDiagnostics;
    /// Host object verified while establishing the worker attachment.
    fn observed_host_path(&self) -> Option<&std::path::Path> {
        None
    }
    /// Cumulative worker-side output loss, retained after closure.
    fn dropped_output_events(&self) -> u64;
    /// # Errors
    ///
    /// Returns any [`ProviderError`] from the worker's `close`, typically
    /// [`ProviderError::Read`] when provider cleanup fails.
    fn close(&mut self) -> Result<(), ProviderError>;
    /// Refresh the latest validated snapshot independently of observations.
    ///
    /// # Errors
    ///
    /// Returns any [`ProviderError`] from the worker's refresh, typically
    /// [`ProviderError::Read`] when the retained-output query fails.
    fn refresh_outputs(&mut self) -> Result<(), ProviderError> {
        Ok(())
    }
    /// Snapshot cached by the bridge, including after cleanup.
    fn retained_outputs(&self) -> Option<WorkerOutputs> {
        None
    }
}
struct NativeBackend<D: HidDriver, P> {
    runtime: ControllerRuntime<D, ProviderSessionSink>,
    protocol: P,
}
impl<D: HidDriver, P> std::ops::Deref for NativeBackend<D, P> {
    type Target = ControllerRuntime<D, ProviderSessionSink>;
    fn deref(&self) -> &Self::Target {
        &self.runtime
    }
}
impl<D: HidDriver, P> std::ops::DerefMut for NativeBackend<D, P> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.runtime
    }
}
// Fixed families use zero-size protocol/worker markers. Opt-in protocol owners
// store a required native protocol and make the worker variant uninhabitable.
enum Backend<D: HidDriver, P, W> {
    Native(NativeBackend<D, P>),
    Hid {
        driver: D,
        runtime: Runtime<D::Hid, HidTransport>,
    },
    Worker {
        marker: W,
        driver: D,
        state: D::State,
        dirty: bool,
        closed: bool,
        bridge: Box<dyn WorkerBridge<D::State>>,
    },
}
pub(crate) struct ControllerSession<D: HidDriver, P = (), W = ()> {
    backend: Backend<D, P, W>,
    association: crate::ControllerAssociation,
    selection: gr_realization_api::RealizationSelection,
    hid_identity: Option<[u8; 6]>,
    started: Instant,
    observations: VecDeque<RawReverseEvent>,
    dropped: u64,
    feedback: super::feedback::Feedback,
    journal: Option<Journal<D::HostCommand>>,
}
impl<D: HidDriver> ControllerSession<D> {
    pub(crate) fn worker(
        driver: D,
        selection: gr_realization_api::RealizationSelection,
        bridge: Box<dyn WorkerBridge<D::State>>,
    ) -> Self {
        let state = driver.neutral_state();
        let association = crate::ControllerAssociation {
            observed_host_path: bridge
                .observed_host_path()
                .and_then(std::path::Path::to_str)
                .map(str::to_owned),
            ..crate::ControllerAssociation::default()
        };
        Self {
            selection,
            association,
            backend: Backend::Worker {
                marker: (),
                driver,
                state,
                dirty: true,
                closed: false,
                bridge,
            },
            hid_identity: None,
            started: Instant::now(),
            observations: VecDeque::new(),
            dropped: 0,
            feedback: super::feedback::Feedback::default(),
            journal: None,
        }
    }
    pub(super) fn native_journal(
        target: gr_realization_api::RealizationId,
    ) -> Result<Option<Journal<D::HostCommand>>, ProviderError> {
        if target == gr_realization_api::RealizationTarget::LINUX_UINPUT {
            D::JOURNAL_LIMITS.map(Journal::new).transpose()
        } else {
            Ok(None)
        }
    }

    pub(super) fn native(
        runtime: ControllerRuntime<D, ProviderSessionSink>,
        journal: Option<Journal<D::HostCommand>>,
    ) -> Self {
        Self {
            selection: runtime.selection(),
            association: crate::ControllerAssociation::default(),
            backend: Backend::Native(NativeBackend {
                runtime,
                protocol: (),
            }),
            hid_identity: None,
            started: Instant::now(),
            observations: VecDeque::new(),
            dropped: 0,
            feedback: super::feedback::Feedback::default(),
            journal,
        }
    }
    pub(super) fn hid(
        driver: D,
        request: ProviderOpenRequest,
        restored: Option<[u8; 6]>,
    ) -> Result<Self, ProviderError> {
        let selection = request.selection;
        let association = crate::ControllerAssociation::requested(&request.realization);
        // Resolve creation identity before opening any provider resource.
        let identity = match restored {
            Some(identity) => identity,
            None => driver.hid_identity()?,
        };
        let journal = driver.hid_journal_limits().map(Journal::new).transpose()?;
        let mut protocol =
            driver.hid_protocol_for_target(request.session, identity, selection.target);
        if let Some(journal) = &journal {
            D::attach_journal(&mut protocol, journal.clone());
        }
        let id = request.session.0;
        let transport = driver.open_hid(request)?;
        let runtime =
            Runtime::new(protocol, transport, id, Limits::default()).map_err(provider_error)?;
        Ok(Self {
            backend: Backend::Hid { driver, runtime },
            association,
            selection,
            hid_identity: Some(identity),
            started: Instant::now(),
            observations: VecDeque::new(),
            dropped: 0,
            feedback: super::feedback::Feedback::default(),
            journal,
        })
    }
    #[cfg(test)]
    pub(super) fn injected_hid(
        driver: D,
        mut runtime: Runtime<D::Hid, HidTransport>,
        identity: [u8; 6],
        target: gr_realization_api::RealizationTarget,
    ) -> Self {
        let journal = driver
            .hid_journal_limits()
            .map(|limits| Journal::new(limits).unwrap());
        if let Some(journal) = &journal {
            runtime
                .update_protocol(|protocol| {
                    D::attach_journal(protocol, journal.clone());
                    Ok(())
                })
                .unwrap();
        }
        Self {
            selection: gr_realization_api::RealizationSelection {
                controller: driver.controller_id(),
                target,
            },
            backend: Backend::Hid { driver, runtime },
            association: crate::ControllerAssociation::default(),
            hid_identity: Some(identity),
            started: Instant::now(),
            observations: VecDeque::new(),
            dropped: 0,
            feedback: super::feedback::Feedback::default(),
            journal,
        }
    }

    /// Convert once at creation: native sessions receive a required protocol;
    /// HID sessions retain their runtime-owned protocol. Workers are refused.
    pub(crate) fn require_protocol(
        self,
        native_protocol: impl FnOnce() -> D::Hid,
    ) -> Result<ProtocolSession<D>, ProviderError> {
        let backend = match self.backend {
            Backend::Native(native) => Backend::Native(NativeBackend {
                runtime: native.runtime,
                protocol: native_protocol(),
            }),
            Backend::Hid { driver, runtime } => Backend::Hid { driver, runtime },
            Backend::Worker {
                mut bridge, closed, ..
            } => {
                if !closed {
                    let _ = bridge.close();
                }
                return Err(ProviderError::Unsupported {
                    reason: "worker cannot own a local protocol".into(),
                });
            }
        };
        Ok(ControllerSession {
            backend,
            association: self.association,
            selection: self.selection,
            hid_identity: self.hid_identity,
            started: self.started,
            observations: self.observations,
            dropped: self.dropped,
            feedback: self.feedback,
            journal: self.journal,
        })
    }
}

pub(crate) type ProtocolSession<D> =
    ControllerSession<D, <D as HidDriver>::Hid, std::convert::Infallible>;
impl<D: HidDriver> ProtocolSession<D> {
    pub(crate) fn protocol(&self) -> &D::Hid {
        match &self.backend {
            Backend::Native(native) => &native.protocol,
            Backend::Hid { runtime, .. } => runtime.protocol(),
            Backend::Worker { marker, .. } => match *marker {},
        }
    }
    pub(crate) fn update_owned_configuration(
        &mut self,
        edit_state: impl FnOnce(&mut D::State) -> Result<(), ControlError>,
        edit_protocol: impl FnOnce(&mut D::Hid) -> Result<(), gr_hid::Error>,
    ) -> Result<(), ControlError> {
        if let Backend::Native(native) = &mut self.backend {
            return edit_native_configuration(
                &mut native.runtime,
                &mut native.protocol,
                edit_state,
                edit_protocol,
            );
        }
        self.update_configuration(edit_state, edit_protocol)
    }
}
impl<D: HidDriver, P, W> ControllerSession<D, P, W> {
    pub(super) fn with_association(mut self, association: crate::ControllerAssociation) -> Self {
        self.association = association;
        self
    }
    pub(crate) const fn association(&self) -> &crate::ControllerAssociation {
        &self.association
    }
    pub(crate) const fn hid_identity(&self) -> Option<[u8; 6]> {
        self.hid_identity
    }
    pub(crate) const fn state(&self) -> &D::State {
        match &self.backend {
            Backend::Native(r) => r.runtime.state(),
            Backend::Hid { runtime, .. } => runtime.state(),
            Backend::Worker { state, .. } => state,
        }
    }
    pub(crate) const fn selection(&self) -> gr_realization_api::RealizationSelection {
        self.selection
    }
    pub(crate) fn is_dirty(&self) -> bool {
        match &self.backend {
            Backend::Native(r) => r.is_dirty(),
            Backend::Hid { runtime, .. } => runtime.is_dirty(),
            Backend::Worker { dirty, .. } => *dirty,
        }
    }
    pub(crate) fn is_closed(&self) -> bool {
        match &self.backend {
            Backend::Native(runtime) => runtime.is_closed(),
            Backend::Hid { runtime, .. } => runtime.is_closed(),
            Backend::Worker { closed, .. } => *closed,
        }
    }
    /// Stage both candidates, validating before either is installed. The old
    /// protocol must also accept the neutralized state (detach policy). No I/O
    /// occurs between installation calls; `Protocol::validate` must be pure.
    pub(crate) fn update_configuration(
        &mut self,
        edit_state: impl FnOnce(&mut D::State) -> Result<(), ControlError>,
        edit_protocol: impl FnOnce(&mut D::Hid) -> Result<(), gr_hid::Error>,
    ) -> Result<(), ControlError> {
        match &mut self.backend {
            Backend::Hid { driver, runtime } => {
                if runtime.is_closed() {
                    return Err(ControlError::Closed);
                }
                let invalid = |_| ControlError::UnsupportedControl {
                    control: "invalid protocol topology edit",
                };
                let mut state = runtime.state().clone();
                let mut protocol = runtime.protocol().clone();
                edit_state(&mut state)?;
                edit_protocol(&mut protocol).map_err(invalid)?;
                driver.validate_state(self.selection, &state)?;
                runtime.protocol().validate(&state).map_err(invalid)?;
                protocol.validate(&state).map_err(invalid)?;
                // Both operations are now prevalidated and cannot fail under
                // the pure validation/clone contract; accepted queue bytes stay intact.
                runtime
                    .update(|s| {
                        *s = state;
                        Ok(())
                    })
                    .map_err(invalid)?;
                runtime
                    .update_protocol(|p| {
                        *p = protocol;
                        Ok(())
                    })
                    .map_err(invalid)
            }
            Backend::Native(_) | Backend::Worker { .. } => {
                Err(ControlError::UnavailableInRealization {
                    selected_target: self.selection.target,
                    available_in: gr_realization_api::RealizationTargetSet::EMPTY,
                })
            }
        }
    }
    /// Native topology is opt-in: its controller-owned protocol/configuration
    /// lives in the topology owner, not every fixed-family runtime.
    pub(crate) fn update_native_configuration(
        &mut self,
        protocol: &mut D::Hid,
        edit_state: impl FnOnce(&mut D::State) -> Result<(), ControlError>,
        edit_protocol: impl FnOnce(&mut D::Hid) -> Result<(), gr_hid::Error>,
    ) -> Result<(), ControlError> {
        let Backend::Native(runtime) = &mut self.backend else {
            return Err(ControlError::UnavailableInRealization {
                selected_target: self.selection.target,
                available_in: gr_realization_api::RealizationTargetSet::EMPTY,
            });
        };
        edit_native_configuration(runtime, protocol, edit_state, edit_protocol)
    }
    pub(crate) fn neutralize(&mut self) -> Result<(), ControlError> {
        self.edit_inputs(|state| {
            D::neutralize_state(state);
            Ok(())
        })
    }
    pub(crate) fn edit_inputs(
        &mut self,
        edit: impl FnOnce(&mut D::State) -> Result<(), ControlError>,
    ) -> Result<(), ControlError> {
        self.edit_inputs_with_driver(|_, state| edit(state))
    }
    fn edit_inputs_with_driver(
        &mut self,
        edit: impl FnOnce(&D, &mut D::State) -> Result<(), ControlError>,
    ) -> Result<(), ControlError> {
        let apply = |driver: &D, previous: &D::State, next: &mut D::State| {
            edit(driver, next)?;
            D::validate_input_edit(previous, next)
        };
        match &mut self.backend {
            Backend::Native(runtime) => runtime.edit_state(apply, D::transition_inputs),
            Backend::Hid { driver, runtime } => runtime.edit_state(
                |previous, next| {
                    apply(driver, previous, next)?;
                    driver.validate_state(self.selection, next)
                },
                D::transition_inputs,
                |_| ControlError::Closed,
            ),
            Backend::Worker {
                driver,
                state,
                dirty,
                closed,
                ..
            } => {
                if *closed {
                    return Err(ControlError::Closed);
                }
                let mut next = state.clone();
                apply(driver, state, &mut next)?;
                driver.validate_state(self.selection, &next)?;
                D::transition_inputs(state, &mut next);
                if next != *state {
                    *state = next;
                    *dirty = true;
                }
                Ok(())
            }
        }
    }
    pub(crate) fn update_state(
        &mut self,
        edit: impl FnOnce(&mut D::State) -> Result<(), ControlError>,
    ) -> Result<(), ControlError> {
        match &mut self.backend {
            Backend::Native(r) => r.update_state(edit),
            Backend::Hid { driver, runtime } => {
                if runtime.is_closed() {
                    return Err(ControlError::Closed);
                }
                let mut state = runtime.state().clone();
                edit(&mut state)?;
                driver.validate_state(self.selection, &state)?;
                runtime
                    .update(|s| {
                        *s = state;
                        Ok(())
                    })
                    .map_err(|_| ControlError::Closed)
            }
            Backend::Worker {
                driver,
                state,
                dirty,
                closed,
                ..
            } => {
                if *closed {
                    return Err(ControlError::Closed);
                }
                let mut next = state.clone();
                edit(&mut next)?;
                driver.validate_state(self.selection, &next)?;
                *state = next;
                *dirty = true;
                Ok(())
            }
        }
    }
    pub(crate) fn apply_digital(
        &mut self,
        update: gr_controller_contract::DigitalControlUpdate,
    ) -> Result<(), ControlError> {
        self.edit_inputs_with_driver(|driver, state| driver.apply_digital(state, update))
    }
    pub(crate) fn now(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_micros()).unwrap_or(u64::MAX)
    }
    pub(crate) fn host_output_cursor(&self) -> Result<HostOutputCursor, HostOutputReadError> {
        self.output_journal().map(Journal::cursor)
    }

    pub(crate) fn read_host_output(
        &self,
        cursor: HostOutputCursor,
        max_batch: usize,
    ) -> Result<HostOutputRead<D::HostCommand>, HostOutputReadError> {
        self.output_journal()?.read(cursor, max_batch)
    }

    fn output_journal(&self) -> Result<&Journal<D::HostCommand>, HostOutputReadError> {
        self.journal
            .as_ref()
            .ok_or(HostOutputReadError::Unsupported(self.selection.target))
    }

    /// Return whether this cycle received a host output report.
    pub(crate) fn service_hid(&mut self) -> Result<bool, ProviderError> {
        let now = self.now();
        let Backend::Hid { runtime, .. } = &mut self.backend else {
            return Ok(false);
        };
        let (events, error) = match runtime.service(now) {
            Ok(events) => (events, None),
            Err(error) => {
                if runtime.is_closed() && error != gr_hid::Error::Closed {
                    if let Some(journal) = &self.journal {
                        let reason = if matches!(
                            error,
                            gr_hid::Error::UncertainDelivery | gr_hid::Error::Deadline
                        ) {
                            StreamCloseReason::UncertainDelivery
                        } else {
                            StreamCloseReason::ProviderFailure
                        };
                        journal.close(reason);
                    }
                }
                (runtime.take_observations(), Some(error))
            }
        };
        let mut output = false;
        for event in events {
            output |= matches!(event, RawReverseEvent::HidOutput { .. });
            if self.observations.len() == 32 {
                self.observations.pop_front();
                self.dropped = self.dropped.saturating_add(1);
            }
            self.observations.push_back(event);
        }
        error.map_or(Ok(output), |e| Err(provider_error(e)))
    }
    pub(crate) fn commit(&mut self) -> Result<(), CommitError> {
        if let Backend::Worker {
            state,
            dirty,
            closed,
            bridge,
            ..
        } = &mut self.backend
        {
            if *closed {
                return Err(CommitError::Backend {
                    reason: "worker is closed".into(),
                });
            }
            if *dirty {
                if let Err(error) = bridge.update(state) {
                    if bridge.diagnostics().state == gr_realization_api::ProviderState::Failed {
                        *closed = true;
                        let _ = bridge.close();
                    }
                    return Err(CommitError::Backend {
                        reason: error.to_string(),
                    });
                }
                *dirty = false;
            }
            return Ok(());
        }
        if let Backend::Native(r) = &mut self.backend {
            return r.commit();
        }
        self.service_hid().map_err(|e| CommitError::Backend {
            reason: e.to_string(),
        })?;
        if self.is_dirty() {
            return Err(CommitError::Backend {
                reason: "HID input remains queued and retryable".into(),
            });
        }
        Ok(())
    }
    // Keep typed native failures distinct from retryable backpressure. Provider
    // diagnostics may retain an error while still reporting Open.
    pub(crate) fn fatal_native_write(&mut self) -> bool {
        match &mut self.backend {
            Backend::Native(runtime) => runtime.with_sink(|sink| sink.fatal_write),
            Backend::Hid { .. } | Backend::Worker { .. } => false,
        }
    }
    pub(crate) fn with_sink<R>(&mut self, operation: impl FnOnce(&mut Self) -> R) -> R {
        operation(self)
    }
    pub(crate) fn drain(
        &mut self,
        callback: &mut dyn FnMut(RawReverseEvent),
    ) -> Result<(), ProviderError> {
        if let Backend::Worker { bridge, closed, .. } = &mut self.backend {
            if *closed {
                return Err(ProviderError::Closed);
            }
            let result = (|| {
                for _ in 0..32 {
                    let Some(event) = bridge.output()? else {
                        break;
                    };
                    callback(event);
                }
                bridge.refresh_outputs()
            })();
            if result.is_err() {
                *closed = true;
                let _ = bridge.close();
            }
            return result;
        }
        if let Backend::Native(r) = &mut self.backend {
            if self.selection.target == gr_realization_api::RealizationTarget::LINUX_UINPUT {
                let result = r.with_sink(|sink| {
                    self.feedback.service(
                        sink,
                        D::RETRY_NATIVE_REPLIES,
                        self.journal.as_ref(),
                        &mut |event| {
                            if self.observations.len() == 32 {
                                self.observations.pop_front();
                                self.dropped = self.dropped.saturating_add(1);
                            }
                            self.observations.push_back(event);
                        },
                    )
                });
                if result.is_err() {
                    if let Some(journal) = &self.journal {
                        journal.close(StreamCloseReason::ProviderFailure);
                    }
                    r.close();
                }
                while let Some(event) = self.observations.pop_front() {
                    callback(event);
                }
                return result;
            }
            return r.with_sink(|sink| sink.drain(callback));
        }
        let result = self.service_hid().map(|_| ());
        while let Some(event) = self.observations.pop_front() {
            callback(event);
        }
        result
    }
    pub(crate) fn reply(&mut self, frame: ProviderFrame) -> Result<(), ProviderError> {
        match &mut self.backend {
            Backend::Native(r) => r.with_sink(|sink| sink.reply(frame)),
            Backend::Hid { .. } => Err(ProviderError::Unsupported {
                reason: "HID replies are owned by the protocol session".into(),
            }),
            Backend::Worker { .. } => Err(ProviderError::Unsupported {
                reason: "USB worker owns HID replies".into(),
            }),
        }
    }
    pub(crate) fn diagnostics(&mut self) -> gr_realization_api::ProviderDiagnostics {
        match &mut self.backend {
            Backend::Native(r) => r.with_sink(|s| s.diagnostics()),
            Backend::Hid { runtime, .. } => {
                let mut diagnostics = runtime.transport().diagnostics();
                if let Some(error) = runtime.cleanup_error() {
                    diagnostics.last_error = Some(format!("cleanup failed: {error}"));
                }
                diagnostics
            }
            Backend::Worker { bridge, .. } => bridge.diagnostics(),
        }
    }
    pub(crate) fn wants_write(&self) -> bool {
        match &self.backend {
            Backend::Native(r) => !r.is_closed() && self.feedback.pending(),
            Backend::Hid { runtime, .. } => runtime.wants_write(),
            Backend::Worker { .. } => false,
        }
    }
    pub(crate) fn next_service_in(&self) -> Option<Duration> {
        match &self.backend {
            Backend::Native(r) if r.is_closed() => None,
            Backend::Native(_) => Some(if self.feedback.pending() {
                Duration::ZERO
            } else {
                Duration::from_millis(4)
            }),
            Backend::Hid { runtime, .. } => runtime
                .deadline()
                .map(|at| Duration::from_micros(at.saturating_sub(self.now()))),
            Backend::Worker { closed, .. } => (!closed).then_some(Duration::from_millis(4)),
        }
    }
    pub(crate) fn optional_protocol(&self) -> Option<&D::Hid> {
        match &self.backend {
            Backend::Native(_) | Backend::Worker { .. } => None,
            Backend::Hid { runtime, .. } => Some(runtime.protocol()),
        }
    }
    pub(crate) fn readiness(&self) -> Option<gr_hid::Readiness> {
        match &self.backend {
            Backend::Native(r) if r.is_closed() => None,
            Backend::Native(_) => Some(gr_hid::Readiness::Poll),
            Backend::Hid { runtime, .. } => runtime.readiness(),
            Backend::Worker { closed, .. } => (!closed).then_some(gr_hid::Readiness::Poll),
        }
    }
    pub(crate) fn retained_outputs(
        &self,
    ) -> Result<<D::Hid as crate::retained::RetainedProtocol>::Outputs, ControlError>
    where
        D::Hid: crate::retained::RetainedProtocol,
    {
        use crate::retained::{OutputState, RetainedProtocol};
        let outputs = match &self.backend {
            Backend::Hid { runtime, .. } => Some(runtime.protocol().retained().clone()),
            Backend::Native(_)
                if self.selection.target == gr_realization_api::RealizationTarget::LINUX_UINPUT =>
            {
                Some(<D::Hid as RetainedProtocol>::Outputs::from_native(
                    self.feedback.playback,
                ))
            }
            Backend::Worker { bridge, .. } => bridge
                .retained_outputs()
                .and_then(<D::Hid as RetainedProtocol>::Outputs::from_worker),
            Backend::Native(_) => None,
        };
        outputs.ok_or(ControlError::UnavailableInRealization {
            selected_target: self.selection.target,
            available_in: gr_realization_api::RealizationTargetSet::new(&[
                gr_realization_api::RealizationTarget::LINUX_UINPUT,
                gr_realization_api::RealizationTarget::LINUX_UHID_USB,
                gr_realization_api::RealizationTarget::LINUX_UHID_BLUETOOTH,
            ]),
        })
    }
    pub(crate) fn dropped_observations(&self) -> u64 {
        self.dropped.saturating_add(match &self.backend {
            Backend::Native(_) => 0,
            Backend::Worker { bridge, .. } => bridge.dropped_output_events(),
            Backend::Hid { runtime, .. } => runtime.dropped_observations(),
        })
    }
    pub(crate) fn fail_output_journal(&self) {
        if let Some(journal) = &self.journal {
            journal.close(StreamCloseReason::ProviderFailure);
        }
    }

    pub(crate) fn close(&mut self) {
        let pending = match &self.backend {
            Backend::Hid { runtime, .. } => runtime.has_pending_reply(),
            _ => self.feedback.pending(),
        };
        self.feedback.clear();
        let cleanup_failed = match &mut self.backend {
            Backend::Native(runtime) => {
                let failed = runtime.with_sink(|sink| {
                    sink.close();
                    sink.close_error.is_some()
                });
                runtime.close();
                failed
            }
            Backend::Hid { runtime, .. } => runtime.close().is_err(),
            Backend::Worker { bridge, closed, .. } => {
                if !*closed {
                    *closed = true;
                    let _ = bridge.close();
                }
                false
            }
        };
        if let Some(journal) = &self.journal {
            journal.close(if pending {
                StreamCloseReason::UncertainDelivery
            } else if cleanup_failed {
                StreamCloseReason::ProviderFailure
            } else {
                StreamCloseReason::OrderlyClose
            });
        }
    }
}
fn edit_native_configuration<D: HidDriver>(
    runtime: &mut ControllerRuntime<D, ProviderSessionSink>,
    protocol: &mut D::Hid,
    edit_state: impl FnOnce(&mut D::State) -> Result<(), ControlError>,
    edit_protocol: impl FnOnce(&mut D::Hid) -> Result<(), gr_hid::Error>,
) -> Result<(), ControlError> {
    if runtime.is_closed() {
        return Err(ControlError::Closed);
    }
    let invalid = |_| ControlError::UnsupportedControl {
        control: "invalid protocol topology edit",
    };
    let mut state = runtime.state().clone();
    let mut next = protocol.clone();
    edit_state(&mut state)?;
    edit_protocol(&mut next).map_err(invalid)?;
    protocol.validate(&state).map_err(invalid)?;
    next.validate(&state).map_err(invalid)?;
    // Driver validation happens before runtime mutation. No provider I/O or
    // fallible work occurs between state acceptance and config installation.
    runtime.update_state(|s| {
        *s = state;
        Ok(())
    })?;
    *protocol = next;
    Ok(())
}

fn provider_error(error: gr_hid::Error) -> ProviderError {
    if error == gr_hid::Error::Closed {
        ProviderError::Closed
    } else {
        ProviderError::Read {
            reason: error.to_string(),
        }
    }
}

pub(crate) fn creation_identity() -> Result<[u8; 6], ProviderError> {
    // OS-backed entropy on every supported development platform, without
    // weakening the per-instance synthetic identity requirement.
    let mut entropy = [0; 6];
    getrandom::fill(&mut entropy).map_err(|error| ProviderError::Open {
        reason: format!("read OS identity entropy: {error}"),
    })?;
    read_identity(&mut &entropy[..])
}

/// Stable identity v1: FNV-1a 64-bit over a version prefix, family tag,
/// separator and key. Keep the input encoding and little-endian extraction
/// fixed for compatibility; this is not a cryptographic hash.
pub(crate) fn derived_identity(family_tag: &str, key: &[u8]) -> [u8; 6] {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in b"vg-identity-v1\0"
        .iter()
        .chain(family_tag.as_bytes())
        .chain(b"\0")
        .chain(key)
    {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let mut identity = [0; 6];
    identity.copy_from_slice(&hash.to_le_bytes()[..6]);
    identity[0] = (identity[0] & 0xfc) | 0x02;
    identity
}

// The session module is private; the already re-exported session type
// provides crate-internal access without changing the common module surface.
impl<D: HidDriver> ControllerSession<D> {
    pub(crate) fn derived_identity(family_tag: &str, key: &[u8]) -> [u8; 6] {
        derived_identity(family_tag, key)
    }
}

fn read_identity(source: &mut impl std::io::Read) -> Result<[u8; 6], ProviderError> {
    let mut identity = [0; 6];
    source
        .read_exact(&mut identity)
        .map_err(|error| ProviderError::Open {
            reason: format!("read OS identity entropy: {error}"),
        })?;
    identity[0] = (identity[0] & 0xfc) | 0x02;
    Ok(identity)
}

#[cfg(test)]
mod identity_tests {
    use super::*;
    #[test]
    fn injected_entropy_is_local_unicast_and_short_reads_fail() {
        assert_eq!(
            read_identity(&mut &[255, 1, 2, 3, 4, 5][..]).unwrap(),
            [254, 1, 2, 3, 4, 5]
        );
        assert!(read_identity(&mut &[1, 2][..]).is_err());
    }

    #[test]
    fn derived_identities_have_pinned_vectors_and_valid_flags() {
        use crate::{
            dualsense::DualSenseIdentity, dualshock4::DualShock4Identity,
            switch_pro::SwitchProIdentity,
        };

        let keys = ["", "com.example.app/player-1", "com.example.app/player-2"];
        let mut seen = std::collections::BTreeSet::new();
        let expected = [
            [18, 206, 92, 128, 95, 181],
            [106, 220, 39, 91, 196, 146],
            [30, 222, 39, 91, 196, 147],
        ];
        for (key, bytes) in keys.into_iter().zip(expected) {
            let identity = DualSenseIdentity::derive(key);
            assert_eq!(identity, DualSenseIdentity::derive(key.as_bytes()));
            assert_eq!(identity.bytes(), bytes);
            assert_eq!(DualSenseIdentity::from_bytes(bytes).unwrap(), identity);
            assert!(seen.insert(bytes));
        }
        let expected = [
            [154, 124, 178, 62, 254, 98],
            [6, 97, 125, 57, 152, 56],
            [238, 91, 125, 57, 152, 53],
        ];
        for (key, bytes) in keys.into_iter().zip(expected) {
            let identity = DualShock4Identity::derive(key);
            assert_eq!(identity, DualShock4Identity::derive(key.as_bytes()));
            assert_eq!(identity.bytes(), bytes);
            assert_eq!(DualShock4Identity::from_bytes(bytes).unwrap(), identity);
            assert!(seen.insert(bytes));
        }
        let expected = [
            [78, 212, 184, 92, 23, 88],
            [230, 214, 68, 66, 245, 222],
            [154, 216, 68, 66, 245, 223],
        ];
        for (key, bytes) in keys.into_iter().zip(expected) {
            let identity = SwitchProIdentity::derive(key);
            assert_eq!(identity, SwitchProIdentity::derive(key.as_bytes()));
            assert_eq!(identity.bytes(), bytes);
            assert_eq!(SwitchProIdentity::from_bytes(bytes).unwrap(), identity);
            assert!(seen.insert(bytes));
        }
    }
}

#[cfg(test)]
mod retained_tests;
