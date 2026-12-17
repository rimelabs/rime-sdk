//! Public request and result type compatibility.
//!
//! Public structs and enums are non-exhaustive so that later fields and variants
//! do not break callers. Compile this outside the SDK crate to protect the
//! supported ways to build and read them: constructors, `with_` setters,
//! assignment to public fields, patterns with `..`, and wildcard match arms.

use rimelabs_sdk::realtime::{
    AddedLineSetting, AudioChunk, ClientDelegation, Delegation, DelegationFiller, HistoryItem,
    HistoryRole, OutputRef, PlaybackReport, PrismFiller, RealtimeAudioFormat,
    RealtimeConnectOptions, RealtimeTimeouts, RealtimeUpdateOptions, ReviewDecision,
    ReviewSettings, ReviewTimeout, ToolDefinition, Truncation, TurnDetection, TurnDetectionUpdate,
};
use rimelabs_sdk::stt::{
    Transcription, TranscriptionMode, TranscriptionOutputContract, TranscriptionUpdate,
};
use rimelabs_sdk::{
    PcmEncoding, PcmFormat, PronunciationEntry, TimestampResult, TimestampStatus, WordTimestamp,
};
use std::time::Duration;

#[test]
fn request_types_build_with_constructors_and_setters() {
    let format = PcmFormat::new(24_000, 1);
    assert_eq!((format.sample_rate, format.channels), (24_000, 1));
    let chunk = AudioChunk::new(vec![0u8; 4], format);
    assert_eq!(chunk.data.len(), 4);
    let mulaw = PcmFormat::mulaw();
    assert_eq!(
        (mulaw.sample_rate, mulaw.channels, mulaw.encoding),
        (8_000, 1, PcmEncoding::Mulaw)
    );
    assert_eq!(format.encoding, PcmEncoding::default());
    let _ = RealtimeConnectOptions::default().audio_format(RealtimeAudioFormat::Mulaw);
    assert_eq!(RealtimeAudioFormat::default(), RealtimeAudioFormat::Pcm16);

    let entry = PronunciationEntry::new("kubectl", "k u b");
    assert_eq!(entry.spelling, "kubectl");

    let tool = ToolDefinition::new("hours", "Store hours", serde_json::Map::new())
        .with_prism_filler(PrismFiller::Auto(None));
    assert!(matches!(tool.prism_filler, Some(PrismFiller::Auto(None))));

    let detection = TurnDetection::default()
        .with_eagerness("high")
        .with_end_of_turn_timeout_ms(2000)
        .with_end_of_turn_min_silence_ms(300)
        .with_interrupt_min_words(2)
        .with_interrupt_phrases(vec!["stop".into()])
        .with_acknowledgment_phrases(vec!["okay".into()]);
    assert_eq!(detection.eagerness.as_deref(), Some("high"));
    assert_eq!(detection.end_of_turn_min_silence_ms, Some(300));
    let update = TurnDetectionUpdate::default().with_interrupt_min_words(3);
    assert_eq!(update.interrupt_min_words, Some(3));

    let mut timeouts = RealtimeTimeouts::default().with_ready(Duration::from_secs(5));
    timeouts.request = Duration::from_secs(2);
    assert_eq!(timeouts.ready, Duration::from_secs(5));

    let item = HistoryItem::message(HistoryRole::System, "note").with_id("item_1");
    assert_eq!(item.id(), Some("item_1"));
    let call = HistoryItem::function_call("call", "hours", "{}");
    let result = HistoryItem::function_result("call", "9 to 5").with_id("result");
    assert_eq!((call.id(), result.id()), (None, Some("result")));
    let _ = (
        Truncation::RetentionRatio(0.5),
        ReviewDecision::Replace("no".into()),
    );
    let settings = ReviewSettings::new(1000, ReviewTimeout::Say("one moment".into()));
    assert_eq!(settings.timeout_ms, 1000);

    let opener = AddedLineSetting::Text("Sorry, go ahead.".into());
    let _ = RealtimeConnectOptions::default()
        .barge_in_opener(opener.clone())
        .empty_reply(AddedLineSetting::None);
    let _ = RealtimeUpdateOptions::default()
        .barge_in_opener(AddedLineSetting::Auto)
        .empty_reply(opener);
    assert_eq!(AddedLineSetting::default(), AddedLineSetting::Auto);

    let mut delegation = ClientDelegation::default()
        .with_timeout_ms(60_000)
        .with_filler(DelegationFiller::Text("One moment.".into()));
    delegation.filler = Some(DelegationFiller::Default);
    assert_eq!(delegation.timeout_ms, Some(60_000));
    let _ = RealtimeConnectOptions::default().delegation(delegation.clone());
    let _ = RealtimeUpdateOptions::default().delegation(delegation.clone());
    let delegation = Delegation::from(delegation);
    assert_eq!(describe_delegation(&delegation), Some(60_000));
    let _ = RealtimeConnectOptions::default().delegation(delegation.clone());
    let _ = RealtimeUpdateOptions::default().delegation(delegation);
}

