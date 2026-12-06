// Coordinator-only probe, appended to the historical Wii lifecycle tests.
// Add a frames_at_close field of type Option<usize> to the fake record at
// both revisions, and record the sent-frame count at fake provider close.
// In the reference scratch tree only, allow a fake provider to select the
// driver-facing Bluetooth close path. Keep production close logic intact.
// Run with an empty synthetic sysfs and no live devices.

#[test]
fn heldout_close_replies_to_queued_wii_host_commands_before_destroy() {
    let (mut controller, fake) = create(WiiEepromImage::default());
    controller
        .attach(WiiExtension::Nunchuk(WiiNunchukInputs::default()), true)
        .unwrap();
    controller.service(&mut |_| {}).unwrap();
    fake.0.lock().unwrap().sent.clear();

    output(&fake, 0x15, &[0]);
    output(&fake, 0x16, &write(0x52, 0xf0, &[0x55]));
    output(&fake, 0x16, &write(0x52, 0xfb, &[0]));
    output(&fake, 0x17, &[4, 0xa4, 0, 0xfa, 0, 6]);
    output(&fake, 0x15, &[0]);
    controller.close();
    controller.close();
    drop(controller);

    let record = fake.0.lock().unwrap();
    let replies = record
        .sent
        .iter()
        .filter_map(|frame| match frame {
            ProviderFrame::HidInput {
                report_id: Some(0x20),
                ..
            } => Some((0x20, &[][..])),
            ProviderFrame::HidInput {
                report_id: Some(0x22),
                bytes,
            } => Some((0x22, &bytes[2..])),
            ProviderFrame::HidInput {
                report_id: Some(0x21),
                bytes,
            } => Some((0x21, &bytes[2..5])),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        replies,
        [
            (0x20, &[][..]),
            (0x22, &[0x16, 0][..]),
            (0x22, &[0x16, 0][..]),
            (0x21, &[0x50, 0, 0xfa][..]),
            (0x20, &[][..]),
        ]
    );
    assert!(record.events.is_empty());
    assert_eq!(record.closed, 1);
    assert_eq!(record.frames_at_close, Some(record.sent.len()));
}
