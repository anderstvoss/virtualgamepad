use super::DualSenseHidOutput;

/// Source-derived 3-bit force levels per active trigger zone (1..=8).
///
/// The zone boundaries are inclusive indices in 0..=9, not physical travel.
/// Claim: ds-l0-device-adaptive-trigger-mode-parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualSenseTriggerZoneForces {
    pub active_zones: u16,
    pub start_zone: u8,
    pub end_zone: u8,
    pub strengths: [Option<u8>; 10],
}

/// Source-supported interpretation of one 11-byte `DualSense` effect block.
///
/// These are compatibility encoder parameters, not measured force/actuation.
/// Unsupported mode bytes or noncanonical parameter layouts preserve all bytes.
/// Claims: ds-l0-device-adaptive-trigger-mode-block,
/// ds-l0-device-adaptive-trigger-mode-parameters,
/// ds-l0-sdl-trigger-demo-modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DualSenseTriggerEffect {
    Off,
    Feedback {
        zones: DualSenseTriggerZoneForces,
    },
    Weapon {
        start_zone: u8,
        end_zone: u8,
        strength: u8,
    },
    Vibration {
        zones: DualSenseTriggerZoneForces,
        frequency_code: u8,
    },
    Unknown {
        mode: u8,
        raw: [u8; 11],
    },
}

/// One trigger's effect bytes and whether this report actually updates it.
/// `effect` is absent if the host did not set that side's validity bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualSenseTriggerEffectUpdate {
    pub valid: bool,
    pub raw: [u8; 11],
    pub effect: Option<DualSenseTriggerEffect>,
}

/// Decode the source-pinned 0x05 / 0x21 / 0x25 / 0x26 effect layouts.
///
/// Force levels are 1..=8, zone indices 0..=9. Vibration frequency is
/// an *unscaled native code*, not verified hertz. SDL demo modes 0x01/0x06
/// intentionally remain Unknown (ds-l0-sdl-trigger-demo-modes).
#[must_use]
pub fn decode_dualsense_trigger_effect(raw: [u8; 11]) -> DualSenseTriggerEffect {
    let unknown = || DualSenseTriggerEffect::Unknown { mode: raw[0], raw };
    match raw[0] {
        0x05 if raw[1..].iter().all(|byte| *byte == 0) => DualSenseTriggerEffect::Off,
        0x25 => {
            let zone_mask = u16::from_le_bytes([raw[1], raw[2]]);
            if zone_mask & !0x03ff != 0
                || zone_mask.count_ones() != 2
                || raw[3] > 7
                || raw[4..].iter().any(|byte| *byte != 0)
            {
                return unknown();
            }
            DualSenseTriggerEffect::Weapon {
                start_zone: u8::try_from(zone_mask.trailing_zeros()).unwrap_or_default(),
                end_zone: u8::try_from(zone_mask.ilog2()).unwrap_or_default(),
                strength: raw[3] + 1,
            }
        }
        0x21 | 0x26 => {
            let zone_mask = u16::from_le_bytes([raw[1], raw[2]]);
            let strength_bits = u32::from_le_bytes([raw[3], raw[4], raw[5], raw[6]]);
            if zone_mask == 0
                || zone_mask & !0x03ff != 0
                || strength_bits >> 30 != 0
                || raw[7] != 0
                || raw[8] != 0
                || raw[10] != 0
                || (raw[0] == 0x21 && raw[9] != 0)
            {
                return unknown();
            }
            let mut strengths = [None; 10];
            for (zone, strength) in strengths.iter_mut().enumerate() {
                let encoded = ((strength_bits >> (zone * 3)) & 7) as u8;
                if zone_mask & (1 << zone) != 0 {
                    *strength = Some(encoded + 1);
                } else if encoded != 0 {
                    return unknown();
                }
            }
            let zones = DualSenseTriggerZoneForces {
                active_zones: zone_mask,
                start_zone: u8::try_from(zone_mask.trailing_zeros()).unwrap_or_default(),
                end_zone: u8::try_from(zone_mask.ilog2()).unwrap_or_default(),
                strengths,
            };
            if raw[0] == 0x21 {
                DualSenseTriggerEffect::Feedback { zones }
            } else {
                DualSenseTriggerEffect::Vibration {
                    zones,
                    frequency_code: raw[9],
                }
            }
        }
        _ => unknown(),
    }
}

