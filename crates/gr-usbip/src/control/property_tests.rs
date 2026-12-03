//! Property tests for the control-request handler.
//!
//! The properties below are derived from:
//! - USB 2.0 chapter 9 control-transfer framing (direction, `wLength`, and the
//!   data-stage rules);
//! - the handler's own documented contract in `ControlState::handle` and the
//!   worker's one-completion-per-setup-packet usage;
//! - the compiled profile descriptors in `crate::profile`, which are the only
//!   profiles this worker serves.
use super::*;
use crate::profile::ids;
use proptest::prelude::*;

/// Every compiled family that declares a USB profile, in both the static and
/// session-serial forms (the latter changes string index 3 and `iSerialNumber`).
fn usb_profiles() -> Vec<Profile> {
    let mut profiles = Vec::new();
    for id in [ids::DUALSENSE, ids::DUALSHOCK4, ids::XBOX360] {
        let spec = crate::profile::spec(id).unwrap();
        profiles.push(Profile::new(spec));
        profiles.push(Profile::for_session(spec, "prop-lab", 7).unwrap());
    }
    profiles
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StateSnapshot {
    configuration: u8,
    alternate: [u8; 4],
}

impl StateSnapshot {
    fn of(state: &ControlState) -> Self {
        Self {
            configuration: state.configuration,
            alternate: state.alternate,
        }
    }
}

fn setup_length(setup: [u8; 8]) -> usize {
    usize::from(u16::from_le_bytes([setup[6], setup[7]]))
}

fn with_length(setup: [u8; 8], length: u16) -> [u8; 8] {
    let [low, high] = length.to_le_bytes();
    [
        setup[0], setup[1], setup[2], setup[3], setup[4], setup[5], low, high,
    ]
}

fn prefix(bytes: &[u8], length: u16) -> Vec<u8> {
    bytes[..bytes.len().min(usize::from(length))].to_vec()
}

/// Properties every call must satisfy, independent of which request matched.
fn assert_transfer_framing(setup: [u8; 8], payload: &[u8], completion: &Completion) {
    let input = setup[0] & 0x80 != 0;
    let length = setup_length(setup);
    // USB control transfers: an IN request has no OUT data stage, and an OUT
    // request's data stage must carry exactly `wLength` bytes.
    let malformed = if input {
        !payload.is_empty()
    } else {
        payload.len() != length
    };
    if malformed {
        assert_eq!(*completion, Completion::Stall);
    }
    if let Completion::Data(data) = completion {
        assert!(
            data.len() <= length,
            "reply of {} bytes exceeds wLength {length}",
            data.len()
        );
    }
}

fn bounded_setup() -> impl Strategy<Value = [u8; 8]> {
    (any::<[u8; 6]>(), 0_u16..=64).prop_map(|(head, length)| {
        with_length(
            [head[0], head[1], head[2], head[3], head[4], head[5], 0, 0],
            length,
        )
    })
}

/// A random setup packet with either an empty, exactly-framed OUT payload, or
/// an arbitrary payload (which must stall for IN and for mismatched OUT).
fn arbitrary_step() -> impl Strategy<Value = ([u8; 8], Vec<u8>)> {
    (
        bounded_setup(),
        0_u8..3,
        prop::collection::vec(any::<u8>(), 0..=64),
    )
        .prop_map(|(setup, mode, junk)| {
            let length = setup_length(setup);
            let input = setup[0] & 0x80 != 0;
            let payload = match mode {
                0 => Vec::new(),
                1 if !input => {
                    let mut payload = junk;
                    payload.resize(length, 0);
                    payload
                }
                _ => junk,
            };
            (setup, payload)
        })
}

fn fixed(setup: [u8; 8]) -> impl Strategy<Value = ([u8; 8], Vec<u8>)> {
    Just((setup, Vec::new()))
}

/// Well-framed requests that reach the interesting standard and class branches.
fn structured_step() -> impl Strategy<Value = ([u8; 8], Vec<u8>)> {
    prop_oneof![
        (0_u8..=1).prop_map(|value| ([0, 9, value, 0, 0, 0, 0, 0], Vec::new())),
        fixed([0, 9, 2, 0, 0, 0, 0, 0]),
        fixed([0, 9, 1, 0, 1, 0, 0, 0]),
        (0_u8..4, 0_u8..=1)
            .prop_map(|(index, value)| ([1, 11, value, 0, index, 0, 0, 0], Vec::new())),
        fixed([1, 11, 1, 0, 0, 0, 0, 0]),
        fixed([1, 11, 1, 0, 3, 0, 0, 0]),
        fixed([1, 11, 0, 0, 4, 0, 0, 0]),
        fixed([1, 11, 1, 0, 1, 0, 1, 0]),
        fixed([0x80, 6, 0, 1, 0, 0, 0x12, 0]),
        fixed([0x80, 6, 0, 2, 0, 0, 0xff, 0]),
        (0_u8..=3).prop_map(|index| ([0x80, 6, index, 3, 0x09, 0x04, 0xff, 0], Vec::new())),
        fixed([0x80, 6, 0, 6, 0, 0, 10, 0]),
        fixed([0x80, 6, 0, 7, 0, 0, 0xff, 0]),
        fixed([0x81, 6, 0, 0x22, 3, 0, 0xff, 0]),
        fixed([0x81, 6, 0, 0x21, 3, 0, 9, 0]),
        fixed([0x80, 8, 0, 0, 0, 0, 1, 0]),
        (0_u8..4).prop_map(|index| ([0x81, 10, 0, 0, index, 0, 1, 0], Vec::new())),
        fixed([0x80, 0, 0, 0, 0, 0, 2, 0]),
        (0_u8..4).prop_map(|index| ([0x81, 0, 0, 0, index, 0, 2, 0], Vec::new())),
        fixed([0xa1, 1, 0, 1, 0, 0x10, 4, 0]),
        fixed([0xa1, 1, 0, 2, 0, 0x10, 1, 0]),
        fixed([0xa1, 2, 0, 1, 0, 0x10, 12, 0]),
    ]
}

fn transition_step() -> impl Strategy<Value = ([u8; 8], Vec<u8>)> {
    prop_oneof![2 => arbitrary_step(), 3 => structured_step()]
}

proptest! {
    /// The handler never panics on arbitrary setup/payload sequences, always
    /// enforces the control-transfer framing rule, and never over-replies.
    #[test]
    fn arbitrary_sequences_are_panic_free_and_bounded(
        steps in prop::collection::vec((any::<[u8; 8]>(), prop::collection::vec(any::<u8>(), 0..=64)), 1..=16),
    ) {
        for profile in usb_profiles() {
            let mut state = ControlState::default();
            for (setup, payload) in &steps {
                let completion = state.handle(&profile, *setup, payload);
                assert_transfer_framing(*setup, payload, &completion);
            }
        }
    }

    /// Configuration and alternate settings are only written by a well-formed
    /// SET_CONFIGURATION or SET_INTERFACE; those writes have the exact effects
    /// documented by the handler. Class requests stall while unconfigured.
    #[test]
    fn state_changes_only_on_valid_standard_requests(
        steps in prop::collection::vec(transition_step(), 1..=16),
    ) {
        for profile in usb_profiles() {
            let mut state = ControlState::default();
            for (setup, payload) in &steps {
                let before = StateSnapshot::of(&state);
                let completion = state.handle(&profile, *setup, payload);
                assert_transfer_framing(*setup, payload, &completion);

                let request_type = setup[0];
                let request = setup[1];
                let value = u16::from_le_bytes([setup[2], setup[3]]);
                let index = u16::from_le_bytes([setup[4], setup[5]]);
                let length = u16::from_le_bytes([setup[6], setup[7]]);
                let framed = (request_type & 0x80 != 0 && payload.is_empty())
                    || (request_type & 0x80 == 0 && payload.len() == usize::from(length));
                let set_configuration = framed
                    && request_type == 0x00
                    && request == 9
                    && value <= 1
                    && index == 0
                    && length == 0;
                let set_interface = framed
                    && request_type == 0x01
                    && request == 11
                    && before.configuration == 1
                    && index < 4
                    && length == 0
                    && (value == 0 || ((index == 1 || index == 2) && value == 1));
                let after = StateSnapshot::of(&state);

                if after != before {
                    assert!(
                        set_configuration || set_interface,
                        "state changed on {setup:?} payload {payload:?}",
                    );
                }
                if set_configuration {
                    assert_eq!(completion, Completion::Data(Vec::new()));
                    assert_eq!(after.configuration, value.to_le_bytes()[0]);
                    assert_eq!(after.alternate, [0; 4]);
                } else if set_interface {
                    assert_eq!(completion, Completion::Data(Vec::new()));
                    assert_eq!(after.configuration, before.configuration);
                    assert_eq!(
                        after.alternate[usize::from(index)],
                        value.to_le_bytes()[0]
                    );
                    for other in 0..4 {
                        if other != usize::from(index) {
                            assert_eq!(after.alternate[other], before.alternate[other]);
                        }
                    }
                } else {
                    assert_eq!(after, before);
                }
                if request_type == 0x00 && request == 9 && !set_configuration {
                    assert_eq!(completion, Completion::Stall);
                }
                if request_type == 0x01 && request == 11 && !set_interface {
                    assert_eq!(completion, Completion::Stall);
                }

                if framed && request_type & 0x60 == 0x20 && before.configuration != 1 {
                    assert_eq!(
                        completion,
                        Completion::Stall,
                        "class request {setup:?} did not stall while unconfigured",
                    );
                }
                assert_eq!(
                    state.playback_active(),
                    state.configuration == 1 && state.alternate[1] == 1
                );
                assert_eq!(
                    state.microphone_active(),
                    state.configuration == 1 && state.alternate[2] == 1
                );

                let configuration = state.configuration;
                let alternate = state.alternate;
                assert_eq!(
                    state.handle(&profile, [0x80, 8, 0, 0, 0, 0, 1, 0], &[]),
                    Completion::Data(vec![configuration]),
                );
                for index in 0_u8..4 {
                    let setup = [0x81, 10, 0, 0, index, 0, 1, 0];
                    let completion = state.handle(&profile, setup, &[]);
                    if configuration == 1 {
                        assert_eq!(
                            completion,
                            Completion::Data(vec![alternate[usize::from(index)]]),
                        );
                    } else {
                        assert_eq!(completion, Completion::Stall);
                    }
                }
            }
        }
    }
}

fn assert_well_formed_device(bytes: &[u8]) {
    assert_eq!(bytes.len(), 18);
    assert_eq!(bytes[0], 18);
    assert_eq!(bytes[1], 1);
    assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 0x0200);
    assert!(bytes[17] >= 1, "device must declare a configuration");
}

