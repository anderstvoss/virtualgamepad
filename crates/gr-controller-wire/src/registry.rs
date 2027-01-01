//! Reviewed family metadata, shared below the broker/controller dependency boundary.
use gr_audio_contract::AudioChannel;
pub use gr_realization_api::ControllerId;

/// Functional composite USB specification; never accepted from an application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsbProfileSpec {
    pub device: [u8; 18],
    pub numbered_reports: bool,
    pub report: &'static [u8],
    pub product_name: &'static str,
    pub playback: &'static [AudioChannel],
    pub microphone: &'static [AudioChannel],
}
#[derive(Debug, Clone, Copy)]
pub struct FamilySpec {
    pub id: ControllerId,
    pub worker_name: &'static str,
    pub broker_tag: Option<u8>,
    pub dummy_hcd_tag: Option<u8>,
    pub dummy_hcd_report_length: Option<usize>,
    pub usb_profile: Option<UsbProfileSpec>,
}
const fn usb(
    vendor: u16,
    product: u16,
    report: &'static [u8],
    product_name: &'static str,
    playback: &'static [AudioChannel],
    microphone: &'static [AudioChannel],
    numbered_reports: bool,
) -> UsbProfileSpec {
    let [vl, vh] = vendor.to_le_bytes();
    let [pl, ph] = product.to_le_bytes();
    UsbProfileSpec {
        numbered_reports,
        device: [
            18, 1, 0, 2, 0xef, 2, 1, 64, vl, vh, pl, ph, 0, 1, 1, 2, 0, 1,
        ],
        report,
        product_name,
        playback,
        microphone,
    }
}
use AudioChannel::{
    AudibleLeft, AudibleRight, HapticLeft, HapticRight, Microphone, MicrophoneLeft, MicrophoneRight,
};
pub const DUALSENSE: FamilySpec = FamilySpec {
    id: ControllerId::new("virtualgamepad.dualsense"),
    worker_name: "dualsense",
    broker_tag: Some(1),
    dummy_hcd_tag: Some(1),
    dummy_hcd_report_length: Some(64),
    usb_profile: Some(usb(
        0x054c,
        0x0ce6,
        crate::dualsense::USB_DESCRIPTOR,
        "Virtualgamepad DualSense emulated audio",
        &[AudibleLeft, AudibleRight, HapticLeft, HapticRight],
        &[MicrophoneLeft, MicrophoneRight],
        true,
    )),
};
pub const DUALSHOCK4: FamilySpec = FamilySpec {
    id: ControllerId::new("virtualgamepad.dualshock4"),
    worker_name: "dualshock4",
    broker_tag: Some(2),
    dummy_hcd_tag: Some(2),
    dummy_hcd_report_length: Some(64),
    usb_profile: Some(usb(
        0x054c,
        0x05c4,
        crate::DUALSHOCK4_USB_DESCRIPTOR,
        "Virtualgamepad DS4 emulated audio",
        &[AudibleLeft, AudibleRight],
        &[Microphone],
        true,
    )),
};
pub const SWITCH_PRO: FamilySpec = FamilySpec {
    id: ControllerId::new("virtualgamepad.switch-pro"),
    worker_name: "switch-pro",
    broker_tag: None,
    dummy_hcd_tag: Some(3),
    dummy_hcd_report_length: Some(64),
    usb_profile: None,
};
pub const XBOX360: FamilySpec = FamilySpec {
    id: ControllerId::new("virtualgamepad.xbox360"),
    worker_name: "xbox360",
    broker_tag: Some(3),
    dummy_hcd_tag: Some(4),
    dummy_hcd_report_length: Some(9),
    usb_profile: Some(usb(
        crate::STANDARD_GAMEPAD_VIRTUAL_IDENTITY.0,
        crate::STANDARD_GAMEPAD_VIRTUAL_IDENTITY.1,
        crate::STANDARD_GAMEPAD_DESCRIPTOR,
        "Virtualgamepad Xbox 360 HID emulated audio",
        &[AudibleLeft, AudibleRight],
        &[Microphone],
        false,
    )),
};
/// Wii has no broker/audio/gadget profile; bus-5 UHID and uinput only.
pub const WII_REMOTE: FamilySpec = FamilySpec {
    id: ControllerId::new("virtualgamepad.wii-remote"),
    worker_name: "wii-remote",
    broker_tag: None,
    dummy_hcd_tag: None,
    dummy_hcd_report_length: None,
    usb_profile: None,
};
/// Wired Steam has no broker, gadget or USB/IP profile.
pub const STEAM_CONTROLLER_2026: FamilySpec = FamilySpec {
    id: ControllerId::new("virtualgamepad.steam-controller-2026"),
    worker_name: "steam-controller-2026",
    broker_tag: None,
    dummy_hcd_tag: None,
    dummy_hcd_report_length: None,
    usb_profile: None,
};
/// Xbox Series uses local evdev only and has no worker or USB transport.
pub const XBOX_SERIES: FamilySpec = FamilySpec {
    id: ControllerId::new("virtualgamepad.xbox-series"),
    worker_name: "xbox-series",
    broker_tag: None,
    dummy_hcd_tag: None,
    dummy_hcd_report_length: None,
    usb_profile: None,
};
/// One source list for metadata and typed implementation dispatch. The callback
/// expands only at compile time; this is not a runtime registration interface.
#[macro_export]
macro_rules! compiled_families {
    ($callback:ident) => {
        $callback! {
            (dualsense, DualSenseDefinition, DUALSENSE, [DualSense]),
            (dualshock4, DualShock4Definition, DUALSHOCK4, [DualShock4]),
            (switch_pro, SwitchProDefinition, SWITCH_PRO, []),
            (xbox360, Xbox360Definition, XBOX360, [Xbox360]),
            (xbox_series, XboxSeriesDefinition, XBOX_SERIES, []),
            (wii_remote, WiiRemoteDefinition, WII_REMOTE, []),
            (steam_controller_2026, SteamController2026Definition, STEAM_CONTROLLER_2026, []),
        }
    };
}
macro_rules! metadata {
    ($(($module:ident, $definition:ident, $spec:ident, [$($variant:ident)?]),)*) => {
        pub static FAMILIES: &[FamilySpec] = &[$($spec,)*];
    };
}
crate::compiled_families!(metadata);

