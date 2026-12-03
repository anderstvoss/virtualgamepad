//! Owned Sony gamepad/contact composition. Live touch requires display isolation.
use crate::common;
use gr_controller_runtime::{
    ComponentFrame, ComponentId, ComponentOpen, CompoundIdentity, CompoundSession,
    CompoundSessionError,
};
use gr_realization_api::{
    EvdevEvent, EventReadiness, NativeAbsoluteAxis, NativeControllerRealization,
    NativeProviderFactory, NativeProviderSession, ProviderDiagnostics, ProviderError,
    ProviderFrame, ProviderOpenRequest, ProviderReverseEvent, ProviderReverseEventSink,
    ProviderState, RealizationSessionId,
};
use std::sync::Arc;

const GAMEPAD: ComponentId = ComponentId(0);
const TOUCH: ComponentId = ComponentId(1);

pub(crate) fn requests(
    mut request: ProviderOpenRequest,
) -> Result<[ProviderOpenRequest; 2], ProviderError> {
    let NativeControllerRealization::Evdev(ref mut spec) = request.realization else {
        return Err(ProviderError::Unsupported {
            reason: "Sony composition requires evdev".into(),
        });
    };
    let mut touch = spec.clone();
    if let Some(path) = spec.physical_path.as_mut() {
        path.push_str("/gamepad");
    }
    if let Some(path) = touch.physical_path.as_mut() {
        path.push_str("/touch");
    }
    // Pinned SDL's Linux native layout revision; not physical firmware evidence.
    spec.identity.version = 0x8111;
    spec.key_codes.retain(|code| !matches!(*code, 325 | 330));
    spec.absolute_axes.retain(|axis| axis.code < 47);
    touch.device_name = match (spec.identity.vendor_id, spec.identity.product_id) {
        (0x054c, 0x05c4) => "Virtual DS4 Touch Contacts",
        (0x054c, 0x0ce6) => "Virtual DualSense Touch Contacts",
        _ => {
            return Err(ProviderError::Unsupported {
                reason: "unknown Sony touch geometry".into(),
            });
        }
    }
    .into();
    if spec.identity.product_id == 0x0ce6 {
        // A companion is a generic touch device, not a second DualSense gamepad.
        // Keep association through creation-scoped phys/uniq, not a gamepad VID/PID.
        touch.identity = gr_realization_api::NativeDeviceIdentity {
            vendor_id: 0,
            product_id: 0,
            version: 1,
        };
    }
    touch.event_codes = vec![common::EV_KEY, common::EV_ABS];
    touch.key_codes.retain(|code| matches!(*code, 325 | 330));
    touch.force_feedback_codes.clear();
    touch.absolute_axes.retain(|axis| axis.code >= 47);
    touch.absolute_axes.extend([
        NativeAbsoluteAxis {
            code: 0,
            minimum: 0,
            maximum: 1919,
            flat: 0,
        },
        NativeAbsoluteAxis {
            code: 1,
            minimum: 0,
            maximum: 941,
            flat: 0,
        },
    ]);
    let mut companion = request.clone();
    companion.realization = NativeControllerRealization::Evdev(touch);
    companion.requirements = gr_realization_api::ProviderRequirements::default();
    Ok([request, companion])
}

pub(crate) fn association(
    identity: CompoundIdentity,
    request: &ProviderOpenRequest,
) -> Result<crate::ControllerAssociation, ProviderError> {
    let [gamepad, _] = requests(request.clone())?;
    let mut association = crate::ControllerAssociation::requested(&gamepad.realization);
    association.requested_physical_path = Some(identity.component(GAMEPAD).physical_path);
    association.requested_unique_id = Some(identity.component(GAMEPAD).unique_id);
    association.companions.push(crate::CompanionAssociation {
        role: "touch",
        requested_physical_path: Some(identity.component(TOUCH).physical_path),
        requested_unique_id: Some(identity.component(TOUCH).unique_id),
    });
    Ok(association)
}

pub(crate) fn open(
    identity: CompoundIdentity,
    request: ProviderOpenRequest,
    factory: Arc<dyn NativeProviderFactory>,
) -> Result<Box<dyn NativeProviderSession>, ProviderError> {
    let application_id = request.session;
    let [gamepad, touch] = requests(request)?;
    let compound = CompoundSession::open_associated(
        identity,
        vec![
            ComponentOpen {
                id: GAMEPAD,
                factory: Arc::clone(&factory),
                request: gamepad,
            },
            ComponentOpen {
                id: TOUCH,
                factory,
                request: touch,
            },
        ],
    )
    .map_err(|error| ProviderError::Open {
        reason: error.to_string(),
    })?;
    Ok(Box::new(Session {
        compound,
        application_id,
        sequence: 0,
    }))
}

