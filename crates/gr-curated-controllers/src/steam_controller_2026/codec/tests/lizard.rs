use super::*;

fn captured_desktop_reports() -> std::collections::BTreeSet<Vec<u8>> {
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/protocol-research/steam-d9-lizard-desktop.hex"
    ))
    .lines()
    .map(|line| {
        line.as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    })
    .collect()
}

fn desktop_reports(protocol: &mut SteamHidProtocol, state: &State, now: u64) -> Vec<Vec<u8>> {
    protocol
        .input(state, now)
        .unwrap()
        .into_iter()
        .filter(|r| matches!(r.id(), Some(0x40 | 0x41)))
        .map(|r| r.wire())
        .collect()
}

#[test]
fn lizard_option_off_is_silent_and_native_input_is_preserved() {
    let state = all_buttons();
    let mut off = SteamHidProtocol::with_desktop_options("VGP-FAKE".into(), true, false, false);
    assert!(desktop_reports(&mut off, &state, 0).is_empty());
    assert_eq!(
        off.input(&state, 1).unwrap()[0].wire()[2..6],
        state.button_bits().to_le_bytes()
    );
    assert!(!crate::steam_controller_2026::SteamController2026Options::default().lizard_mode());
}

#[test]
fn lizard_single_keys_match_observed_complete_reports_and_release_once() {
    for (button, usage) in [
        (Button::A, 0x28),
        (Button::B, 0x29),
        (Button::Menu, 0x29),
        (Button::View, 0x2b),
        (Button::Up, 0x52),
        (Button::Down, 0x51),
        (Button::Left, 0x50),
        (Button::Right, 0x4f),
    ] {
        let mut p = SteamHidProtocol::with_desktop_options("VGP-FAKE".into(), true, false, true);
        let mut s = State::default();
        s.set_button(button, true);
        let expected = vec![0x41, 0, 0, usage, 0, 0, 0, 0, 0];
        assert!(captured_desktop_reports().contains(&expected));
        assert_eq!(desktop_reports(&mut p, &s, 0), vec![expected]);
        assert!(desktop_reports(&mut p, &s, 1).is_empty());
        s.neutralize();
        assert_eq!(
            desktop_reports(&mut p, &s, 2),
            vec![vec![0x41, 0, 0, 0, 0, 0, 0, 0, 0]]
        );
        assert!(desktop_reports(&mut p, &s, 3).is_empty());
    }
    for button in [
        Button::X,
        Button::Y,
        Button::Qam,
        Button::Steam,
        Button::L4,
        Button::L5,
        Button::R4,
        Button::R5,
        Button::LeftShoulder,
        Button::RightShoulder,
        Button::LeftStick,
        Button::RightStick,
    ] {
        let mut p = SteamHidProtocol::with_desktop_options("VGP-FAKE".into(), true, false, true);
        let mut s = State::default();
        s.set_button(button, true);
        assert!(desktop_reports(&mut p, &s, 0).is_empty());
    }
}

#[test]
fn lizard_mouse_uses_native_trigger_bits_repeats_and_releases() {
    for mask in [0, 1, 2] {
        assert!(captured_desktop_reports().contains(&vec![0x40, mask, 0, 0, 0, 0]));
    }
    for (button, mask) in [(Button::LeftTrigger, 2), (Button::RightTrigger, 1)] {
        let mut p = SteamHidProtocol::with_desktop_options("VGP-FAKE".into(), true, false, true);
        let mut s = State {
            triggers: [32767; 2],
            ..State::default()
        };
        assert!(
            desktop_reports(&mut p, &s, 0).is_empty(),
            "no guessed analogue threshold"
        );
        s.set_button(button, true);
        assert_eq!(
            desktop_reports(&mut p, &s, 1),
            vec![vec![0x40, mask, 0, 0, 0, 0]]
        );
        assert_eq!(p.deadline(), Some(4001));
        assert_eq!(
            desktop_reports(&mut p, &s, 4001),
            vec![vec![0x40, mask, 0, 0, 0, 0]]
        );
        s.set_button(button, false);
        assert_eq!(
            desktop_reports(&mut p, &s, 8001),
            vec![vec![0x40, 0, 0, 0, 0, 0]]
        );
        assert_eq!(p.deadline(), None);
    }
}

