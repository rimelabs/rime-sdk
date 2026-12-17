use super::{session, types::*};
use crate::{Client, Error, ErrorKind, PronunciationEntry};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::http::Uri;

/// Prism operations on a parent client.
pub struct Realtime<'a> {
    pub(crate) client: &'a Client,
}
pub(super) fn text(value: &str, limit: usize) -> Result<(), Error> {
    if value.trim().is_empty() || value.chars().count() > limit {
        Err(Error::new(
            ErrorKind::Input,
            "text must be nonblank and within the character limit",
        ))
    } else {
        Ok(())
    }
}
/// Filler speech: a tool's text or instructions, or a delegation's line.
fn filler_text(value: &str) -> Result<(), Error> {
    text(value, 500)
}
pub(super) fn request_metadata(labels: &Labels, reserved: &[(&str, &str)]) -> Result<Value, Error> {
    if labels.keys().any(|key| key.starts_with("prism_")) {
        return Err(Error::new(
            ErrorKind::Input,
            "request metadata keys cannot start with prism_",
        ));
    }
    let mut metadata = json!(labels);
    let object = metadata.as_object_mut().expect("labels form an object");
    for (key, value) in reserved {
        object.insert((*key).to_owned(), json!(value));
    }
    Ok(metadata)
}
fn tool_settings(definitions: &[ToolDefinition]) -> Result<Vec<Value>, Error> {
    let mut tools = vec![];
    let mut names = std::collections::HashSet::new();
    for t in definitions {
        text(&t.name, 4000)?;
        if !names.insert(&t.name) {
            return Err(Error::new(ErrorKind::Input, "tool names must be unique"));
        }
        let mut v = json!({"type":"function","function":{"name":t.name,"description":t.description,"parameters":t.parameters}});
        if let Some(f) = &t.prism_filler {
            v["prism_filler"] = match f {
                PrismFiller::None => json!({"type":"none"}),
                PrismFiller::Text(s) => {
                    filler_text(s)?;
                    json!({"type":"text","text":s})
                }
                PrismFiller::Auto(s) => {
                    let mut v = json!({"type":"auto"});
                    if let Some(s) = s {
                        filler_text(s)?;
                        v["instructions"] = json!(s)
                    }
                    v
                }
            }
        }
        tools.push(v)
    }
    Ok(tools)
}

