use crate::realtime::{client, protocol::decode, RealtimeAudioFormat};
use serde_json::Value;

#[test]
fn ipv6_loopback_endpoint_is_accepted() {
    use crate::realtime::{client::settings, RealtimeConnectOptions};
    let endpoint = "ws://[::1]:8765/v1/realtime";
    let uri: tokio_tungstenite::tungstenite::http::Uri = endpoint.parse().unwrap();
    assert_eq!(uri.host(), Some("[::1]"));
    assert!(settings(&RealtimeConnectOptions::default().endpoint(endpoint)).is_ok());
    assert!(settings(
        &RealtimeConnectOptions::default().endpoint("ws://[2001:db8::1]:8765/v1/realtime")
    )
    .is_err());
}

#[test]
fn integer_fields_accept_integral_json_numbers() {
    use crate::realtime::RealtimeEvent;
    for (number, expected) in [
        ("0", 0),
        ("-0.0", 0),
        ("1000.0", 1000),
        ("1e3", 1000),
        ("9007199254740991", 9_007_199_254_740_991),
        ("9007199254740991.0", 9_007_199_254_740_991),
    ] {
        let event = format!(
            r#"{{"type":"prism.input_audio_buffer.speech_hint","audio_start_ms":{number}}}"#
        );
        let wire = decode(&event, "session-1", RealtimeAudioFormat::Pcm16)
            .unwrap()
            .unwrap();
        let Some(RealtimeEvent::SpeechHint { audio_start_ms }) = wire.payload else {
            panic!("missing speech hint for {number}");
        };
        assert_eq!(audio_start_ms, expected, "{number}");
    }
    for number in [
        "-1",
        "-0.5",
        "1.5",
        "9007199254740992",
        "9007199254740992.0",
        "1e20",
        "1e400",
        "true",
        "null",
        "\"1000\"",
    ] {
        let event = format!(
            r#"{{"type":"prism.input_audio_buffer.speech_hint","audio_start_ms":{number}}}"#
        );
        assert!(
            decode(&event, "session-1", RealtimeAudioFormat::Pcm16).is_err(),
            "{number}"
        );
    }
}

#[test]
fn connect_without_runtime_returns_input_error() {
    use crate::{Client, ErrorKind, RealtimeConnectOptions};
    use std::{
        future::Future,
        task::{Context, Poll, Waker},
    };
    let client = Client::builder().api_key("test").build().unwrap();
    let realtime = client.realtime();
    let mut connect = std::pin::pin!(realtime.connect(RealtimeConnectOptions::default()));
    let mut context = Context::from_waker(Waker::noop());
    match connect.as_mut().poll(&mut context) {
        Poll::Ready(Err(error)) => assert_eq!(error.kind(), ErrorKind::Input),
        _ => panic!("connect must reject calls outside a Tokio runtime"),
    }
}

/// The SDK's value for an expected added line in wire form, where type
/// "unknown" stands for a type the SDK does not recognize.
fn added_line(expected: &Value) -> crate::realtime::AddedLineSetting {
    use crate::realtime::AddedLineSetting;
    match expected["type"].as_str() {
        Some("auto") => AddedLineSetting::Auto,
        Some("text") => AddedLineSetting::Text(expected["text"].as_str().unwrap().into()),
        Some("none") => AddedLineSetting::None,
        Some("unknown") => AddedLineSetting::Unknown,
        _ => panic!("unexpected added line {expected}"),
    }
}

/// The SDK's value for an expected audio format, named as the SDKs name it.
fn audio_format(expected: &Value) -> RealtimeAudioFormat {
    match expected.as_str() {
        Some("pcm16") => RealtimeAudioFormat::Pcm16,
        Some("mulaw") => RealtimeAudioFormat::Mulaw,
        _ => panic!("unexpected audio format {expected}"),
    }
}