#[test]
fn lizard_pad_scaling_fraction_overflow_and_contact_boundaries_are_bounded() {
    let mut p = SteamHidProtocol::with_desktop_options("VGP-FAKE".into(), true, false, true);
    let mut s = State::default();
    s.pads[1].touch = true;
    s.pads[1].position = [-32000, -32000];
    assert!(
        desktop_reports(&mut p, &s, 0).is_empty(),
        "contact establishes baseline"
    );
    s.pads[1].position = [-31936, -31936];
    assert!(desktop_reports(&mut p, &s, 1).is_empty());
    s.pads[1].position = [-31872, -31872];
    assert_eq!(
        desktop_reports(&mut p, &s, 2),
        vec![vec![0x40, 0, 1, 255, 0, 0]]
    );
    s.pads[1].position = [32000, 32000];
    let reports = desktop_reports(&mut p, &s, 3);
    assert!(reports.len() <= 4);
    assert_eq!(
        reports
            .iter()
            .map(|r| i32::from(i8::from_le_bytes([r[2]])))
            .sum::<i32>(),
        499
    );
    assert_eq!(
        reports
            .iter()
            .map(|r| i32::from(i8::from_le_bytes([r[3]])))
            .sum::<i32>(),
        -499
    );
    s.pads[1].touch = false;
    assert!(desktop_reports(&mut p, &s, 4).is_empty());
    s.pads[1].position = [-32000, 32000];
    s.pads[1].touch = true;
    assert!(desktop_reports(&mut p, &s, 5).is_empty());
    s.pads[0].touch = true;
    p.input(&s, 6).unwrap();
    s.pads[0].position = [1024, 1024];
    assert_eq!(
        desktop_reports(&mut p, &s, 7),
        vec![vec![0x40, 0, 0, 0, 255, 1]]
    );
    s.pads[0].click = true;
    assert!(desktop_reports(&mut p, &s, 8).is_empty());
    s.pads[1].click = true;
    assert_eq!(
        desktop_reports(&mut p, &s, 9),
        vec![vec![0x40, 1, 0, 0, 0, 0]]
    );
}

#[test]
fn lizard_setting9_gates_mouse_and_mapping_clear_gates_keyboard_independently() {
    let mut p = SteamHidProtocol::with_desktop_options("VGP-FAKE".into(), true, false, true);
    let mut s = State::default();
    s.pads[1].touch = true;
    p.input(&s, 0).unwrap();
    assert_eq!(
        p.request(&compat_setting_request(&[(9, 0)]), 1).0,
        Reply::Set(Ok(()))
    );
    s.pads[1].position = [2048, 2048];
    s.set_button(Button::A, true);
    assert_eq!(
        desktop_reports(&mut p, &s, 2),
        vec![vec![0x41, 0, 0, 0x28, 0, 0, 0, 0, 0]]
    );
    assert_eq!(
        p.request(&set("feature-lizard-disable-clear"), 3).0,
        Reply::Set(Ok(()))
    );
    assert_eq!(
        desktop_reports(&mut p, &s, 4),
        vec![vec![0x41, 0, 0, 0, 0, 0, 0, 0, 0]]
    );
    assert_eq!(
        p.request(&set("feature-lizard-enable-map"), 5).0,
        Reply::Set(Ok(()))
    );
    assert_eq!(
        desktop_reports(&mut p, &s, 6),
        vec![vec![0x41, 0, 0, 0x28, 0, 0, 0, 0, 0]]
    );
    assert_eq!(
        p.request(&set("feature-lizard-enable-defaults"), 7).0,
        Reply::Set(Ok(()))
    );
    assert_eq!(
        p.request(&compat_setting_request(&[(71, 1)]), 8).0,
        Reply::Set(Ok(()))
    );
    s.neutralize();
    p.input(&s, 9).unwrap();
    assert!(
        desktop_reports(&mut p, &s, 10_000_000).is_empty(),
        "no invented watchdog output"
    );
}

