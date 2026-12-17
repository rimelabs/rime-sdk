//! Public Rust event pattern, constructor, and root export compatibility.
//!
//! Event variants and read-only structs are non-exhaustive so that Prism can add
//! fields without breaking callers. Compile this outside the SDK crate to protect
//! the supported ways to read and build them: patterns with `..`, constructors,
//! `with_` setters, and assignment to public fields.

use rimelabs_sdk::{
    RealtimeEvent, RealtimeFault, RealtimeIdleTimeout, ReplyRequestOptions, ResponseUsage,
    ReviewRequest, SessionEvent, SessionInfo,
};

// Binding fields by name proves they exist; `..` covers fields added later.
fn match_with_rest_patterns(event: &RealtimeEvent) -> usize {
    match event {
        RealtimeEvent::ResponseStarted {
            response, cause, ..
        } => response.response_id().len() + cause.len(),
        RealtimeEvent::ResponseEnded {
            response,
            status,
            reason,
            ..
        } => response.response_id().len() + status.len() + reason.as_ref().map_or(0, String::len),
        RealtimeEvent::SpeechStopped {
            end_reason,
            end_of_turn_min_silence_ms,
            ..
        } => {
            end_reason.as_ref().map_or(0, String::len)
                + end_of_turn_min_silence_ms.map_or(0, |ms| ms as usize)
        }
        RealtimeEvent::DelegationStarted {
            delegation, expert, ..
        } => delegation.delegation_id().len() + expert.as_ref().map_or(0, String::len),
        RealtimeEvent::DelegationEnded {
            delegation,
            status,
            answer,
            ..
        } => delegation.session_id().len() + status.len() + answer.as_ref().map_or(0, String::len),
        _ => 0,
    }
}

#[test]
fn rest_patterns_and_root_exports_compile() {
    let stopped = RealtimeEvent::speech_stopped("item", 50)
        .with_end_reason("semantic")
        .with_end_of_turn_min_silence_ms(300);
    assert_eq!(match_with_rest_patterns(&stopped), "semantic".len() + 300);
    let _ = ReplyRequestOptions::default();
    let usage = ResponseUsage::new(10, 5, 15, 32_768);
    assert_eq!(usage.total_tokens, 15);
    let mut truncation = rimelabs_sdk::ResponseTruncation::new(2);
    truncation.first_kept_item_id = Some("item".into());
    assert_eq!(truncation.items_left_out, 2);
    let _ = RealtimeIdleTimeout::new(300.0);
    let idle = RealtimeIdleTimeout::new(15.0).with_reason("silence_prompts");
    assert_eq!(idle.reason, "silence_prompts");
}

#[test]
fn greeting_and_silence_prompts_build_outside_the_crate() {
    use rimelabs_sdk::{
        Greeting, RealtimeConnectOptions, RealtimeUpdateOptions, SilencePrompts,
        SilencePromptsThen, SpokenLine,
    };
    let greeting =
        Greeting::new(SpokenLine::Text("This call is recorded.".into())).interruptible(false);
    assert_eq!(greeting.interruptible, Some(false));
    let prompts = SilencePrompts::new(15000, vec![SpokenLine::Instruction("Ask.".into())])
        .then(SilencePromptsThen::End);
    assert_eq!(prompts.after_ms, 15000);
    assert_eq!(prompts.then, Some(SilencePromptsThen::End));
    let _ = RealtimeConnectOptions::default()
        .greeting(greeting)
        .silence_prompts(prompts.clone());
    let _ = RealtimeUpdateOptions::default().silence_prompts(prompts);
    let _ = RealtimeUpdateOptions::default().silence_prompts_off();
}

#[test]
fn applications_can_build_events_for_tests() {
    use rimelabs_sdk::{Review, ReviewDecision, TurnDetection};
    let detection = TurnDetection::default().with_interrupt_min_words(2);
    assert_eq!(detection.interrupt_min_words, Some(2));

    let mut event = SessionEvent::new(
        "session",
        "event",
        RealtimeEvent::transcript_delta("item", "hello").with_transcript("hello"),
    );
    event.request_id = Some("request".into());
    event.server_time_ms = Some(1);
    if let RealtimeEvent::TranscriptDelta {
        item_id,
        delta,
        transcript,
        ..
    } = &event.payload
    {
        assert_eq!(
            (item_id.as_str(), delta.as_str(), transcript.as_deref()),
            ("item", "hello", Some("hello"))
        );
    } else {
        panic!("expected transcript");
    }

    let stopped = RealtimeEvent::speech_stopped("item", 50)
        .with_end_reason("semantic")
        .with_end_of_turn_min_silence_ms(300);
    let RealtimeEvent::SpeechStopped {
        audio_end_ms,
        end_reason,
        end_of_turn_min_silence_ms,
        ..
    } = stopped
    else {
        panic!("expected speech stop");
    };
    assert_eq!(
        (
            audio_end_ms,
            end_reason.as_deref(),
            end_of_turn_min_silence_ms
        ),
        (50, Some("semantic"), Some(300))
    );

    let mut fault = RealtimeFault::new("no_transcript", "No speech");
    fault.scope = "utterance".into();
    let failed = RealtimeEvent::transcript_failed("item", fault);
    assert!(matches!(
        failed,
        RealtimeEvent::TranscriptFailed { ref fault, .. } if fault.scope == "utterance"
    ));

    let mut info = SessionInfo::new("session");
    info.voice = "aurora".into();
    assert_eq!((info.model, info.interrupt_on_speech), ("prism", true));
    assert_eq!(info.delegation, None);
    info.delegation = Some(rimelabs_sdk::ClientDelegation::default().into());
    info.delegation = Some(rimelabs_sdk::Delegation::Client(
        rimelabs_sdk::ClientDelegation::default().with_timeout_ms(120_000),
    ));
    assert!(matches!(
        info.delegation,
        Some(rimelabs_sdk::Delegation::Client(ref settings)) if settings.timeout_ms == Some(120_000)
    ));

    let request = ReviewRequest::new("review", "reply", "item", 0, "Hello.");
    assert_eq!(request.text, "Hello.");
    let _ = Review::new(|_| async { Ok(ReviewDecision::Allow) });
}

#[test]
#[should_panic(expected = "with_end_reason applies to SpeechStopped")]
fn optional_field_setters_name_their_variant() {
    let _ = RealtimeEvent::speech_started("item", 10).with_end_reason("semantic");
}
