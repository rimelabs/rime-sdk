//! Streaming speech recognition for one caller-ended utterance.
pub(crate) const MAX_TRANSCRIPT_BYTES: usize = 1024 * 1024;

mod audio;
mod protocol;
mod queue;
mod stream;
#[cfg(test)]
mod tests;
mod transcribe;
mod transport;
pub use transcribe::{TranscribeOptions, Transcription};

use crate::{client::validate_timeout, Client, Error, ErrorKind};
pub use audio::{PcmEncoding, PcmFormat};
use bytes::Bytes;
use futures_core::Stream;
use std::time::Duration;
pub use stream::TranscriptStream;

/// Transcript formatting intent, not a guarantee of exact tokens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum TranscriptionMode {
    /// Normalize speech to written text.
    #[default]
    Written,
    /// Preserve spoken wording.
    Verbatim,
}

/// Meaning of streaming text updates. Fixed for each utterance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum TranscriptionOutputContract {
    /// Replace provisional text with each partial snapshot.
    #[default]
    RevisedHypotheses,
    /// Append permanent fragments exactly, including server separators.
    AppendFragments,
}
impl TranscriptionOutputContract {
    pub(super) fn wire(self) -> i32 {
        match self {
            Self::RevisedHypotheses => {
                rimelabs_api::StreamingOutputContract::RevisedHypotheses as i32
            }
            Self::AppendFragments => rimelabs_api::StreamingOutputContract::AppendFragments as i32,
        }
    }
}

/// Options for one utterance. TTS client defaults do not apply.
#[derive(Clone, Debug)]
pub struct TranscriptionOptions {
    language: String,
    output_contract: TranscriptionOutputContract,
    mode: TranscriptionMode,
    context_terms: Vec<String>,
    input_format: PcmFormat,
    timeout: Option<Duration>,
}
impl TranscriptionOptions {
    /// Select a required spoken BCP-47 language tag, passed unchanged to the service.
    pub fn new(language: impl Into<String>) -> Self {
        Self {
            language: language.into(),
            output_contract: TranscriptionOutputContract::default(),
            mode: TranscriptionMode::Written,
            context_terms: Vec::new(),
            input_format: PcmFormat::default(),
            timeout: None,
        }
    }
    /// Select replacement hypotheses (default) or permanent append fragments.
    pub fn output_contract(mut self, contract: TranscriptionOutputContract) -> Self {
        self.output_contract = contract;
        self
    }
    /// Select written or verbatim formatting intent.
    pub fn mode(mut self, mode: TranscriptionMode) -> Self {
        self.mode = mode;
        self
    }
    /// Set recognition hints, preserving their order and contents.
    pub fn context_terms(mut self, terms: Vec<String>) -> Self {
        self.context_terms = terms;
        self
    }
    /// Set the raw PCM16 input format. The default is 16 kHz mono. Mu-law is
    /// refused.
    pub fn input_format(mut self, format: PcmFormat) -> Self {
        self.input_format = format;
        self
    }
    /// Set an overall timeout from first poll until final consumption, including pauses.
    /// `None` disables it. Zero is invalid.
    pub fn timeout(mut self, timeout: Option<Duration>) -> Self {
        self.timeout = timeout;
        self
    }
}

/// Transcript updates: replace partials, append deltas, and confirm with the final.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TranscriptionUpdate {
    /// A revisable snapshot.
    #[non_exhaustive]
    Partial {
        /// Complete current text.
        text: String,
    },
    /// A permanent fragment to append, including server newline separators.
    #[non_exhaustive]
    Delta {
        /// Exact fragment text.
        text: String,
    },
    /// A confirmed result after successful protocol and gRPC completion.
    #[non_exhaustive]
    Final {
        /// Complete final text; silence can produce an empty string.
        text: String,
        /// Canonical language confirmed by the service.
        language: String,
    },
}
impl TranscriptionUpdate {
    /// A revisable snapshot, for example to test an update handler.
    pub fn partial(text: impl Into<String>) -> Self {
        Self::Partial { text: text.into() }
    }
    /// A permanent fragment to append.
    pub fn delta(text: impl Into<String>) -> Self {
        Self::Delta { text: text.into() }
    }
    /// A confirmed final result.
    pub fn final_result(text: impl Into<String>, language: impl Into<String>) -> Self {
        Self::Final {
            text: text.into(),
            language: language.into(),
        }
    }
}

/// Speech-to-text operations backed by a shared client.
pub struct Stt<'a> {
    pub(crate) client: &'a Client,
}
impl Stt<'_> {
    /// Create a lazy transcript stream. Network work starts on the first poll.
    /// Audio is read only after the service accepts the configuration.
    /// The source must yield without blocking Tokio; dropping the result cancels it.
    ///
    /// # Panics
    /// Panics if the current Tokio runtime does not have time enabled.
    pub fn stream<S>(
        &self,
        source: S,
        options: TranscriptionOptions,
    ) -> Result<TranscriptStream, Error>
    where
        S: Stream<Item = Result<Bytes, Error>> + Send + 'static,
    {
        self.client.ensure_open()?;
        crate::client::require_runtime()?;
        // Speech-to-text takes PCM16, and the SDK does not transcode mu-law.
        // Refuse it before the format's own checks: their mu-law rule, 8 kHz
        // mono, would point to a format speech-to-text refuses as well.
        if options.input_format.encoding != PcmEncoding::Pcm16 {
            return Err(Error::new(
                ErrorKind::AudioFormat,
                "speech-to-text takes PCM16 input only",
            ));
        }
        options.input_format.validate()?;
        validate_timeout(options.timeout)?;
        stream::start(self.client.inner.clone(), source, options)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Limits {
    pub acceptance: Duration,
    pub completion: Duration,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            acceptance: Duration::from_secs(10),
            completion: Duration::from_secs(120),
        }
    }
}
