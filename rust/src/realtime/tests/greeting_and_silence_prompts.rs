use super::conversation::{emit, Playback, Source};
use super::peer::{event, Peer};
use super::schema;
use crate::realtime::client;
use crate::{
    ConversationRunner, ErrorKind, Greeting, RealtimeConnectOptions, RealtimeEvent,
    RealtimeUpdateOptions, ReplyOptions, SilencePrompts, SilencePromptsThen, SpokenLine,
};
use futures_util::StreamExt;
use serde_json::json;
use std::{
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

fn prompts() -> SilencePrompts {
    SilencePrompts::new(
        15000,
        vec![
            SpokenLine::Instruction("Ask if the caller is still there.".into()),
            SpokenLine::Text("Goodbye.".into()),
        ],
    )
}
/// A recording notice, with `interruptible` left unset for `None`.
fn recording_notice(interruptible: Option<bool>) -> Greeting {
    let greeting = Greeting::new(SpokenLine::Text("This call is recorded.".into()));
    match interruptible {
        Some(value) => greeting.interruptible(value),
        None => greeting,
    }
}

#[test]
fn settings_leave_out_the_greeting_and_silence_prompts_unless_set() {
    let defaults = client::settings(&RealtimeConnectOptions::default()).unwrap();
    assert!(defaults.get("greeting").is_none());
    assert!(defaults.get("silence_prompts").is_none());
    assert_eq!(
        client::patch(RealtimeUpdateOptions::default()).unwrap(),
        json!({})
    );
}

#[tokio::test]
async fn connect_sends_the_greeting_and_silence_prompts() {
    let mut peer = Peer::new().await;
    let (client, session) = peer
        .setup_with(
            RealtimeConnectOptions::default()
                .greeting(recording_notice(Some(false)))
                .silence_prompts(prompts().then(SilencePromptsThen::End)),
        )
        .await;
    let settings = peer.update().await;
    assert_eq!(
        settings["greeting"],
        json!({"text": "This call is recorded.", "interruptible": false})
    );
    assert_eq!(
        settings["silence_prompts"],
        json!({"after_ms": 15000, "prompts": [
            {"instruction": "Ask if the caller is still there."}, {"text": "Goodbye."}
        ], "then": "end"})
    );
    session.close().await;
    client.close().await;
}

/// Prism owns the defaults of `interruptible` and `then`, so each is sent
/// only when set.
#[tokio::test]
async fn interruptible_and_then_are_sent_only_when_set() {
    let line = json!({"instruction": "Greet the caller."});
    let wire_prompts = json!({"after_ms": 15000, "prompts": [
        {"instruction": "Ask if the caller is still there."}, {"text": "Goodbye."}
    ]});
    for (interruptible, then, sent_interruptible, sent_then) in [
        (None, None, None, None),
        (
            Some(true),
            Some(SilencePromptsThen::Wait),
            Some(true),
            Some("wait"),
        ),
        (
            Some(false),
            Some(SilencePromptsThen::End),
            Some(false),
            Some("end"),
        ),
    ] {
        let mut greeting = Greeting::new(SpokenLine::Instruction("Greet the caller.".into()));
        if let Some(value) = interruptible {
            greeting = greeting.interruptible(value);
        }
        let mut silence_prompts = prompts();
        if let Some(value) = then {
            silence_prompts = silence_prompts.then(value);
        }
        let mut peer = Peer::new().await;
        let (client, session) = peer
            .setup_with(
                RealtimeConnectOptions::default()
                    .greeting(greeting)
                    .silence_prompts(silence_prompts),
            )
            .await;
        let settings = peer.update().await;
        let mut expected_greeting = line.clone();
        if let Some(value) = sent_interruptible {
            expected_greeting["interruptible"] = json!(value);
        }
        let mut expected_prompts = wire_prompts.clone();
        if let Some(value) = sent_then {
            expected_prompts["then"] = json!(value);
        }
        let case = format!("interruptible={interruptible:?} then={then:?}");
        assert_eq!(settings["greeting"], expected_greeting, "{case}");
        assert_eq!(settings["silence_prompts"], expected_prompts, "{case}");
        session.close().await;
        client.close().await;
    }
}

#[tokio::test]
async fn update_replaces_and_turns_off_the_silence_prompts() {
    let mut peer = Peer::new().await;
    let (client, session) = peer.setup().await;
    let handle = session.clone();
    let update = tokio::spawn(async move {
        handle
            .update(RealtimeUpdateOptions::default().silence_prompts(prompts()))
            .await
    });
    let q = peer.next("session.update").await;
    assert_eq!(
        q["session"],
        json!({"silence_prompts": {"after_ms": 15000, "prompts": [
            {"instruction": "Ask if the caller is still there."}, {"text": "Goodbye."}
        ]}})
    );
    // Prism confirms the prompts with its default then filled in.
    let mut confirmed = q["session"]["silence_prompts"].clone();
    confirmed["then"] = json!("wait");
    peer.send(
        json!({"type": "session.updated", "prism_request_event_id": q["event_id"],
        "session": {"id": "session-1", "voice": "test", "silence_prompts": confirmed}}),
    )
    .await;
    let info = update.await.unwrap().unwrap();
    let confirmed = prompts().then(SilencePromptsThen::Wait);
    assert_eq!(info.silence_prompts, Some(confirmed.clone()));
    assert_eq!(session.info().silence_prompts, Some(confirmed));

    let handle = session.clone();
    let update = tokio::spawn(async move {
        handle
            .update(RealtimeUpdateOptions::default().silence_prompts_off())
            .await
    });
    let q = peer.next("session.update").await;
    assert_eq!(q["session"], json!({"silence_prompts": null}));
    peer.send(
        json!({"type": "session.updated", "prism_request_event_id": q["event_id"],
        "session": {"id": "session-1", "voice": "test"}}),
    )
    .await;
    assert_eq!(update.await.unwrap().unwrap().silence_prompts, None);
    session.close().await;
    client.close().await;
}

/// Prism owns the limits on the silence prompts: the SDK sends values outside
/// them as given, and Prism's refusal reaches the caller.
#[tokio::test]
async fn silence_prompt_limits_belong_to_prism() {
    let line = || SpokenLine::Text("Hello?".into());
    for (prompts, sent) in [
        (
            SilencePrompts::new(1000, vec![line()]),
            json!({"after_ms": 1000, "prompts": [{"text": "Hello?"}]}),
        ),
        (
            SilencePrompts::new(90000, vec![line()]),
            json!({"after_ms": 90000, "prompts": [{"text": "Hello?"}]}),
        ),
        (
            SilencePrompts::new(15000, vec![]),
            json!({"after_ms": 15000, "prompts": []}),
        ),
        (
            SilencePrompts::new(15000, vec![line(); 6]),
            json!({"after_ms": 15000, "prompts": vec![json!({"text": "Hello?"}); 6]}),
        ),
        (
            SilencePrompts::new(15000, vec![line()]).then(SilencePromptsThen::Unknown),
            json!({"after_ms": 15000, "prompts": [{"text": "Hello?"}], "then": "unknown"}),
        ),
    ] {
        let connect =
            client::settings(&RealtimeConnectOptions::default().silence_prompts(prompts.clone()))
                .unwrap();
        assert_eq!(connect["silence_prompts"], sent);

        let mut peer = Peer::new().await;
        peer.pass_invalid_requests();
        let (client, session) = peer.setup().await;
        let handle = session.clone();
        let update = tokio::spawn(async move {
            handle
                .update(RealtimeUpdateOptions::default().silence_prompts(prompts))
                .await
        });
        let q = peer.next("session.update").await;
        assert_eq!(q["session"], json!({"silence_prompts": sent}));
        assert!(!schema::is_valid_request(&q), "the schema accepts {q}");
        let refusal = json!({"code": "invalid_client_event", "scope": "event",
            "owner": {"event_id": q["event_id"]}});
        peer.send(json!({"type": "error", "error": refusal})).await;
        let error = update.await.unwrap().unwrap_err();
        assert_eq!(
            error.realtime_fault().map(|fault| fault.code.as_str()),
            Some("invalid_client_event")
        );
        assert_eq!(session.info().silence_prompts, None);
        session.close().await;
        client.close().await;
    }
}

#[tokio::test]
async fn greeting_and_silence_prompt_replies_carry_their_cause() {
    let peer = Peer::new().await;
    let (client, session) = peer.setup().await;
    let mut events = session.events().unwrap();
    for (id, cause) in [("opening", "greeting"), ("check-in", "silence_prompt")] {
        peer.send(json!({"type": "response.created",
            "response": {"id": id, "metadata": {"prism_cause": cause}}}))
            .await;
        match event(&mut events).await.payload {
            RealtimeEvent::ResponseStarted {
                response,
                cause: started,
                ..
            } => assert_eq!((response.response_id(), started.as_str()), (id, cause)),
            other => panic!("expected a started reply, got {other:?}"),
        }
    }
    session.close().await;
    client.close().await;
}

#[tokio::test]
async fn ending_after_the_silence_prompts_reports_the_reason() {
    let peer = Peer::new().await;
    let (client, session) = peer.setup().await;
    let mut events = session.events().unwrap();
    peer.send(
        json!({"type": "session.idle_timeout", "reason": "silence_prompts",
        "idle_timeout_s": 15}),
    )
    .await;
    let error = tokio::time::timeout(Duration::from_secs(3), events.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Timeout);
    let idle = error.realtime_idle_timeout().unwrap();
    assert_eq!(
        (idle.reason.as_str(), idle.idle_timeout_s),
        ("silence_prompts", 15.0)
    );
    assert_eq!(
        idle.to_string(),
        "realtime caller stayed silent through every silence prompt"
    );
    client.close().await;
}

#[tokio::test]
async fn runner_keeps_playing_a_greeting_that_cannot_be_interrupted() {
    // Prism keeps speaking a greeting that is not interruptible, so local
    // playback must keep it too. Other replies in that session still stop.
    // The peer's session.updated echoes no greeting, so the policy comes from
    // the connect option.
    // Unset, Prism lets the caller cut the greeting off, so the runner cuts it too.
    for (interruptible, cause, cut) in [
        (Some(false), Some("greeting"), false),
        (Some(true), Some("greeting"), true),
        (None, Some("greeting"), true),
        (Some(false), None, true),
    ] {
        let mut peer = Peer::new().await;
        let (client, session) = peer
            .setup_with(RealtimeConnectOptions::default().greeting(recording_notice(interruptible)))
            .await;
        let (playback, mut outputs) = Playback::new();
        let (seen, mut speech_seen) = mpsc::channel(1);
        let stop = CancellationToken::new();
        let task = tokio::spawn(
            ConversationRunner::new(
                session.clone(),
                Source(Arc::new(AtomicBool::new(false))),
                playback,
            )
            .on_event(move |event| {
                if matches!(&event.payload, RealtimeEvent::SpeechStarted { .. }) {
                    seen.try_send(()).unwrap();
                }
                Ok(())
            })
            .run(stop.clone()),
        );
        let metadata = cause.map_or(json!({}), |cause| json!({"prism_cause": cause}));
        peer.send(json!({"type": "response.created",
            "response": {"id": "opening", "metadata": metadata}}))
            .await;
        emit(&peer, "opening", "opening-output").await;
        let output = outputs.recv().await.unwrap();
        peer.send(
            json!({"type": "input_audio_buffer.speech_started", "item_id": "speech",
            "audio_start_ms": 0}),
        )
        .await;
        tokio::time::timeout(Duration::from_secs(3), speech_seen.recv())
            .await
            .unwrap()
            .unwrap();
        let case = format!("interruptible={interruptible:?} cause={cause:?}");
        assert_eq!(output.done.is_cancelled(), cut, "{case}");
        if cut {
            let q = peer.next("conversation.item.truncate").await;
            assert_eq!(q["item_id"], "opening-output", "{case}");
            peer.send(
                json!({"type": "conversation.item.truncated", "item_id": "opening-output",
                "audio_end_ms": 12, "content_index": 0}),
            )
            .await;
        } else {
            peer.no_request().await;
            peer.ended("opening").await;
            output.finish(19.0);
            let report = peer.next("prism.playback.drained").await;
            assert_eq!(report["response_id"], "opening", "{case}");
        }
        stop.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(3), task)
            .await
            .unwrap();
        client.close().await;
    }
}