#[test]
fn shared_protocol() {
    use crate::realtime::{
        ClientDelegation, Delegation, DelegationFiller, DelegationRef, RealtimeEvent,
    };
    let cases: Value =
        serde_json::from_str(include_str!("../../../testdata/prism/protocol.json")).unwrap();
    for c in cases.as_array().unwrap() {
        // As in a default session: "incomplete audio frame" stays invalid.
        let result = decode(
            &c["event"].to_string(),
            "session-1",
            RealtimeAudioFormat::Pcm16,
        );
        if c["invalid"] == true {
            assert!(result.is_err(), "{}", c["name"])
        } else {
            let event = result.unwrap_or_else(|e| panic!("{}: {e}", c["name"]));
            if let Some(expected) = c.get("expected_fault") {
                let Some(crate::realtime::RealtimeEvent::Fault(fault)) =
                    &event.as_ref().unwrap().payload
                else {
                    panic!("missing fault: {}", c["name"]);
                };
                assert_eq!(fault.code, expected["code"].as_str().unwrap());
                assert_eq!(fault.scope, expected["scope"].as_str().unwrap());
                assert_eq!(fault.review_id.as_deref(), expected["review_id"].as_str());
                assert_eq!(
                    fault.response_id.as_deref(),
                    expected["response_id"].as_str()
                );
            }
            if let Some(expected) = c.get("expected_truncation") {
                let Some(crate::realtime::RealtimeEvent::ResponseEnded { truncation, .. }) =
                    &event.as_ref().unwrap().payload
                else {
                    panic!("missing response end");
                };
                if expected.is_null() {
                    assert!(truncation.is_none());
                } else {
                    let truncation = truncation.as_ref().unwrap();
                    assert_eq!(
                        truncation.items_left_out,
                        expected["items_left_out"].as_u64().unwrap()
                    );
                    assert_eq!(
                        truncation.first_kept_item_id.as_deref(),
                        expected["first_kept_item_id"].as_str()
                    );
                }
            }
            if let Some(expected) = c.get("expected_usage") {
                let usage = &event.as_ref().unwrap().usage;
                if expected.is_null() {
                    assert!(usage.is_none());
                } else {
                    let usage = usage.as_ref().unwrap();
                    assert_eq!(
                        usage.input_tokens,
                        expected["input_tokens"].as_u64().unwrap()
                    );
                    assert_eq!(
                        usage.output_tokens,
                        expected["output_tokens"].as_u64().unwrap()
                    );
                    assert_eq!(
                        usage.total_tokens,
                        expected["total_tokens"].as_u64().unwrap()
                    );
                    assert_eq!(
                        usage.context_window,
                        expected["context_window"].as_u64().unwrap()
                    );
                }
            }
            if let Some(expected) = c.get("expected_instruction_item_id") {
                assert_eq!(
                    event.as_ref().unwrap().instruction_item_id.as_deref(),
                    expected.as_str()
                );
            }
            if let Some(expected) = c.get("expected_idle_timeout_s") {
                let idle = event.as_ref().unwrap().idle_timeout.as_ref();
                assert_eq!(idle.map(|idle| idle.idle_timeout_s), expected.as_f64());
            }
            if let Some(expected) = c.get("expected_idle_reason") {
                let idle = event.as_ref().unwrap().idle_timeout.as_ref();
                assert_eq!(idle.map(|idle| idle.reason.as_str()), expected.as_str());
            }
            if let Some(expected) = c.get("expected_cause") {
                let Some(crate::realtime::RealtimeEvent::ResponseStarted { cause, .. }) =
                    &event.as_ref().unwrap().payload
                else {
                    panic!("missing response start: {}", c["name"]);
                };
                assert_eq!(Some(cause.as_str()), expected.as_str(), "{}", c["name"]);
            }
            // Compare decoded settings in their wire form, which the SDK sends.
            if let Some(expected) = c.get("expected_greeting") {
                let info = event.as_ref().unwrap().info.as_ref().unwrap();
                let greeting = info.greeting.as_ref().map(client::greeting);
                assert_eq!(&greeting.unwrap_or(Value::Null), expected, "{}", c["name"]);
            }
            if let Some(expected) = c.get("expected_silence_prompts") {
                let info = event.as_ref().unwrap().info.as_ref().unwrap();
                let prompts = info.silence_prompts.as_ref().map(client::silence_prompts);
                assert_eq!(&prompts.unwrap_or(Value::Null), expected, "{}", c["name"]);
            }
            if let Some(expected) = c.get("expected_min_silence_ms") {
                let Some(crate::realtime::RealtimeEvent::SpeechStopped {
                    end_of_turn_min_silence_ms,
                    ..
                }) = &event.as_ref().unwrap().payload
                else {
                    panic!("missing speech stop: {}", c["name"]);
                };
                assert_eq!(
                    *end_of_turn_min_silence_ms,
                    expected.as_u64(),
                    "{}",
                    c["name"]
                );
            }
            if let Some(expected) = c.get("expected_language") {
                let info = event.as_ref().unwrap().info.as_ref().expect("session view");
                assert_eq!(info.language.as_deref(), expected.as_str(), "{}", c["name"]);
            }
            if let Some(expected) = c.get("expected_context_terms") {
                let info = event.as_ref().unwrap().info.as_ref().expect("session view");
                let want: Option<Vec<String>> = serde_json::from_value(expected.clone()).unwrap();
                assert_eq!(info.context_terms, want, "{}", c["name"]);
            }
            if let Some(expected) = c.get("expected_custom_lexicon") {
                let info = event.as_ref().unwrap().info.as_ref().expect("session view");
                let want = expected.as_array().map(|entries| {
                    entries
                        .iter()
                        .map(|entry| {
                            crate::PronunciationEntry::new(
                                entry["spelling"].as_str().unwrap(),
                                entry["pronunciation"].as_str().unwrap(),
                            )
                        })
                        .collect::<Vec<_>>()
                });
                assert_eq!(info.custom_lexicon, want, "{}", c["name"]);
            }
            if let Some(expected) = c.get("expected_barge_in_opener") {
                let info = event.as_ref().unwrap().info.as_ref().expect("session view");
                assert_eq!(info.barge_in_opener, added_line(expected), "{}", c["name"]);
            }
            if let Some(expected) = c.get("expected_empty_reply") {
                let info = event.as_ref().unwrap().info.as_ref().expect("session view");
                assert_eq!(info.empty_reply, added_line(expected), "{}", c["name"]);
            }
            if let Some(expected) = c.get("expected_delegation_settings") {
                let info = event.as_ref().unwrap().info.as_ref().expect("session view");
                let want = (!expected.is_null()).then(|| {
                    assert_eq!(expected["type"], "client", "{}", c["name"]);
                    let filler = match (
                        expected["filler"]["type"].as_str().unwrap(),
                        expected["filler"]["text"].as_str(),
                    ) {
                        ("default", None) => DelegationFiller::Default,
                        ("none", None) => DelegationFiller::None,
                        ("text", Some(text)) => DelegationFiller::Text(text.into()),
                        other => panic!("unexpected filler {other:?}"),
                    };
                    Delegation::Client(
                        ClientDelegation::default()
                            .with_timeout_ms(
                                expected["client"]["timeout_ms"].as_u64().unwrap() as u32
                            )
                            .with_filler(filler),
                    )
                });
                assert_eq!(info.delegation, want, "{}", c["name"]);
            }
            if let Some(expected) = c.get("expected_delegation") {
                let want_ref = DelegationRef {
                    session_id: "session-1".into(),
                    delegation_id: expected["delegation_id"].as_str().unwrap().into(),
                };
                match &event.as_ref().unwrap().payload {
                    Some(RealtimeEvent::DelegationStarted {
                        delegation,
                        response,
                        expert,
                    }) => {
                        assert_eq!(delegation, &want_ref, "{}", c["name"]);
                        assert_eq!(response.session_id(), "session-1");
                        assert_eq!(
                            response.response_id(),
                            expected["response_id"].as_str().unwrap()
                        );
                        assert_eq!(expert.as_deref(), expected["expert"].as_str());
                    }
                    Some(RealtimeEvent::DelegationEnded {
                        delegation,
                        status,
                        answer,
                    }) => {
                        assert_eq!(delegation, &want_ref, "{}", c["name"]);
                        assert_eq!(status, expected["status"].as_str().unwrap());
                        assert_eq!(answer.as_deref(), expected["answer"].as_str());
                    }
                    _ => panic!("missing delegation: {}", c["name"]),
                }
            }
            if let Some(expected) = c.get("expected_input_audio_format") {
                let info = event.as_ref().unwrap().info.as_ref().expect("session view");
                let want = audio_format(expected);
                assert_eq!(info.input_audio_format, want, "{}", c["name"]);
            }
            if let Some(expected) = c.get("expected_output_audio_format") {
                let info = event.as_ref().unwrap().info.as_ref().expect("session view");
                let want = audio_format(expected);
                assert_eq!(info.output_audio_format, want, "{}", c["name"]);
            }
            if let Some(expected) = c.get("expected_reason") {
                let Some(crate::realtime::RealtimeEvent::ResponseEnded { reason, .. }) =
                    &event.as_ref().unwrap().payload
                else {
                    panic!("missing response end: {}", c["name"]);
                };
                assert_eq!(reason.as_deref(), expected.as_str(), "{}", c["name"]);
            }
            if c.get("expected_kept_text").is_some() {
                let Some(crate::realtime::RealtimeEvent::ItemTruncated {
                    item_id,
                    content_index,
                    audio_end_ms,
                    kept_text,
                }) = &event.as_ref().unwrap().payload
                else {
                    panic!("missing truncation: {}", c["name"]);
                };
                assert_eq!(item_id, c["event"]["item_id"].as_str().unwrap());
                assert_eq!(*content_index, 0);
                assert_eq!(*audio_end_ms, 1200);
                assert_eq!(kept_text.as_deref(), c["expected_kept_text"].as_str());
            }
            assert_eq!(
                event.map(|e| e.kind).as_deref().unwrap_or("ignored"),
                c["expected_kind"].as_str().unwrap(),
                "{}",
                c["name"]
            );
        }
    }
}

