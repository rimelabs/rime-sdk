use super::types::*;
use crate::{Error, ErrorKind};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{Map, Value};

pub(super) struct Wire {
    pub kind: String,
    pub history: Vec<super::HistoryItem>,
    pub created_id: Option<String>,
    pub interrupt_known: bool,
    pub event_id: String,
    pub server_time_ms: Option<u64>,
    pub review: Option<ReviewRequest>,
    pub request_id: Option<String>,
    pub target: String,
    pub index: u64,
    pub token: Option<String>,
    pub idle_timeout: Option<RealtimeIdleTimeout>,
    pub instruction_item_id: Option<String>,
    pub usage: Option<ResponseUsage>,
    pub info: Option<SessionInfo>,
    pub payload: Option<RealtimeEvent>,
}
fn invalid(field: &str) -> Error {
    Error::new(
        ErrorKind::Stream,
        format!("invalid realtime field: {field}"),
    )
}
fn object(v: &Value) -> Result<&Map<String, Value>, Error> {
    v.as_object().ok_or_else(|| invalid("object"))
}
fn string(v: &Value) -> Result<String, Error> {
    v.as_str()
        .map(str::to_owned)
        .ok_or_else(|| invalid("string"))
}
fn id(v: &Value) -> Result<String, Error> {
    let s = string(v)?;
    if s.is_empty() {
        return Err(invalid("id"));
    }
    Ok(s)
}
fn optional(v: &Value) -> Result<Option<String>, Error> {
    if v.is_null() {
        Ok(None)
    } else {
        Ok(Some(string(v)?))
    }
}
fn integer(v: &Value) -> Result<u64, Error> {
    v.as_f64()
        .filter(|n| {
            n.is_finite() && (0.0..=9_007_199_254_740_991.0).contains(n) && n.fract() == 0.0
        })
        .map(|n| n as u64)
        .ok_or_else(|| invalid("integer"))
}
/// The client's own labels in `metadata`: string values under keys without
/// Prism's `prism_` prefix.
fn labels(metadata: &Value) -> Labels {
    metadata
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| !k.starts_with("prism_"))
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
        .collect()
}
fn enumeration(s: String, known: &[&str]) -> String {
    if known.contains(&s.as_str()) {
        s
    } else {
        "unknown".into()
    }
}
/// An optional `end_of_turn_min_silence_ms` within Prism's limits.
fn min_silence(o: &Map<String, Value>, name: &str) -> Result<Option<u64>, Error> {
    o.get("end_of_turn_min_silence_ms")
        .map(|v| {
            integer(v)
                .ok()
                .filter(|value| MIN_SILENCE_LIMITS.contains(value))
                .ok_or_else(|| invalid(name))
        })
        .transpose()
}
fn revision(v: &Value) -> Result<Option<u64>, Error> {
    v.get("prism_settings_revision").map(integer).transpose()
}
fn response_truncation(response: &Value) -> Result<Option<ResponseTruncation>, Error> {
    let Some(value) = response.get("prism_truncation") else {
        return Ok(None);
    };
    object(value)?;
    let count = integer(&value["items_left_out"])?;
    if count == 0 {
        return Err(invalid("prism_truncation.items_left_out"));
    }
    Ok(Some(ResponseTruncation {
        items_left_out: count,
        first_kept_item_id: value.get("first_kept_item_id").map(string).transpose()?,
    }))
}
fn response_usage(response: &Value) -> Result<Option<ResponseUsage>, Error> {
    let Some(value) = response.get("usage").filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    object(value)?;
    Ok(Some(ResponseUsage {
        input_tokens: integer(&value["input_tokens"])?,
        output_tokens: integer(&value["output_tokens"])?,
        total_tokens: integer(&value["total_tokens"])?,
        context_window: integer(&value["context_window"])?,
    }))
}
fn context_terms(value: &Value) -> Result<Vec<String>, Error> {
    value
        .as_array()
        .ok_or_else(|| invalid("session.context_terms"))?
        .iter()
        .map(string)
        .collect()
}
fn custom_lexicon(value: &Value) -> Result<Vec<crate::PronunciationEntry>, Error> {
    value
        .as_array()
        .ok_or_else(|| invalid("session.custom_lexicon"))?
        .iter()
        .map(|entry| {
            object(entry)?;
            Ok(crate::PronunciationEntry::new(
                string(&entry["spelling"])?,
                string(&entry["pronunciation"])?,
            ))
        })
        .collect()
}
/// An added line as Prism confirmed it. Absent reads as auto, as Prism does,
/// and a type this release does not know as unknown. Prism owns the text
/// rules, so the text is kept as sent.
fn added_line(view: &Map<String, Value>, name: &str) -> Result<AddedLineSetting, Error> {
    let Some(value) = view.get(name) else {
        return Ok(AddedLineSetting::Auto);
    };
    let field = format!("session.{name}");
    let setting = value.as_object().ok_or_else(|| invalid(&field))?;
    match setting.get("type").and_then(Value::as_str) {
        Some("auto") => Ok(AddedLineSetting::Auto),
        Some("text") => setting
            .get("text")
            .and_then(Value::as_str)
            .map(|text| AddedLineSetting::Text(text.to_owned()))
            .ok_or_else(|| invalid(&format!("{field}.text"))),
        Some("none") => Ok(AddedLineSetting::None),
        Some(_) => Ok(AddedLineSetting::Unknown),
        None => Err(invalid(&format!("{field}.type"))),
    }
}