/// Prism has finished the greeting, but its audio still plays here when the
/// caller speaks over the next reply. Only the next reply is cut.
#[tokio::test]
async fn runner_cuts_a_newer_reply_but_not_a_greeting_still_playing() {
    let mut peer = Peer::new().await;
    let (client, session) = peer
        .setup_with(RealtimeConnectOptions::default().greeting(recording_notice(Some(false))))
        .await;
    let (playback, mut outputs) = Playback::new();
    let (seen, mut speech_seen) = mpsc::channel(1);
    let stop = CancellationToken::new();
    let task = tokio::spawn(
        ConversationRunner::new(
            session.clone(),
            Source(Arc::new(AtomicBool::new(false))),
            playback,
        )
        .on_event(move |event| {
            if matches!(&event.payload, RealtimeEvent::SpeechStarted { .. }) {
                seen.try_send(()).unwrap();
            }
            Ok(())
        })
        .run(stop.clone()),
    );
    peer.send(json!({"type": "response.created",
        "response": {"id": "greeting", "metadata": {"prism_cause": "greeting"}}}))
        .await;
    emit(&peer, "greeting", "greeting-output").await;
    let greeting = outputs.recv().await.unwrap();
    peer.ended("greeting").await;
    peer.send(json!({"type": "response.created", "response": {"id": "next"}}))
        .await;
    emit(&peer, "next", "next-output").await;
    let next = outputs.recv().await.unwrap();
    peer.send(
        json!({"type": "input_audio_buffer.speech_started", "item_id": "speech",
        "audio_start_ms": 0}),
    )
    .await;
    tokio::time::timeout(Duration::from_secs(3), speech_seen.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(!greeting.done.is_cancelled(), "the greeting was cut");
    assert!(next.done.is_cancelled(), "the next reply played on");
    let q = peer.next("conversation.item.truncate").await;
    assert_eq!(q["item_id"], "next-output");
    assert_eq!(q["audio_end_ms"], 12);
    peer.send(
        json!({"type": "conversation.item.truncated", "item_id": "next-output",
        "audio_end_ms": 12, "content_index": 0, "prism_request_event_id": q["event_id"]}),
    )
    .await;
    greeting.finish(40.0);
    let report = peer.next("prism.playback.drained").await;
    assert_eq!(report["response_id"], "greeting");
    assert_eq!(report["played_ms"], 40.0);
    stop.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(3), task)
        .await
        .unwrap();
    client.close().await;
}

