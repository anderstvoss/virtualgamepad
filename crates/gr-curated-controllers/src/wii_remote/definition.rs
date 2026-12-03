use super::RuntimeState;
use crate::common;
use crate::registry::{
    ControllerFamily, CreationOptionKind, CreationToggle, FamilyOperation, FamilyRealization,
    FamilySpec, PermissionClass, RealizationTier,
};
use gr_controller_contract::{
    AuxiliaryButtonInput, ControlError, ControllerSurface, DigitalControlUpdate, InputControlId,
    InputTopology, RealizationControllerDefinition, RealizationManifest, RealizationManifestEntry,
    RealizationValidationStatus, TargetAwareControllerDriver, TargetRestriction, TypedInput,
    construction::{ControllerSurfaceSpec, InputTopologySpec, TypedInputSpec},
};
use gr_realization_api::{
    ControllerId, ProviderFrame, ProviderRequirements, RealizationSelection, RealizationSessionId,
    RealizationTarget,
};

#[derive(Default)]
pub struct WiiRemoteDefinition;
pub(super) const BUTTONS: &[AuxiliaryButtonInput] = &[
    AuxiliaryButtonInput {
        id: InputControlId::new("left"),
        label: "Left",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("right"),
        label: "Right",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("up"),
        label: "Up",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("down"),
        label: "Down",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("plus"),
        label: "Plus",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("minus"),
        label: "Minus",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("one"),
        label: "One",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("two"),
        label: "Two",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("a"),
        label: "A",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("b"),
        label: "B",
    },
    AuxiliaryButtonInput {
        id: InputControlId::new("home"),
        label: "Home",
    },
];
static IR: &[TypedInput] = &[TypedInputSpec {
    id: InputControlId::new("ir"),
    title: "IR points",
    kind: super::ir_kind(),
}
.build()];
pub static TOPOLOGY: InputTopology = InputTopologySpec {
    auxiliary_buttons: BUTTONS,
    typed_inputs: IR,
    ..InputTopologySpec::from_descriptor(InputTopology::EMPTY)
}
.build();
static RESTRICTIONS: &[TargetRestriction] = &[
    TargetRestriction {
        feature: "Bluetooth radio pairing",
        reason: "UHID publishes the typed address as kernel uniq; it does not create a radio device or a pairing channel",
    },
    TargetRestriction {
        feature: "source-only compatibility model",
        reason: "synthetic descriptor; factory calibration, early Plus and Classic Pro identity remain No evidence",
    },
    TargetRestriction {
        feature: "speaker audio",
        reason: "speaker control, configuration and decoded data are journaled as source-model records; playback remains gated under D7 and ADR-0023",
    },
    TargetRestriction {
        feature: "early integrated Plus identity",
        reason: "No evidence: wii-early-plus-revision-gap",
    },
];
static NATIVE_OUTPUT_KINDS: &[gr_controller_contract::OutputKind] = &[
    gr_controller_contract::OutputKind::Rumble {
        motors: &[gr_controller_contract::MotorRole::Strong],
    },
    gr_controller_contract::OutputKind::PlayerIndicator { count: 4 },
];
static EVDEV_OUTPUT_KINDS: &[gr_controller_contract::OutputKind] =
    &[gr_controller_contract::OutputKind::Rumble {
        motors: &[
            gr_controller_contract::MotorRole::Strong,
            gr_controller_contract::MotorRole::Weak,
        ],
    }];