impl DualSenseHidOutput {
    /// Return (right, left) trigger updates from a USB report; None for
    /// unrecognized reports. Raw bytes are retained even when validity is
    /// unset. Validity bits are 0x04 (right) and 0x08 (left) of flag0.
    /// Claims: ds-l0-sdl-trigger-demo-modes, ds-l0-device-adaptive-trigger-mode-block.
    #[must_use]
    pub fn trigger_effects(
        &self,
    ) -> Option<(DualSenseTriggerEffectUpdate, DualSenseTriggerEffectUpdate)> {
        let Self::UsbOutput {
            valid_flag0,
            right_trigger_effect,
            left_trigger_effect,
            ..
        } = self
        else {
            return None;
        };
        Some(decode_trigger_updates(
            *valid_flag0,
            *right_trigger_effect,
            *left_trigger_effect,
        ))
    }
}

pub(super) fn decode_trigger_updates(
    valid_flag0: u8,
    right: [u8; 11],
    left: [u8; 11],
) -> (DualSenseTriggerEffectUpdate, DualSenseTriggerEffectUpdate) {
    let update = |raw: [u8; 11], valid: bool| DualSenseTriggerEffectUpdate {
        valid,
        raw,
        effect: valid.then(|| decode_dualsense_trigger_effect(raw)),
    };
    (
        update(right, valid_flag0 & 0x04 != 0),
        update(left, valid_flag0 & 0x08 != 0),
    )
}

#[cfg(test)]
mod dualsense_trigger_effect_tests {
    use super::*;
    use crate::dualsense::decode_dualsense_hid_output;

    // Source claims: ds-l0-device-adaptive-trigger-mode-block,
    // ds-l0-device-adaptive-trigger-mode-parameters.
    #[test]
    fn off_reset_and_unpinned_sdl_demo_modes_keep_raw() {
        let reset = [0x05, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            decode_dualsense_trigger_effect(reset),
            DualSenseTriggerEffect::Off
        );
        let mut nonzero_reset = reset;
        nonzero_reset[10] = 1;
        assert_eq!(
            decode_dualsense_trigger_effect(nonzero_reset),
            DualSenseTriggerEffect::Unknown {
                mode: 0x05,
                raw: nonzero_reset
            }
        );
        // ds-l0-sdl-trigger-demo-modes: SDL sends 0x01 and 0x06, but
        // the demonstration does not pin general parameter semantics.
        for (mode, p1, p2, p3) in [(0x01, 0, 110, 0), (0x06, 15, 63, 128)] {
            let mut raw = [0; 11];
            raw[0..4].copy_from_slice(&[mode, p1, p2, p3]);
            assert_eq!(
                decode_dualsense_trigger_effect(raw),
                DualSenseTriggerEffect::Unknown { mode, raw }
            );
        }
        let mut unknown = [0; 11];
        unknown[0] = 0xfe;
        unknown[10] = 0xa5;
        assert_eq!(
            decode_dualsense_trigger_effect(unknown),
            DualSenseTriggerEffect::Unknown {
                mode: 0xfe,
                raw: unknown
            }
        );
    }

    // ds-l0-device-adaptive-trigger-mode-parameters: 10 zone bits,
    // two Weapon boundary positions and one-based force levels.
    #[test]
    fn weapon_minimum_maximum_and_invalid_masks() {
        let mut lowest = [0; 11];
        lowest[0..3].copy_from_slice(&[0x25, 0x03, 0]);
        assert_eq!(
            decode_dualsense_trigger_effect(lowest),
            DualSenseTriggerEffect::Weapon {
                start_zone: 0,
                end_zone: 1,
                strength: 1
            }
        );
        let mut highest = [0; 11];
        highest[0..4].copy_from_slice(&[0x25, 0, 0x03, 7]);
        assert_eq!(
            decode_dualsense_trigger_effect(highest),
            DualSenseTriggerEffect::Weapon {
                start_zone: 8,
                end_zone: 9,
                strength: 8
            }
        );
        for (slot, value) in [(1, 0_u8), (2, 0x80), (3, 8), (10, 1)] {
            let mut malformed = lowest;
            malformed[slot] = value;
            assert!(matches!(
                decode_dualsense_trigger_effect(malformed),
                DualSenseTriggerEffect::Unknown { raw, .. } if raw == malformed
            ));
        }
    }