pub(crate) fn split(events: Vec<EvdevEvent>) -> [ComponentFrame; 2] {
    let mut gamepad = Vec::new();
    let mut touch = Vec::new();
    let mut contacts = [[-1, 0, 0]; 2];
    let mut slot = 0;
    for event in events {
        match (event.event_type, event.code) {
            (common::EV_ABS, 47) => {
                slot = usize::try_from(event.value).unwrap_or(2);
                touch.push(event);
            }
            (common::EV_ABS, code @ (53 | 54 | 57)) => {
                if let Some(contact) = contacts.get_mut(slot) {
                    contact[match code {
                        57 => 0,
                        53 => 1,
                        _ => 2,
                    }] = event.value;
                }
                touch.push(event);
            }
            (common::EV_KEY, 325 | 330) => touch.push(event),
            (common::EV_SYN, common::SYN_REPORT) => {}
            _ => gamepad.push(event),
        }
    }
    // Legacy coordinates represent the first active contact, never the gamepad stick.
    if let Some(contact) = contacts.iter().find(|contact| contact[0] >= 0) {
        for (code, value) in [(0, contact[1]), (1, contact[2])] {
            touch.push(EvdevEvent {
                event_type: common::EV_ABS,
                code,
                value,
            });
        }
    }
    for events in [&mut gamepad, &mut touch] {
        events.push(EvdevEvent {
            event_type: common::EV_SYN,
            code: common::SYN_REPORT,
            value: 0,
        });
    }
    [
        ComponentFrame {
            component: GAMEPAD,
            frame: ProviderFrame::Evdev(gamepad),
        },
        ComponentFrame {
            component: TOUCH,
            frame: ProviderFrame::Evdev(touch),
        },
    ]
}
fn error(error: CompoundSessionError) -> ProviderError {
    match error {
        CompoundSessionError::Provider { source, .. } => source,
        CompoundSessionError::Closed => ProviderError::Closed,
        other => ProviderError::Unsupported {
            reason: other.to_string(),
        },
    }
}
struct Session {
    compound: CompoundSession,
    application_id: RealizationSessionId,
    sequence: u64,
}
impl NativeProviderSession for Session {
    fn send(&mut self, frame: ProviderFrame) -> Result<(), ProviderError> {
        match frame {
            ProviderFrame::Evdev(events) => self.compound.send(&split(events)).map_err(error),
            reply @ (ProviderFrame::ForceFeedbackUploadReply { .. }
            | ProviderFrame::ForceFeedbackEraseReply { .. }) => {
                self.compound.reply(GAMEPAD, reply).map_err(error)
            }
            _ => Err(ProviderError::Unsupported {
                reason: "Sony evdev accepts input snapshots and conventional feedback completions"
                    .into(),
            }),
        }
    }
    fn drain_reverse_events(
        &mut self,
        sink: &mut dyn ProviderReverseEventSink,
    ) -> Result<(), ProviderError> {
        let mut unexpected = false;
        let result = self
            .compound
            .drain_reverse(&mut |component, event| {
                if component == GAMEPAD {
                    sink.push(ProviderReverseEvent {
                        session: self.application_id,
                        sequence: self.sequence,
                        event,
                    });
                    self.sequence = self.sequence.wrapping_add(1);
                } else {
                    unexpected = true;
                }
            })
            .map_err(error);
        result?;
        if unexpected {
            return Err(ProviderError::Read {
                reason: "unexpected output on Sony contact-only companion".into(),
            });
        }
        Ok(())
    }
    fn readiness(&self) -> EventReadiness {
        EventReadiness::AlwaysPoll
    }
    fn diagnostics(&self) -> ProviderDiagnostics {
        let diagnostics = self.compound.diagnostics();
        let mut result = ProviderDiagnostics {
            state: if diagnostics.closed {
                ProviderState::Closed
            } else {
                ProviderState::Open
            },
            frames_sent: 0,
            reverse_events_drained: 0,
            write_failures: 0,
            lifecycle_events: 0,
            dropped_writes: 0,
            last_dropped_write: None,
            last_error: None,
        };
        for component in diagnostics.components {
            result.frames_sent += component.provider.frames_sent;
            result.reverse_events_drained += component.provider.reverse_events_drained;
            result.write_failures += component.provider.write_failures;
            result.lifecycle_events += component.provider.lifecycle_events;
            result.dropped_writes = result
                .dropped_writes
                .saturating_add(component.provider.dropped_writes);
            if component.provider.last_error.is_some() {
                result.last_error = component.provider.last_error;
            }
        }
        result
    }
    fn close(&mut self) -> Result<(), ProviderError> {
        let diagnostics = self.compound.close();
        if let Some(reason) = diagnostics
            .components
            .into_iter()
            .find_map(|component| component.last_close_error)
        {
            return Err(ProviderError::Write { reason });
        }
        Ok(())
    }
}

fn prepare_lab_components(
    identity: CompoundIdentity,
    request: ProviderOpenRequest,
    paths: &[String; 2],
) -> Result<([ProviderOpenRequest; 2], crate::ControllerAssociation), ProviderError> {
    let mut prepared = requests(request)?;
    for (request, path) in prepared.iter_mut().zip(paths) {
        let NativeControllerRealization::Evdev(spec) = &mut request.realization else {
            unreachable!("Sony requests are evdev");
        };
        spec.physical_path = Some(path.clone());
    }
    let mut association = crate::ControllerAssociation::requested(&prepared[0].realization);
    association.requested_unique_id = Some(identity.component(GAMEPAD).unique_id);
    association.companions.push(crate::CompanionAssociation {
        role: "touch",
        requested_physical_path: Some(paths[1].clone()),
        requested_unique_id: Some(identity.component(TOUCH).unique_id),
    });
    Ok((prepared, association))
}