fn describe_delegation(delegation: &Delegation) -> Option<u32> {
    match delegation {
        Delegation::Client(settings) => settings.timeout_ms,
        _ => None,
    }
}

fn describe_filler(filler: &DelegationFiller) -> &str {
    match filler {
        DelegationFiller::Default => "default",
        DelegationFiller::Text(line) => line,
        DelegationFiller::None => "none",
        _ => "other",
    }
}

fn describe_added_line(setting: &AddedLineSetting) -> String {
    match setting {
        AddedLineSetting::Auto => "auto".into(),
        AddedLineSetting::Text(text) => format!("text {text}"),
        AddedLineSetting::None => "none".into(),
        _ => "other".into(),
    }
}

// Only Prism events carry an OutputRef, so this checks that the report builds
// outside the crate without running it.
fn heard_words_report(output: OutputRef) -> PlaybackReport {
    PlaybackReport::interrupted(output, 1200).with_audio_transcript("Your payment amount")
}

#[test]
fn an_interrupted_report_builds_with_the_words_heard() {
    let _: fn(OutputRef) -> PlaybackReport = heard_words_report;
}

fn describe_audio(format: RealtimeAudioFormat, encoding: PcmEncoding) -> String {
    let format = match format {
        RealtimeAudioFormat::Pcm16 => "pcm16",
        RealtimeAudioFormat::Mulaw => "mulaw",
        _ => "other",
    };
    let encoding = match encoding {
        PcmEncoding::Pcm16 => "pcm16",
        PcmEncoding::Mulaw => "mulaw",
        _ => "other",
    };
    format!("{format} {encoding}")
}

fn describe_history(item: &HistoryItem) -> String {
    match item {
        HistoryItem::Message { role, text, .. } => format!("{role:?}: {text}"),
        HistoryItem::FunctionCall { name, .. } => format!("call {name}"),
        HistoryItem::FunctionResult { output, .. } => format!("result {output}"),
        _ => String::new(),
    }
}

fn describe_update(update: &TranscriptionUpdate) -> String {
    match update {
        TranscriptionUpdate::Partial { text, .. } => format!("partial {text}"),
        TranscriptionUpdate::Delta { text, .. } => format!("delta {text}"),
        TranscriptionUpdate::Final { text, language, .. } => format!("final {language} {text}"),
        _ => String::new(),
    }
}

#[test]
fn results_build_for_tests_and_match_with_rest_patterns() {
    assert_eq!(
        describe_history(&HistoryItem::message(HistoryRole::User, "hi")),
        "User: hi"
    );
    assert_eq!(
        describe_added_line(&AddedLineSetting::Text("Hmm.".into())),
        "text Hmm."
    );
    assert_eq!(describe_added_line(&AddedLineSetting::Unknown), "other");
    assert_eq!(
        describe_audio(RealtimeAudioFormat::Mulaw, PcmEncoding::Mulaw),
        "mulaw mulaw"
    );
    assert_eq!(
        describe_update(&TranscriptionUpdate::partial("he")),
        "partial he"
    );
    assert_eq!(
        describe_update(&TranscriptionUpdate::delta("llo")),
        "delta llo"
    );
    assert_eq!(
        describe_update(&TranscriptionUpdate::final_result("hello", "en")),
        "final en hello"
    );

    let mut transcription = Transcription::new("hello", "en");
    transcription.request_id = Some("request".into());
    assert_eq!(transcription.request_id.as_deref(), Some("request"));

    let result = TimestampResult::new(
        TimestampStatus::new(0, ""),
        vec![WordTimestamp::new("hello", 0.0, 0.4)],
    );
    assert_eq!(result.spans[0].end, 0.4);

    let mode = match TranscriptionMode::default() {
        TranscriptionMode::Written => "written",
        _ => "other",
    };
    let contract = match TranscriptionOutputContract::default() {
        TranscriptionOutputContract::RevisedHypotheses => "revised",
        _ => "other",
    };
    assert_eq!((mode, contract), ("written", "revised"));
    assert_eq!(describe_filler(&DelegationFiller::None), "none");
}
