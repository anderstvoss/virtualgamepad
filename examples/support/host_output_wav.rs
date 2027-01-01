use std::{
    fs::{File, OpenOptions},
    io::{self, BufWriter, Seek, Write},
    path::{Path, PathBuf},
};
use virtualgamepad::{WiiSpeakerConfiguration, WiiSpeakerDataDisposition, WiiSpeakerFormat};

pub struct SpeakerWav {
    path: PathBuf,
    segment: Option<Segment>,
    segment_count: usize,
}

impl SpeakerWav {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            segment: None,
            segment_count: 0,
        }
    }

    pub fn write(
        &mut self,
        configuration: WiiSpeakerConfiguration,
        disposition: WiiSpeakerDataDisposition,
        pcm: &[i16],
    ) -> io::Result<()> {
        if disposition != WiiSpeakerDataDisposition::Decoded || pcm.is_empty() {
            return Ok(());
        }
        let Some(rate) = configuration.sample_rate_hz else {
            return Ok(());
        };
        let clock = (configuration.format, configuration.divisor);
        if self
            .segment
            .as_ref()
            .is_some_and(|segment| segment.clock != clock)
        {
            self.finish()?;
        }
        if self.segment.is_none() {
            let path = if self.segment_count == 0 {
                self.path.clone()
            } else {
                self.path
                    .with_extension(format!("{}.wav", self.segment_count + 1))
            };
            self.segment = Some(Segment::new(&path, clock, rate)?);
            self.segment_count += 1;
        }
        let segment = self.segment.as_mut().expect("segment was just created");
        let bytes = u32::try_from(pcm.len().saturating_mul(2)).map_err(io::Error::other)?;
        let next_length = segment
            .length
            .checked_add(bytes)
            .filter(|length| *length <= u32::MAX - 36)
            .ok_or_else(|| io::Error::other("WAV segment exceeds RIFF size limit"))?;
        for sample in pcm {
            segment.file.write_all(&sample.to_le_bytes())?;
        }
        segment.length = next_length;
        Ok(())
    }

    pub fn finish(&mut self) -> io::Result<()> {
        if let Some(mut segment) = self.segment.take() {
            segment.file.rewind()?;
            segment
                .file
                .write_all(&wav_header(segment.rate, segment.length))?;
            segment.file.flush()?;
        }
        Ok(())
    }
}

struct Segment {
    file: BufWriter<File>,
    clock: (WiiSpeakerFormat, u16),
    rate: u32,
    length: u32,
}

impl Segment {
    fn new(path: &Path, clock: (WiiSpeakerFormat, u16), rate: u32) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = BufWriter::new(options.open(path)?);
        file.write_all(&wav_header(rate, 0))?;
        Ok(Self {
            file,
            clock,
            rate,
            length: 0,
        })
    }
}

fn wav_header(rate: u32, length: u32) -> [u8; 44] {
    let mut header =
        *b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\0\0\0\0\0\0\0\0\x02\0\x10\0data\0\0\0\0";
    header[4..8].copy_from_slice(&(36 + length).to_le_bytes());
    header[24..28].copy_from_slice(&rate.to_le_bytes());
    header[28..32].copy_from_slice(&(rate * 2).to_le_bytes());
    header[40..44].copy_from_slice(&length.to_le_bytes());
    header
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_pcm_header_has_native_rate_and_payload_size() {
        let header = wav_header(6_000_000 / 3_072, 80);
        assert_eq!(&header[..4], b"RIFF");
        assert_eq!(&header[4..8], &116_u32.to_le_bytes());
        assert_eq!(&header[22..24], &1_u16.to_le_bytes());
        assert_eq!(&header[24..28], &1953_u32.to_le_bytes());
        assert_eq!(&header[28..32], &3906_u32.to_le_bytes());
        assert_eq!(&header[34..36], &16_u16.to_le_bytes());
        assert_eq!(&header[36..40], b"data");
        assert_eq!(&header[40..44], &80_u32.to_le_bytes());
    }
}