fn assert_well_formed_configuration(bytes: &[u8], expected_type: u8) {
    assert!(bytes.len() >= 9);
    assert_eq!(usize::from(bytes[0]), 9);
    assert_eq!(bytes[1], expected_type);
    assert_eq!(
        usize::from(u16::from_le_bytes([bytes[2], bytes[3]])),
        bytes.len(),
    );
    let mut offset = 0;
    while offset < bytes.len() {
        assert!(
            offset + 2 <= bytes.len(),
            "truncated descriptor at {offset}"
        );
        let size = usize::from(bytes[offset]);
        assert!(size >= 2, "descriptor at {offset} has length {size}");
        assert!(
            offset + size <= bytes.len(),
            "descriptor at {offset} overruns"
        );
        offset += size;
    }
    assert_eq!(offset, bytes.len());
}

fn assert_well_formed_string(bytes: &[u8]) {
    assert!(bytes.len() >= 2);
    assert_eq!(usize::from(bytes[0]), bytes.len());
    assert_eq!(bytes[1], 3);
}

fn assert_hid_descriptor(bytes: &[u8], report_length: usize) {
    assert_eq!(bytes.len(), 9);
    assert_eq!(bytes[0], 9);
    assert_eq!(bytes[1], 0x21);
    assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 0x0111);
    assert_eq!(bytes[5], 1);
    assert_eq!(bytes[6], 0x22);
    assert_eq!(
        usize::from(u16::from_le_bytes([bytes[7], bytes[8]])),
        report_length,
    );
}

