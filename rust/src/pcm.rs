use crate::{Error, ErrorKind};

/// How headerless input audio codes each sample.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PcmEncoding {
    /// Signed 16-bit little-endian samples. The default.
    #[default]
    Pcm16,
    /// G.711 mu-law, one byte per sample, at 8 kHz mono. Only Prism sessions
    /// opened with `RealtimeAudioFormat::Mulaw` take and return it.
    Mulaw,
}

/// Headerless input audio: PCM16 by default, or 8 kHz mono mu-law for Prism.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PcmFormat {
    /// Frames per second: 8000, 16000, 24000, or 48000; 8000 for mu-law.
    pub sample_rate: u32,
    /// One for mono, two for interleaved stereo; one for mu-law.
    pub channels: u16,
    /// Sample coding. Defaults to PCM16.
    pub encoding: PcmEncoding,
}
impl Default for PcmFormat {
    fn default() -> Self {
        Self::new(16_000, 1)
    }
}
impl PcmFormat {
    /// Describe PCM16 input. `validate` checks the rate and channel count when
    /// the format is used.
    pub fn new(sample_rate: u32, channels: u16) -> Self {
        Self {
            sample_rate,
            channels,
            encoding: PcmEncoding::Pcm16,
        }
    }
    /// Describe 8 kHz mono G.711 mu-law, the audio a mu-law Prism session
    /// takes and returns.
    pub fn mulaw() -> Self {
        Self {
            sample_rate: 8_000,
            channels: 1,
            encoding: PcmEncoding::Mulaw,
        }
    }
    /// Bytes in one frame: one sample for each channel.
    pub(crate) fn frame_bytes(self) -> usize {
        let sample_bytes = match self.encoding {
            PcmEncoding::Pcm16 => 2,
            PcmEncoding::Mulaw => 1,
        };
        self.channels as usize * sample_bytes
    }
    pub(crate) fn validate(self) -> Result<(), Error> {
        let (supported, rule) = match self.encoding {
            PcmEncoding::Pcm16 => (
                matches!(self.sample_rate, 8000 | 16000 | 24000 | 48000)
                    && matches!(self.channels, 1 | 2),
                "use PCM16 at 8, 16, 24 or 48 kHz, with one or two channels",
            ),
            PcmEncoding::Mulaw => (
                self.sample_rate == 8000 && self.channels == 1,
                "use mu-law at 8 kHz with one channel",
            ),
        };
        if supported {
            Ok(())
        } else {
            Err(Error::new(ErrorKind::AudioFormat, rule))
        }
    }
}

// Matches the shared audioop vectors, including floor rounding for negative values.
// Feed at most SOURCE_BYTES at a time so conversion allocations stay bounded.
pub(crate) const SOURCE_BYTES: usize = 16_384;
#[derive(Clone)]
pub(crate) struct InputAudio {
    format: PcmFormat,
    pending: Vec<u8>,
    phase: i32,
    previous: i32,
}
impl InputAudio {
    pub fn new(format: PcmFormat) -> Self {
        debug_assert_eq!(
            format.encoding,
            PcmEncoding::Pcm16,
            "the converter reads PCM16"
        );
        Self {
            format,
            pending: Vec::new(),
            phase: -16_000,
            previous: 0,
        }
    }
    pub fn feed(&mut self, data: &[u8]) -> Vec<u8> {
        debug_assert!(data.len() <= SOURCE_BYTES);
        self.pending.extend_from_slice(data);
        let frame = self.format.channels as usize * 2;
        let complete = self.pending.len() / frame * frame;
        let mut output = Vec::new();
        for sample in self.pending[..complete].chunks_exact(frame) {
            let mut current = i16::from_le_bytes([sample[0], sample[1]]) as i32;
            if frame == 4 {
                current =
                    (current + i16::from_le_bytes([sample[2], sample[3]]) as i32).div_euclid(2);
            }
            self.phase += 16_000;
            while self.phase >= 0 {
                let value = (self.previous * self.phase + current * (16_000 - self.phase))
                    .div_euclid(16_000);
                output.extend_from_slice(&(value as i16).to_le_bytes());
                self.phase -= self.format.sample_rate as i32;
            }
            self.previous = current;
        }
        self.pending.drain(..complete);
        output
    }
    pub fn finish(&self) -> Result<(), Error> {
        if !self.pending.is_empty() {
            return Err(Error::new(
                ErrorKind::AudioFormat,
                "audio ended with an incomplete PCM16 frame",
            ));
        }
        Ok(())
    }
}