#[tokio::test]
async fn options_validate_before_connection() {
    use crate::{
        realtime::{PrismFiller, RealtimeConnectOptions, ToolDefinition, TurnDetection},
        Client, ErrorKind,
    };
    let client = Client::builder().api_key("test").build().unwrap();
    let cases = [
        RealtimeConnectOptions::default().endpoint("ws://example.com/v1/realtime"),
        RealtimeConnectOptions::default().endpoint("wss://example.com/wrong"),
        RealtimeConnectOptions::default().endpoint("wss://user:password@example.com/v1/realtime"),
        RealtimeConnectOptions::default().turn_detection(TurnDetection {
            eagerness: Some("invalid".into()),
            end_of_turn_timeout_ms: None,
            ..TurnDetection::default()
        }),
        RealtimeConnectOptions::default().turn_detection(TurnDetection {
            eagerness: None,
            end_of_turn_timeout_ms: Some(999),
            ..TurnDetection::default()
        }),
        RealtimeConnectOptions::default().tools(vec![ToolDefinition {
            name: "tool".into(),
            description: String::new(),
            parameters: Default::default(),
            prism_filler: Some(PrismFiller::Text(" ".into())),
        }]),
        RealtimeConnectOptions::default().request_id("  "),
        RealtimeConnectOptions::default().request_id("line\nbreak"),
        RealtimeConnectOptions::default().request_id("é"),
    ];
    for options in cases {
        let result = client.realtime().connect(options).await;
        assert_eq!(result.err().unwrap().kind(), ErrorKind::Input)
    }
    client.close().await;
}