/// The other-speed descriptor must differ from the high-speed configuration
/// only in its descriptor type and the full-speed endpoint intervals.
fn assert_other_speed_configuration(full: &[u8], configuration: &[u8]) {
    assert_well_formed_configuration(full, 7);
    assert_eq!(full.len(), configuration.len());
    assert_eq!(full[0], configuration[0]);
    assert_eq!(full[1], 7);
    assert_eq!(&full[2..9], &configuration[2..9]);
    let mut offset = 9;
    while offset < full.len() {
        let size = usize::from(full[offset]);
        assert!(size >= 2);
        assert_eq!(full[offset + 1], configuration[offset + 1]);
        if full[offset + 1] == 5 {
            assert!(size >= 7, "endpoint descriptor is too short");
            assert_eq!(
                &full[offset..offset + 6],
                &configuration[offset..offset + 6]
            );
            assert_eq!(full[offset + 6], 1, "full-speed interval must be one frame");
            assert_eq!(
                &full[offset + 7..offset + size],
                &configuration[offset + 7..offset + size],
            );
        } else {
            assert_eq!(
                &full[offset..offset + size],
                &configuration[offset..offset + size],
            );
        }
        offset += size;
    }
    assert_eq!(offset, full.len());
}

proptest! {
    /// Descriptor replies are exactly the unmodified compiled descriptor,
    /// truncated to `wLength`; unknown or wrong-language requests stall.
    #[test]
    fn descriptor_replies_are_prefixes_of_well_formed_descriptors(length in any::<u16>()) {
        for profile in usb_profiles() {
            let mut state = ControlState::default();
            let configuration = profile.configuration().to_vec();
            let other_speed = {
                let mut data = configuration.clone();
                data[1] = 7;
                let mut offset = 0;
                while offset < data.len() {
                    if data[offset + 1] == 5 {
                        data[offset + 6] = 1;
                    }
                    offset += usize::from(data[offset]);
                }
                data
            };
            let hid_descriptor = {
                let [low, high] = u16::try_from(profile.report().len()).unwrap().to_le_bytes();
                vec![9, 0x21, 0x11, 1, 0, 1, 0x22, low, high]
            };
            let qualifier = vec![10, 6, 0, 2, 0xef, 2, 1, 64, 1, 0];

            assert_well_formed_device(profile.device());
            assert_well_formed_configuration(&configuration, 2);
            assert_other_speed_configuration(&other_speed, &configuration);
            assert_hid_descriptor(&hid_descriptor, profile.report().len());

            let mut cases: Vec<([u8; 8], Option<Vec<u8>>)> = vec![
                ([0x80, 6, 0, 1, 0, 0, 0, 0], Some(profile.device().to_vec())),
                ([0x80, 6, 0, 2, 0, 0, 0, 0], Some(configuration.clone())),
                ([0x80, 6, 0, 6, 0, 0, 0, 0], Some(qualifier)),
                ([0x80, 6, 0, 7, 0, 0, 0, 0], Some(other_speed)),
                ([0x81, 6, 0, 0x22, 3, 0, 0, 0], Some(profile.report().to_vec())),
                ([0x81, 6, 0, 0x21, 3, 0, 0, 0], Some(hid_descriptor)),
                ([0x80, 6, 0, 1, 1, 0, 0, 0], None),
                ([0x80, 6, 1, 1, 0, 0, 0, 0], None),
                ([0x80, 6, 0, 8, 0, 0, 0, 0], None),
                ([0x81, 6, 0, 0x22, 2, 0, 0, 0], None),
                ([0x81, 6, 0, 0x21, 4, 0, 0, 0], None),
                ([0x81, 6, 0, 0x23, 3, 0, 0, 0], None),
                ([0x00, 6, 0, 1, 0, 0, 0, 0], None),
            ];
            for index in 0_u8..=4 {
                for language in [0_u16, 0x0409] {
                    let [low, high] = language.to_le_bytes();
                    if let Some(string) = profile.string(index) {
                        assert_well_formed_string(&string);
                    }
                    cases.push((
                        [0x80, 6, index, 3, low, high, 0, 0],
                        profile.string(index),
                    ));
                }
            }
            cases.push(([0x80, 6, 3, 3, 0x11, 0x04, 0, 0], None));

            for (base, expected) in cases {
                let setup = with_length(base, length);
                let completion = state.handle(&profile, setup, &[]);
                assert_transfer_framing(setup, &[], &completion);
                let expected = expected.map_or(Completion::Stall, |bytes| {
                    Completion::Data(prefix(&bytes, length))
                });
                assert_eq!(completion, expected, "setup {setup:?} length {length}");
            }
        }
    }

    /// UAC2 clock reads return the fixed 48 kHz clock data, truncated to
    /// `wLength`; unsupported selectors and requests stall.
    #[test]
    fn clock_reads_are_bounded_prefixes(
        request in 1_u8..=2,
        value in any::<u16>(),
        length in any::<u16>(),
    ) {
        for profile in usb_profiles() {
            let mut state = ControlState::default();
            assert_eq!(
                state.handle(&profile, [0, 9, 1, 0, 0, 0, 0, 0], &[]),
                Completion::Data(Vec::new()),
            );
            let [low, high] = value.to_le_bytes();
            let setup = with_length([0xa1, request, low, high, 0, 0x10, 0, 0], length);
            let completion = state.handle(&profile, setup, &[]);
            assert_transfer_framing(setup, &[], &completion);
            let full = match (request, value) {
                (1, 0x0100) => Some(48_000_u32.to_le_bytes().to_vec()),
                (1, 0x0200) => Some(vec![1]),
                (2, 0x0100) => {
                    let mut range = vec![1, 0];
                    for value in [48_000_u32, 48_000, 0] {
                        range.extend(value.to_le_bytes());
                    }
                    Some(range)
                }
                _ => None,
            };
            let expected = full.map_or(Completion::Stall, |bytes| {
                Completion::Data(prefix(&bytes, length))
            });
            assert_eq!(completion, expected, "request {request} value {value:#06x}");
        }
    }
}