#[test]
fn lizard_fake_polling_acks_every_mode_write_and_cleanup_preserves_sibling() {
    let a = Fake::default();
    let b = Fake::default();
    let mut first = Runtime::new(
        SteamHidProtocol::with_desktop_options("VGP-A".into(), true, false, true),
        a.clone(),
        1,
        Limits::default(),
    )
    .unwrap();
    let mut sibling = Runtime::new(
        SteamHidProtocol::with_desktop_options("VGP-B".into(), true, false, true),
        b.clone(),
        1,
        Limits::default(),
    )
    .unwrap();
    first.service(0).unwrap();
    sibling.service(0).unwrap();
    for (i, request) in [
        compat_setting_request(&[(9, 0)]),
        set("feature-lizard-disable-clear"),
        set("feature-lizard-enable-map"),
        set("feature-lizard-enable-defaults"),
    ]
    .into_iter()
    .enumerate()
    {
        let i = u64::try_from(i).unwrap() + 1;
        enqueue(&a, i, request);
        first.service(i).unwrap();
        assert_eq!(a.0.borrow().commands.iter().filter(|c|matches!(c,Command::Reply{token,reply:Reply::Set(Ok(()))}if token.ordinal==i)).count(),1);
        assert!(!first.wants_write());
    }
    first
        .update(|s| {
            s.set_button(Button::A, true);
            Ok(())
        })
        .unwrap();
    first.service(20).unwrap();
    first.close().unwrap();
    first.close().unwrap();
    sibling
        .update(|s| {
            s.set_button(Button::View, true);
            Ok(())
        })
        .unwrap();
    sibling.service(21).unwrap();
    assert!(
        b.0.borrow()
            .commands
            .iter()
            .any(|c| matches!(c,Command::Input(r)if r.wire()==vec![0x41,0,0,0x2b,0,0,0,0,0]))
    );
    assert_eq!(a.0.borrow().closes, 1);
    sibling.close().unwrap();
    let mut p = SteamHidProtocol::with_desktop_options("VGP-C".into(), true, false, true);
    let mut s = State::default();
    s.set_button(Button::RightTrigger, true);
    p.input(&s, 0).unwrap();
    p.lifecycle(Lifecycle::Stop, 1);
    p.lifecycle(Lifecycle::Stop, 2);
    assert!(p.input(&s, 3).unwrap().is_empty());
    assert_eq!(p.deadline(), None);
    p.lifecycle(
        Lifecycle::Start {
            numbered_input: true,
            numbered_output: true,
            numbered_feature: true,
        },
        4,
    );
    assert!(desktop_reports(&mut p, &State::default(), 5).is_empty());
}

#[test]
fn lizard_keyboard_deduplicates_shared_keys_and_reports_six_slot_rollover() {
    let mut p = SteamHidProtocol::with_desktop_options("VGP-FAKE".into(), true, false, true);
    let mut s = State::default();
    s.set_button(Button::B, true);
    s.set_button(Button::Menu, true);
    assert_eq!(
        desktop_reports(&mut p, &s, 0),
        vec![vec![0x41, 0, 0, 0x29, 0, 0, 0, 0, 0]]
    );
    s.set_button(Button::B, false);
    assert!(desktop_reports(&mut p, &s, 1).is_empty());
    for button in [
        Button::A,
        Button::View,
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
    ] {
        s.set_button(button, true);
    }
    assert_eq!(
        desktop_reports(&mut p, &s, 2),
        vec![vec![0x41, 0, 0, 1, 1, 1, 1, 1, 1]]
    );
    s.set_button(Button::A, false);
    let keys = desktop_reports(&mut p, &s, 3);
    assert_eq!(
        keys,
        vec![vec![0x41, 0, 0, 0x29, 0x2b, 0x4f, 0x50, 0x51, 0x52]]
    );
    s.neutralize();
    assert_eq!(
        desktop_reports(&mut p, &s, 4),
        vec![vec![0x41, 0, 0, 0, 0, 0, 0, 0, 0]]
    );
}

#[test]
fn lizard_batched_mode_changes_clear_mouse_history_but_invalid_batches_preserve_it() {
    let mut p = SteamHidProtocol::with_desktop_options("VGP-FAKE".into(), true, false, true);
    let mut s = State::default();
    s.pads[1].touch = true;
    assert!(desktop_reports(&mut p, &s, 0).is_empty());
    s.pads[1].position = [128, 0];
    assert_eq!(
        desktop_reports(&mut p, &s, 1),
        vec![vec![0x40, 0, 1, 0, 0, 0]]
    );
    // No input poll between either pair of host mode requests.
    for (off, on) in [
        (
            compat_setting_request(&[(9, 0)]),
            compat_setting_request(&[(9, 1)]),
        ),
        (
            set("feature-lizard-disable-clear"),
            set("feature-lizard-enable-map"),
        ),
    ] {
        assert_eq!(p.request(&off, 2).0, Reply::Set(Ok(())));
        assert_eq!(p.request(&on, 3).0, Reply::Set(Ok(())));
        s.pads[1].position[0] = -s.pads[1].position[0] + 1000;
        assert!(desktop_reports(&mut p, &s, 4).is_empty());
        s.pads[1].position[0] += 128;
        assert_eq!(
            desktop_reports(&mut p, &s, 5),
            vec![vec![0x40, 0, 1, 0, 0, 0]]
        );
    }
    assert_eq!(
        p.request(&compat_setting_request(&[(9, 0), (250, 1)]), 6).0,
        Reply::Set(Err(ReplyError::Unsupported))
    );
    s.pads[1].position[0] += 128;
    assert_eq!(
        desktop_reports(&mut p, &s, 7),
        vec![vec![0x40, 0, 1, 0, 0, 0]]
    );
}