pub mod ids {
    use super::ControllerId;
    macro_rules! constants {
        ($(($module:ident, $definition:ident, $spec:ident, [$($variant:ident)?]),)*) => { $(pub const $spec: ControllerId = super::$spec.id;)* };
    }
    crate::compiled_families!(constants);
}
/// Look up only a compiled family; never constructs caller-defined profiles.
#[must_use]
pub fn find(id: ControllerId) -> Option<&'static FamilySpec> {
    FAMILIES.iter().find(|family| family.id == id)
}

/// Resolve an installed worker name only when the family declares audio.
#[must_use]
pub fn worker_id(name: &str) -> Option<ControllerId> {
    FAMILIES
        .iter()
        .find(|family| {
            family.worker_name == name
                && family.usb_profile.is_some()
                && family.broker_tag.is_some()
        })
        .map(|family| family.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_audio_contract::{AudioChannel, PcmFormat};
    use std::collections::HashSet;

    /// The compiled family list, expanded from the same macro as `FAMILIES`.
    macro_rules! expected_ids {
        ($(($module:ident, $definition:ident, $spec:ident, [$($variant:ident)?]),)*) => {
            const EXPECTED_IDS: &[ControllerId] = &[$($spec.id),*];
        };
    }
    crate::compiled_families!(expected_ids);

    #[test]
    fn compiled_family_list_keeps_its_exact_public_ids() {
        let exact = [
            ControllerId::new("virtualgamepad.dualsense"),
            ControllerId::new("virtualgamepad.dualshock4"),
            ControllerId::new("virtualgamepad.switch-pro"),
            ControllerId::new("virtualgamepad.xbox360"),
            ControllerId::new("virtualgamepad.xbox-series"),
            ControllerId::new("virtualgamepad.wii-remote"),
            ControllerId::new("virtualgamepad.steam-controller-2026"),
        ];
        assert_eq!(EXPECTED_IDS, &exact[..]);
        assert_eq!(FAMILIES.len(), exact.len());
        for (family, expected) in FAMILIES.iter().zip(EXPECTED_IDS) {
            assert_eq!(family.id, *expected);
        }
        let constants = [
            ids::DUALSENSE,
            ids::DUALSHOCK4,
            ids::SWITCH_PRO,
            ids::XBOX360,
            ids::XBOX_SERIES,
            ids::WII_REMOTE,
            ids::STEAM_CONTROLLER_2026,
        ];
        assert_eq!(&constants[..], EXPECTED_IDS);
    }

    #[test]
    fn family_ids_and_worker_names_are_unique_and_non_empty() {
        let mut seen_ids = HashSet::new();
        let mut seen_workers = HashSet::new();
        for family in FAMILIES {
            assert!(
                seen_ids.insert(family.id),
                "duplicate family id {}",
                family.id
            );
            assert!(
                !family.worker_name.is_empty(),
                "empty worker name for {}",
                family.id
            );
            assert!(
                seen_workers.insert(family.worker_name),
                "duplicate worker name {}",
                family.worker_name
            );
        }
    }

    #[test]
    fn find_returns_the_compiled_entry_and_rejects_unknown_ids() {
        for family in FAMILIES {
            let found = find(family.id).expect("compiled family is findable");
            assert!(std::ptr::eq(found, family));
        }
        assert!(find(ControllerId::new("test.unknown")).is_none());
        assert!(find(ControllerId::new("")).is_none());
    }

    #[test]
    fn worker_lookup_resolves_only_audio_capable_families() {
        for family in FAMILIES {
            let audio_capable = family.broker_tag.is_some() && family.usb_profile.is_some();
            assert_eq!(
                worker_id(family.worker_name),
                audio_capable.then_some(family.id),
                "worker lookup for {}",
                family.id
            );
        }
        assert_eq!(worker_id(""), None);
        assert_eq!(worker_id("test.unknown"), None);
    }

    #[test]
    fn broker_tags_are_unique_and_paired_with_usb_profiles() {
        let mut tags = HashSet::new();
        for family in FAMILIES {
            match family.broker_tag {
                Some(tag) => {
                    assert_ne!(tag, 0, "broker tag 0 is not a compiled profile");
                    assert!(
                        tags.insert(tag),
                        "duplicate broker tag {tag} for {}",
                        family.id
                    );
                    assert!(
                        family.usb_profile.is_some(),
                        "broker family {} has no USB audio profile",
                        family.id
                    );
                }
                None => assert!(
                    family.usb_profile.is_none(),
                    "USB audio profile {} has no broker tag",
                    family.id
                ),
            }
        }
        assert_eq!(tags.len(), 3);
    }

    #[test]
    fn broker_tags_keep_their_wire_values() {
        for (id, tag) in [(ids::DUALSENSE, 1), (ids::DUALSHOCK4, 2), (ids::XBOX360, 3)] {
            assert_eq!(
                find(id).expect("compiled family").broker_tag,
                Some(tag),
                "broker tag for {id}"
            );
        }
    }

    #[test]
    fn dummy_hcd_tags_and_report_lengths_stay_paired_and_unique() {
        let mut tags = HashSet::new();
        for family in FAMILIES {
            match (family.dummy_hcd_tag, family.dummy_hcd_report_length) {
                (Some(tag), Some(length)) => {
                    assert_ne!(tag, 0, "dummy_hcd tag 0 for {}", family.id);
                    assert!(
                        tags.insert(tag),
                        "duplicate dummy_hcd tag {tag} for {}",
                        family.id
                    );
                    assert!(length > 0, "zero report length for {}", family.id);
                }
                (None, None) => {}
                (tag, length) => panic!(
                    "dummy_hcd tag/length disagree for {}: {tag:?}/{length:?}",
                    family.id
                ),
            }
        }
        assert_eq!(tags.len(), 4);
    }

    #[test]
    fn dummy_hcd_wire_tags_and_report_lengths_are_exact() {
        for (id, tag, length) in [
            (ids::DUALSENSE, 1, 64),
            (ids::DUALSHOCK4, 2, 64),
            (ids::SWITCH_PRO, 3, 64),
            (ids::XBOX360, 4, 9),
        ] {
            let family = find(id).expect("compiled family");
            assert_eq!(
                (family.dummy_hcd_tag, family.dummy_hcd_report_length),
                (Some(tag), Some(length)),
                "dummy_hcd metadata for {id}"
            );
        }
        for id in [
            ids::WII_REMOTE,
            ids::STEAM_CONTROLLER_2026,
            ids::XBOX_SERIES,
        ] {
            let family = find(id).expect("compiled family");
            assert_eq!(family.dummy_hcd_tag, None, "dummy_hcd tag for {id}");
            assert_eq!(
                family.dummy_hcd_report_length, None,
                "dummy_hcd report length for {id}"
            );
        }
    }

    #[test]
    fn usb_profiles_fit_the_usbip_device_and_audio_descriptors() {
        for family in FAMILIES {
            let Some(usb) = &family.usb_profile else {
                continue;
            };
            assert_eq!(usb.device.len(), 18, "device descriptor for {}", family.id);
            assert_eq!(usb.device[0], 18);
            assert_eq!(usb.device[1], 1);
            assert_eq!(
                usb.device[14], 1,
                "iManufacturer must select the fixed vendor string for {}",
                family.id
            );
            assert_eq!(
                usb.device[15], 2,
                "iProduct must select the compiled product name for {}",
                family.id
            );
            assert_eq!(
                usb.device[16], 0,
                "static profile must not expose a session serial for {}",
                family.id
            );
            assert_eq!(
                usb.device[17], 1,
                "exactly one configuration for {}",
                family.id
            );
            assert!(!usb.report.is_empty(), "empty report for {}", family.id);
            assert!(
                u16::try_from(usb.report.len()).is_ok(),
                "report descriptor exceeds the configuration length field for {}",
                family.id
            );
            assert!(
                !usb.product_name.is_empty(),
                "empty product name for {}",
                family.id
            );
            assert!(
                usb.product_name.encode_utf16().count() <= 126,
                "product name exceeds the USB string descriptor length byte for {}",
                family.id
            );
            assert!(
                PcmFormat::new(48_000, usb.playback).is_ok(),
                "playback layout is not a valid PCM layout for {}",
                family.id
            );
            assert!(
                PcmFormat::new(48_000, usb.microphone).is_ok(),
                "microphone layout is not a valid PCM layout for {}",
                family.id
            );
            assert!(!usb.playback.is_empty(), "no playback for {}", family.id);
            assert!(
                !usb.microphone.is_empty(),
                "no microphone for {}",
                family.id
            );
        }
    }

    #[test]
    fn audio_channel_layouts_keep_their_exact_semantic_order() {
        use AudioChannel::{
            AudibleLeft, AudibleRight, HapticLeft, HapticRight, Microphone, MicrophoneLeft,
            MicrophoneRight,
        };

        let cases: [(ControllerId, &[AudioChannel], &[AudioChannel]); 3] = [
            (
                ids::DUALSENSE,
                &[AudibleLeft, AudibleRight, HapticLeft, HapticRight],
                &[MicrophoneLeft, MicrophoneRight],
            ),
            (ids::DUALSHOCK4, &[AudibleLeft, AudibleRight], &[Microphone]),
            (ids::XBOX360, &[AudibleLeft, AudibleRight], &[Microphone]),
        ];
        for (id, playback, microphone) in cases {
            let usb = find(id)
                .expect("compiled family")
                .usb_profile
                .as_ref()
                .expect("audio family has a USB profile");
            assert_eq!(usb.playback, playback, "playback channels for {id}");
            assert_eq!(usb.microphone, microphone, "microphone channels for {id}");
        }
    }

    #[test]
    fn usb_profiles_select_the_reviewed_descriptors_and_identities() {
        let dualsense = find(ids::DUALSENSE)
            .expect("compiled family")
            .usb_profile
            .as_ref()
            .expect("audio family has a USB profile");
        assert_eq!(dualsense.report, crate::dualsense::USB_DESCRIPTOR);
        assert_eq!(&dualsense.device[8..12], &[0x4c, 0x05, 0xe6, 0x0c]);

        let dualshock4 = find(ids::DUALSHOCK4)
            .expect("compiled family")
            .usb_profile
            .as_ref()
            .expect("audio family has a USB profile");
        assert_eq!(dualshock4.report, crate::DUALSHOCK4_USB_DESCRIPTOR);

        let xbox360 = find(ids::XBOX360)
            .expect("compiled family")
            .usb_profile
            .as_ref()
            .expect("audio family has a USB profile");
        assert_eq!(xbox360.report, crate::STANDARD_GAMEPAD_DESCRIPTOR);
        assert_eq!(
            &xbox360.device[8..12],
            &[0, 0, 0, 0],
            "standard HID identity must not select a vendor-native decoder"
        );
        assert_eq!(crate::STANDARD_GAMEPAD_VIRTUAL_IDENTITY, (0, 0));
    }

    #[test]
    fn numbered_reports_match_the_supported_hid_protocols() {
        for (id, numbered) in [
            (ids::DUALSENSE, true),
            (ids::DUALSHOCK4, true),
            (ids::XBOX360, false),
        ] {
            let usb = find(id)
                .expect("compiled family")
                .usb_profile
                .as_ref()
                .expect("audio family has a USB profile");
            assert_eq!(usb.numbered_reports, numbered, "numbered reports for {id}");
        }
    }
}