fn expected_kind(tag: u8) -> ReportType {
    match tag {
        1 => ReportType::Input,
        2 => ReportType::Output,
        3 => ReportType::Feature,
        other => ReportType::Other(other),
    }
}

fn class_setup() -> impl Strategy<Value = [u8; 8]> {
    (any::<[u8; 6]>(), 0_u16..=64).prop_map(|(head, length)| {
        let mut setup = with_length(
            [head[0], head[1], head[2], head[3], head[4], head[5], 0, 0],
            length,
        );
        // Keep the direction and recipient bits, force the class type bits.
        setup[0] = (setup[0] & 0x9f) | 0x20;
        setup
    })
}

proptest! {
    /// No class request is interpreted before SET_CONFIGURATION(1), and such a
    /// request cannot change the unconfigured state.
    #[test]
    fn class_requests_stall_while_unconfigured(setup in class_setup()) {
        let length = setup_length(setup);
        let payload = if setup[0] & 0x80 != 0 {
            Vec::new()
        } else {
            vec![0_u8; length]
        };
        for profile in usb_profiles() {
            let mut state = ControlState::default();
            let before = StateSnapshot::of(&state);
            let completion = state.handle(&profile, setup, &payload);
            assert_transfer_framing(setup, &payload, &completion);
            assert_eq!(completion, Completion::Stall);
            assert_eq!(StateSnapshot::of(&state), before);
        }
    }

    /// HID GET_REPORT is forwarded only for a configured interface 3 with a
    /// report id that matches the compiled numbering scheme.
    #[test]
    fn hid_get_reports_follow_compiled_numbering(
        id in any::<u8>(),
        tag in 0_u8..=4,
        length in 0_u16..=4097,
    ) {
        for profile in usb_profiles() {
            let mut state = ControlState::default();
            assert_eq!(
                state.handle(&profile, [0, 9, 1, 0, 0, 0, 0, 0], &[]),
                Completion::Data(Vec::new()),
            );
            let setup = with_length([0xa1, 1, id, tag, 3, 0, 0, 0], length);
            let completion = state.handle(&profile, setup, &[]);
            assert_transfer_framing(setup, &[], &completion);
            let expected = if (1..=4096).contains(&length)
                && profile.numbered_reports() == (id != 0)
            {
                Completion::Hid(RequestKind::Get {
                    kind: expected_kind(tag),
                    id: (id != 0).then_some(id),
                })
            } else {
                Completion::Stall
            };
            assert_eq!(completion, expected, "id {id} tag {tag} length {length}");
        }
    }

    /// HID SET_REPORT forwards exactly the validated wire payload, including a
    /// numbered report id that must match `wValue`.
    #[test]
    fn hid_set_reports_require_numbered_wire_identity(
        id in any::<u8>(),
        tag in 0_u8..=4,
        mode in 0_u8..3,
        junk in prop::collection::vec(any::<u8>(), 0..=32),
    ) {
        for profile in usb_profiles() {
            let mut state = ControlState::default();
            assert_eq!(
                state.handle(&profile, [0, 9, 1, 0, 0, 0, 0, 0], &[]),
                Completion::Data(Vec::new()),
            );
            let numbered = profile.numbered_reports();
            let payload = if numbered && mode == 0 {
                let mut payload = vec![id];
                payload.extend_from_slice(&junk);
                payload
            } else {
                junk.clone()
            };
            let length = u16::try_from(payload.len()).unwrap();
            let setup = with_length([0x21, 9, id, tag, 3, 0, 0, 0], length);
            let completion = state.handle(&profile, setup, &payload);
            assert_transfer_framing(setup, &payload, &completion);
            let kind = expected_kind(tag);
            let expected = if (1..=4096).contains(&length)
                && numbered == (id != 0)
            {
                Report::from_wire(kind, numbered, &payload)
                    .ok()
                    .filter(|report| report.id() == (id != 0).then_some(id))
            } else {
                None
            }
            .map_or(Completion::Stall, |report| {
                Completion::Hid(RequestKind::Set(report))
            });
            assert_eq!(completion, expected, "id {id} tag {tag} payload {payload:?}");
        }
    }
}