#[tokio::test]
async fn request_reply_sends_say_and_interruptible() {
    let options = ReplyOptions::default;
    for (options, want) in [
        (
            options()
                .say("I'm transferring you now.")
                .interruptible(false),
            json!({"say": "I'm transferring you now.", "interruptible": false}),
        ),
        (options().say("One moment."), json!({"say": "One moment."})),
        (
            options()
                .instruction("Read the disclosure.")
                .interruptible(false),
            json!({"prism_instruction": "Read the disclosure.", "interruptible": false}),
        ),
        (
            options().interruptible(false),
            json!({"interruptible": false}),
        ),
        (
            options().instruction("Ask if the caller is still there."),
            json!({"prism_instruction": "Ask if the caller is still there."}),
        ),
    ] {
        let mut peer = Peer::new().await;
        let (client, session) = peer.setup().await;
        peer.send(json!({"type": "prism.typed_input.ready"})).await;
        let clone = session.clone();
        let pending = tokio::spawn(async move { clone.request_reply(options).await });
        let request = peer.next("response.create").await;
        let mut response = request["response"].clone();
        assert_eq!(response["metadata"]["prism_cause"], "proactive");
        response.as_object_mut().unwrap().remove("metadata");
        assert_eq!(response, want);
        peer.accept(&request, "reply-1").await;
        pending.await.unwrap().unwrap();
        client.close().await;
    }
}