    // ds-l0-device-adaptive-trigger-mode-parameters:
    // LE16 active-zone mask; LE32 three bits per zone (1..=8 exposed).
    #[test]
    fn feedback_minimum_maximum_and_unpinned_parameters() {
        let mut min = [0; 11];
        min[0..3].copy_from_slice(&[0x21, 1, 0]);
        let mut min_levels = [None; 10];
        min_levels[0] = Some(1);
        assert_eq!(
            decode_dualsense_trigger_effect(min),
            DualSenseTriggerEffect::Feedback {
                zones: DualSenseTriggerZoneForces {
                    active_zones: 1,
                    start_zone: 0,
                    end_zone: 0,
                    strengths: min_levels
                }
            }
        );
        let mut max = [0; 11];
        max[0..7].copy_from_slice(&[0x21, 0xff, 0x03, 0xff, 0xff, 0xff, 0x3f]);
        assert_eq!(
            decode_dualsense_trigger_effect(max),
            DualSenseTriggerEffect::Feedback {
                zones: DualSenseTriggerZoneForces {
                    active_zones: 0x03ff,
                    start_zone: 0,
                    end_zone: 9,
                    strengths: [Some(8); 10]
                }
            }
        );
        for (slot, value) in [(1, 0), (2, 0x80), (6, 0x80), (7, 1), (9, 1)] {
            let mut malformed = min;
            malformed[slot] = value;
            assert!(matches!(
                decode_dualsense_trigger_effect(malformed),
                DualSenseTriggerEffect::Unknown { raw, .. } if raw == malformed
            ));
        }
        let mut inactive_force = min;
        inactive_force[3] = 0x08; // Only zone 0 is marked active.
        assert!(matches!(
            decode_dualsense_trigger_effect(inactive_force),
            DualSenseTriggerEffect::Unknown { .. }
        ));
    }

    // ds-l0-device-adaptive-trigger-mode-parameters:
    // Frequency is a native code, not a verified Hz conversion.
    #[test]
    fn vibration_minimum_maximum_and_frequency_code() {
        let mut min = [0; 11];
        min[0..3].copy_from_slice(&[0x26, 1, 0]);
        let mut levels = [None; 10];
        levels[0] = Some(1);
        assert_eq!(
            decode_dualsense_trigger_effect(min),
            DualSenseTriggerEffect::Vibration {
                zones: DualSenseTriggerZoneForces {
                    active_zones: 1,
                    start_zone: 0,
                    end_zone: 0,
                    strengths: levels
                },
                frequency_code: 0
            }
        );
        let mut max = [0; 11];
        max[0..7].copy_from_slice(&[0x26, 0xff, 0x03, 0xff, 0xff, 0xff, 0x3f]);
        max[9] = u8::MAX;
        assert_eq!(
            decode_dualsense_trigger_effect(max),
            DualSenseTriggerEffect::Vibration {
                zones: DualSenseTriggerZoneForces {
                    active_zones: 0x03ff,
                    start_zone: 0,
                    end_zone: 9,
                    strengths: [Some(8); 10]
                },
                frequency_code: u8::MAX
            }
        );
    }

    // ds-l0-sdl-trigger-demo-modes pins right=0x04 and left=0x08.
    // A report without valid bits is not a command to turn effects off.
    #[test]
    fn usb_side_validity_and_native_byte_agreement() {
        let mut right_raw = [0; 11];
        right_raw[0..4].copy_from_slice(&[0x25, 0x03, 0, 7]);
        let mut left_raw = [0; 11];
        left_raw[0..3].copy_from_slice(&[0x21, 1, 0]);
        for length in [47, 62] {
            for flags in [0, 0x04, 0x08, 0x0c] {
                let mut raw = vec![0; length];
                raw[0] = flags;
                raw[10..21].copy_from_slice(&right_raw);
                raw[21..32].copy_from_slice(&left_raw);
                let output = decode_dualsense_hid_output(Some(0x02), raw.clone());
                let (right, left) = output.trigger_effects().expect("valid USB frame");
                assert_eq!(right.raw, right_raw);
                assert_eq!(left.raw, left_raw);
                assert_eq!(right.valid, flags & 0x04 != 0);
                assert_eq!(left.valid, flags & 0x08 != 0);
                assert_eq!(
                    right.effect,
                    (flags & 0x04 != 0).then(|| decode_dualsense_trigger_effect(right_raw))
                );
                assert_eq!(
                    left.effect,
                    (flags & 0x08 != 0).then(|| decode_dualsense_trigger_effect(left_raw))
                );
                let DualSenseHidOutput::UsbOutput { raw: retained, .. } = output else {
                    panic!("expected USB report");
                };
                assert_eq!(retained, raw);
            }
        }
        assert!(
            decode_dualsense_hid_output(Some(0x31), vec![0; 77])
                .trigger_effects()
                .is_none(),
            "Bluetooth output is not parsed by this USB-only path"
        );
    }
}