// Fixed boundary cases the random generators above rarely reach.

/// The handler's HID report bound on `wLength`, shared by `GET_REPORT` and
/// `SET_REPORT` (see `ControlState::handle`).
const REPORT_BOUND: u16 = 4096;

fn configured(profile: &Profile) -> ControlState {
    let mut state = ControlState::default();
    assert_eq!(
        state.handle(profile, [0, 9, 1, 0, 0, 0, 0, 0], &[]),
        Completion::Data(Vec::new()),
    );
    state
}

/// The report ID the profile's wire format requires: numbered profiles must
/// name a non-zero ID, unnumbered profiles must use zero.
fn wire_id(profile: &Profile) -> u8 {
    u8::from(profile.numbered_reports())
}

#[test]
fn get_report_accepts_the_length_bound_and_stalls_one_past_it() {
    for profile in usb_profiles() {
        let mut state = configured(&profile);
        let id = wire_id(&profile);
        let accepted = with_length([0xa1, 1, id, 1, 3, 0, 0, 0], REPORT_BOUND);
        assert_eq!(
            state.handle(&profile, accepted, &[]),
            Completion::Hid(RequestKind::Get {
                kind: ReportType::Input,
                id: (id != 0).then_some(id),
            }),
        );
        let rejected = with_length(accepted, REPORT_BOUND + 1);
        assert_eq!(state.handle(&profile, rejected, &[]), Completion::Stall);
        let empty = with_length(accepted, 0);
        assert_eq!(state.handle(&profile, empty, &[]), Completion::Stall);
    }
}

