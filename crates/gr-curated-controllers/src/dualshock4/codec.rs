use super::{DualShock4DeviceData, DualShock4SessionState, DualShock4TouchContact, bluetooth};
use crate::common;
use gr_controller_wire::dualshock4_feature_responses;
use gr_realization_api::{EvdevEvent, NativeHidReportKey, ProviderFrame};
use std::collections::BTreeMap;

pub(super) fn ds4_evdev_frame(state: &DualShock4SessionState) -> ProviderFrame {
    let mut events = Vec::with_capacity(31);
    for (code, pressed) in [304, 305, 308, 307].into_iter().zip(state.inputs.face) {
        events.push(EvdevEvent {
            event_type: common::EV_KEY,
            code,
            value: i32::from(pressed),
        });
    }
    for (code, pressed) in [310, 311, 314, 315, 316, 704, 317, 318]
        .into_iter()
        .zip(state.inputs.buttons)
    {
        events.push(EvdevEvent {
            event_type: common::EV_KEY,
            code,
            value: i32::from(pressed),
        });
    }
    for (code, value) in [
        (312, state.inputs.triggers.0.raw()),
        (313, state.inputs.triggers.1.raw()),
    ] {
        events.push(EvdevEvent {
            event_type: common::EV_KEY,
            code,
            value: i32::from(value != 0),
        });
    }
    for (code, value) in [
        (0, i32::from(state.inputs.left.0.raw())),
        (1, i32::from(state.inputs.left.1.raw())),
        (2, i32::from(state.inputs.triggers.0.raw())),
        (3, i32::from(state.inputs.right.0.raw())),
        (4, i32::from(state.inputs.right.1.raw())),
        (5, i32::from(state.inputs.triggers.1.raw())),
        (
            16,
            i32::from(state.inputs.dpad[3]) - i32::from(state.inputs.dpad[2]),
        ),
        (
            17,
            i32::from(state.inputs.dpad[1]) - i32::from(state.inputs.dpad[0]),
        ),
    ] {
        events.push(EvdevEvent {
            event_type: common::EV_ABS,
            code,
            value,
        });
    }
    for (slot, contact) in state.inputs.touches.into_iter().enumerate() {
        events.push(EvdevEvent {
            event_type: common::EV_ABS,
            code: 47, // ABS_MT_SLOT
            value: i32::try_from(slot).expect("two DS4 touch slots fit i32"),
        });
        events.push(EvdevEvent {
            event_type: common::EV_ABS,
            code: 57, // ABS_MT_TRACKING_ID
            value: contact.map_or(-1, |contact| i32::from(contact.id())),
        });
        if let Some(contact) = contact {
            events.extend([
                EvdevEvent {
                    event_type: common::EV_ABS,
                    code: 53, // ABS_MT_POSITION_X
                    value: i32::from(contact.x()),
                },
                EvdevEvent {
                    event_type: common::EV_ABS,
                    code: 54, // ABS_MT_POSITION_Y
                    value: i32::from(contact.y()),
                },
            ]);
        }
    }
    events.push(EvdevEvent {
        event_type: common::EV_KEY,
        code: 330, // BTN_TOUCH
        value: i32::from(state.inputs.touches.iter().any(Option::is_some)),
    });
    events.push(EvdevEvent {
        event_type: common::EV_SYN,
        code: common::SYN_REPORT,
        value: 0,
    });
    ProviderFrame::Evdev(events)
}
pub(super) fn ds4_frame(state: &DualShock4SessionState) -> ProviderFrame {
    let mut bytes = vec![0; 63];
    write_ds4_common(state, &mut bytes);
    ProviderFrame::HidInput {
        report_id: Some(1),
        bytes,
    }
}

// Both USB and Bluetooth use this nine-byte input prefix.
pub(super) fn write_ds4_prefix(state: &DualShock4SessionState, b: &mut [u8]) {
    b[..4].copy_from_slice(&[
        state.inputs.left.0.raw(),
        state.inputs.left.1.raw(),
        state.inputs.right.0.raw(),
        state.inputs.right.1.raw(),
    ]);
    b[4] = common::pack_face_hat(state.inputs.face, state.inputs.dpad);
    b[5] = common::pack_buttons(
        &state.inputs.buttons,
        [
            state.inputs.triggers.0.raw() != 0,
            state.inputs.triggers.1.raw() != 0,
        ],
    );
    b[6] = (state.status.sequence << 4)
        | u8::from(state.inputs.buttons[4])
        | (u8::from(state.inputs.buttons[5]) << 1);
    b[7] = state.inputs.triggers.0.raw();
    b[8] = state.inputs.triggers.1.raw();
}

// The caller supplies zero-initialized space for at least 42 common bytes.
pub(super) fn write_ds4_common(state: &DualShock4SessionState, b: &mut [u8]) {
    write_ds4_prefix(state, b);
    b[9..11].copy_from_slice(&state.status.sensor_timestamp.to_le_bytes());
    common::encode_motion(
        &mut b[12..24],
        state.inputs.motion.gyroscope,
        state.inputs.motion.accelerometer,
    );
    // A zero count means "no update", not "all contacts released" to the host.
    b[32] = 1;
    b[33] = state.status.touch_sequence;
    encode_ds4_touches(&mut b[34..42], state.inputs.touches);
    b[29] = 0x1b;
}
fn encode_ds4_touches(bytes: &mut [u8], touches: [Option<DualShock4TouchContact>; 2]) {
    for (slot, contact) in touches.into_iter().enumerate() {
        let offset = slot * 4;
        common::pack_contact(
            &mut bytes[offset..offset + 4],
            contact.map(|contact| (contact.id(), contact.x(), contact.y())),
        );
    }
}

pub(super) fn advance_ds4_timing(state: &mut DualShock4SessionState) {
    state.status.sequence = state.status.sequence.wrapping_add(1);
    // 4 ms at 5.33 µs/tick. This matches the motion worker cadence and lets
    // hid-playstation produce monotonically timed samples.
    state.status.sensor_timestamp = state.status.sensor_timestamp.wrapping_add(750);
    if state.inputs.touches.iter().any(Option::is_some) {
        state.status.touch_sequence = state.status.touch_sequence.wrapping_add(1);
    }
}

#[cfg(test)]
pub(super) fn features(identity: [u8; 6]) -> BTreeMap<NativeHidReportKey, Vec<u8>> {
    features_with_data(identity, None)
}
pub(super) fn features_with_data(
    identity: [u8; 6],
    data: Option<DualShock4DeviceData>,
) -> BTreeMap<NativeHidReportKey, Vec<u8>> {
    const F: u8 = 0;
    let data = data.unwrap_or_default();
    dualshock4_feature_responses(identity)
        .into_iter()
        .map(|(report_id, bytes)| match report_id {
            0x02 => (report_id, data.calibration.to_vec()),
            0xa3 => (report_id, data.firmware.to_vec()),
            _ => (report_id, bytes),
        })
        .map(|(report_id, bytes)| {
            (
                NativeHidReportKey {
                    report_id,
                    report_type: F,
                },
                bytes,
            )
        })
        .collect()
}
pub(super) fn bluetooth_features(identity: [u8; 6]) -> BTreeMap<NativeHidReportKey, Vec<u8>> {
    bluetooth::features(identity)
        .into_iter()
        .map(|(report_id, bytes)| {
            (
                NativeHidReportKey {
                    report_id,
                    report_type: 0,
                },
                bytes,
            )
        })
        .collect()
}
