//! Sample transport contracts. Directions always describe the virtual controller.
use crate::AudioError;

/// Host-visible audio topology selected once, before resources are opened.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum AudioExposure {
    #[default]
    Disabled,
    /// Functional host endpoints, with explicitly documented topology differences.
    Emulated,
}

/// Exactly one owner for every exposed group in the selected direction.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum AudioAccess {
    #[default]
    Samples,
    NativeClient,
}

/// Immutable creation policy; changing it requires a new controller.
/// Playback/microphone access each applies to all exposed groups in that direction.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AudioOptions {
    exposure: AudioExposure,
    playback: AudioAccess,
    microphone: AudioAccess,
}
impl AudioOptions {
    #[must_use]
    pub const fn new(exposure: AudioExposure) -> Self {
        Self {
            exposure,
            playback: AudioAccess::Samples,
            microphone: AudioAccess::Samples,
        }
    }
    #[must_use]
    pub const fn with_playback_access(mut self, access: AudioAccess) -> Self {
        self.playback = access;
        self
    }
    #[must_use]
    pub const fn with_microphone_access(mut self, access: AudioAccess) -> Self {
        self.microphone = access;
        self
    }
    #[must_use]
    pub const fn exposure(self) -> AudioExposure {
        self.exposure
    }
    #[must_use]
    pub const fn playback_access(self) -> AudioAccess {
        self.playback
    }
    #[must_use]
    pub const fn microphone_access(self) -> AudioAccess {
        self.microphone
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SampleDirection {
    HostToController,
    ControllerToHost,
}

/// Semantic roles, independent of desktop surround-speaker labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AudioChannel {
    AudibleLeft,
    AudibleRight,
    Speaker,
    Microphone,
    MicrophoneLeft,
    MicrophoneRight,
    HapticLeft,
    HapticRight,
}

/// Interleaved signed 16-bit PCM. Future encodings need an explicit API extension.
/// The format describes transport, not physical fidelity or resampling policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PcmFormat {
    rate: u32,
    channels: Box<[AudioChannel]>,
}
impl PcmFormat {
    /// # Errors
    /// Rejects zero rate, empty/oversized layouts and repeated semantic channels.
    pub fn new(rate: u32, channels: &[AudioChannel]) -> Result<Self, AudioError> {
        if rate == 0
            || channels.is_empty()
            || channels.len() > 32
            || channels
                .iter()
                .enumerate()
                .any(|(i, ch)| channels[..i].contains(ch))
        {
            return Err(AudioError::InvalidRequirement);
        }
        Ok(Self {
            rate,
            channels: channels.into(),
        })
    }
    #[must_use]
    pub const fn sample_rate_hz(&self) -> u32 {
        self.rate
    }
    #[must_use]
    pub fn channels(&self) -> &[AudioChannel] {
        &self.channels
    }
}