static EVDEV_RESTRICTIONS: &[TargetRestriction] = &[
    TargetRestriction {
        feature: "host-visible Bluetooth identity",
        reason: "uinput exposes a physical correlation path but has no unique-ID setter",
    },
    TargetRestriction {
        feature: "speaker controls",
        reason: "uinput has no HID output-report or addressed memory channel; speaker enable/mute and register acknowledgements are unavailable",
    },
    TargetRestriction {
        feature: "bus and fuzz",
        reason: "uinput provider declares BUS_USB and exposes no fuzz field; kernel consumer uses BUS_BLUETOOTH and nonzero fuzz",
    },
    TargetRestriction {
        feature: "IR visibility and blob metadata",
        reason: "evdev carries coordinates without explicit visibility/blob metadata; missing points retain the consumer sentinel (1023,1023), beyond advertised Y bounds",
    },
    TargetRestriction {
        feature: "LEDs and battery",
        reason: "uinput has no Wii LED-class or power_supply endpoint; accepted rumble channels collapse to the one native motor",
    },
    TargetRestriction {
        feature: "EEPROM and calibration",
        reason: "evdev has no addressed memory channel; imported EEPROM and extension calibration are available only through Bluetooth-bus UHID",
    },
    TargetRestriction {
        feature: "Classic Pro identity",
        reason: "No evidence: Classic Pro wire revision is unresolved; attach explicitly rejects",
    },
    common::FEEDBACK_RESTRICTION,
];
const fn surface(target: RealizationTarget, evdev: bool) -> ControllerSurface {
    ControllerSurfaceSpec {
        target,
        validation_status: RealizationValidationStatus::ResearchBacked,
        digital_controls: &[],
        axes: &[],
        outputs: if evdev {
            &common::CONVENTIONAL_RUMBLE
        } else {
            &[]
        },
        output_kinds: if evdev {
            EVDEV_OUTPUT_KINDS
        } else {
            NATIVE_OUTPUT_KINDS
        },
        restrictions: if evdev {
            EVDEV_RESTRICTIONS
        } else {
            RESTRICTIONS
        },
        input_topology: &super::topology::BASE,
    }
    .build()
}
pub static UINPUT: ControllerSurface = surface(RealizationTarget::LINUX_UINPUT, true);
pub static BLUETOOTH: ControllerSurface = surface(RealizationTarget::LINUX_UHID_BLUETOOTH, false);
impl RealizationControllerDefinition for WiiRemoteDefinition {
    fn controller_id(&self) -> ControllerId {
        gr_controller_wire::registry::WII_REMOTE.id
    }
    fn realization_manifest(&self) -> RealizationManifest {
        static ENTRIES: &[RealizationManifestEntry] = &[
            RealizationManifestEntry {
                target: RealizationTarget::LINUX_UINPUT,
                provider_requirements: ProviderRequirements {
                    requires_reverse_output: true,
                },
                audio_sidecar: None,
            },
            RealizationManifestEntry {
                target: RealizationTarget::LINUX_UHID_BLUETOOTH,
                provider_requirements: ProviderRequirements {
                    requires_reverse_output: true,
                },
                audio_sidecar: None,
            },
        ];
        RealizationManifest::new(ENTRIES)
    }
}
impl TargetAwareControllerDriver for WiiRemoteDefinition {
    type State = super::WiiRemoteInputs;
    type Frame = ProviderFrame;
    fn neutral_state(&self) -> Self::State {
        super::WiiRemoteInputs::default()
    }
    fn apply_digital(
        &self,
        _: &mut Self::State,
        _: DigitalControlUpdate,
    ) -> Result<(), ControlError> {
        Err(ControlError::UnsupportedControl {
            control: "use native Wii Remote buttons",
        })
    }
    fn validate_state(
        &self,
        selection: RealizationSelection,
        state: &Self::State,
    ) -> Result<(), ControlError> {
        if !matches!(
            selection.target,
            RealizationTarget::LINUX_UHID_BLUETOOTH | RealizationTarget::LINUX_UINPUT
        ) {
            return Err(common::unavailable(selection.target));
        }
        super::extensions::validate(state.extension())
    }
    fn encode(
        &self,
        selection: RealizationSelection,
        state: &Self::State,
    ) -> Result<ProviderFrame, ControlError> {
        self.validate_state(selection, state)?;
        Ok(super::realizations::frame(
            super::realizations::Role::Core,
            &RuntimeState {
                inputs: state.clone(),
                ..RuntimeState::default()
            },
        ))
    }
}
const WII_HID: &[RealizationTarget] = &[RealizationTarget::LINUX_UHID_BLUETOOTH];
const EVDEV: &[RealizationTarget] = &[RealizationTarget::LINUX_UINPUT];
impl ControllerFamily for WiiRemoteDefinition {
    const OUTPUT_KINDS: &'static [gr_controller_contract::OutputKind] = NATIVE_OUTPUT_KINDS;
    const SUBSYSTEMS: &'static [FamilyOperation] = &[FamilyOperation {
        name: "speaker_control",
        targets: WII_HID,
        detail: "Acknowledges speaker control and register writes; journals source-model speaker data. Playback is unavailable.",
    }];
    const PERSISTENT_RESOURCES: &'static [FamilyOperation] = &[FamilyOperation {
        name: "eeprom",
        targets: WII_HID,
        detail: "Caller-owned EEPROM and extension calibration, with explicit retain or discard after close.",
    }];
    const REFUSED_OPERATIONS: &'static [FamilyOperation] = &[
        FamilyOperation {
            name: "speaker_control",
            targets: EVDEV,
            detail: "Uinput has no HID output-report or addressed memory channel.",
        },
        FamilyOperation {
            name: "speaker_playback",
            targets: WII_HID,
            detail: "Speaker data is journaled; no audio endpoint or playback is provided.",
        },
        FamilyOperation {
            name: "eeprom",
            targets: EVDEV,
            detail: "Uinput has no addressed memory channel.",
        },
    ];
    const CREATION_TOGGLES: &'static [CreationToggle] = &[
        CreationToggle {
            name: "motionplus_passthrough_id_mirror",
            label: "Passthrough ID mirror (compat)",
            default: true,
            kind: CreationOptionKind::Compat,
            targets: WII_HID,
            fidelity: "Mirrors the active child ID at F6. F7 stays 0x02 without challenge readiness.",
        },
        CreationToggle {
            name: "motionplus_passthrough_calibration_copy",
            label: "Child calibration copy (compat)",
            default: true,
            kind: CreationOptionKind::Compat,
            targets: WII_HID,
            fidelity: "Exposes the exact imported child block at 0x40 during active passthrough.",
        },
        CreationToggle {
            name: "motionplus_activation_reattach_status",
            label: "Activation re-attach status (compat)",
            default: true,
            kind: CreationOptionKind::Compat,
            targets: WII_HID,
            fidelity: "Sends a status edge so consumers reselect reporting after MotionPlus activation.",
        },
        CreationToggle {
            name: "motionplus_inactive_id_external_style",
            label: "External-style inactive MotionPlus ID (compat)",
            default: false,
            kind: CreationOptionKind::Feature,
            targets: WII_HID,
            fidelity: "On TR, exposes the external-style inactive ID for Cemu activation.",
        },
    ];
    const SPEC: &'static FamilySpec = &gr_controller_wire::registry::WII_REMOTE;
    fn topology() -> &'static InputTopology {
        &super::topology::MAXIMUM
    }
    fn realizations() -> &'static [FamilyRealization] {
        static REALIZATIONS: &[FamilyRealization] = &[
            FamilyRealization::new(&UINPUT, RealizationTier::Generic, PermissionClass::Uinput),
            FamilyRealization::new(
                &BLUETOOTH,
                RealizationTier::NativeHid,
                PermissionClass::Uhid,
            ),
        ];
        REALIZATIONS
    }
    fn manifest() -> RealizationManifest {
        Self.realization_manifest()
    }
}

