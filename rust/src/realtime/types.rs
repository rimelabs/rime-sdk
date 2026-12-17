use crate::{PcmEncoding, PcmFormat, PronunciationEntry};
use bytes::Bytes;
use serde_json::{Map, Value};
use std::{collections::BTreeMap, fmt, future::Future, pin::Pin, sync::Arc, time::Duration};

/// Your labels for replies, keys to strings, such as `{"step": "3"}`. Prism
/// takes at most 16, keys up to 64 characters without the `prism_` prefix and
/// values up to 512.
pub type Labels = BTreeMap<String, String>;

pub(super) const SPEED_LIMITS: std::ops::RangeInclusive<f64> = 0.85..=1.3;
pub(super) const INTERRUPT_WORD_LIMITS: std::ops::RangeInclusive<u64> = 1..=10;
pub(super) const MIN_SILENCE_LIMITS: std::ops::RangeInclusive<u64> = 0..=5000;
pub(super) const MAX_PHRASES: usize = 100;
pub(super) const DELEGATION_TIMEOUT_MS_LIMITS: std::ops::RangeInclusive<u32> = 1000..=300_000;

/// Independent Prism connection, admission, and acknowledgment timeouts.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct RealtimeTimeouts {
    /// Handshake and session creation budget. Defaults to ten seconds.
    pub connect: Duration,
    /// Turn admission budget. Defaults to thirty seconds.
    pub ready: Duration,
    /// Write and acknowledgment budget. Defaults to ten seconds.
    pub request: Duration,
}
impl Default for RealtimeTimeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(10),
            ready: Duration::from_secs(30),
            request: Duration::from_secs(10),
        }
    }
}
impl RealtimeTimeouts {
    /// Set the handshake and session creation budget.
    #[must_use]
    pub fn with_connect(mut self, value: Duration) -> Self {
        self.connect = value;
        self
    }
    /// Set the turn admission budget.
    #[must_use]
    pub fn with_ready(mut self, value: Duration) -> Self {
        self.ready = value;
        self
    }
    /// Set the write and acknowledgment budget.
    #[must_use]
    pub fn with_request(mut self, value: Duration) -> Self {
        self.request = value;
        self
    }
}
/// Turn detection timing. Omitted fields keep the server default.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct TurnDetection {
    /// Low, medium, high, or auto.
    pub eagerness: Option<String>,
    /// Maximum silence, from 1000 through 10000 milliseconds.
    pub end_of_turn_timeout_ms: Option<u32>,
    /// Minimum silence before a turn may end. Fixed when the session starts.
    pub end_of_turn_min_silence_ms: Option<u32>,
    /// Words needed to interrupt an active reply.
    pub interrupt_min_words: Option<u32>,
    /// Phrases that interrupt without the word threshold. Empty clears the list.
    pub interrupt_phrases: Option<Vec<String>>,
    /// Phrases that do not interrupt. Empty clears the list.
    pub acknowledgment_phrases: Option<Vec<String>>,
}
/// Mutable turn settings. Omitted fields keep their values.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct TurnDetectionUpdate {
    /// Words needed to interrupt an active reply.
    pub interrupt_min_words: Option<u32>,
    /// Phrases that interrupt without the word threshold.
    pub interrupt_phrases: Option<Vec<String>>,
    /// Phrases that do not interrupt.
    pub acknowledgment_phrases: Option<Vec<String>>,
}
impl TurnDetection {
    /// Set the eagerness: low, medium, high, or auto.
    #[must_use]
    pub fn with_eagerness(mut self, value: impl Into<String>) -> Self {
        self.eagerness = Some(value.into());
        self
    }
    /// Set the maximum silence, from 1000 through 10000 milliseconds.
    #[must_use]
    pub fn with_end_of_turn_timeout_ms(mut self, value: u32) -> Self {
        self.end_of_turn_timeout_ms = Some(value);
        self
    }
    /// Set the minimum silence before a turn may end.
    #[must_use]
    pub fn with_end_of_turn_min_silence_ms(mut self, value: u32) -> Self {
        self.end_of_turn_min_silence_ms = Some(value);
        self
    }
    /// Set the words needed to interrupt an active reply.
    #[must_use]
    pub fn with_interrupt_min_words(mut self, value: u32) -> Self {
        self.interrupt_min_words = Some(value);
        self
    }
    /// Set the phrases that interrupt without the word threshold. Empty clears the list.
    #[must_use]
    pub fn with_interrupt_phrases(mut self, value: Vec<String>) -> Self {
        self.interrupt_phrases = Some(value);
        self
    }
    /// Set the phrases that do not interrupt. Empty clears the list.
    #[must_use]
    pub fn with_acknowledgment_phrases(mut self, value: Vec<String>) -> Self {
        self.acknowledgment_phrases = Some(value);
        self
    }
}
impl TurnDetectionUpdate {
    /// Set the words needed to interrupt an active reply.
    #[must_use]
    pub fn with_interrupt_min_words(mut self, value: u32) -> Self {
        self.interrupt_min_words = Some(value);
        self
    }
    /// Set the phrases that interrupt without the word threshold. Empty clears the list.
    #[must_use]
    pub fn with_interrupt_phrases(mut self, value: Vec<String>) -> Self {
        self.interrupt_phrases = Some(value);
        self
    }
    /// Set the phrases that do not interrupt. Empty clears the list.
    #[must_use]
    pub fn with_acknowledgment_phrases(mut self, value: Vec<String>) -> Self {
        self.acknowledgment_phrases = Some(value);
        self
    }
}
/// One provisional speech chunk. Its response need not have started yet.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReviewRequest {
    /// Review identifier, unique in this session.
    pub review_id: String,
    /// Raw response identifier, including provisional replies.
    pub response_id: String,
    /// Message identifier.
    pub item_id: String,
    /// Zero-based chunk index within the reply.
    pub index: u64,
    /// Proposed speech, not proof that the text was spoken.
    pub text: String,
}
impl ReviewRequest {
    /// Build a request, for example to test a review callback.
    pub fn new(
        review_id: impl Into<String>,
        response_id: impl Into<String>,
        item_id: impl Into<String>,
        index: u64,
        text: impl Into<String>,
    ) -> Self {
        Self {
            review_id: review_id.into(),
            response_id: response_id.into(),
            item_id: item_id.into(),
            index,
            text: text.into(),
        }
    }
}
/// A decision on one proposed chunk.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReviewDecision {
    /// Speak the proposed text.
    Allow,
    /// Speak this text and end the rest of the reply.
    Replace(String),
    /// Do not speak this chunk or later chunks.
    Stop,
}
/// Server action when a review has no answer in time.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReviewTimeout {
    /// Stop the reply.
    Stop,
    /// Speak the proposed text.
    Speak,
    /// Speak this text and end the rest of the reply.
    Say(String),
}
/// Review settings confirmed by the server.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReviewSettings {
    /// Server budget for each chunk, in milliseconds.
    pub timeout_ms: u32,
    /// Action when no result arrives in time.
    pub on_timeout: ReviewTimeout,
}
impl ReviewSettings {
    /// Build confirmed review settings, for example in tests.
    pub fn new(timeout_ms: u32, on_timeout: ReviewTimeout) -> Self {
        Self {
            timeout_ms,
            on_timeout,
        }
    }
}
type ReviewFuture = Pin<Box<dyn Future<Output = Result<ReviewDecision, crate::Error>> + Send>>;
/// Session-owned asynchronous review. Callbacks must yield and support cancellation.
/// Up to 128 reviews run concurrently, including provisional replies. A callback
/// error sends Stop when possible and then fails the session. Server timeout
/// policy controls expired reviews; the SDK never retries a result.
#[derive(Clone)]
pub struct Review {
    pub(crate) callback: Arc<dyn Fn(ReviewRequest) -> ReviewFuture + Send + Sync>,
    pub(crate) settings: ReviewSettings,
}
impl fmt::Debug for Review {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Review")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}
impl Review {
    /// Register a callback. Defaults to a 1000 ms budget and Stop on timeout.
    pub fn new<F, Fut>(callback: F) -> Self
    where
        F: Fn(ReviewRequest) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<ReviewDecision, crate::Error>> + Send + 'static,
    {
        Self {
            callback: Arc::new(move |request| Box::pin(callback(request))),
            settings: ReviewSettings {
                timeout_ms: 1000,
                on_timeout: ReviewTimeout::Stop,
            },
        }
    }
    /// Set the server budget, from 100 through 5000 ms.
    pub fn timeout_ms(mut self, value: u32) -> Self {
        self.settings.timeout_ms = value;
        self
    }
    /// Set the action the server takes on timeout.
    pub fn on_timeout(mut self, value: ReviewTimeout) -> Self {
        self.settings.on_timeout = value;
        self
    }
}
/// Speech to use while an application tool runs.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum PrismFiller {
    /// No filler speech.
    None,
    /// Fixed text, at most 500 Unicode scalar values.
    Text(String),
    /// Generated speech with optional instructions, at most 500 scalar values.
    Auto(Option<String>),
}
/// What Prism says for a line it adds to a spoken reply on its own: the
/// barge-in opener or the empty-reply line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum AddedLineSetting {
    /// Prism's line, in the session's language. The default.
    #[default]
    Auto,
    /// This line, said as given: nonblank, at most 500 Unicode scalar values.
    Text(String),
    /// No line.
    None,
    /// In session info, a type that this SDK release does not recognize. It
    /// cannot be sent.
    Unknown,
}
/// What Prism says when a reply calls `call_expert` before saying anything.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DelegationFiller {
    /// The model's trained line in the session's language, such as "Let me check on that."
    Default,
    /// Your line, nonblank and at most 500 Unicode scalar values.
    Text(String),
    /// Say nothing.
    None,
}
/// Client delegation: Prism offers the model `call_expert`, and your code answers.
///
/// Each call arrives as `RealtimeEvent::DelegationStarted`. Ask your expert, then
/// send its advice with `RealtimeSession::answer_delegation` within the timeout.
/// `None` keeps a setting: at connect, Prism's default of 120,000 ms and
/// `DelegationFiller::Default`. Only connect can turn delegation on; a later
/// update changes its timeout and filler.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClientDelegation {
    /// How long Prism waits for each answer, from 1000 through 300000 ms.
    pub timeout_ms: Option<u32>,
    /// What Prism says while the expert works. `None` in `SessionInfo` means a
    /// filler this SDK does not know.
    pub filler: Option<DelegationFiller>,
}
impl ClientDelegation {
    /// Set how long Prism waits for each answer, from 1000 through 300000 ms.
    #[must_use]
    pub fn with_timeout_ms(mut self, value: u32) -> Self {
        self.timeout_ms = Some(value);
        self
    }
    /// Set what Prism says while the expert works.
    #[must_use]
    pub fn with_filler(mut self, value: DelegationFiller) -> Self {
        self.filler = Some(value);
        self
    }
}
/// How a session delegates `call_expert`. A session has at most one.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Delegation {
    /// Your code answers each call; see `ClientDelegation`.
    Client(ClientDelegation),
}
impl From<ClientDelegation> for Delegation {
    fn from(value: ClientDelegation) -> Self {
        Self::Client(value)
    }
}
/// An application-owned function. The SDK never executes tools.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ToolDefinition {
    /// Function name.
    pub name: String,
    /// Function description.
    pub description: String,
    /// JSON schema for function arguments.
    pub parameters: Map<String, Value>,
    /// Optional speech while the function runs.
    pub prism_filler: Option<PrismFiller>,
}
impl ToolDefinition {
    /// Define a function from its name, description, and JSON schema for arguments.
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        parameters: Map<String, Value>,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            parameters,
            prism_filler: None,
        }
    }
    /// Set the speech to use while the function runs.
    #[must_use]
    pub fn with_prism_filler(mut self, value: PrismFiller) -> Self {
        self.prism_filler = Some(value);
        self
    }
}
/// The model's thinking budget before each reply. A new session starts at
/// `None`; leaving the option out of an update keeps the current value. A
/// model that does not think ignores it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReasoningEffort {
    /// No reasoning content before the reply.
    None,
    /// The model's `low` budget.
    Low,
    /// The model's `medium` budget.
    Medium,
    /// The model's `max` budget.
    Max,
    /// A value Prism reported that this SDK does not know. Never sent: a
    /// request with it fails with `ErrorKind::Input`.
    Unknown,
}
impl ReasoningEffort {
    /// The wire name of an effort Prism takes; none for `Unknown`.
    pub(crate) fn as_str(self) -> Option<&'static str> {
        match self {
            Self::None => Some("none"),
            Self::Low => Some("low"),
            Self::Medium => Some("medium"),
            Self::Max => Some("max"),
            Self::Unknown => None,
        }
    }
    /// The effort Prism reported, `Unknown` for a name this SDK does not know.
    pub(crate) fn received(value: &str) -> Self {
        [Self::None, Self::Low, Self::Medium, Self::Max]
            .into_iter()
            .find(|effort| effort.as_str() == Some(value))
            .unwrap_or(Self::Unknown)
    }
}
/// History policy when the context fills. Omit it to keep the server default.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Truncation {
    /// Drop oldest turns, retaining 0.8 of available history capacity.
    Auto,
    /// Keep history; an oversized prompt fails with context_length_exceeded.
    Disabled,
    /// Retain this fraction of available history capacity, above zero and at most one.
    RetentionRatio(f64),
}
/// A line Prism speaks on its own. Prism refuses blank or overlong text.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SpokenLine {
    /// Said as written, without the model. Prism normalizes it first, so
    /// "$5" is read as "five dollars".
    Text(String),
    /// What to say; the model writes the words.
    Instruction(String),
}
/// What the assistant says first, before the caller speaks. Fixed at connection.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Greeting {
    /// The opening line.
    pub line: SpokenLine,
    /// Whether the caller's speech stops the greeting. With false, Prism
    /// answers what the caller said once the greeting ends. None leaves it
    /// to Prism, whose default lets the caller cut in.
    pub interruptible: Option<bool>,
}
impl Greeting {
    /// A greeting with `interruptible` left to Prism.
    pub fn new(line: SpokenLine) -> Self {
        Self {
            line,
            interruptible: None,
        }
    }
    /// Set false for a line the caller must hear, such as a recording notice.
    pub fn interruptible(mut self, value: bool) -> Self {
        self.interruptible = Some(value);
        self
    }
}
/// What the session does once the last silence prompt has played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SilencePromptsThen {
    /// Keep waiting for the caller; the idle timeout still applies.
    Wait,
    /// End the call: the session fails with a `RealtimeIdleTimeout` whose
    /// reason is `silence_prompts`. Make the last prompt a goodbye.
    End,
    /// In session info, a value that this SDK release does not recognize.
    /// Prism refuses it in an update.
    Unknown,
}
/// What the assistant says when the caller stays silent. Prism owns the
/// limits below and refuses values outside them with `invalid_client_event`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SilencePrompts {
    /// Silence before each prompt, from 5000 through 60000 milliseconds.
    pub after_ms: u32,
    /// The prompts in order, from one through five. The caller speaking, or a
    /// reply that is not a prompt or a tool continuation, starts them over
    /// from the first.
    pub prompts: Vec<SpokenLine>,
    /// What happens after the last prompt. None leaves it to Prism, whose
    /// default is `Wait`.
    pub then: Option<SilencePromptsThen>,
}
impl SilencePrompts {
    /// Prompts with `then` left to Prism.
    pub fn new(after_ms: u32, prompts: Vec<SpokenLine>) -> Self {
        Self {
            after_ms,
            prompts,
            then: None,
        }
    }
    /// Set what happens after the last prompt.
    pub fn then(mut self, value: SilencePromptsThen) -> Self {
        self.then = Some(value);
        self
    }
}
/// A change to the silence prompts in an update.
#[derive(Clone, Debug)]
pub(crate) enum SilencePromptsUpdate {
    /// Replace the prompts. Different prompts start over from the first.
    Replace(SilencePrompts),
    /// Turn the prompts off.
    Off,
}
/// The audio a Prism session takes and returns. Fixed for the session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RealtimeAudioFormat {
    /// PCM16. The SDK converts input to 16 kHz mono; replies are 24 kHz mono.
    /// The default.
    #[default]
    Pcm16,
    /// 8 kHz mono G.711 mu-law both ways, sent and returned as is. Needs a
    /// Prism release that takes `audio/PCMU`.
    Mulaw,
}
impl RealtimeAudioFormat {
    /// The name in Prism's session settings.
    pub(super) fn wire_name(self) -> &'static str {
        match self {
            Self::Pcm16 => "pcm16",
            Self::Mulaw => "audio/PCMU",
        }
    }
    /// The format a name in Prism's session settings stands for. `audio/L16`
    /// is Prism's other name for PCM16.
    pub(super) fn from_wire_name(name: &str) -> Option<Self> {
        match name {
            "pcm16" | "audio/L16" => Some(Self::Pcm16),
            "audio/PCMU" => Some(Self::Mulaw),
            _ => None,
        }
    }
    /// Refuse a chunk `send_audio` cannot send in this session. The SDK does
    /// not transcode between PCM16 and mu-law.
    pub(super) fn check_input(self, format: PcmFormat) -> Result<(), crate::Error> {
        let (taken, refusal) = match self {
            Self::Pcm16 => (
                PcmEncoding::Pcm16,
                "this session takes PCM16 audio; mu-law needs RealtimeAudioFormat::Mulaw",
            ),
            Self::Mulaw => (
                PcmEncoding::Mulaw,
                "this mu-law session takes mu-law audio only",
            ),
        };
        if format.encoding == taken {
            Ok(())
        } else {
            Err(crate::Error::new(crate::ErrorKind::AudioFormat, refusal))
        }
    }
    /// Bytes in one `input_audio_buffer.append`: 40 ms of the audio Prism
    /// receives, 16 kHz mono PCM16 or 8 kHz mu-law.
    pub(super) fn append_bytes(self) -> usize {
        match self {
            Self::Pcm16 => 1280,
            Self::Mulaw => 320,
        }
    }
    /// The format of reply audio.
    pub(super) fn output_format(self) -> PcmFormat {
        match self {
            Self::Pcm16 => PcmFormat::new(24_000, 1),
            Self::Mulaw => PcmFormat::mulaw(),
        }
    }
}
/// Prism settings, independent of TTS configuration.
#[derive(Clone, Debug)]
pub struct RealtimeConnectOptions {
    pub(crate) endpoint: String,
    pub(crate) voice: Option<String>,
    pub(crate) language: Option<String>,
    pub(crate) instructions: Option<String>,
    pub(crate) tools: Vec<ToolDefinition>,
    pub(crate) interrupt: bool,
    pub(crate) detection: TurnDetection,
    pub(crate) client_ends_turns: bool,
    pub(crate) speed: Option<f64>,
    pub(crate) reasoning_effort: Option<ReasoningEffort>,
    pub(crate) review: Option<Review>,
    pub(crate) truncation: Option<Truncation>,
    pub(crate) greeting: Option<Greeting>,
    pub(crate) silence_prompts: Option<SilencePrompts>,
    pub(crate) timeouts: RealtimeTimeouts,
    pub(crate) request_id: Option<String>,
    pub(crate) response_metadata: Option<Labels>,
    pub(crate) context_terms: Option<Vec<String>>,
    pub(crate) custom_lexicon: Option<Vec<PronunciationEntry>>,
    pub(crate) barge_in_opener: Option<AddedLineSetting>,
    pub(crate) empty_reply: Option<AddedLineSetting>,
    pub(crate) delegation: Option<Delegation>,
    pub(crate) audio_format: RealtimeAudioFormat,
}
impl Default for RealtimeConnectOptions {
    fn default() -> Self {
        Self {
            endpoint: "wss://prism.api.rime.ai/v1/realtime".into(),
            voice: None,
            language: None,
            instructions: None,
            tools: vec![],
            interrupt: true,
            detection: TurnDetection::default(),
            client_ends_turns: false,
            speed: None,
            reasoning_effort: None,
            review: None,
            truncation: None,
            greeting: None,
            silence_prompts: None,
            timeouts: RealtimeTimeouts::default(),
            request_id: None,
            response_metadata: None,
            context_terms: None,
            custom_lexicon: None,
            barge_in_opener: None,
            empty_reply: None,
            delegation: None,
            audio_format: RealtimeAudioFormat::Pcm16,
        }
    }
}
impl RealtimeConnectOptions {
    /// Set the speech speed multiplier, from 0.85 through 1.3. Omission keeps the server default.
    pub fn speed(mut self, value: f64) -> Self {
        self.speed = Some(value);
        self
    }
    /// Select the reasoning effort for the session. The model configuration assigns a token
    /// budget to each enabled effort level. Omission keeps the server default.
    pub fn reasoning_effort(mut self, value: ReasoningEffort) -> Self {
        self.reasoning_effort = Some(value);
        self
    }
    /// Review each spoken chunk before Prism speaks it. Fixed at connection.
    pub fn review(mut self, value: Review) -> Self {
        self.review = Some(value);
        self
    }
    /// Set history truncation, also changeable during a call.
    pub fn truncation(mut self, value: Truncation) -> Self {
        self.truncation = Some(value);
        self
    }
    /// Have the assistant speak first. Omission waits for the caller.
    pub fn greeting(mut self, value: Greeting) -> Self {
        self.greeting = Some(value);
        self
    }
    /// Have the assistant check on a caller who goes silent.
    pub fn silence_prompts(mut self, value: SilencePrompts) -> Self {
        self.silence_prompts = Some(value);
        self
    }
    /// Override the Prism endpoint. Plain ws is restricted to localhost.
    pub fn endpoint(mut self, value: impl Into<String>) -> Self {
        self.endpoint = value.into();
        self
    }
    /// Select a Prism voice.
    pub fn voice(mut self, value: impl Into<String>) -> Self {
        self.voice = Some(value.into());
        self
    }
    /// Set the language Prism speaks and expects to hear, as a BCP 47 tag such
    /// as "es". Omission uses Prism's default, English. It cannot change later
    /// in the session. Older Prism releases refuse it.
    pub fn language(mut self, value: impl Into<String>) -> Self {
        self.language = Some(value.into());
        self
    }
    /// Set session instructions.
    pub fn instructions(mut self, value: impl Into<String>) -> Self {
        self.instructions = Some(value.into());
        self
    }
    /// Register application-owned functions.
    pub fn tools(mut self, value: Vec<ToolDefinition>) -> Self {
        self.tools = value;
        self
    }
    /// Interrupt playback on detected speech. Defaults to true.
    pub fn interrupt_on_speech(mut self, value: bool) -> Self {
        self.interrupt = value;
        self
    }
    /// Set speech endpoint timing.
    pub fn turn_detection(mut self, value: TurnDetection) -> Self {
        self.detection = value;
        self
    }
    /// Prism detects no turns: the session starts and ends each one with
    /// `start_turn` and `end_turn`, and asks for replies with `reply_to_turns`.
    /// Turn detection settings and `interrupt_on_speech(false)` do not apply
    /// then. This cannot change later in the session.
    pub fn client_ends_turns(mut self, value: bool) -> Self {
        self.client_ends_turns = value;
        self
    }
    /// Set positive operation budgets.
    pub fn timeouts(mut self, value: RealtimeTimeouts) -> Self {
        self.timeouts = value;
        self
    }
    /// Send the upgrade's x-request-id. It must be nonblank printable ASCII, or `connect`
    /// returns an input error. Prism replaces IDs longer than 128 characters.
    /// A gateway can replace shorter IDs too. `info().request_id` reports the ID
    /// Prism actually used.
    pub fn request_id(mut self, value: impl Into<String>) -> Self {
        self.request_id = Some(value.into());
        self
    }
    /// Label every reply. Change the labels with `set_response_metadata`.
    pub fn response_metadata(mut self, value: Labels) -> Self {
        self.response_metadata = Some(value);
        self
    }
    /// Words and phrases speech-to-text favors in the caller's turns, such as
    /// "Skyvale". Omission sends none, since older Prism releases refuse it.
    pub fn context_terms(mut self, value: Vec<String>) -> Self {
        self.context_terms = Some(value);
        self
    }
    /// How replies say words, as Coda's custom lexicon takes it. Omission sends
    /// none, since older Prism releases refuse it.
    pub fn custom_lexicon(mut self, value: Vec<PronunciationEntry>) -> Self {
        self.custom_lexicon = Some(value);
        self
    }
    /// What a spoken reply opens with after the caller cut the previous one
    /// off; Prism's own line is short, such as "Hmm.". Omission sends nothing,
    /// since older Prism releases refuse the field.
    pub fn barge_in_opener(mut self, value: AddedLineSetting) -> Self {
        self.barge_in_opener = Some(value);
        self
    }
    /// What a spoken reply says when the model wrote nothing and called no
    /// tool; Prism's own line is one such as "Sorry, could you say that again?".
    /// Omission sends nothing, since older Prism releases refuse the field.
    pub fn empty_reply(mut self, value: AddedLineSetting) -> Self {
        self.empty_reply = Some(value);
        self
    }
    /// Let the model ask your expert through `call_expert`; see `Delegation`.
    /// Pass a `ClientDelegation`. Omission sends none, since older Prism
    /// releases refuse it.
    pub fn delegation(mut self, value: impl Into<Delegation>) -> Self {
        self.delegation = Some(value.into());
        self
    }
    /// The audio the session takes and returns. Defaults to PCM16. Mu-law
    /// needs a Prism release that takes `audio/PCMU`; older ones refuse it.
    pub fn audio_format(mut self, value: RealtimeAudioFormat) -> Self {
        self.audio_format = value;
        self
    }
}
/// Partial settings for an existing session. Omitted fields keep their values.
#[derive(Clone, Debug, Default)]
pub struct RealtimeUpdateOptions {
    pub(crate) speed: Option<f64>,
    pub(crate) reasoning_effort: Option<ReasoningEffort>,
    pub(crate) detection: Option<TurnDetectionUpdate>,
    pub(crate) instructions: Option<String>,
    pub(crate) tools: Option<Vec<ToolDefinition>>,
    pub(crate) context_terms: Option<Vec<String>>,
    pub(crate) custom_lexicon: Option<Vec<PronunciationEntry>>,
    pub(crate) barge_in_opener: Option<AddedLineSetting>,
    pub(crate) empty_reply: Option<AddedLineSetting>,
    pub(crate) voice: Option<String>,
    pub(crate) interrupt: Option<bool>,
    pub(crate) truncation: Option<Truncation>,
    pub(crate) silence_prompts: Option<SilencePromptsUpdate>,
    pub(crate) delegation: Option<Delegation>,
}
impl RealtimeUpdateOptions {
    /// Set the speech speed for subsequent replies, from 0.85 through 1.3.
    pub fn speed(mut self, value: f64) -> Self {
        self.speed = Some(value);
        self
    }
    /// Select the reasoning effort for replies that start after this update. A reply in
    /// progress keeps its current effort.
    pub fn reasoning_effort(mut self, value: ReasoningEffort) -> Self {
        self.reasoning_effort = Some(value);
        self
    }
    /// Change interrupt settings for subsequent replies.
    pub fn turn_detection(mut self, value: TurnDetectionUpdate) -> Self {
        self.detection = Some(value);
        self
    }
    /// Set history truncation, also changeable during a call.
    pub fn truncation(mut self, value: Truncation) -> Self {
        self.truncation = Some(value);
        self
    }
    /// Replace instructions. An empty string clears them.
    pub fn instructions(mut self, value: impl Into<String>) -> Self {
        self.instructions = Some(value.into());
        self
    }
    /// Replace the complete tool list. An empty list removes all tools.
    pub fn tools(mut self, value: Vec<ToolDefinition>) -> Self {
        self.tools = Some(value);
        self
    }
    /// Replace the complete context term list. An empty list clears it.
    pub fn context_terms(mut self, value: Vec<String>) -> Self {
        self.context_terms = Some(value);
        self
    }
    /// Replace the complete custom lexicon. An empty list clears it.
    pub fn custom_lexicon(mut self, value: Vec<PronunciationEntry>) -> Self {
        self.custom_lexicon = Some(value);
        self
    }
    /// Change what a spoken reply opens with after the caller cut the previous
    /// one off. A reply keeps the setting in force when it starts.
    pub fn barge_in_opener(mut self, value: AddedLineSetting) -> Self {
        self.barge_in_opener = Some(value);
        self
    }
    /// Change what a spoken reply says when the model wrote nothing and called
    /// no tool. A reply keeps the setting in force when it starts.
    pub fn empty_reply(mut self, value: AddedLineSetting) -> Self {
        self.empty_reply = Some(value);
        self
    }
    /// Change voice. An empty string selects the deployment default.
    pub fn voice(mut self, value: impl Into<String>) -> Self {
        self.voice = Some(value.into());
        self
    }
    /// Set whether user speech interrupts subsequent replies.
    pub fn interrupt_on_speech(mut self, value: bool) -> Self {
        self.interrupt = Some(value);
        self
    }
    /// Replace the silence prompts, or set them in a session that has none.
    /// Different prompts start over from the first, and the same ones change
    /// nothing.
    pub fn silence_prompts(mut self, value: SilencePrompts) -> Self {
        self.silence_prompts = Some(SilencePromptsUpdate::Replace(value));
        self
    }
    /// Turn the silence prompts off.
    pub fn silence_prompts_off(mut self) -> Self {
        self.silence_prompts = Some(SilencePromptsUpdate::Off);
        self
    }
    /// Change the delegation timeout or filler for later calls; pass a
    /// `ClientDelegation`. Prism refuses this with `session_setting_fixed`
    /// when the session was opened without delegation.
    pub fn delegation(mut self, value: impl Into<Delegation>) -> Self {
        self.delegation = Some(value.into());
        self
    }
}
/// Proactive reply options.
#[derive(Clone, Debug, Default)]
pub struct ReplyOptions {
    pub(crate) instruction: Option<String>,
    pub(crate) say: Option<String>,
    pub(crate) interruptible: Option<bool>,
    pub(crate) tool_call: Option<ToolCallRef>,
    pub(crate) metadata: Labels,
}
impl ReplyOptions {
    /// Set instructions for this reply.
    pub fn instruction(mut self, value: impl Into<String>) -> Self {
        self.instruction = Some(value.into());
        self
    }
    /// Words Prism says as written, without the model. Not with
    /// `instruction` or `tool_call`, since the model writes a tool's report.
    pub fn say(mut self, value: impl Into<String>) -> Self {
        self.say = Some(value.into());
        self
    }
    /// Set false to keep the caller from cutting the reply off: it plays to
    /// its end, then Prism answers what the caller said over it. Prism's
    /// default is true.
    pub fn interruptible(mut self, value: bool) -> Self {
        self.interruptible = Some(value);
        self
    }
    /// Request a report about an already recorded tool result.
    pub fn tool_call(mut self, value: ToolCallRef) -> Self {
        self.tool_call = Some(value);
        self
    }
    /// Label only this reply; request labels override matching session labels.
    pub fn metadata(mut self, value: Labels) -> Self {
        self.metadata = value;
        self
    }
}
/// Options for a typed reply or tool continuation.
#[derive(Clone, Debug, Default)]
pub struct ReplyRequestOptions {
    pub(crate) metadata: Labels,
}
impl ReplyRequestOptions {
    /// Label only this reply; request labels override matching session labels.
    pub fn metadata(mut self, value: Labels) -> Self {
        self.metadata = value;
        self
    }
}
/// Complete frames of headerless audio, at most 192000 bytes: PCM16, or
/// mu-law in a mu-law session.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct AudioChunk {
    /// Raw audio data without headers.
    pub data: Bytes,
    /// Sample rate, channel count and encoding. Reply audio is 24 kHz mono
    /// PCM16, or 8 kHz mono mu-law in a mu-law session.
    pub format: PcmFormat,
}
impl AudioChunk {
    /// Wrap raw audio frames in the given format.
    pub fn new(data: impl Into<Bytes>, format: PcmFormat) -> Self {
        Self {
            data: data.into(),
            format,
        }
    }
}
/// A retained response in one session. Fields cannot be forged by callers.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ResponseRef {
    pub(crate) session_id: String,
    pub(crate) response_id: String,
}
impl ResponseRef {
    /// Owning session ID.
    pub fn session_id(&self) -> &str {
        &self.session_id
    }
    /// Service response ID.
    pub fn response_id(&self) -> &str {
        &self.response_id
    }
}
/// A history message in one session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemRef {
    pub(crate) session_id: String,
    pub(crate) item_id: String,
}
impl ItemRef {
    /// Owning session ID.
    pub fn session_id(&self) -> &str {
        &self.session_id
    }
    /// Service item ID.
    pub fn item_id(&self) -> &str {
        &self.item_id
    }
}
/// A function call in one response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolCallRef {
    pub(crate) response: ResponseRef,
    pub(crate) call_id: String,
}
impl ToolCallRef {
    /// Owning response.
    pub fn response(&self) -> &ResponseRef {
        &self.response
    }
    /// Service function call ID.
    pub fn call_id(&self) -> &str {
        &self.call_id
    }
}
/// A call to `call_expert` that Prism handed to your code. Fields cannot be
/// forged by callers.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DelegationRef {
    pub(crate) session_id: String,
    pub(crate) delegation_id: String,
}
impl DelegationRef {
    /// Owning session ID.
    pub fn session_id(&self) -> &str {
        &self.session_id
    }
    /// Service delegation ID, the `call_id` its answer names.
    pub fn delegation_id(&self) -> &str {
        &self.delegation_id
    }
}
/// One assistant output's audio content.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OutputRef {
    pub(crate) response: ResponseRef,
    pub(crate) item_id: String,
    pub(crate) output_index: u64,
    pub(crate) content_index: u64,
}
impl OutputRef {
    /// Owning response.
    pub fn response(&self) -> &ResponseRef {
        &self.response
    }
    /// Service message ID.
    pub fn item_id(&self) -> &str {
        &self.item_id
    }
    /// Position in the response.
    pub fn output_index(&self) -> u64 {
        self.output_index
    }
    /// Content position. Prism currently requires zero.
    pub fn content_index(&self) -> u64 {
        self.content_index
    }
}
/// Effective settings supplied by Prism. None means the field was not published.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SessionInfo {
    /// Opaque server release or commit, absent on older images.
    pub version: Option<String>,
    /// Applied speech speed multiplier.
    pub speed: Option<f64>,
    /// The reasoning effort for the next reply, absent when an older server does not publish it.
    pub reasoning_effort: Option<ReasoningEffort>,
    /// Applied review settings, absent when unavailable or disabled.
    pub review: Option<ReviewSettings>,
    /// Applied minimum silence, fixed at session setup.
    pub end_of_turn_min_silence_ms: Option<u64>,
    /// Applied interruption word threshold.
    pub interrupt_min_words: Option<u64>,
    /// Applied interrupt phrases. None differs from an empty list.
    pub interrupt_phrases: Option<Vec<String>>,
    /// Applied acknowledgment phrases. None differs from an empty list.
    pub acknowledgment_phrases: Option<Vec<String>>,
    /// History policy, absent when an older server does not publish it.
    pub truncation: Option<Truncation>,
    /// Settings revision published by the server, if available.
    pub settings_revision: Option<u64>,
    /// Model name, always prism.
    pub model: &'static str,
    /// Session ID.
    pub session_id: String,
    /// Selected voice.
    pub voice: String,
    /// Effective interruption setting.
    pub interrupt_on_speech: bool,
    /// Tool result budget in seconds.
    pub tool_result_timeout_s: Option<f64>,
    /// Tool continuation budget in seconds.
    pub tool_continuation_timeout_s: Option<f64>,
    /// Effective eagerness. Future values become unknown.
    pub eagerness: Option<String>,
    /// Effective maximum silence.
    pub end_of_turn_timeout_ms: Option<u64>,
    /// The x-request-id Prism's logs name the session by.
    pub request_id: Option<String>,
    /// The labels replies carry, as Prism last confirmed them.
    pub response_metadata: Option<Labels>,
    /// True when the client starts and ends each user turn; Prism then detects none.
    pub client_ends_turns: bool,
    /// What a spoken reply opens with after a barge-in, as Prism last
    /// confirmed it; `Auto` when the server does not publish it.
    pub barge_in_opener: AddedLineSetting,
    /// What a spoken reply with no words and no tool call says, as Prism last
    /// confirmed it; `Auto` when the server does not publish it.
    pub empty_reply: AddedLineSetting,
    /// The words speech-to-text favors, as Prism last confirmed them.
    pub context_terms: Option<Vec<String>>,
    /// How replies say words, as Prism last confirmed it.
    pub custom_lexicon: Option<Vec<PronunciationEntry>>,
    /// The greeting Prism confirmed; None when the session has none or the
    /// server does not publish it.
    pub greeting: Option<Greeting>,
    /// The silence prompts Prism confirmed; None when the session has none or
    /// the server does not publish them.
    pub silence_prompts: Option<SilencePrompts>,
    /// The language replies are spoken in, as Prism resolved the session's tag
    /// ("es-MX" is "es"). It does not change during the session.
    pub language: Option<String>,
    /// How the session delegates, with Prism's defaults filled in; `None` when
    /// it does not.
    pub delegation: Option<Delegation>,
    /// The audio Prism takes, as it last confirmed it; `Pcm16` when the
    /// server does not publish it.
    pub input_audio_format: RealtimeAudioFormat,
    /// The audio Prism returns, as it last confirmed it; `Pcm16` when the
    /// server does not publish it, as older releases do not.
    pub output_audio_format: RealtimeAudioFormat,
}
impl SessionInfo {
    /// Build session settings with no published values, for example in tests.
    ///
    /// Interruption is on and the voice is empty. Set other public fields after
    /// construction.
    pub fn new(session_id: impl Into<String>) -> Self {
        Self {
            version: None,
            speed: None,
            reasoning_effort: None,
            review: None,
            end_of_turn_min_silence_ms: None,
            interrupt_min_words: None,
            interrupt_phrases: None,
            acknowledgment_phrases: None,
            truncation: None,
            settings_revision: None,
            model: "prism",
            session_id: session_id.into(),
            voice: String::new(),
            interrupt_on_speech: true,
            tool_result_timeout_s: None,
            tool_continuation_timeout_s: None,
            eagerness: None,
            end_of_turn_timeout_ms: None,
            request_id: None,
            response_metadata: None,
            client_ends_turns: false,
            barge_in_opener: AddedLineSetting::Auto,
            empty_reply: AddedLineSetting::Auto,
            context_terms: None,
            custom_lexicon: None,
            greeting: None,
            silence_prompts: None,
            language: None,
            delegation: None,
            input_audio_format: RealtimeAudioFormat::Pcm16,
            output_audio_format: RealtimeAudioFormat::Pcm16,
        }
    }
}
/// Structured service error, available from Error::realtime_fault.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RealtimeFault {
    /// Service error code.
    pub code: String,
    /// Service explanation.
    pub message: String,
    /// Event, utterance, response, tool_roundtrip, review, session, or unknown.
    pub scope: String,
    /// Owning request ID.
    pub request_id: Option<String>,
    /// Owning response ID.
    pub response_id: Option<String>,
    /// Reviewed chunk identifier; absent for faults without review ownership.
    pub review_id: Option<String>,
    /// Owning item ID.
    pub item_id: Option<String>,
    /// Owning function calls.
    pub call_ids: Vec<String>,
    /// Diagnostic correlation ID.
    pub correlation_id: Option<String>,
    /// Invalid parameter, when supplied.
    pub parameter: Option<String>,
}
impl RealtimeFault {
    /// Build a fault with an unknown scope and no owners, for example in tests.
    /// Set other public fields after construction.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            scope: "unknown".into(),
            request_id: None,
            response_id: None,
            review_id: None,
            item_id: None,
            call_ids: Vec::new(),
            correlation_id: None,
            parameter: None,
        }
    }
    /// Whether the same request, unchanged, may succeed on another attempt.
    ///
    /// Only `capacity_exceeded`, `unavailable`, and `response_timeout` return true.
    /// Unknown codes return false. The application owns retry timing, limits,
    /// and recovery after partial output; this method does not replay a request.
    pub fn retryable(&self) -> bool {
        matches!(
            self.code.as_str(),
            "capacity_exceeded" | "unavailable" | "response_timeout"
        )
    }
}
impl fmt::Display for RealtimeFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for RealtimeFault {}
/// Prism's idle limit when it closes a conversation.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RealtimeIdleTimeout {
    /// Seconds of inactivity allowed by the server. With reason
    /// `silence_prompts`, the session's silence before each prompt.
    pub idle_timeout_s: f64,
    /// `idle_timeout`, or `silence_prompts` when the caller stayed silent
    /// through every silence prompt and the prompts end the call.
    pub reason: String,
}
impl RealtimeIdleTimeout {
    /// Build an idle timeout, for example in tests.
    pub fn new(idle_timeout_s: f64) -> Self {
        Self {
            idle_timeout_s,
            reason: "idle_timeout".into(),
        }
    }
    /// Set why Prism closed the session, for example `silence_prompts`.
    #[must_use]
    pub fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = reason.into();
        self
    }
}
impl fmt::Display for RealtimeIdleTimeout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.reason == "silence_prompts" {
            write!(
                f,
                "realtime caller stayed silent through every silence prompt"
            )
        } else {
            write!(
                f,
                "realtime session idle for {} seconds",
                self.idle_timeout_s
            )
        }
    }
}
impl std::error::Error for RealtimeIdleTimeout {}
/// One event with protocol correlation.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SessionEvent {
    /// Server send time as Unix milliseconds. Absent for old images and local events.
    pub server_time_ms: Option<u64>,
    /// Owning session.
    pub session_id: String,
    /// Server event identifier, if supplied.
    pub event_id: String,
    /// Echoed client request identifier.
    pub request_id: Option<String>,
    /// Typed event contents.
    pub payload: RealtimeEvent,
}
impl SessionEvent {
    /// Build an event without a request ID or server time, for example in tests.
    /// Set those public fields after construction.
    pub fn new(
        session_id: impl Into<String>,
        event_id: impl Into<String>,
        payload: RealtimeEvent,
    ) -> Self {
        Self {
            server_time_ms: None,
            session_id: session_id.into(),
            event_id: event_id.into(),
            request_id: None,
            payload,
        }
    }
}
/// History items excluded from a reply's prompt, not deleted from history.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ResponseTruncation {
    /// Number of excluded items, not turns. Already hidden items are not counted.
    pub items_left_out: u64,
    /// Oldest retained item; None when no earlier item was retained.
    pub first_kept_item_id: Option<String>,
}
impl ResponseTruncation {
    /// Build a summary with no retained item, for example in tests.
    /// Set `first_kept_item_id` after construction.
    pub fn new(items_left_out: u64) -> Self {
        Self {
            items_left_out,
            first_kept_item_id: None,
        }
    }
}
/// Model tokens counted for a reply.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ResponseUsage {
    /// Tokens in the prompt, including speech.
    pub input_tokens: u64,
    /// Tokens generated by the model.
    pub output_tokens: u64,
    /// Input plus output tokens.
    pub total_tokens: u64,
    /// Maximum shared context size.
    pub context_window: u64,
}
impl ResponseUsage {
    /// Build token counts, for example in tests.
    pub fn new(
        input_tokens: u64,
        output_tokens: u64,
        total_tokens: u64,
        context_window: u64,
    ) -> Self {
        Self {
            input_tokens,
            output_tokens,
            total_tokens,
            context_window,
        }
    }
}
/// Typed Prism event contents. Unknown wire events are ignored.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum RealtimeEvent {
    /// A playback report was recorded, with the text retained in history.
    #[non_exhaustive]
    ItemTruncated {
        /// Conversation item identifier. No retained response reference is needed.
        item_id: String,
        /// Content part reported by the server.
        content_index: u64,
        /// Reported playback time in milliseconds.
        audio_end_ms: u64,
        /// None when unavailable, including during generation; empty when no words
        /// remain. Without a reported transcript, tool-call replies retain all words,
        /// which can differ from audible text.
        kept_text: Option<String>,
    },
    /// A typed or proactive turn can be submitted.
    InputReady,
    /// Possible speech; applications can lower playback volume.
    #[non_exhaustive]
    SpeechHint {
        /// Audio start time.
        audio_start_ms: u64,
    },
    /// Confirmed user speech.
    #[non_exhaustive]
    SpeechStarted {
        /// Input item.
        item_id: String,
        /// Audio start time.
        audio_start_ms: u64,
    },
    /// End of a user speech turn.
    #[non_exhaustive]
    SpeechStopped {
        /// Input item.
        item_id: String,
        /// Audio end time.
        audio_end_ms: u64,
        /// Semantic, timeout, silence, max_duration, detector_changed,
        /// client_commit (the client's `end_turn`), or unknown.
        end_reason: Option<String>,
        /// Minimum silence in force when the turn ended, absent on older images.
        /// With `eagerness` `auto` and no configured minimum, Prism adjusts it
        /// during the call.
        end_of_turn_min_silence_ms: Option<u64>,
    },
    /// Input audio committed.
    #[non_exhaustive]
    InputCommitted {
        /// Input item.
        item_id: String,
    },
    /// Incremental input transcription.
    #[non_exhaustive]
    TranscriptDelta {
        /// All words so far, when supplied. Replace captions even when this is empty.
        transcript: Option<String>,
        /// Input item.
        item_id: String,
        /// Text to append.
        delta: String,
    },
    /// Final input transcription.
    #[non_exhaustive]
    TranscriptFinal {
        /// Input item.
        item_id: String,
        /// Complete text.
        text: String,
    },
    /// Input transcription failed.
    #[non_exhaustive]
    TranscriptFailed {
        /// Input item.
        item_id: String,
        /// Service fault.
        fault: RealtimeFault,
    },
    /// A new response was accepted.
    #[non_exhaustive]
    ResponseStarted {
        /// Settings revision the reply began with, if published.
        settings_revision: Option<u64>,
        /// New response.
        response: ResponseRef,
        /// Speech, text, tools, proactive, greeting, silence_prompt, or unknown.
        cause: String,
        /// Parent tool response.
        parent: Option<ResponseRef>,
        /// Typed input history item.
        input_item_id: Option<String>,
        /// The session's labels when the reply began.
        metadata: Labels,
        /// The user items the reply answers; empty when Prism names none.
        input_item_ids: Vec<String>,
    },
    /// A nudge instruction was saved for later replies.
    #[non_exhaustive]
    ResponseInstructionSaved {
        /// Response that used the instruction.
        response: ResponseRef,
        /// Saved item, removable with delete_item after the response ends.
        item_id: String,
    },
    /// A caller cancelled a submitted reply request.
    #[non_exhaustive]
    ResponseAbandoned {
        /// Accepted response to discard.
        response: ResponseRef,
    },
    /// Assistant output began.
    #[non_exhaustive]
    MessageStarted {
        /// Output reference.
        output: OutputRef,
    },
    /// Incremental assistant text.
    #[non_exhaustive]
    TextDelta {
        /// Output reference.
        output: OutputRef,
        /// Text to append.
        delta: String,
    },
    /// Complete assistant text.
    #[non_exhaustive]
    TextDone {
        /// Output reference.
        output: OutputRef,
        /// Complete text.
        text: String,
    },
    /// Assistant audio.
    #[non_exhaustive]
    AudioDelta {
        /// Output reference.
        output: OutputRef,
        /// Mono PCM16 at 24 kHz, or 8 kHz mu-law in a mu-law session.
        audio: AudioChunk,
    },
    /// No more audio for this output.
    #[non_exhaustive]
    AudioDone {
        /// Output reference.
        output: OutputRef,
    },
    /// An application must execute a function.
    #[non_exhaustive]
    ToolCall {
        /// Function reference.
        call: ToolCallRef,
        /// Function item.
        item_id: String,
        /// Function name.
        name: String,
        /// Parsed JSON object.
        arguments: Map<String, Value>,
    },
    /// The model called `call_expert`. Ask your expert and answer with
    /// `RealtimeSession::answer_delegation`.
    ///
    /// The call is in no reply's output and opens no tool round. Prism says
    /// the advice itself once it arrives.
    #[non_exhaustive]
    DelegationStarted {
        /// Delegation to answer.
        delegation: DelegationRef,
        /// Reply that called `call_expert`.
        response: ResponseRef,
        /// Expert the model named, if any.
        expert: Option<String>,
    },
    /// How a delegation ended.
    #[non_exhaustive]
    DelegationEnded {
        /// Delegation that ended.
        delegation: DelegationRef,
        /// Completed, failed, cancelled, or unknown. `failed`: the expert had
        /// no advice, or none came within the timeout; Prism then refuses
        /// later advice with `conflict`. `cancelled`: you deleted the call
        /// while it waited; stop asking your expert, as Prism refuses later
        /// advice with `conflict`.
        status: String,
        /// The advice, only when `completed`.
        answer: Option<String>,
    },
    /// A response finished generating. Audio can still be playing.
    #[non_exhaustive]
    ResponseEnded {
        /// Settings revision the reply began with, if published.
        settings_revision: Option<u64>,
        /// None when the server reports no exclusions or the information is unavailable.
        truncation: Option<ResponseTruncation>,
        /// Response reference.
        response: ResponseRef,
        /// Completed, cancelled, failed, or unknown.
        status: String,
        /// Why it ended, as Prism sent it, for example `stop`, `max_output_tokens`,
        /// `audio_cut`, or `review_stopped`. Prism may add values.
        reason: Option<String>,
    },
    /// Prism counted model tokens for a completed reply.
    #[non_exhaustive]
    ResponseUsageRecorded {
        /// Response whose tokens were counted.
        response: ResponseRef,
        /// Input, output, and total tokens with the context window.
        usage: ResponseUsage,
    },
    /// A nonterminal service error.
    Fault(RealtimeFault),
}
/// Constructors for events an application can build, for example in tests.
///
/// Events that hold response, output, tool, or delegation references come only
/// from a session. Optional fields start as `None`; set them with the `with_` methods.
impl RealtimeEvent {
    /// A recorded playback report.
    pub fn item_truncated(
        item_id: impl Into<String>,
        content_index: u64,
        audio_end_ms: u64,
    ) -> Self {
        Self::ItemTruncated {
            item_id: item_id.into(),
            content_index,
            audio_end_ms,
            kept_text: None,
        }
    }
    /// Possible speech.
    pub fn speech_hint(audio_start_ms: u64) -> Self {
        Self::SpeechHint { audio_start_ms }
    }
    /// Confirmed user speech.
    pub fn speech_started(item_id: impl Into<String>, audio_start_ms: u64) -> Self {
        Self::SpeechStarted {
            item_id: item_id.into(),
            audio_start_ms,
        }
    }
    /// The end of a user speech turn.
    pub fn speech_stopped(item_id: impl Into<String>, audio_end_ms: u64) -> Self {
        Self::SpeechStopped {
            item_id: item_id.into(),
            audio_end_ms,
            end_reason: None,
            end_of_turn_min_silence_ms: None,
        }
    }
    /// Committed input audio.
    pub fn input_committed(item_id: impl Into<String>) -> Self {
        Self::InputCommitted {
            item_id: item_id.into(),
        }
    }
    /// Incremental input transcription.
    pub fn transcript_delta(item_id: impl Into<String>, delta: impl Into<String>) -> Self {
        Self::TranscriptDelta {
            transcript: None,
            item_id: item_id.into(),
            delta: delta.into(),
        }
    }
    /// Final input transcription.
    pub fn transcript_final(item_id: impl Into<String>, text: impl Into<String>) -> Self {
        Self::TranscriptFinal {
            item_id: item_id.into(),
            text: text.into(),
        }
    }
    /// Failed input transcription.
    pub fn transcript_failed(item_id: impl Into<String>, fault: RealtimeFault) -> Self {
        Self::TranscriptFailed {
            item_id: item_id.into(),
            fault,
        }
    }
    /// Set the text a playback report kept.
    ///
    /// # Panics
    ///
    /// Panics unless the event is `ItemTruncated`.
    #[must_use]
    pub fn with_kept_text(mut self, text: impl Into<String>) -> Self {
        match &mut self {
            Self::ItemTruncated { kept_text, .. } => *kept_text = Some(text.into()),
            _ => panic!("with_kept_text applies to ItemTruncated"),
        }
        self
    }
    /// Set what ended a speech turn.
    ///
    /// # Panics
    ///
    /// Panics unless the event is `SpeechStopped`.
    #[must_use]
    pub fn with_end_reason(mut self, reason: impl Into<String>) -> Self {
        match &mut self {
            Self::SpeechStopped { end_reason, .. } => *end_reason = Some(reason.into()),
            _ => panic!("with_end_reason applies to SpeechStopped"),
        }
        self
    }
    /// Set the minimum silence in force when a speech turn ended.
    ///
    /// # Panics
    ///
    /// Panics unless the event is `SpeechStopped`.
    #[must_use]
    pub fn with_end_of_turn_min_silence_ms(mut self, silence_ms: u64) -> Self {
        match &mut self {
            Self::SpeechStopped {
                end_of_turn_min_silence_ms,
                ..
            } => *end_of_turn_min_silence_ms = Some(silence_ms),
            _ => panic!("with_end_of_turn_min_silence_ms applies to SpeechStopped"),
        }
        self
    }
    /// Set all transcribed words so far.
    ///
    /// # Panics
    ///
    /// Panics unless the event is `TranscriptDelta`.
    #[must_use]
    pub fn with_transcript(mut self, text: impl Into<String>) -> Self {
        match &mut self {
            Self::TranscriptDelta { transcript, .. } => *transcript = Some(text.into()),
            _ => panic!("with_transcript applies to TranscriptDelta"),
        }
        self
    }
}
/// Device playback measurements.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum PlaybackReport {
    /// Discard the unplayed portion of a message.
    #[non_exhaustive]
    Interrupted {
        /// A known output.
        output: OutputRef,
        /// Measured played time.
        audio_end_ms: u32,
        /// The words the caller heard; send only words that have played.
        /// Prism keeps them, trimmed, as the reply's text, and ignores them
        /// when blank or when `audio_end_ms` is 0.
        audio_transcript: Option<String>,
    },
    /// Confirm that a response has fully drained from the device.
    #[non_exhaustive]
    Finished {
        /// Response reference.
        response: ResponseRef,
        /// Measured total played time.
        played_ms: Option<f64>,
        /// Measured audible tail.
        audible_tail_ms: Option<f64>,
    },
}
impl PlaybackReport {
    /// Report that playback of an output stopped after `audio_end_ms`.
    pub fn interrupted(output: OutputRef, audio_end_ms: u32) -> Self {
        Self::Interrupted {
            output,
            audio_end_ms,
            audio_transcript: None,
        }
    }
    /// Send the words the caller heard with an interrupted report.
    ///
    /// # Panics
    ///
    /// Panics unless the report is `Interrupted`.
    #[must_use]
    pub fn with_audio_transcript(mut self, words: impl Into<String>) -> Self {
        match &mut self {
            Self::Interrupted {
                audio_transcript, ..
            } => *audio_transcript = Some(words.into()),
            _ => panic!("with_audio_transcript applies to Interrupted"),
        }
        self
    }
    /// Report that a response has fully drained from the device, with the
    /// measured total played time and audible tail when known.
    pub fn finished(
        response: ResponseRef,
        played_ms: Option<f64>,
        audible_tail_ms: Option<f64>,
    ) -> Self {
        Self::Finished {
            response,
            played_ms,
            audible_tail_ms,
        }
    }
}