/// Controller-defined stream group. Shared channels have one clock and sample owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioStreamDescription {
    name: &'static str,
    direction: SampleDirection,
    format: PcmFormat,
}
impl AudioStreamDescription {
    #[must_use]
    pub const fn new(name: &'static str, direction: SampleDirection, format: PcmFormat) -> Self {
        Self {
            name,
            direction,
            format,
        }
    }
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }
    #[must_use]
    pub const fn direction(&self) -> SampleDirection {
        self.direction
    }
    #[must_use]
    pub const fn format(&self) -> &PcmFormat {
        &self.format
    }
}
/// A controller-owned profile, not a claim of identical USB descriptors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioProfile {
    id: &'static str,
    streams: Box<[AudioStreamDescription]>,
    onboard_speaker_source: Option<AudioChannel>,
    limitation: &'static str,
}
impl AudioProfile {
    #[must_use]
    pub fn new(
        id: &'static str,
        streams: &[AudioStreamDescription],
        limitation: &'static str,
    ) -> Self {
        Self {
            id,
            streams: streams.into(),
            onboard_speaker_source: None,
            limitation,
        }
    }
    /// Semantic playback channel routed to the controller's built-in speaker,
    /// when the provider has a documented mapping for that controller profile.
    #[must_use]
    pub const fn with_onboard_speaker_source(mut self, source: AudioChannel) -> Self {
        self.onboard_speaker_source = Some(source);
        self
    }
    #[must_use]
    pub const fn id(&self) -> &'static str {
        self.id
    }
    #[must_use]
    pub fn streams(&self) -> &[AudioStreamDescription] {
        &self.streams
    }
    #[must_use]
    pub const fn onboard_speaker_source(&self) -> Option<AudioChannel> {
        self.onboard_speaker_source
    }
    #[must_use]
    pub const fn limitation(&self) -> &'static str {
        self.limitation
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AudioError;
    use AudioChannel::{
        AudibleLeft, AudibleRight, HapticLeft, HapticRight, Microphone, MicrophoneLeft,
        MicrophoneRight, Speaker,
    };

    const DISTINCT: [AudioChannel; 8] = [
        AudibleLeft,
        AudibleRight,
        Speaker,
        Microphone,
        MicrophoneLeft,
        MicrophoneRight,
        HapticLeft,
        HapticRight,
    ];

    #[test]
    fn pcm_format_accepts_the_lowest_rate_and_one_channel() {
        let format = PcmFormat::new(1, &[Microphone]).unwrap();
        assert_eq!(format.sample_rate_hz(), 1);
        assert_eq!(format.channels(), &[Microphone][..]);
    }

    #[test]
    fn pcm_format_accepts_all_eight_semantic_channels_in_order() {
        let format = PcmFormat::new(48_000, &DISTINCT).unwrap();
        assert_eq!(format.sample_rate_hz(), 48_000);
        assert_eq!(format.channels(), &DISTINCT[..]);
    }

    #[test]
    fn pcm_format_rejects_a_zero_rate() {
        assert_eq!(
            PcmFormat::new(0, &[AudibleLeft]),
            Err(AudioError::InvalidRequirement)
        );
    }

    #[test]
    fn pcm_format_rejects_an_empty_layout() {
        assert_eq!(
            PcmFormat::new(48_000, &[]),
            Err(AudioError::InvalidRequirement)
        );
    }

    #[test]
    fn pcm_format_rejects_adjacent_and_separated_duplicates() {
        assert_eq!(
            PcmFormat::new(48_000, &[AudibleLeft, AudibleLeft]),
            Err(AudioError::InvalidRequirement)
        );
        assert_eq!(
            PcmFormat::new(48_000, &[HapticLeft, AudibleRight, HapticLeft]),
            Err(AudioError::InvalidRequirement)
        );
    }

    #[test]
    fn pcm_format_rejects_a_ninth_channel_because_no_variant_is_left() {
        let mut nine = DISTINCT.to_vec();
        nine.push(AudibleLeft);
        assert_eq!(
            PcmFormat::new(48_000, &nine),
            Err(AudioError::InvalidRequirement)
        );
    }

    #[test]
    fn pcm_format_compares_by_rate_and_channel_order() {
        let format = PcmFormat::new(48_000, &[AudibleLeft, AudibleRight]).unwrap();
        assert_eq!(
            format,
            PcmFormat::new(48_000, &[AudibleLeft, AudibleRight]).unwrap()
        );
        assert_ne!(
            format,
            PcmFormat::new(44_100, &[AudibleLeft, AudibleRight]).unwrap()
        );
        assert_ne!(
            format,
            PcmFormat::new(48_000, &[AudibleRight, AudibleLeft]).unwrap()
        );
    }

    #[test]
    fn audio_options_default_to_disabled_with_sample_access() {
        let options = AudioOptions::default();
        assert_eq!(options.exposure(), AudioExposure::Disabled);
        assert_eq!(options.playback_access(), AudioAccess::Samples);
        assert_eq!(options.microphone_access(), AudioAccess::Samples);
        assert_eq!(options, AudioOptions::new(AudioExposure::Disabled));
    }

    #[test]
    fn audio_options_new_sets_exposure_and_keeps_sample_access() {
        let options = AudioOptions::new(AudioExposure::Emulated);
        assert_eq!(options.exposure(), AudioExposure::Emulated);
        assert_eq!(options.playback_access(), AudioAccess::Samples);
        assert_eq!(options.microphone_access(), AudioAccess::Samples);
    }

    #[test]
    fn audio_options_builders_change_one_direction_at_a_time() {
        let playback = AudioOptions::new(AudioExposure::Emulated)
            .with_playback_access(AudioAccess::NativeClient);
        assert_eq!(playback.exposure(), AudioExposure::Emulated);
        assert_eq!(playback.playback_access(), AudioAccess::NativeClient);
        assert_eq!(playback.microphone_access(), AudioAccess::Samples);

        let both = playback.with_microphone_access(AudioAccess::NativeClient);
        assert_eq!(both.playback_access(), AudioAccess::NativeClient);
        assert_eq!(both.microphone_access(), AudioAccess::NativeClient);

        let back = both
            .with_playback_access(AudioAccess::Samples)
            .with_microphone_access(AudioAccess::Samples);
        assert_eq!(back, AudioOptions::new(AudioExposure::Emulated));
    }

    #[test]
    fn audio_options_builders_are_const_constructible() {
        const OPTIONS: AudioOptions = AudioOptions::new(AudioExposure::Emulated)
            .with_playback_access(AudioAccess::NativeClient);
        assert_eq!(OPTIONS.exposure(), AudioExposure::Emulated);
        assert_eq!(OPTIONS.playback_access(), AudioAccess::NativeClient);
    }

    #[test]
    fn stream_description_exposes_constructor_inputs() {
        let format = PcmFormat::new(48_000, &[AudibleLeft, AudibleRight]).unwrap();
        let description = AudioStreamDescription::new(
            "headset",
            SampleDirection::HostToController,
            format.clone(),
        );
        assert_eq!(description.name(), "headset");
        assert_eq!(description.direction(), SampleDirection::HostToController);
        assert_eq!(description.format(), &format);
        assert_eq!(
            description,
            AudioStreamDescription::new("headset", SampleDirection::HostToController, format)
        );
    }

    #[test]
    fn stream_description_keeps_capture_direction() {
        let format = PcmFormat::new(48_000, &[Microphone]).unwrap();
        let description =
            AudioStreamDescription::new("microphone", SampleDirection::ControllerToHost, format);
        assert_eq!(description.name(), "microphone");
        assert_eq!(description.direction(), SampleDirection::ControllerToHost);
        assert_eq!(description.format().channels(), &[Microphone][..]);
    }

    fn stream() -> AudioStreamDescription {
        AudioStreamDescription::new(
            "headset",
            SampleDirection::HostToController,
            PcmFormat::new(48_000, &[AudibleLeft, AudibleRight]).unwrap(),
        )
    }

    #[test]
    fn profile_exposes_constructor_inputs_without_an_onboard_speaker() {
        let profile = AudioProfile::new("profile.test", &[stream()], "no impulse motors");
        assert_eq!(profile.id(), "profile.test");
        assert_eq!(profile.streams(), &[stream()][..]);
        assert_eq!(profile.limitation(), "no impulse motors");
        assert_eq!(profile.onboard_speaker_source(), None);
    }

    #[test]
    fn profile_with_onboard_speaker_source_records_the_semantic_channel() {
        let profile = AudioProfile::new("profile.test", &[stream()], "reduced fidelity")
            .with_onboard_speaker_source(Speaker);
        assert_eq!(profile.onboard_speaker_source(), Some(Speaker));
        assert_eq!(profile.streams(), &[stream()][..]);
        assert_eq!(profile.limitation(), "reduced fidelity");
        assert_eq!(profile.id(), "profile.test");
    }

    #[test]
    fn profile_constructor_accepts_an_empty_stream_list() {
        let profile = AudioProfile::new("profile.empty", &[], "");
        assert!(profile.streams().is_empty());
        assert_eq!(profile.id(), "profile.empty");
        assert_eq!(profile.limitation(), "");
        assert_eq!(profile.onboard_speaker_source(), None);
    }
}