/// Instance configuration stays in the controller package, outside registry metadata.
pub(super) struct Configured {
    pub(super) options: super::Compat,
    pub(super) image: super::WiiEepromImage,
    pub(super) revision: super::WiiRemoteRevision,
    pub(super) role: super::realizations::Role,
    pub(super) provider: Option<std::sync::Arc<dyn gr_realization_api::NativeProviderFactory>>,
}
impl RealizationControllerDefinition for Configured {
    fn controller_id(&self) -> ControllerId {
        WiiRemoteDefinition.controller_id()
    }
    fn realization_manifest(&self) -> RealizationManifest {
        WiiRemoteDefinition.realization_manifest()
    }
}
impl TargetAwareControllerDriver for Configured {
    type State = RuntimeState;
    type Frame = ProviderFrame;
    fn neutral_state(&self) -> Self::State {
        RuntimeState::new(self.revision)
    }
    fn apply_digital(
        &self,
        state: &mut Self::State,
        update: DigitalControlUpdate,
    ) -> Result<(), ControlError> {
        WiiRemoteDefinition.apply_digital(&mut state.inputs, update)
    }
    fn validate_state(
        &self,
        selection: RealizationSelection,
        state: &Self::State,
    ) -> Result<(), ControlError> {
        if !state.revision.has_identity_evidence() {
            return Err(common::unavailable(selection.target));
        }
        WiiRemoteDefinition.validate_state(selection, &state.inputs)
    }
    fn encode(
        &self,
        selection: RealizationSelection,
        state: &Self::State,
    ) -> Result<ProviderFrame, ControlError> {
        self.validate_state(selection, state)?;
        Ok(super::realizations::frame(self.role, state))
    }
}
impl common::HidDriver for Configured {
    type HostCommand = super::WiiRemoteHostCommand;
    const JOURNAL_LIMITS: Option<crate::host_output::FamilyJournalLimits> =
        Some(crate::host_output::FamilyJournalLimits {
            records: 96,
            bytes: 8192,
            // 20 ADPCM bytes produce at most 40 i16 samples (80 bytes), stored
            // inline in the command. The envelope includes the command and HID
            // metadata; add the maximum 22 original wire bytes. Use the exact
            // target layout rather than guessing alignment or double-counting samples.
            record_bytes: std::mem::size_of::<
                crate::host_output::HostOutputCommand<super::WiiRemoteHostCommand>,
            >() + 22,
            batch: 24,
            hid_wire_bytes: 22,
        });

