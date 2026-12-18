/// steam-alpha2-ae-selector1-short-form and steam-alpha2-ae-virtual-length-rejection:
/// all three forms retain the same synthetic descriptor-sized GET reply.
#[test]
fn ablation_heldout_serial_selector1_matrix() {
    for compat in [false, true] {
        let fake = Fake::default();
        let mut runtime = Runtime::new(
            SteamHidProtocol::with_options("VGP-TEST-0123456789".into(), compat),
            fake.clone(),
            1,
            Limits::default(),
        )
        .unwrap();
        let mut expected_wire = [0; 64];
        expected_wire[..23].copy_from_slice(b"\x01\xae\x14\x01VGP-TEST-0123456789");
        let serial_reply = Reply::Get(Ok(Report::from_wire(
            ReportType::Feature,
            true,
            &expected_wire,
        )
        .unwrap()));
        runtime.service(0).unwrap();
        let mut ordinal = 1;
        for (length, selector) in [0, 1, 2, 20, 21, 22, 23, 255].into_iter().flat_map(|length| {
            [0, 1, 2, 255].into_iter().map(move |selector| (length, selector))
        }) {
            let accepted = selector == 1 && matches!(length, 1 | 21 | 22);
            let mut wire = [0; 64];
            wire[..4].copy_from_slice(&[1, 0xae, length, selector]);
            let request = Report::from_wire(ReportType::Feature, true, &wire).unwrap();
            let (set_reply, get_reply) = if accepted {
                (Reply::Set(Ok(())), serial_reply.clone())
            } else {
                (
                    Reply::Set(Err(ReplyError::Invalid)),
                    Reply::Get(Err(ReplyError::Unsupported)),
                )
            };
            for (kind, expected) in [(RequestKind::Set(request), set_reply), (get(), get_reply)] {
                enqueue(&fake, ordinal, kind);
                runtime.service(ordinal * 2).unwrap();
                let command = Command::Reply {
                    token: RequestId {
                        session: 1,
                        ordinal,
                    },
                    reply: expected,
                };
                assert_eq!(fake.0.borrow().commands.last(), Some(&command));
                assert!(fake.0.borrow().events.is_empty());
                assert!(!runtime.wants_write());
                runtime.service(ordinal * 2 + 1).unwrap();
                assert_eq!(
                    fake.0
                        .borrow()
                        .commands
                        .iter()
                        .filter(|c| matches!(c, Command::Reply { token, .. } if token.ordinal == ordinal))
                        .count(),
                    1
                );
                assert!(!runtime.wants_write());
                ordinal += 1;
            }
        }
        runtime.close().unwrap();
        runtime.close().unwrap();
        assert_eq!(runtime.service(ordinal * 2), Err(Error::Closed));
        drop(runtime);
        assert_eq!(fake.0.borrow().closes, 1);
    }
}