#[tokio::test]
async fn request_reply_refuses_an_invalid_say_before_any_write() {
    let mut peer = Peer::new().await;
    let (client, session) = peer.setup().await;
    let mut events = session.events().unwrap();
    // A tool call with its result recorded, so a report request for it is
    // otherwise valid.
    peer.turn(&session, "reply-1").await;
    event(&mut events).await;
    event(&mut events).await;
    peer.send(
        json!({"type": "response.function_call_arguments.done", "response_id": "reply-1",
        "item_id": "call-item", "call_id": "call-1", "name": "lookup", "arguments": "{}"}),
    )
    .await;
    let RealtimeEvent::ToolCall { call, .. } = event(&mut events).await.payload else {
        panic!("missing call")
    };
    peer.ended("reply-1").await;
    event(&mut events).await;
    let clone = session.clone();
    let recorded = call.clone();
    let task = tokio::spawn(async move { clone.submit_tool_result(&recorded, "shipped").await });
    let q = peer.next("conversation.item.create").await;
    peer.send(
        json!({"type": "conversation.item.created", "prism_request_event_id": q["event_id"],
        "item": {"type": "function_call_output", "call_id": "call-1"}}),
    )
    .await;
    task.await.unwrap().unwrap();
    peer.send(json!({"type": "prism.typed_input.ready"})).await;
    for options in [
        ReplyOptions::default()
            .say("Hi.")
            .instruction("Greet the caller."),
        ReplyOptions::default()
            .say("Your order shipped.")
            .tool_call(call.clone()),
        ReplyOptions::default().say(" "),
    ] {
        let error = session.request_reply(options).await.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Input);
    }
    peer.no_request().await;
    let clone = session.clone();
    let report = tokio::spawn(async move {
        let options = ReplyOptions::default()
            .instruction("Tell the caller the order shipped.")
            .interruptible(false)
            .tool_call(call);
        clone.request_reply(options).await
    });
    let q = peer.next("response.create").await;
    assert_eq!(q["response"]["prism_call_id"], "call-1");
    assert_eq!(q["response"]["interruptible"], false);
    peer.accept(&q, "report").await;
    report.await.unwrap().unwrap();
    client.close().await;
}