fn open_lab_components(
    identity: CompoundIdentity,
    prepared: [ProviderOpenRequest; 2],
    factory: &Arc<dyn NativeProviderFactory>,
) -> Result<Box<dyn NativeProviderSession>, ProviderError> {
    let application_id = prepared[0].session;
    let compound = CompoundSession::open_associated_prepared_evdev(
        identity,
        prepared
            .into_iter()
            .zip([GAMEPAD, TOUCH])
            .map(|(request, id)| ComponentOpen {
                id,
                factory: Arc::clone(factory),
                request,
            })
            .collect(),
    )
    .map_err(|error| ProviderError::Open {
        reason: error.to_string(),
    })?;
    Ok(Box::new(Session {
        compound,
        application_id,
        sequence: 0,
    }))
}

pub(crate) fn open_native(
    request: gr_realization_api::ProviderOpenRequest,
    association: &mut crate::ControllerAssociation,
) -> Result<Box<dyn gr_realization_api::NativeProviderSession>, ProviderError> {
    use std::io::Read;
    if request.selection.target != gr_realization_api::RealizationTarget::LINUX_UINPUT {
        return gr_realization_api::NativeProviderFactory::open(
            &gr_provider_linux_dummy_hcd::LinuxDummyHcdProvider,
            request,
        );
    }
    let mut creation = [0; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut entropy| entropy.read_exact(&mut creation))
        .map_err(|error| ProviderError::Open {
            reason: error.to_string(),
        })?;
    let identity = gr_controller_runtime::CompoundIdentity {
        logical: creation,
        creation,
    };
    if let Some(paths) = common::input_lab_uinput_labels(
        request.selection.controller.as_str(),
        common::input_lab_enabled(),
    )? {
        let (prepared, lab_association) = prepare_lab_components(identity, request, &paths)?;
        let factory: Arc<dyn NativeProviderFactory> =
            Arc::new(gr_provider_linux_uinput::LinuxUinputProvider);
        let session = open_lab_components(identity, prepared, &factory)?;
        *association = lab_association;
        return Ok(session);
    }
    *association = self::association(identity, &request)?;
    open(
        identity,
        request,
        std::sync::Arc::new(gr_provider_linux_uinput::LinuxUinputProvider),
    )
}

#[cfg(test)]
mod lab_tests {
    use super::*;
    use gr_realization_api::{
        ControllerId, ProviderRequirements, RealizationSelection, RealizationTarget,
    };

    fn request(product: u16) -> ProviderOpenRequest {
        let mut realization = crate::dualsense::realization();
        let NativeControllerRealization::Evdev(spec) = &mut realization else {
            panic!("evdev");
        };
        // Synthetic Sony-shape requests exercise both touch identity policies.
        spec.identity.product_id = product;
        spec.physical_path = Some("synthetic-input".into());
        ProviderOpenRequest {
            session: RealizationSessionId(7),
            requirements: ProviderRequirements::default(),
            selection: RealizationSelection {
                controller: ControllerId::new("test.sony-lab"),
                target: RealizationTarget::LINUX_UINPUT,
            },
            realization,
        }
    }

    #[test]
    fn lab_components_preserve_controls_and_exact_association_for_both_sony_shapes() {
        for product in [0x0ce6, 0x05c4] {
            let identity = CompoundIdentity {
                logical: [7; 16],
                creation: [8; 16],
            };
            let paths = [
                "virtualgamepad/input-lab/uinput/dualsense/p2a-i0".to_owned(),
                "virtualgamepad/input-lab/uinput/dualsense/p2a-i1".to_owned(),
            ];
            let original = requests(request(product)).unwrap();
            let (prepared, association) =
                prepare_lab_components(identity, request(product), &paths).unwrap();
            assert_eq!(
                association.requested_physical_path.as_deref(),
                Some(paths[0].as_str())
            );
            assert_eq!(
                association.companions[0].requested_physical_path.as_deref(),
                Some(paths[1].as_str())
            );
            assert_eq!(
                association.requested_unique_id,
                Some(identity.component(GAMEPAD).unique_id)
            );
            for (index, (actual, expected)) in prepared.iter().zip(&original).enumerate() {
                let (
                    NativeControllerRealization::Evdev(actual),
                    NativeControllerRealization::Evdev(expected),
                ) = (&actual.realization, &expected.realization)
                else {
                    panic!("evdev");
                };
                assert_eq!(actual.physical_path.as_deref(), Some(paths[index].as_str()));
                assert_eq!(actual.key_codes, expected.key_codes);
                assert_eq!(actual.event_codes, expected.event_codes);
                assert_eq!(actual.absolute_axes, expected.absolute_axes);
                assert_eq!(actual.force_feedback_codes, expected.force_feedback_codes);
                assert_eq!(actual.identity, expected.identity);
            }
        }
    }
}