pub(super) fn truncation(value: &Truncation) -> Result<Value, Error> {
    match value {
        Truncation::Auto => Ok(json!("auto")),
        Truncation::Disabled => Ok(json!("disabled")),
        Truncation::RetentionRatio(r) if *r > 0.0 && *r <= 1.0 => {
            Ok(json!({"type":"retention_ratio", "retention_ratio":r}))
        }
        _ => Err(Error::new(
            ErrorKind::Input,
            "retention ratio must be above zero and at most one",
        )),
    }
}
fn reasoning(value: ReasoningEffort) -> Result<Value, Error> {
    let effort = value.as_str().ok_or_else(|| {
        Error::new(
            ErrorKind::Input,
            "reasoning effort must be none, low, medium, or max",
        )
    })?;
    Ok(json!({ "effort": effort }))
}
fn speed(value: f64) -> Result<Value, Error> {
    if !value.is_finite() || !SPEED_LIMITS.contains(&value) {
        return Err(Error::new(
            ErrorKind::Input,
            "speed must be finite and from 0.85 through 1.3",
        ));
    }
    Ok(json!(value))
}
fn interrupts(value: &TurnDetectionUpdate, target: &mut Value) -> Result<(), Error> {
    if let Some(words) = value.interrupt_min_words {
        if !INTERRUPT_WORD_LIMITS.contains(&u64::from(words)) {
            return Err(Error::new(
                ErrorKind::Input,
                "interrupt_min_words must be from 1 through 10",
            ));
        }
        target["interrupt_min_words"] = json!(words);
    }
    for (name, phrases) in [
        ("interrupt_phrases", &value.interrupt_phrases),
        ("acknowledgment_phrases", &value.acknowledgment_phrases),
    ] {
        if let Some(phrases) = phrases {
            if phrases.len() > MAX_PHRASES {
                return Err(Error::new(
                    ErrorKind::Input,
                    format!("{name} must contain at most {MAX_PHRASES} strings"),
                ));
            }
            target[name] = json!(phrases);
        }
    }
    Ok(())
}
pub(super) fn review_settings(value: &ReviewSettings) -> Result<Value, Error> {
    if !(100..=5000).contains(&value.timeout_ms) {
        return Err(Error::new(
            ErrorKind::Input,
            "review timeout must be 100 to 5000 ms",
        ));
    }
    let mut result = json!({"timeout_ms": value.timeout_ms});
    result["on_timeout"] = match &value.on_timeout {
        ReviewTimeout::Stop => json!("stop"),
        ReviewTimeout::Speak => json!("speak"),
        ReviewTimeout::Say(text) => {
            self::text(text, 500)?;
            result["timeout_line"] = json!(text);
            json!("say")
        }
    };
    Ok(result)
}
/// An added line in its wire form. The SDK checks the text as it checks a
/// filler's; Prism stays the authority on it.
pub(super) fn added_line(name: &str, value: &AddedLineSetting) -> Result<Value, Error> {
    match value {
        AddedLineSetting::Auto => Ok(json!({"type": "auto"})),
        AddedLineSetting::Text(line) => {
            text(line, 500)?;
            Ok(json!({"type": "text", "text": line}))
        }
        AddedLineSetting::None => Ok(json!({"type": "none"})),
        AddedLineSetting::Unknown => Err(Error::new(
            ErrorKind::Input,
            format!("{name} must be auto, text or none"),
        )),
    }
}
/// The entries in order and unchanged. Prism refuses an update over its limits
/// or with bad X-SAMPA.
fn custom_lexicon_settings(entries: &[PronunciationEntry]) -> Value {
    entries
        .iter()
        .map(|entry| json!({"spelling": entry.spelling, "pronunciation": entry.pronunciation}))
        .collect()
}
fn spoken_line(value: &SpokenLine) -> Value {
    match value {
        SpokenLine::Text(text) => json!({"text": text}),
        SpokenLine::Instruction(instruction) => json!({"instruction": instruction}),
    }
}
/// The greeting. An unset `interruptible` stays out, so Prism's default
/// applies.
pub(super) fn greeting(value: &Greeting) -> Value {
    let mut result = spoken_line(&value.line);
    if let Some(interruptible) = value.interruptible {
        result["interruptible"] = json!(interruptible);
    }
    result
}
/// The prompts as given. Prism owns the limits on `after_ms`, the number of
/// prompts and `then`, and refuses values outside them with
/// `invalid_client_event`. An unset `then` stays out, so Prism's default
/// applies.
pub(super) fn silence_prompts(value: &SilencePrompts) -> Value {
    let prompts: Vec<Value> = value.prompts.iter().map(spoken_line).collect();
    let mut result = json!({"after_ms": value.after_ms, "prompts": prompts});
    if let Some(then) = value.then {
        result["then"] = json!(match then {
            SilencePromptsThen::Wait => "wait",
            SilencePromptsThen::End => "end",
            SilencePromptsThen::Unknown => "unknown",
        });
    }
    result
}
/// The delegation for one update: its type plus only the settings the caller
/// set, so Prism keeps the others.
pub(super) fn delegation_settings(value: &Delegation) -> Result<Value, Error> {
    match value {
        Delegation::Client(client) => client_delegation_settings(client),
    }
}
fn client_delegation_settings(value: &ClientDelegation) -> Result<Value, Error> {
    let mut result = json!({"type": "client"});
    if let Some(timeout_ms) = value.timeout_ms {
        if !DELEGATION_TIMEOUT_MS_LIMITS.contains(&timeout_ms) {
            return Err(Error::new(
                ErrorKind::Input,
                "delegation timeout must be from 1000 through 300000 ms",
            ));
        }
        result["client"] = json!({"timeout_ms": timeout_ms});
    }
    if let Some(filler) = &value.filler {
        result["filler"] = match filler {
            DelegationFiller::Default => json!({"type": "default"}),
            DelegationFiller::Text(line) => {
                filler_text(line)?;
                json!({"type": "text", "text": line})
            }
            DelegationFiller::None => json!({"type": "none"}),
        };
    }
    Ok(result)
}
pub(super) fn patch(o: RealtimeUpdateOptions) -> Result<Value, Error> {
    let mut result = json!({});
    if let Some(value) = o.speed {
        result["speed"] = speed(value)?;
    }
    if let Some(value) = o.reasoning_effort {
        result["reasoning"] = reasoning(value)?;
    }
    if let Some(value) = &o.truncation {
        result["truncation"] = truncation(value)?;
    }
    if let Some(value) = o.instructions {
        result["instructions"] = json!(value)
    }
    if let Some(value) = o.voice {
        result["voice"] = json!(value)
    }
    if let Some(value) = o.tools {
        result["tools"] = json!(tool_settings(&value)?)
    }
    if let Some(terms) = &o.context_terms {
        result["context_terms"] = json!(terms)
    }
    if let Some(entries) = &o.custom_lexicon {
        result["custom_lexicon"] = custom_lexicon_settings(entries)
    }
    match &o.silence_prompts {
        Some(SilencePromptsUpdate::Replace(value)) => {
            result["silence_prompts"] = silence_prompts(value)
        }
        // Null is the only way to turn the prompts off.
        Some(SilencePromptsUpdate::Off) => result["silence_prompts"] = Value::Null,
        None => {}
    }
    if let Some(delegation) = &o.delegation {
        result["delegation"] = delegation_settings(delegation)?
    }
    let mut detection = json!({});
    if let Some(value) = o.interrupt {
        detection["interrupt_response"] = json!(value);
    }
    if let Some(value) = o.detection {
        interrupts(&value, &mut detection)?;
    }
    if !detection.as_object().expect("detection object").is_empty() {
        result["turn_detection"] = detection;
    }
    if let Some(value) = &o.barge_in_opener {
        result["barge_in_opener"] = added_line("barge_in_opener", value)?
    }
    if let Some(value) = &o.empty_reply {
        result["empty_reply"] = added_line("empty_reply", value)?
    }
    Ok(result)
}