#[tokio::test]
async fn runner_keeps_playing_a_say_that_cannot_be_interrupted() {
    // Speech interrupts other replies in this session.
    for interruptible in [false, true] {
        let mut peer = Peer::new().await;
        let (client, session) = peer.setup().await;
        let (playback, mut outputs) = Playback::new();
        let (seen, mut speech_seen) = mpsc::channel(1);
        let stop = CancellationToken::new();
        let task = tokio::spawn(
            ConversationRunner::new(
                session.clone(),
                Source(Arc::new(AtomicBool::new(false))),
                playback,
            )
            .on_event(move |event| {
                if matches!(&event.payload, RealtimeEvent::SpeechStarted { .. }) {
                    seen.try_send(()).unwrap();
                }
                Ok(())
            })
            .run(stop.clone()),
        );
        peer.send(json!({"type": "prism.typed_input.ready"})).await;
        let options = ReplyOptions::default()
            .say("I'm transferring you to billing now.")
            .interruptible(interruptible);
        let clone = session.clone();
        let reply = tokio::spawn(async move { clone.request_reply(options).await });
        let q = peer.next("response.create").await;
        peer.accept(&q, "say").await;
        reply.await.unwrap().unwrap();
        emit(&peer, "say", "say-output").await;
        let output = outputs.recv().await.unwrap();
        peer.send(
            json!({"type": "input_audio_buffer.speech_started", "item_id": "speech",
            "audio_start_ms": 0}),
        )
        .await;
        tokio::time::timeout(Duration::from_secs(3), speech_seen.recv())
            .await
            .unwrap()
            .unwrap();
        let case = format!("interruptible={interruptible}");
        assert_eq!(output.done.is_cancelled(), interruptible, "{case}");
        if interruptible {
            let q = peer.next("conversation.item.truncate").await;
            assert_eq!(q["item_id"], "say-output", "{case}");
            peer.send(
                json!({"type": "conversation.item.truncated", "item_id": "say-output",
                "audio_end_ms": 12, "content_index": 0}),
            )
            .await;
        } else {
            peer.no_request().await;
            peer.ended("say").await;
            output.finish(19.0);
            let report = peer.next("prism.playback.drained").await;
            assert_eq!(report["response_id"], "say", "{case}");
        }
        stop.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(3), task)
            .await
            .unwrap();
        client.close().await;
    }
}