#[test]
fn lizard_mapping_transitions_release_held_mouse_and_keys_exactly_once() {
    for request in [
        set("feature-lizard-disable-clear"),
        set("feature-lizard-enable-map"),
    ] {
        let mut p = SteamHidProtocol::with_desktop_options("VGP-FAKE".into(), true, false, true);
        let mut s = State::default();
        s.set_button(Button::A, true);
        s.set_button(Button::RightTrigger, true);
        assert_eq!(desktop_reports(&mut p, &s, 0).len(), 2);
        assert_eq!(p.request(&request, 1).0, Reply::Set(Ok(())));
        assert_eq!(p.deadline(), Some(0));
        // A second accepted reset before polling must preserve/coalesce releases.
        assert_eq!(p.request(&request, 2).0, Reply::Set(Ok(())));
        assert_eq!(
            desktop_reports(&mut p, &s, 3),
            vec![
                vec![0x40, 0, 0, 0, 0, 0],
                vec![0x41, 0, 0, 0, 0, 0, 0, 0, 0],
            ]
        );
        assert_eq!(p.deadline(), None);
        s.neutralize();
        for now in [4, 4_000, 1_000_000] {
            assert!(desktop_reports(&mut p, &s, now).is_empty());
        }
    }
}

#[test]
fn lizard_mouse_only_transitions_release_buttons_and_preserve_held_keyboard() {
    for request in [
        compat_setting_request(&[(9, 0)]),
        set("feature-lizard-enable-defaults"),
    ] {
        let mut p = SteamHidProtocol::with_desktop_options("VGP-FAKE".into(), true, false, true);
        let mut s = State::default();
        s.set_button(Button::A, true);
        s.set_button(Button::LeftTrigger, true);
        assert_eq!(desktop_reports(&mut p, &s, 0).len(), 2);
        assert_eq!(p.request(&request, 1).0, Reply::Set(Ok(())));
        assert_eq!(p.deadline(), Some(0));
        assert_eq!(
            desktop_reports(&mut p, &s, 2),
            vec![vec![0x40, 0, 0, 0, 0, 0]]
        );
        s.set_button(Button::LeftTrigger, false);
        assert!(desktop_reports(&mut p, &s, 3).is_empty());
        s.set_button(Button::A, false);
        assert_eq!(
            desktop_reports(&mut p, &s, 4),
            vec![vec![0x41, 0, 0, 0, 0, 0, 0, 0, 0]]
        );
        assert!(desktop_reports(&mut p, &s, 5).is_empty());
    }
}

#[test]
fn lizard_empty_or_rejected_mode_changes_queue_no_release() {
    for request in [
        set("feature-lizard-disable-clear"),
        set("feature-lizard-enable-map"),
        set("feature-lizard-enable-defaults"),
        compat_setting_request(&[(9, 0)]),
    ] {
        let mut p = SteamHidProtocol::with_desktop_options("VGP-FAKE".into(), true, false, true);
        assert!(desktop_reports(&mut p, &State::default(), 0).is_empty());
        assert_eq!(p.request(&request, 1).0, Reply::Set(Ok(())));
        assert_eq!(p.deadline(), None);
        assert!(desktop_reports(&mut p, &State::default(), 2).is_empty());
    }
    let mut p = SteamHidProtocol::with_desktop_options("VGP-FAKE".into(), true, false, true);
    let mut s = State::default();
    s.set_button(Button::A, true);
    s.set_button(Button::RightTrigger, true);
    p.input(&s, 0).unwrap();
    let before = p.protocol.outputs.clone();
    assert_eq!(
        p.request(&compat_setting_request(&[(9, 0), (250, 1)]), 1).0,
        Reply::Set(Err(ReplyError::Unsupported))
    );
    assert_eq!(p.protocol.outputs, before);
    assert!(!p.protocol.desktop.has_releases());
    // The existing held-button refresh is not a release or a key re-press.
    assert_eq!(
        desktop_reports(&mut p, &s, 2),
        vec![vec![0x40, 1, 0, 0, 0, 0]]
    );
    assert_eq!(
        p.request(&compat_setting_request(&[(9, 2)]), 3).0,
        Reply::Set(Err(ReplyError::Invalid))
    );
    assert!(!p.protocol.desktop.has_releases());
}

