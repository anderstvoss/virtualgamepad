//! Internal Sony Bluetooth HIDP CRC-32 framing.

fn update_crc(mut crc: u32, byte: u8) -> u32 {
    crc ^= u32::from(byte);
    for _ in 0..8 {
        crc = (crc >> 1) ^ if crc & 1 != 0 { 0xedb8_8320 } else { 0 };
    }
    crc
}

/// Reflected IEEE CRC-32 of the seed followed by the ordered chunks,
/// excluding the CRC trailer; the result is in little-endian wire order.
pub(super) fn checksum(seed: u8, chunks: &[&[u8]]) -> [u8; 4] {
    let mut crc = update_crc(u32::MAX, seed);
    for &chunk in chunks {
        for &byte in chunk {
            crc = update_crc(crc, byte);
        }
    }
    (!crc).to_le_bytes()
}

#[cfg(test)]
mod tests {
    use super::checksum;

    #[test]
    fn known_seeded_crc_vectors() {
        // Independent IEEE CRC-32 vectors of seed || ASCII "123456789".
        for (seed, expected) in [
            (0xa1, [0x11, 0x24, 0xed, 0x88]),
            (0xa2, [0x12, 0x9f, 0xda, 0x63]),
            (0xa3, [0x2c, 0xf4, 0x18, 0x8c]),
        ] {
            assert_eq!(checksum(seed, &[b"123456789"]), expected);
            assert_eq!(checksum(seed, &[b"1", b"", b"2345", b"6789"]), expected);
        }
    }

    #[test]
    fn report_id_and_payload_chunks_match_contiguous_crc() {
        let payload: [u8; 73] = std::array::from_fn(|i| u8::try_from(i).unwrap());
        for (seed, expected) in [
            (0xa1, [0x06, 0xa4, 0xa8, 0x47]),
            (0xa2, [0xe0, 0xea, 0x3a, 0x98]),
            (0xa3, [0x7d, 0x2d, 0x64, 0x64]),
        ] {
            let mut contiguous = [0_u8; 74];
            contiguous[0] = 0x11;
            contiguous[1..].copy_from_slice(&payload);
            assert_eq!(checksum(seed, &[&[0x11], &payload]), expected);
            assert_eq!(checksum(seed, &[&contiguous]), expected);
        }
    }
}