pub(super) fn settings(o: &RealtimeConnectOptions) -> Result<Value, Error> {
    for d in [o.timeouts.connect, o.timeouts.ready, o.timeouts.request] {
        crate::client::validate_timeout(Some(d))?;
    }
    let u: Uri = o
        .endpoint
        .parse()
        .map_err(|_| Error::new(ErrorKind::Input, "invalid Prism endpoint"))?;
    let host = u.host().unwrap_or_default();
    if !matches!(u.scheme_str(), Some("ws" | "wss"))
        || host.is_empty()
        || u.authority().is_some_and(|a| a.as_str().contains('@'))
        || (u.port().is_some() && u.port_u16().is_none())
        || o.endpoint.contains('#')
        || u.path().trim_end_matches('/') != "/v1/realtime"
    {
        return Err(Error::new(
            ErrorKind::Input,
            "endpoint must be a ws or wss URL ending in /v1/realtime",
        ));
    }
    if u.scheme_str() == Some("ws") && !matches!(host, "localhost" | "127.0.0.1" | "[::1]") {
        return Err(Error::new(ErrorKind::Input, "use wss outside localhost"));
    }
    let mut d = json!({"interrupt_response":o.interrupt});
    if let Some(s) = &o.detection.eagerness {
        if !["low", "medium", "high", "auto"].contains(&s.as_str()) {
            return Err(Error::new(ErrorKind::Input, "invalid turn eagerness"));
        }
        d["eagerness"] = json!(s)
    }
    if let Some(n) = o.detection.end_of_turn_timeout_ms {
        if !(1000..=10000).contains(&n) {
            return Err(Error::new(
                ErrorKind::Input,
                "turn timeout must be 1000 to 10000 ms",
            ));
        }
        d["prism_end_of_turn_timeout_ms"] = json!(n)
    }
    if let Some(value) = o.detection.end_of_turn_min_silence_ms {
        if !MIN_SILENCE_LIMITS.contains(&u64::from(value)) {
            return Err(Error::new(
                ErrorKind::Input,
                "end_of_turn_min_silence_ms must be from 0 through 5000",
            ));
        }
        d["end_of_turn_min_silence_ms"] = json!(value);
    }
    interrupts(
        &TurnDetectionUpdate {
            interrupt_min_words: o.detection.interrupt_min_words,
            interrupt_phrases: o.detection.interrupt_phrases.clone(),
            acknowledgment_phrases: o.detection.acknowledgment_phrases.clone(),
        },
        &mut d,
    )?;
    let tools = tool_settings(&o.tools)?;
    if let Some(id) = &o.request_id {
        if id.trim().is_empty() || !id.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
            return Err(Error::new(
                ErrorKind::Input,
                "request ID must be nonblank printable ASCII",
            ));
        }
    }
    let audio = o.audio_format;
    let mut result = json!({"modalities":["text","audio"],"input_audio_format":audio.wire_name(),"turn_detection":d,"tools":tools});
    // Older Prism releases refuse output_audio_format, so PCM16 leaves it out.
    if audio != RealtimeAudioFormat::Pcm16 {
        result["output_audio_format"] = json!(audio.wire_name());
    }
    if o.client_ends_turns {
        let detection = &o.detection;
        let tuned = detection.eagerness.is_some()
            || detection.end_of_turn_timeout_ms.is_some()
            || detection.end_of_turn_min_silence_ms.is_some()
            || detection.interrupt_min_words.is_some()
            || detection.interrupt_phrases.is_some()
            || detection.acknowledgment_phrases.is_some();
        if tuned || !o.interrupt {
            return Err(Error::new(
                ErrorKind::Input,
                "turn settings do not apply with client_ends_turns",
            ));
        }
        result["turn_detection"] = Value::Null;
    }
    if let Some(value) = &o.truncation {
        result["truncation"] = truncation(value)?;
    }
    if let Some(value) = o.speed {
        result["speed"] = speed(value)?;
    }
    if let Some(value) = o.reasoning_effort {
        result["reasoning"] = reasoning(value)?;
    }
    if let Some(value) = &o.review {
        result["prism_review"] = review_settings(&value.settings)?;
    }
    // Older Prism releases refuse undeclared fields, so send these only when set.
    if let Some(value) = &o.greeting {
        result["greeting"] = greeting(value);
    }
    if let Some(value) = &o.silence_prompts {
        result["silence_prompts"] = silence_prompts(value);
    }
    if let Some(labels) = &o.response_metadata {
        result["prism_response_metadata"] = json!(labels)
    }
    if let Some(terms) = &o.context_terms {
        result["context_terms"] = json!(terms)
    }
    if let Some(entries) = &o.custom_lexicon {
        result["custom_lexicon"] = custom_lexicon_settings(entries)
    }
    // Older Prism releases refuse undeclared fields, so send these only when set.
    if let Some(value) = &o.barge_in_opener {
        result["barge_in_opener"] = added_line("barge_in_opener", value)?
    }
    if let Some(value) = &o.empty_reply {
        result["empty_reply"] = added_line("empty_reply", value)?
    }
    if let Some(delegation) = &o.delegation {
        result["delegation"] = delegation_settings(delegation)?
    }
    for (key, value) in [
        ("voice", &o.voice),
        ("language", &o.language),
        ("instructions", &o.instructions),
    ] {
        if let Some(s) = value {
            text(s, usize::MAX)?;
            result[key] = json!(s)
        }
    }
    Ok(result)
}
impl Realtime<'_> {
    /// Authenticate and initialize a Prism session. Dropping this future requests cleanup.
    pub async fn connect(
        &self,
        options: RealtimeConnectOptions,
    ) -> Result<super::RealtimeSession, Error> {
        crate::client::require_runtime()?;
        self.client.ensure_open()?;
        let settings = settings(&options)?;
        session::connect(self.client.inner.clone(), options, settings).await
    }
}