#[test]
fn lizard_runtime_services_release_without_application_input_and_preserves_sibling() {
    let fake = Fake::default();
    let sibling_fake = Fake::default();
    let mut runtime = Runtime::new(
        SteamHidProtocol::with_desktop_options("VGP-FAKE".into(), true, false, true),
        fake.clone(),
        1,
        Limits::default(),
    )
    .unwrap();
    let mut sibling = Runtime::new(
        SteamHidProtocol::with_desktop_options("VGP-SIBLING".into(), true, false, true),
        sibling_fake.clone(),
        1,
        Limits::default(),
    )
    .unwrap();
    runtime.service(0).unwrap();
    sibling.service(0).unwrap();
    for r in [&mut runtime, &mut sibling] {
        r.update(|s| {
            s.set_button(Button::A, true);
            s.set_button(Button::RightTrigger, true);
            Ok(())
        })
        .unwrap();
        r.service(1).unwrap();
    }
    let rejected_start = fake.0.borrow().commands.len();
    enqueue(&fake, 1, compat_setting_request(&[(9, 0), (250, 1)]));
    runtime.service(2).unwrap();
    let rejected = fake.0.borrow().commands[rejected_start..].to_vec();
    assert_eq!(rejected.len(), 1);
    assert!(matches!(
        &rejected[0],
        Command::Reply {
            reply: Reply::Set(Err(ReplyError::Unsupported)),
            ..
        }
    ));
    let start = fake.0.borrow().commands.len();
    enqueue(&fake, 2, set("feature-lizard-disable-clear"));
    runtime.service(3).unwrap();
    let commands = fake.0.borrow().commands[start..].to_vec();
    assert!(matches!(
        &commands[0],
        Command::Reply {
            reply: Reply::Set(Ok(())),
            ..
        }
    ));
    let released: Vec<_> = commands
        .iter()
        .filter_map(|c| match c {
            Command::Input(r) if matches!(r.id(), Some(0x40 | 0x41)) => Some(r.wire()),
            _ => None,
        })
        .collect();
    assert_eq!(
        released,
        vec![
            vec![0x40, 0, 0, 0, 0, 0],
            vec![0x41, 0, 0, 0, 0, 0, 0, 0, 0]
        ]
    );
    let count = fake.0.borrow().commands.len();
    for now in [4, 4_001, 20_000] {
        runtime.service(now).unwrap();
    }
    assert_eq!(fake.0.borrow().commands.len(), count);
    let sibling_start = sibling_fake.0.borrow().commands.len();
    sibling.service(4_001).unwrap();
    assert!(
        sibling_fake.0.borrow().commands[sibling_start..]
            .iter()
            .any(|c| matches!(c, Command::Input(r) if r.wire() == vec![0x40, 1, 0, 0, 0, 0]))
    );
    runtime.close().unwrap();
    runtime.close().unwrap();
    sibling.close().unwrap();
    assert_eq!(fake.0.borrow().closes, 1);
    assert_eq!(sibling_fake.0.borrow().closes, 1);
}

#[test]
fn lizard_stop_discards_pending_releases_without_replaying_them_after_start() {
    let mut p = SteamHidProtocol::with_desktop_options("VGP-FAKE".into(), true, false, true);
    let mut s = State::default();
    s.set_button(Button::A, true);
    s.set_button(Button::RightTrigger, true);
    p.input(&s, 0).unwrap();
    p.request(&set("feature-lizard-disable-clear"), 1);
    assert!(p.protocol.desktop.has_releases());
    p.lifecycle(Lifecycle::Stop, 2);
    p.lifecycle(Lifecycle::Stop, 3);
    assert!(!p.protocol.desktop.has_releases());
    assert_eq!(p.deadline(), None);
    assert!(p.input(&s, 4).unwrap().is_empty());
    p.lifecycle(
        Lifecycle::Start {
            numbered_input: true,
            numbered_output: true,
            numbered_feature: true,
        },
        5,
    );
    p.request(&set("feature-lizard-enable-map"), 6);
    assert!(desktop_reports(&mut p, &State::default(), 7).is_empty());
}