#[tokio::test]
async fn duplicate_tool_names_do_not_connect() {
    use crate::{Client, ErrorKind, RealtimeConnectOptions, ToolDefinition};
    use tokio::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = Client::builder().api_key("test").build().unwrap();
    let tool = |parameters| ToolDefinition {
        name: "lookup".into(),
        description: String::new(),
        parameters,
        prism_filler: None,
    };
    let options = RealtimeConnectOptions::default()
        .endpoint(format!(
            "ws://{}/v1/realtime",
            listener.local_addr().unwrap()
        ))
        .tools(vec![
            tool(serde_json::from_value(serde_json::json!({"type":"object"})).unwrap()),
            tool(serde_json::from_value(serde_json::json!({"type":"string"})).unwrap()),
        ]);
    assert_eq!(
        client
            .realtime()
            .connect(options)
            .await
            .err()
            .unwrap()
            .kind(),
        ErrorKind::Input
    );
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(20), listener.accept())
            .await
            .is_err()
    );
    client.close().await;
}

#[test]
fn response_started_labels_and_inputs() {
    use crate::realtime::{Labels, RealtimeEvent};
    use serde_json::json;
    let started = |mut response: Value| {
        response["id"] = json!("reply-1");
        let raw = json!({"type": "response.created", "response": response});
        match decode(&raw.to_string(), "session-1", RealtimeAudioFormat::Pcm16)
            .unwrap()
            .unwrap()
            .payload
        {
            Some(RealtimeEvent::ResponseStarted {
                metadata,
                input_item_ids,
                ..
            }) => (metadata, input_item_ids),
            _ => panic!("not a started reply"),
        }
    };
    let (labels, inputs) = started(
        json!({"metadata": {"prism_cause": "user_text", "prism_input_item_id": "item-3", "step": "3", "nested": {"a": 1}}}),
    );
    assert_eq!(labels, Labels::from([("step".into(), "3".into())]));
    assert_eq!(inputs, ["item-3"]);
    let inputs = started(json!({"prism_input_item_ids": ["item-1", "item-2"]})).1;
    assert_eq!(inputs, ["item-1", "item-2"]);
    assert_eq!(started(json!({})), (Labels::new(), vec![]));
}