#[test]
fn set_report_accepts_the_length_bound_and_stalls_one_past_it() {
    for profile in usb_profiles() {
        let mut state = configured(&profile);
        let id = wire_id(&profile);
        let numbered = profile.numbered_reports();
        for (length, accepted) in [(REPORT_BOUND, true), (REPORT_BOUND + 1, false)] {
            let mut payload = vec![0x5a; usize::from(length)];
            if numbered {
                payload[0] = id;
            }
            let setup = with_length([0x21, 9, id, 2, 3, 0, 0, 0], length);
            let expected = if accepted {
                Completion::Hid(RequestKind::Set(
                    Report::from_wire(ReportType::Output, numbered, &payload).unwrap(),
                ))
            } else {
                Completion::Stall
            };
            assert_eq!(
                state.handle(&profile, setup, &payload),
                expected,
                "SET_REPORT wLength {length}",
            );
        }
    }
}

#[test]
fn in_requests_carrying_a_payload_stall_without_changing_state() {
    for profile in usb_profiles() {
        let mut state = configured(&profile);
        let before = StateSnapshot::of(&state);
        // Valid IN requests in every other respect: GET_DESCRIPTOR(device),
        // GET_CONFIGURATION and GET_REPORT.
        for setup in [
            [0x80, 6, 0, 1, 0, 0, 18, 0],
            [0x80, 8, 0, 0, 0, 0, 1, 0],
            [0xa1, 1, wire_id(&profile), 1, 3, 0, 64, 0],
        ] {
            assert_ne!(state.handle(&profile, setup, &[]), Completion::Stall);
            assert_eq!(state.handle(&profile, setup, &[0]), Completion::Stall);
            assert_eq!(StateSnapshot::of(&state), before);
        }
    }
}

#[test]
fn set_configuration_clears_selected_alternate_settings() {
    for profile in usb_profiles() {
        for configuration in [0_u8, 1] {
            let mut state = configured(&profile);
            for interface in [1_u8, 2] {
                assert_eq!(
                    state.handle(&profile, [1, 11, 1, 0, interface, 0, 0, 0], &[]),
                    Completion::Data(Vec::new()),
                );
            }
            assert!(state.playback_active() && state.microphone_active());
            assert_eq!(
                state.handle(&profile, [0, 9, configuration, 0, 0, 0, 0, 0], &[]),
                Completion::Data(Vec::new()),
            );
            assert_eq!(
                StateSnapshot::of(&state),
                StateSnapshot {
                    configuration,
                    alternate: [0; 4],
                },
            );
            assert!(!state.playback_active() && !state.microphone_active());
        }
    }
}
