//! Compiled functional UAC2/HID profiles. These are deliberately not physical
//! controller-matching descriptors; notably the reference `DualSense` uses UAC1.
#[cfg(test)]
use gr_controller_wire::STANDARD_GAMEPAD_DESCRIPTOR;

pub use gr_controller_wire::registry::{ControllerId, UsbProfileSpec, ids};

/// Resolve the compiled USB profile for a controller family.
///
/// # Errors
///
/// Returns [`std::io::Error`] with kind [`std::io::ErrorKind::Other`] when `id`
/// is not a compiled registry family or its family entry has no USB profile.
pub fn spec(id: ControllerId) -> std::io::Result<&'static UsbProfileSpec> {
    gr_controller_wire::registry::find(id)
        .and_then(|family| family.usb_profile.as_ref())
        .ok_or_else(|| std::io::Error::other("unknown compiled USB profile"))
}
/// Compiled descriptors; session identity is restricted to a validated broker instance.
pub struct Profile {
    spec: UsbProfileSpec,
    device: [u8; 18],
    configuration: Vec<u8>,
    report: &'static [u8],
    playback: u8,
    microphone: u8,
    serial: Option<String>,
}
impl Profile {
    /// Reject a mismatched stream before any host attachment. Semantic channel
    /// order matters as well as sample count: haptics must never become speakers.
    #[must_use]
    pub fn accepts_playback(&self, format: &gr_audio_contract::PcmFormat) -> bool {
        format.sample_rate_hz() == 48_000 && format.channels() == self.spec.playback
    }
    #[must_use]
    pub fn accepts_microphone(&self, format: &gr_audio_contract::PcmFormat) -> bool {
        format.sample_rate_hz() == 48_000 && format.channels() == self.spec.microphone
    }
    #[must_use]
    /// Build a reviewed compiled composite profile.
    ///
    /// # Panics
    /// Panics if a compiled channel layout or descriptor exceeds USB limits.
    pub fn new(spec: &UsbProfileSpec) -> Self {
        let playback = u8::try_from(spec.playback.len()).expect("compiled playback layout fits");
        let microphone =
            u8::try_from(spec.microphone.len()).expect("compiled microphone layout fits");
        Self {
            spec: *spec,
            device: spec.device,
            configuration: configuration(spec.report.len(), playback, microphone),
            report: spec.report,
            playback,
            microphone,
            serial: None,
        }
    }
    /// Compile a session serial for isolation before attachment. The instance
    /// must come from administrator-owned broker configuration, never a client.
    /// Static profiles created by `new` retain their original descriptors.
    ///
    /// # Errors
    ///
    /// Returns [`std::io::Error`] with kind [`std::io::ErrorKind::Other`] when
    /// `instance` is empty, longer than 32 bytes, or contains anything other than
    /// lowercase ASCII letters, digits or `-`, or when `generation` is zero.
    pub fn for_session(
        spec: &UsbProfileSpec,
        instance: impl AsRef<str>,
        generation: u64,
    ) -> std::io::Result<Self> {
        let instance = instance.as_ref();
        if instance.is_empty()
            || instance.len() > 32
            || !instance
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            || generation == 0
        {
            return Err(std::io::Error::other(
                "invalid compiled USB session identity",
            ));
        }
        let mut profile = Self::new(spec);
        profile.serial = Some(format!("vg-{instance}-{generation:016x}"));
        profile.device[16] = 3;
        Ok(profile)
    }
    #[must_use]
    pub const fn numbered_reports(&self) -> bool {
        self.spec.numbered_reports
    }
    #[must_use]
    pub fn device(&self) -> &[u8] {
        &self.device
    }
    #[must_use]
    pub fn configuration(&self) -> &[u8] {
        &self.configuration
    }
    #[must_use]
    pub const fn report(&self) -> &'static [u8] {
        self.report
    }
    #[must_use]
    pub const fn playback_channels(&self) -> u8 {
        self.playback
    }
    #[must_use]
    pub const fn microphone_channels(&self) -> u8 {
        self.microphone
    }
    #[must_use]
    pub fn string(&self, index: u8) -> Option<Vec<u8>> {
        if index == 0 {
            return Some(vec![4, 3, 9, 4]);
        }
        let text = match index {
            1 => "Virtualgamepad",
            2 => self.spec.product_name,
            3 => self.serial.as_deref()?,
            _ => return None,
        };
        let mut bytes = vec![0, 3];
        for unit in text.encode_utf16() {
            bytes.extend(unit.to_le_bytes());
        }
        bytes[0] = u8::try_from(bytes.len()).ok()?;
        Some(bytes)
    }
}
fn channel_mask(channels: u8) -> u32 {
    match channels {
        4 => 0x33,
        2 => 3,
        _ => 0,
    }
}
fn input_terminal(bytes: &mut Vec<u8>, id: u8, terminal: u16, channels: u8) {
    let [low, high] = terminal.to_le_bytes();
    bytes.extend([17, 0x24, 2, id, low, high, 0, 0x10, channels]);
    bytes.extend(channel_mask(channels).to_le_bytes());
    bytes.extend([0, 0, 0, 0]);
}
fn output_terminal(bytes: &mut Vec<u8>, id: u8, terminal: u16, source: u8) {
    let [low, high] = terminal.to_le_bytes();
    bytes.extend([12, 0x24, 3, id, low, high, 0, source, 0x10, 0, 0, 0]);
}
fn stream(bytes: &mut Vec<u8>, interface: u8, terminal: u8, channels: u8, endpoint: u8) {
    bytes.extend([9, 4, interface, 0, 0, 1, 2, 0x20, 0]);
    bytes.extend([9, 4, interface, 1, 1, 1, 2, 0x20, 0]);
    bytes.extend([16, 0x24, 1, terminal, 0, 1, 1, 0, 0, 0, channels]);
    bytes.extend(channel_mask(channels).to_le_bytes());
    bytes.push(0);
    bytes.extend([6, 0x24, 2, 1, 2, 16]);
    let [low, high] = (49_u16 * u16::from(channels) * 2).to_le_bytes();
    // Adaptive playback, asynchronous capture; one high-speed millisecond.
    bytes.extend([
        7,
        5,
        endpoint,
        if endpoint & 0x80 == 0 { 9 } else { 5 },
        low,
        high,
        4,
    ]);
    bytes.extend([8, 0x25, 1, 0, 0, 0, 0, 0]);
}
fn configuration(report_length: usize, playback: u8, microphone: u8) -> Vec<u8> {
    let mut bytes = vec![9, 2, 0, 0, 4, 1, 0, 0x80, 250];
    bytes.extend([8, 11, 0, 3, 1, 0, 0x20, 0]); // Audio interface association.
    bytes.extend([9, 4, 0, 0, 0, 1, 1, 0x20, 0]);
    bytes.extend([9, 0x24, 1, 0, 2, 8, 75, 0, 0]);
    bytes.extend([8, 0x24, 10, 0x10, 1, 5, 0, 0]); // Fixed clock; rate/validity read-only.
    input_terminal(&mut bytes, 1, 0x0101, playback);
    output_terminal(&mut bytes, 3, 0x0301, 1);
    input_terminal(&mut bytes, 4, 0x0201, microphone);
    output_terminal(&mut bytes, 6, 0x0101, 4);
    stream(&mut bytes, 1, 1, playback, 1);
    stream(&mut bytes, 2, 6, microphone, 0x82);
    bytes.extend([9, 4, 3, 0, 2, 3, 0, 0, 0]);
    let length = u16::try_from(report_length)
        .expect("compiled HID report descriptor fits")
        .to_le_bytes();
    bytes.extend([9, 0x21, 0x11, 1, 0, 1, 0x22, length[0], length[1]]);
    bytes.extend([7, 5, 0x83, 3, 64, 0, 4]);
    bytes.extend([7, 5, 0x04, 3, 64, 0, 4]);
    let length = u16::try_from(bytes.len())
        .expect("compiled USB configuration fits")
        .to_le_bytes();
    bytes[2..4].copy_from_slice(&length);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_compiled_audio_families_have_usb_specs() {
        assert!(spec(ControllerId::new("test.unknown")).is_err());
        assert!(spec(ids::SWITCH_PRO).is_err());
        for family in gr_controller_wire::registry::FAMILIES {
            if let Some(usb) = &family.usb_profile {
                assert!(std::ptr::eq(spec(family.id).unwrap(), usb));
            } else {
                assert!(spec(family.id).is_err());
            }
        }
    }

    #[test]
    fn standard_hid_usb_identity_cannot_claim_the_native_xbox_wire_protocol() {
        for profile in [
            Profile::new(crate::profile::spec(crate::profile::ids::XBOX360).unwrap()),
            Profile::for_session(
                crate::profile::spec(crate::profile::ids::XBOX360).unwrap(),
                "test-lab",
                9,
            )
            .unwrap(),
        ] {
            assert_eq!(&profile.device()[8..12], &[0, 0, 0, 0]);
            assert_eq!(profile.report(), STANDARD_GAMEPAD_DESCRIPTOR);
            let other = Profile::new(crate::profile::spec(crate::profile::ids::DUALSENSE).unwrap());
            assert_eq!(&other.device()[8..12], &[0x4c, 0x05, 0xe6, 0x0c]);
        }
    }

    #[test]
    fn session_serial_is_exact_and_invalid_identity_is_rejected() {
        for id in [
            crate::profile::ids::DUALSENSE,
            crate::profile::ids::DUALSHOCK4,
            crate::profile::ids::XBOX360,
        ] {
            let static_profile = Profile::new(crate::profile::spec(id).unwrap());
            let profile =
                Profile::for_session(crate::profile::spec(id).unwrap(), "lab-test", 0x123).unwrap();
            assert_eq!(static_profile.device()[16], 0);
            assert_eq!(profile.device()[16], 3);
            assert_eq!(profile.configuration(), static_profile.configuration());
            assert_eq!(profile.report(), static_profile.report());
            let mut expected = vec![60, 3];
            for unit in "vg-lab-test-0000000000000123".encode_utf16() {
                expected.extend(unit.to_le_bytes());
            }
            expected[0] = u8::try_from(expected.len()).unwrap();
            assert_eq!(profile.string(3), Some(expected));
            assert!(profile.string(4).is_none());
        }
        for instance in [
            "",
            "../escape",
            "Upper",
            "a_b",
            "a/b",
            "a\n",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        ] {
            assert!(
                Profile::for_session(
                    crate::profile::spec(crate::profile::ids::DUALSENSE).unwrap(),
                    instance,
                    1
                )
                .is_err()
            );
        }
        assert!(
            Profile::for_session(
                crate::profile::spec(crate::profile::ids::DUALSENSE).unwrap(),
                "lab",
                0
            )
            .is_err()
        );
    }

    #[test]
    fn all_profiles_have_complete_lengths_and_separate_hid_audio_endpoints() {
        for (id, playback, microphone) in [
            (crate::profile::ids::DUALSENSE, 4, 2),
            (crate::profile::ids::DUALSHOCK4, 2, 1),
            (crate::profile::ids::XBOX360, 2, 1),
        ] {
            let p = Profile::new(crate::profile::spec(id).unwrap());
            let bytes = p.configuration();
            assert_eq!(
                usize::from(u16::from_le_bytes([bytes[2], bytes[3]])),
                bytes.len()
            );
            assert_eq!(p.playback_channels(), playback);
            assert_eq!(p.microphone_channels(), microphone);
            let mut offset = 0;
            let mut endpoints = Vec::new();
            let mut audio_lengths = 0;
            let mut interface = 255;
            while offset < bytes.len() {
                let size = usize::from(bytes[offset]);
                assert!(size >= 2);
                let descriptor = &bytes[offset..offset + size];
                match descriptor[1] {
                    4 => interface = descriptor[2],
                    5 => endpoints.push((interface, descriptor[2], descriptor[3])),
                    0x24 if interface == 0 => audio_lengths += size,
                    0x21 => assert_eq!(
                        usize::from(u16::from_le_bytes([descriptor[7], descriptor[8]])),
                        p.report().len()
                    ),
                    _ => {}
                }
                offset += size;
            }
            assert_eq!(audio_lengths, 75);
            assert_eq!(
                endpoints,
                [(1, 1, 9), (2, 0x82, 5), (3, 0x83, 3), (3, 4, 3)]
            );
            assert_eq!(p.device()[17], 1);
            for index in 0..=2 {
                let s = p.string(index).unwrap();
                assert_eq!(usize::from(s[0]), s.len());
            }
            assert!(p.string(3).is_none());
        }
    }
}