    fn attach_journal(
        protocol: &mut Self::Hid,
        journal: crate::host_output::Journal<Self::HostCommand>,
    ) {
        protocol.journal = Some(journal);
    }

    fn validate_input_edit(previous: &Self::State, next: &Self::State) -> Result<(), ControlError> {
        if next.revision() != previous.revision()
            || next.motion_plus_attached() != previous.motion_plus_attached()
            || std::mem::discriminant(next.extension())
                != std::mem::discriminant(previous.extension())
        {
            return Err(ControlError::UnsupportedControl {
                control: "native input edit cannot change Wii identity or attachment",
            });
        }
        if !next.motion_plus_attached
            && next.inputs.motion_plus != super::WiiMotionPlusInputs::default()
        {
            return Err(ControlError::UnsupportedControl {
                control: "MotionPlus input requires active attachment",
            });
        }
        Ok(())
    }

    type Hid = super::codec::WiiProtocol;
    fn neutralize_state(state: &mut Self::State) {
        state.neutralize();
    }
    fn open_native(
        &self,
        request: gr_realization_api::ProviderOpenRequest,
        _: &mut crate::ControllerAssociation,
    ) -> Result<Box<dyn gr_realization_api::NativeProviderSession>, gr_realization_api::ProviderError>
    {
        use gr_realization_api::NativeProviderFactory;
        match &self.provider {
            Some(factory) => factory.open(request),
            None => gr_provider_linux_uinput::LinuxUinputProvider.open(request),
        }
    }
    fn open_hid(
        &self,
        request: gr_realization_api::ProviderOpenRequest,
    ) -> Result<gr_provider_linux_uhid::HidTransport, gr_realization_api::ProviderError> {
        if let Some(provider) = &self.provider {
            let session = request.session;
            return Ok(gr_provider_linux_uhid::HidTransport::from_session(
                provider.open(request)?,
                session,
                [true, true, false],
            ));
        }
        gr_provider_linux_uhid::LinuxUhidProvider::for_target(
            RealizationTarget::LINUX_UHID_BLUETOOTH,
        )?
        .open_transport(request)
    }
    fn hid_protocol(&self, _: RealizationSessionId, _: [u8; 6]) -> Self::Hid {
        let mut protocol =
            super::codec::WiiProtocol::with_creation_options(self.image.clone(), self.options);
        protocol.state = RuntimeState::new(self.revision);
        protocol
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_input_driver_keeps_default_revision_core_frame_encoding() {
        let mut inputs = super::super::WiiRemoteInputs::default();
        inputs.set_button(super::super::WiiRemoteButton::A, true);
        inputs.set_accelerometer([17, 511, 1023]).unwrap();
        for target in [
            RealizationTarget::LINUX_UINPUT,
            RealizationTarget::LINUX_UHID_BLUETOOTH,
        ] {
            let selection = RealizationSelection {
                controller: WiiRemoteDefinition.controller_id(),
                target,
            };
            let runtime = RuntimeState {
                inputs: inputs.clone(),
                ..RuntimeState::default()
            };
            assert_eq!(
                WiiRemoteDefinition.encode(selection, &inputs).unwrap(),
                super::super::realizations::frame(super::super::realizations::Role::Core, &runtime)
            );
        }
    }
    #[test]
    fn family_has_exact_first_realizations_and_no_broker_profile() {
        let entry = crate::registry::FAMILIES
            .iter()
            .find(|f| f.id == WiiRemoteDefinition.controller_id())
            .unwrap();
        assert!(entry.spec.broker_tag.is_none());
        assert!(entry.spec.usb_profile.is_none());
        assert!(entry.spec.dummy_hcd_tag.is_none());
        assert_eq!(
            (entry.realizations)()
                .iter()
                .map(|r| r.surface.target())
                .collect::<Vec<_>>(),
            vec![
                RealizationTarget::LINUX_UINPUT,
                RealizationTarget::LINUX_UHID_BLUETOOTH
            ]
        );
        (entry.topology)().validate().unwrap();
        assert_eq!((entry.topology)().auxiliary_buttons().len(), 28);
        assert_eq!(
            (entry.topology)().typed_inputs()[0].kind(),
            super::super::ir_kind()
        );
    }
}