/// An audio format as Prism confirmed it. Absent reads as PCM16, as older
/// servers imply. Another name fails: the SDK could not handle that audio.
fn audio_format(view: &Map<String, Value>, name: &str) -> Result<RealtimeAudioFormat, Error> {
    let Some(value) = view.get(name) else {
        return Ok(RealtimeAudioFormat::Pcm16);
    };
    value
        .as_str()
        .and_then(RealtimeAudioFormat::from_wire_name)
        .ok_or_else(|| invalid(&format!("session.{name}")))
}
fn strings(value: &Value) -> Result<Vec<String>, Error> {
    value
        .as_array()
        .filter(|values| values.len() <= MAX_PHRASES)
        .ok_or_else(|| invalid("phrases"))?
        .iter()
        .map(string)
        .collect()
}
fn review_settings(value: &Value) -> Result<ReviewSettings, Error> {
    object(value)?;
    let timeout_ms = integer(&value["timeout_ms"])?;
    if !(100..=5000).contains(&timeout_ms) {
        return Err(invalid("review.timeout_ms"));
    }
    let on_timeout = match value["on_timeout"].as_str() {
        Some("stop") => ReviewTimeout::Stop,
        Some("speak") => ReviewTimeout::Speak,
        Some("say") => ReviewTimeout::Say(string(&value["timeout_line"])?),
        _ => return Err(invalid("review.on_timeout")),
    };
    let settings = ReviewSettings {
        timeout_ms: timeout_ms as u32,
        on_timeout,
    };
    if !matches!(settings.on_timeout, ReviewTimeout::Say(_)) && value.get("timeout_line").is_some()
    {
        return Err(invalid("review.timeout_line"));
    }
    super::client::review_settings(&settings).map_err(|_| invalid("review settings"))?;
    Ok(settings)
}
fn spoken_line(value: &Value, name: &str) -> Result<SpokenLine, Error> {
    let o = object(value)?;
    match (o.get("text"), o.get("instruction")) {
        (Some(text), None) => Ok(SpokenLine::Text(string(text)?)),
        (None, Some(instruction)) => Ok(SpokenLine::Instruction(string(instruction)?)),
        _ => Err(invalid(name)),
    }
}
fn greeting(value: &Value) -> Result<Greeting, Error> {
    let line = spoken_line(value, "session.greeting")?;
    // Prism fills in interruptible. The SDK holds no default, so an absent
    // one stays None.
    let interruptible = value
        .get("interruptible")
        .map(|v| {
            v.as_bool()
                .ok_or_else(|| invalid("session.greeting.interruptible"))
        })
        .transpose()?;
    Ok(Greeting {
        line,
        interruptible,
    })
}
fn silence_prompts(value: &Value) -> Result<SilencePrompts, Error> {
    object(value)?;
    let after_ms = u32::try_from(integer(&value["after_ms"])?)
        .map_err(|_| invalid("session.silence_prompts.after_ms"))?;
    let prompts = value["prompts"]
        .as_array()
        .ok_or_else(|| invalid("session.silence_prompts.prompts"))?
        .iter()
        .map(|line| spoken_line(line, "session.silence_prompts.prompts"))
        .collect::<Result<_, _>>()?;
    // Prism fills in then. The SDK holds no default, so an absent one stays
    // None.
    let then = match value.get("then").map(Value::as_str) {
        None => None,
        Some(Some("wait")) => Some(SilencePromptsThen::Wait),
        Some(Some("end")) => Some(SilencePromptsThen::End),
        Some(Some(_)) => Some(SilencePromptsThen::Unknown),
        Some(None) => return Err(invalid("session.silence_prompts.then")),
    };
    // Prism owns the limits, so values outside today's are kept.
    Ok(SilencePrompts {
        after_ms,
        prompts,
        then,
    })
}
/// The session's delegation; `None` for a type this SDK does not know.
fn delegation_settings(value: &Value) -> Result<Option<Delegation>, Error> {
    let malformed = || invalid("session.delegation");
    object(value).map_err(|_| malformed())?;
    if string(&value["type"]).map_err(|_| malformed())? != "client" {
        return Ok(None);
    }
    object(&value["client"]).map_err(|_| malformed())?;
    let timeout_ms = integer(&value["client"]["timeout_ms"])
        .ok()
        .and_then(|ms| u32::try_from(ms).ok())
        .ok_or_else(|| invalid("session.delegation.client.timeout_ms"))?;
    let filler = &value["filler"];
    object(filler).map_err(|_| malformed())?;
    let text = optional(&filler["text"]).map_err(|_| malformed())?;
    let filler = match (
        string(&filler["type"]).map_err(|_| malformed())?.as_str(),
        text,
    ) {
        ("default", None) => Some(DelegationFiller::Default),
        ("none", None) => Some(DelegationFiller::None),
        ("text", Some(line)) => Some(DelegationFiller::Text(line)),
        ("default" | "none" | "text", _) => return Err(malformed()),
        _ => None,
    };
    let delegation = Delegation::Client(ClientDelegation {
        timeout_ms: Some(timeout_ms),
        filler,
    });
    // The same limits the SDK checks before sending.
    super::client::delegation_settings(&delegation).map_err(|_| malformed())?;
    Ok(Some(delegation))
}
fn view(v: &Value) -> Result<SessionInfo, Error> {
    let o = object(v)?;
    let mut s = SessionInfo {
        version: o.get("version").map(string).transpose()?,
        speed: o
            .get("speed")
            .map(|v| {
                v.as_f64()
                    .filter(|v| v.is_finite() && SPEED_LIMITS.contains(v))
                    .ok_or_else(|| invalid("session.speed"))
            })
            .transpose()?,
        reasoning_effort: o
            .get("reasoning")
            .map(|value| {
                object(value)?;
                value["effort"]
                    .as_str()
                    .map(ReasoningEffort::received)
                    .ok_or_else(|| invalid("session.reasoning.effort"))
            })
            .transpose()?,
        review: o.get("prism_review").map(review_settings).transpose()?,
        end_of_turn_min_silence_ms: None,
        interrupt_min_words: None,
        interrupt_phrases: None,
        acknowledgment_phrases: None,
        truncation: o
            .get("truncation")
            .map(|value| {
                let t = match value.as_str() {
                    Some("auto") => Truncation::Auto,
                    Some("disabled") => Truncation::Disabled,
                    _ if value["type"] == "retention_ratio" => Truncation::RetentionRatio(
                        value["retention_ratio"]
                            .as_f64()
                            .ok_or_else(|| invalid("session.truncation"))?,
                    ),
                    _ => return Err(invalid("session.truncation")),
                };
                super::client::truncation(&t).map_err(|_| invalid("session.truncation"))?;
                Ok(t)
            })
            .transpose()?,
        settings_revision: revision(v)?,
        model: "prism",
        session_id: id(&v["id"])?,
        voice: String::new(),
        interrupt_on_speech: true,
        tool_result_timeout_s: None,
        tool_continuation_timeout_s: None,
        eagerness: None,
        end_of_turn_timeout_ms: None,
        request_id: optional(&v["request_id"])?,
        response_metadata: None,
        client_ends_turns: false,
        barge_in_opener: added_line(o, "barge_in_opener")?,
        empty_reply: added_line(o, "empty_reply")?,
        context_terms: o.get("context_terms").map(context_terms).transpose()?,
        custom_lexicon: o.get("custom_lexicon").map(custom_lexicon).transpose()?,
        greeting: o.get("greeting").map(greeting).transpose()?,
        silence_prompts: o
            .get("silence_prompts")
            .filter(|value| !value.is_null())
            .map(silence_prompts)
            .transpose()?,
        language: o.get("language").map(string).transpose()?,
        delegation: o
            .get("delegation")
            .map(delegation_settings)
            .transpose()?
            .flatten(),
        input_audio_format: audio_format(o, "input_audio_format")?,
        output_audio_format: audio_format(o, "output_audio_format")?,
    };
    if let Some(v) = o.get("voice") {
        s.voice = string(v)?
    }
    if let Some(v) = o.get("prism_response_metadata") {
        object(v)?;
        s.response_metadata = Some(labels(v))
    }
    if let Some(v) = o.get("prism_effective_interrupt_response") {
        s.interrupt_on_speech = v.as_bool().ok_or_else(|| invalid("interrupt"))?
    }
    // turn_detection null: the client ends every turn, and there is no detection to report.
    if o.get("turn_detection").is_some_and(Value::is_null) {
        s.client_ends_turns = true;
    } else if let Some(v) = o.get("turn_detection") {
        let d = object(v)?;
        s.end_of_turn_min_silence_ms =
            min_silence(d, "session.turn_detection.end_of_turn_min_silence_ms")?;
        s.interrupt_min_words = d.get("interrupt_min_words").map(integer).transpose()?;
        if s.interrupt_min_words
            .is_some_and(|value| !INTERRUPT_WORD_LIMITS.contains(&value))
        {
            return Err(invalid("session.turn_detection.interrupt_min_words"));
        }
        s.interrupt_phrases = d.get("interrupt_phrases").map(strings).transpose()?;
        s.acknowledgment_phrases = d.get("acknowledgment_phrases").map(strings).transpose()?;
        if let Some(v) = d.get("eagerness") {
            s.eagerness = Some(enumeration(string(v)?, &["low", "medium", "high", "auto"]))
        }
        if let Some(v) = d.get("prism_end_of_turn_timeout_ms") {
            let n = integer(v)?;
            if !(1000..=10000).contains(&n) {
                return Err(invalid("turn timeout"));
            }
            s.end_of_turn_timeout_ms = Some(n)
        }
    }
    if let Some(v) = o.get("prism_tool_waits") {
        let d = object(v)?;
        let duration = |key| -> Result<Option<f64>, Error> {
            let v = d.get(key).ok_or_else(|| invalid(key))?;
            if v.is_null() {
                Ok(None)
            } else {
                v.as_f64()
                    .filter(|n| n.is_finite() && *n > 0.0)
                    .map(Some)
                    .ok_or_else(|| invalid(key))
            }
        };
        s.tool_result_timeout_s = duration("result_timeout_s")?;
        s.tool_continuation_timeout_s = duration("continuation_timeout_s")?
    }
    Ok(s)
}
fn fault(v: &Value) -> Result<RealtimeFault, Error> {
    let o = object(v)?;
    let owner = if v["owner"].is_null() {
        None
    } else {
        Some(object(&v["owner"])?)
    };
    let field = |k| -> Result<Option<String>, Error> {
        optional(owner.and_then(|o| o.get(k)).unwrap_or(&Value::Null))
    };
    let review_id = owner
        .and_then(|owner| owner.get("review_id"))
        .filter(|value| !value.is_null())
        .map(id)
        .transpose()?;
    if o.get("scope").and_then(Value::as_str) == Some("review") && review_id.is_none() {
        return Err(invalid("error.owner.review_id"));
    }
    let calls = match owner.and_then(|o| o.get("call_ids")) {
        None | Some(Value::Null) => vec![],
        Some(Value::Array(a)) => a.iter().map(id).collect::<Result<_, _>>()?,
        _ => return Err(invalid("call_ids")),
    };
    Ok(RealtimeFault {
        code: o
            .get("code")
            .map(string)
            .transpose()?
            .unwrap_or_else(|| "unknown".into()),
        message: o
            .get("message")
            .map(string)
            .transpose()?
            .unwrap_or_default(),
        scope: enumeration(
            o.get("scope").map(string).transpose()?.unwrap_or_default(),
            &[
                "event",
                "utterance",
                "response",
                "tool_roundtrip",
                "review",
                "session",
            ],
        ),
        request_id: field("event_id")?,
        response_id: field("response_id")?,
        review_id,
        item_id: field("item_id")?,
        call_ids: calls,
        correlation_id: optional(&v["correlation_id"])?,
        parameter: optional(&v["param"])?,
    })
}
pub(super) fn fault_error(f: RealtimeFault) -> Error {
    Error::new(ErrorKind::Realtime, f.to_string())
        .with_request_id(f.request_id.as_deref())
        .caused_by(f)
}
/// Decode one server event. `audio_format` is the session's: it decides how
/// reply audio decodes.
pub(super) fn decode(
    raw: &str,
    session_id: &str,
    audio_format: RealtimeAudioFormat,
) -> Result<Option<Wire>, Error> {
    let v: Value = serde_json::from_str(raw).map_err(|_| invalid("JSON"))?;
    let o = object(&v)?;
    let k = string(&v["type"])?;
    let mut w = Wire {
        interrupt_known: false,
        kind: String::new(),
        history: vec![],
        created_id: None,
        event_id: String::new(),
        server_time_ms: None,
        review: None,
        request_id: None,
        target: String::new(),
        index: 0,
        token: None,
        idle_timeout: None,
        instruction_item_id: None,
        usage: None,
        info: None,
        payload: None,
    };
    let reference = |v: &Value| -> Result<ResponseRef, Error> {
        if session_id.is_empty() {
            return Err(invalid("event before session.created"));
        }
        Ok(ResponseRef {
            session_id: session_id.into(),
            response_id: id(v)?,
        })
    };
    let delegation = |v: &Value| -> Result<DelegationRef, Error> {
        if session_id.is_empty() {
            return Err(invalid("event before session.created"));
        }
        Ok(DelegationRef {
            session_id: session_id.into(),
            delegation_id: id(v)?,
        })
    };
    use RealtimeEvent::*;
    match k.as_str() {
        "session.created" | "session.updated" => {
            w.kind = k;
            w.info = Some(view(&v["session"])?);
            w.interrupt_known = v["session"]
                .get("prism_effective_interrupt_response")
                .is_some()
        }
        "prism.review.requested" => {
            w.kind = "review.requested".into();
            w.review = Some(ReviewRequest {
                review_id: id(&v["review_id"])?,
                response_id: id(&v["response_id"])?,
                item_id: id(&v["item_id"])?,
                index: integer(&v["index"])?,
                text: string(&v["text"])?,
            });
        }
        "session.idle_timeout" => {
            let reason = string(&v["reason"])?;
            if !["idle_timeout", "silence_prompts"].contains(&reason.as_str()) {
                return Err(invalid("reason"));
            }
            let timeout = v["idle_timeout_s"]
                .as_f64()
                .ok_or_else(|| invalid("idle_timeout_s"))?;
            if !timeout.is_finite() || timeout < 1.0 {
                return Err(invalid("idle_timeout_s"));
            }
            w.kind = "session.idle_timeout".into();
            w.idle_timeout = Some(RealtimeIdleTimeout::new(timeout).with_reason(reason));
        }
        "conversation.item.created" => {
            w.created_id = optional(&v["item"]["id"])?;
            let d = object(&v["item"])?;
            if v["item"]["type"] == "function_call_output" {
                w.kind = "tool.result.created".into();
                w.target = id(&v["item"]["call_id"])?
            } else {
                if d.get("type")
                    .is_some_and(|v| v != "message" && v != "function_call")
                {
                    return Err(invalid("item.type"));
                }
                w.kind = "item.created".into();
                w.target = id(&v["item"]["id"])?
            }
        }
        "prism.conversation" => {
            w.kind = "history.listed".into();
            w.history = v["items"]
                .as_array()
                .ok_or_else(|| invalid("items"))?
                .iter()
                .map(super::history::listed)
                .collect::<Result<_, _>>()?;
        }
        "conversation.item.deleted" => {
            w.kind = "item.deleted".into();
            w.target = id(&v["item_id"])?;
        }
        "input_audio_buffer.cleared" => w.kind = "audio.cleared".into(),
        "conversation.item.truncated" => {
            w.kind = "item.truncated".into();
            w.target = id(&v["item_id"])?;
            w.index = integer(&v["content_index"])?;
            w.payload = Some(ItemTruncated {
                item_id: w.target.clone(),
                content_index: w.index,
                audio_end_ms: integer(&v["audio_end_ms"])?,
                kept_text: v.get("prism_kept_text").map(string).transpose()?,
            });
        }
        "prism.typed_input.ready" => {
            w.kind = "input.ready".into();
            w.payload = Some(InputReady)
        }
        "prism.input_audio_buffer.speech_hint" => {
            w.kind = "speech.hint".into();
            w.payload = Some(SpeechHint {
                audio_start_ms: integer(&v["audio_start_ms"])?,
            })
        }
        "input_audio_buffer.speech_started" => {
            w.kind = "speech.started".into();
            w.payload = Some(SpeechStarted {
                item_id: id(&v["item_id"])?,
                audio_start_ms: integer(&v["audio_start_ms"])?,
            })
        }
        "input_audio_buffer.speech_stopped" => {
            w.kind = "speech.stopped".into();
            w.payload = Some(SpeechStopped {
                item_id: id(&v["item_id"])?,
                audio_end_ms: integer(&v["audio_end_ms"])?,
                end_reason: o
                    .get("prism_end_reason")
                    .map(|v| {
                        string(v).map(|s| {
                            enumeration(
                                s,
                                &[
                                    "semantic",
                                    "timeout",
                                    "silence",
                                    "max_duration",
                                    "detector_changed",
                                    "client_commit",
                                ],
                            )
                        })
                    })
                    .transpose()?,
                end_of_turn_min_silence_ms: min_silence(o, "end_of_turn_min_silence_ms")?,
            })
        }
        "input_audio_buffer.committed" => {
            w.kind = "input.committed".into();
            w.payload = Some(InputCommitted {
                item_id: id(&v["item_id"])?,
            })
        }
        "conversation.item.input_audio_transcription.delta" => {
            w.kind = "transcript.delta".into();
            w.payload = Some(TranscriptDelta {
                transcript: o.get("transcript").map(string).transpose()?,
                item_id: id(&v["item_id"])?,
                delta: string(&v["delta"])?,
            })
        }
        "conversation.item.input_audio_transcription.completed" => {
            w.kind = "transcript.final".into();
            w.payload = Some(TranscriptFinal {
                item_id: id(&v["item_id"])?,
                text: string(&v["transcript"])?,
            })
        }
        "conversation.item.input_audio_transcription.failed" => {
            w.kind = "transcript.failed".into();
            let item_id = id(&v["item_id"])?;
            let f = fault(
                &serde_json::json!({"code":string(&v["error"]["code"])?,"message":string(&v["error"]["message"])?,"scope":"utterance","owner":{"item_id":item_id}}),
            )?;
            w.payload = Some(TranscriptFailed { item_id, fault: f })
        }
        "response.created" | "response.done" => {
            let d = &v["response"];
            object(d)?;
            let response = reference(&d["id"])?;
            let m = &d["metadata"];
            if !m.is_null() {
                object(m)?;
            }
            if k == "response.created" {
                w.kind = "response.started".into();
                let cause = match m.get("prism_cause").map(string).transpose()?.as_deref() {
                    None => "speech",
                    Some("user_text") => "text",
                    Some("tool_continuation") => "tools",
                    Some("proactive") => "proactive",
                    Some("greeting") => "greeting",
                    Some("silence_prompt") => "silence_prompt",
                    _ => "unknown",
                }
                .into();
                let parent = if m["prism_parent_response_id"].is_null() {
                    None
                } else {
                    Some(reference(&m["prism_parent_response_id"])?)
                };
                let input_item_id = optional(&m["prism_input_item_id"])?;
                let input_item_ids = match &d["prism_input_item_ids"] {
                    Value::Null => input_item_id.iter().cloned().collect(),
                    Value::Array(a) => a.iter().map(id).collect::<Result<_, _>>()?,
                    _ => return Err(invalid("prism_input_item_ids")),
                };
                w.instruction_item_id = if m["prism_instruction_item_id"].is_null() {
                    None
                } else {
                    Some(id(&m["prism_instruction_item_id"])?)
                };
                w.payload = Some(ResponseStarted {
                    settings_revision: revision(d)?,
                    response,
                    cause,
                    parent,
                    input_item_id,
                    metadata: labels(m),
                    input_item_ids,
                });
            } else {
                w.kind = "response.ended".into();
                let details = &d["status_details"];
                if !details.is_null() {
                    object(details)?;
                }
                w.token = optional(&m["prism_drain_token"])?;
                w.usage = response_usage(d)?;
                w.payload = Some(ResponseEnded {
                    settings_revision: revision(d)?,
                    truncation: response_truncation(d)?,
                    response,
                    status: enumeration(
                        string(&d["status"])?,
                        &["completed", "cancelled", "failed"],
                    ),
                    reason: optional(&details["reason"])?,
                })
            }
        }
        "response.function_call_arguments.done" => {
            w.kind = "tool.call".into();
            let args: Value = serde_json::from_str(&string(&v["arguments"])?)
                .map_err(|_| invalid("arguments"))?;
            w.payload = Some(ToolCall {
                call: ToolCallRef {
                    response: reference(&v["response_id"])?,
                    call_id: id(&v["call_id"])?,
                },
                item_id: id(&v["item_id"])?,
                name: string(&v["name"])?,
                arguments: object(&args)?.clone(),
            })
        }
        "session.delegation.created" => {
            object(&v["delegation"])?;
            w.kind = "delegation.started".into();
            w.payload = Some(DelegationStarted {
                delegation: delegation(&v["delegation"]["id"])?,
                response: reference(&v["response_id"])?,
                expert: optional(&v["expert"])?,
            })
        }
        "session.delegation.done" => {
            w.kind = "delegation.ended".into();
            w.payload = Some(DelegationEnded {
                delegation: delegation(&v["delegation_id"])?,
                status: enumeration(string(&v["status"])?, &["completed", "failed", "cancelled"]),
                answer: optional(&v["answer"])?,
            })
        }
        "response.output_item.added"
        | "response.text.delta"
        | "response.text.done"
        | "response.audio.delta"
        | "response.audio.done" => {
            let (item_id, index) = if k == "response.output_item.added" {
                let d = &v["item"];
                object(d)?;
                if string(&d["type"])? != "message" {
                    return Ok(None);
                }
                (
                    id(&d["id"])?,
                    o.get("content_index")
                        .map(integer)
                        .transpose()?
                        .unwrap_or(0),
                )
            } else {
                (id(&v["item_id"])?, integer(&v["content_index"])?)
            };
            if index != 0 {
                return Err(invalid("content_index must be zero"));
            };
            let output = OutputRef {
                response: reference(&v["response_id"])?,
                item_id,
                output_index: integer(&v["output_index"])?,
                content_index: index,
            };
            let (kind, payload) = match k.as_str() {
                "response.output_item.added" => ("message.started", MessageStarted { output }),
                "response.text.delta" => (
                    "text.delta",
                    TextDelta {
                        output,
                        delta: string(&v["delta"])?,
                    },
                ),
                "response.text.done" => (
                    "text.done",
                    TextDone {
                        output,
                        text: string(&v["text"])?,
                    },
                ),
                "response.audio.done" => ("audio.done", AudioDone { output }),
                _ => {
                    let format = audio_format.output_format();
                    let data = STANDARD
                        .decode(string(&v["delta"])?)
                        .map_err(|_| invalid("audio.delta"))?;
                    if data.len() % format.frame_bytes() != 0 {
                        return Err(invalid("audio.delta"));
                    }
                    (
                        "audio.delta",
                        AudioDelta {
                            output,
                            audio: AudioChunk {
                                data: data.into(),
                                format,
                            },
                        },
                    )
                }
            };
            w.kind = kind.into();
            w.payload = Some(payload);
        }
        "error" => {
            w.kind = "error".into();
            w.payload = Some(Fault(fault(&v["error"])?))
        }
        _ => return Ok(None),
    }
    w.server_time_ms = o.get("server_time_ms").map(integer).transpose()?;
    w.event_id = o
        .get("event_id")
        .map(string)
        .transpose()?
        .unwrap_or_default();
    w.request_id = optional(&v["prism_request_event_id"])?;
    Ok(Some(w))
}
