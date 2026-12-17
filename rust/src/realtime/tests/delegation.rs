//! Client delegation through the public Prism session.
//!
//! The peer plays Prism as rimelabs/rime#4846 serves client delegation: the
//! first update turns it on, `session.delegation.created` hands a call to the
//! client, Prism acknowledges the answer as a tool result, and
//! `session.delegation.done` ends the call.
use super::peer::{event, Peer};
use crate::{
    realtime::{
        ClientDelegation, Delegation, DelegationFiller, DelegationRef, RealtimeConnectOptions,
        RealtimeEvent, RealtimeEvents, RealtimeSession, RealtimeUpdateOptions, ResponseRef,
    },
    Client, Error, ErrorKind,
};
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::{net::TcpListener, task::JoinHandle};

const ADVICE: &str = "Ask the caller for the order number, then look it up.";
const DELEGATION_ID: &str = "call_6aad71312c2946fab1210919";

/// The delegation Prism confirms when the first update names no settings.
fn prism_defaults() -> Value {
    json!({"type": "client", "client": {"timeout_ms": 120000}, "filler": {"type": "default"}})
}

/// Prism's view after an update: the settings it names over the current ones.
fn merged(current: &Value, given: &Value) -> Value {
    let mut view = current.clone();
    if let Some(timeout_ms) = given["client"].get("timeout_ms") {
        view["client"]["timeout_ms"] = timeout_ms.clone();
    }
    if let Some(filler) = given.get("filler") {
        view["filler"] = filler.clone();
    }
    view
}

fn updated(request: &Value, view: Value) -> Value {
    json!({"type": "session.updated", "prism_request_event_id": request["event_id"], "session": view})
}

fn refusal(request: &Value, code: &str, param: Option<&str>) -> Value {
    let mut error = json!({"code": code, "message": code, "scope": "event", "owner": {"event_id": request["event_id"]}});
    if let Some(param) = param {
        error["param"] = json!(param);
    }
    json!({"type": "error", "error": error})
}

/// A Prism release with client delegation answering the first update.
fn current_prism(request: &Value, mut view: Value) -> Value {
    if let Some(given) = request["session"].get("delegation") {
        view["delegation"] = merged(&prism_defaults(), given);
    }
    updated(request, view)
}

/// A Prism release before delegation, which refuses a field it does not declare.
fn older_prism(request: &Value, view: Value) -> Value {
    if request["session"].get("delegation").is_some() {
        return refusal(request, "invalid_client_event", Some("session.delegation"));
    }
    updated(request, view)
}

fn delegation(timeout_ms: u32, filler: DelegationFiller) -> ClientDelegation {
    ClientDelegation::default()
        .with_timeout_ms(timeout_ms)
        .with_filler(filler)
}

async fn delegating_session(p: &Peer) -> (Client, RealtimeSession, RealtimeEvents) {
    let (client, session) = p
        .setup_with(RealtimeConnectOptions::default().delegation(ClientDelegation::default()))
        .await;
    let events = session.events().unwrap();
    (client, session, events)
}

/// Prism hands a call to the client, from the reply `reply-1`.
async fn delegate(p: &Peer, delegation_id: &str) {
    p.send(json!({"type": "session.delegation.created",
        "delegation": {"id": delegation_id, "type": "delegation"}, "response_id": "reply-1"}))
        .await
}

/// Prism takes an answer: it acknowledges it, then ends the delegation with it.
async fn take(p: &Peer, request: &Value) {
    let call_id = &request["item"]["call_id"];
    p.send(
        json!({"type": "conversation.item.created", "prism_request_event_id": request["event_id"],
        "item": {"type": "function_call_output", "id": "item-answer", "call_id": call_id}}),
    )
    .await;
    p.send(
        json!({"type": "session.delegation.done", "delegation_id": call_id,
        "status": "completed", "answer": request["item"]["output"]}),
    )
    .await;
}

fn answer(
    session: &RealtimeSession,
    delegation: &DelegationRef,
    output: &str,
) -> JoinHandle<Result<(), Error>> {
    let (session, delegation, output) = (session.clone(), delegation.clone(), output.to_owned());
    tokio::spawn(async move { session.answer_delegation(&delegation, output).await })
}

async fn started(events: &mut RealtimeEvents) -> (DelegationRef, ResponseRef, Option<String>) {
    match event(events).await.payload {
        RealtimeEvent::DelegationStarted {
            delegation,
            response,
            expert,
        } => (delegation, response, expert),
        other => panic!("expected a started delegation, got {other:?}"),
    }
}

async fn ended(events: &mut RealtimeEvents) -> (DelegationRef, String, Option<String>) {
    match event(events).await.payload {
        RealtimeEvent::DelegationEnded {
            delegation,
            status,
            answer,
        } => (delegation, status, answer),
        other => panic!("expected an ended delegation, got {other:?}"),
    }
}

fn fault_code(error: &Error) -> &str {
    &error.realtime_fault().expect("missing fault").code
}

#[tokio::test]
async fn connect_sends_delegation_and_reads_back_prisms_defaults() {
    let mut p = Peer::with_first_update(current_prism).await;
    let (c, s, _events) = delegating_session(&p).await;
    assert_eq!(p.update().await["delegation"], json!({"type": "client"}));
    assert_eq!(
        s.info().delegation,
        Some(Delegation::Client(delegation(
            120000,
            DelegationFiller::Default
        )))
    );
    c.close().await;
}

#[tokio::test]
async fn update_sends_only_the_settings_it_names() {
    let mut p = Peer::with_first_update(current_prism).await;
    let line = DelegationFiller::Text("One moment while I check.".into());
    let (c, s) = p
        .setup_with(RealtimeConnectOptions::default().delegation(delegation(60000, line.clone())))
        .await;
    let sent = p.update().await["delegation"].clone();
    assert_eq!(
        sent,
        json!({"type": "client", "client": {"timeout_ms": 60000},
            "filler": {"type": "text", "text": "One moment while I check."}})
    );
    assert_eq!(
        s.info().delegation,
        Some(Delegation::Client(delegation(60000, line)))
    );
    let mut view = merged(&prism_defaults(), &sent);

    let clone = s.clone();
    let task = tokio::spawn(async move {
        clone
            .update(RealtimeUpdateOptions::default().instructions("Be brief."))
            .await
    });
    let q = p.next("session.update").await;
    assert!(q["session"].get("delegation").is_none(), "{q}");
    p.send(updated(
        &q,
        json!({"id": "session-1", "voice": "test", "delegation": view}),
    ))
    .await;
    task.await.unwrap().unwrap();

    let clone = s.clone();
    let task = tokio::spawn(async move {
        clone
            .update(
                RealtimeUpdateOptions::default()
                    .delegation(ClientDelegation::default().with_filler(DelegationFiller::None)),
            )
            .await
    });
    let q = p.next("session.update").await;
    assert_eq!(
        q["session"]["delegation"],
        json!({"type": "client", "filler": {"type": "none"}})
    );
    view = merged(&view, &q["session"]["delegation"]);
    p.send(updated(
        &q,
        json!({"id": "session-1", "voice": "test", "delegation": view}),
    ))
    .await;
    let info = task.await.unwrap().unwrap();
    assert_eq!(
        info.delegation,
        Some(Delegation::Client(delegation(
            60000,
            DelegationFiller::None
        )))
    );
    c.close().await;
}

#[tokio::test]
async fn a_session_without_delegation_sends_none() {
    let mut p = Peer::with_first_update(older_prism).await;
    let (c, s) = p.setup().await;
    assert!(p.update().await.get("delegation").is_none());
    assert_eq!(s.info().delegation, None);
    c.close().await;
}

#[tokio::test]
async fn a_server_too_old_for_delegation_refuses_it_by_name() {
    let mut p = Peer::with_first_update(older_prism).await;
    let client = Client::builder().api_key("test").build().unwrap();
    let error = client
        .realtime()
        .connect(
            RealtimeConnectOptions::default()
                .endpoint(&p.endpoint)
                .delegation(ClientDelegation::default()),
        )
        .await
        .err()
        .expect("an older Prism refuses delegation");
    assert_eq!(p.update().await["delegation"], json!({"type": "client"}));
    let fault = error.realtime_fault().expect("missing fault");
    assert_eq!(fault.code, "invalid_client_event");
    assert_eq!(fault.parameter.as_deref(), Some("session.delegation"));
    client.close().await;
}

#[tokio::test]
async fn a_later_update_cannot_turn_delegation_on() {
    let mut p = Peer::with_first_update(current_prism).await;
    let (c, s) = p.setup().await;
    let clone = s.clone();
    let task = tokio::spawn(async move {
        clone
            .update(
                RealtimeUpdateOptions::default()
                    .delegation(ClientDelegation::default().with_timeout_ms(60000)),
            )
            .await
    });
    let q = p.next("session.update").await;
    assert_eq!(
        q["session"]["delegation"],
        json!({"type": "client", "client": {"timeout_ms": 60000}})
    );
    p.send(refusal(
        &q,
        "session_setting_fixed",
        Some("session.delegation.type"),
    ))
    .await;
    let error = task.await.unwrap().unwrap_err();
    assert_eq!(fault_code(&error), "session_setting_fixed");
    assert_eq!(s.info().delegation, None);
    c.close().await;
}

#[tokio::test]
async fn a_delegated_call_reaches_the_caller_and_its_answer_reaches_prism() {
    let mut p = Peer::with_first_update(current_prism).await;
    let (c, s, mut events) = delegating_session(&p).await;
    p.send(
        json!({"type": "session.delegation.created", "event_id": "evt-1",
        "delegation": {"id": DELEGATION_ID, "type": "delegation"},
        "response_id": "reply-1", "expert": "expert-1"}),
    )
    .await;
    let (delegation, response, expert) = started(&mut events).await;
    assert_eq!(delegation.session_id(), "session-1");
    assert_eq!(delegation.delegation_id(), DELEGATION_ID);
    assert_eq!(
        (response.session_id(), response.response_id()),
        ("session-1", "reply-1")
    );
    assert_eq!(expert.as_deref(), Some("expert-1"));

    let output = json!({"answer": ADVICE}).to_string();
    let task = answer(&s, &delegation, &output);
    let q = p.next("conversation.item.create").await;
    assert_eq!(
        q["item"],
        json!({"type": "function_call_output", "call_id": DELEGATION_ID, "output": output})
    );
    take(&p, &q).await;
    task.await.unwrap().unwrap();
    assert_eq!(
        ended(&mut events).await,
        (delegation, "completed".into(), Some(output))
    );
    c.close().await;
}

#[tokio::test]
async fn the_same_answer_twice_is_sent_once_and_a_different_one_is_refused() {
    let mut p = Peer::with_first_update(current_prism).await;
    let (c, s, mut events) = delegating_session(&p).await;
    delegate(&p, "call-1").await;
    let (delegation, ..) = started(&mut events).await;
    // The second waits for Prism to take the first, then sends nothing.
    let first = answer(&s, &delegation, ADVICE);
    let second = answer(&s, &delegation, ADVICE);
    let q = p.next("conversation.item.create").await;
    take(&p, &q).await;
    first.await.unwrap().unwrap();
    second.await.unwrap().unwrap();
    p.no_request().await;
    s.answer_delegation(&delegation, ADVICE).await.unwrap();
    let error = s
        .answer_delegation(&delegation, "Something else.")
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Input);
    p.no_request().await;
    c.close().await;
}

#[tokio::test]
async fn an_answer_after_the_timeout_gets_prisms_conflict() {
    let mut p = Peer::with_first_update(current_prism).await;
    let (c, s, mut events) = delegating_session(&p).await;
    delegate(&p, "call-1").await;
    let (delegation, ..) = started(&mut events).await;
    p.send(
        json!({"type": "session.delegation.done", "delegation_id": "call-1", "status": "failed"}),
    )
    .await;
    assert_eq!(
        ended(&mut events).await,
        (delegation.clone(), "failed".into(), None)
    );
    let task = answer(&s, &delegation, ADVICE);
    let q = p.next("conversation.item.create").await;
    assert_eq!(q["item"]["call_id"], "call-1");
    p.send(refusal(&q, "conflict", None)).await;
    let error = task.await.unwrap().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Realtime);
    assert_eq!(fault_code(&error), "conflict");
    c.close().await;
}

#[tokio::test]
async fn a_refused_answer_is_not_recorded_and_can_be_sent_again() {
    let mut p = Peer::with_first_update(current_prism).await;
    let (c, s, mut events) = delegating_session(&p).await;
    delegate(&p, "call-1").await;
    let (delegation, ..) = started(&mut events).await;
    let task = answer(&s, &delegation, ADVICE);
    let q = p.next("conversation.item.create").await;
    p.send(refusal(&q, "tool_call_not_found", None)).await;
    let error = task.await.unwrap().unwrap_err();
    assert_eq!(fault_code(&error), "tool_call_not_found");
    // The event stream carries the refusal too.
    assert!(matches!(
        event(&mut events).await.payload,
        RealtimeEvent::Fault(fault) if fault.code == "tool_call_not_found"
    ));

    let task = answer(&s, &delegation, ADVICE);
    let q = p.next("conversation.item.create").await;
    assert_eq!(q["item"]["output"], ADVICE);
    take(&p, &q).await;
    task.await.unwrap().unwrap();
    assert_eq!(
        ended(&mut events).await,
        (delegation, "completed".into(), Some(ADVICE.into()))
    );
    c.close().await;
}

#[tokio::test]
async fn a_failed_answer_reaches_prism_as_written() {
    let mut p = Peer::with_first_update(current_prism).await;
    let (c, s, mut events) = delegating_session(&p).await;
    delegate(&p, "call-1").await;
    let (delegation, ..) = started(&mut events).await;
    let task = answer(&s, &delegation, r#"{"status": "failed"}"#);
    let q = p.next("conversation.item.create").await;
    assert_eq!(
        q["item"],
        json!({"type": "function_call_output", "call_id": "call-1", "output": r#"{"status": "failed"}"#})
    );
    p.send(
        json!({"type": "conversation.item.created", "prism_request_event_id": q["event_id"],
        "item": {"type": "function_call_output", "id": "item-answer", "call_id": "call-1"}}),
    )
    .await;
    p.send(
        json!({"type": "session.delegation.done", "delegation_id": "call-1", "status": "failed"}),
    )
    .await;
    task.await.unwrap().unwrap();
    assert_eq!(
        ended(&mut events).await,
        (delegation, "failed".into(), None)
    );
    c.close().await;
}

#[tokio::test]
async fn unknown_or_foreign_delegations_are_refused_before_sending() {
    let mut p = Peer::with_first_update(current_prism).await;
    let (c, s, mut events) = delegating_session(&p).await;
    delegate(&p, "call-1").await;
    started(&mut events).await;
    for (session_id, delegation_id) in [("session-1", "call-never"), ("session-2", "call-1")] {
        let foreign = DelegationRef {
            session_id: session_id.into(),
            delegation_id: delegation_id.into(),
        };
        let error = s.answer_delegation(&foreign, ADVICE).await.unwrap_err();
        assert_eq!(
            error.kind(),
            ErrorKind::Input,
            "{session_id} {delegation_id}"
        );
    }
    p.no_request().await;
    c.close().await;
}

#[tokio::test]
async fn a_delegation_whose_call_was_deleted_ends_cancelled() {
    let p = Peer::with_first_update(current_prism).await;
    let (c, _s, mut events) = delegating_session(&p).await;
    delegate(&p, "call-1").await;
    let (delegation, ..) = started(&mut events).await;
    p.send(json!({"type": "session.delegation.done", "delegation_id": "call-1", "status": "cancelled"}))
        .await;
    assert_eq!(
        ended(&mut events).await,
        (delegation, "cancelled".into(), None)
    );
    c.close().await;
}

#[tokio::test]
async fn unknown_statuses_and_delegation_events_do_not_fail_the_session() {
    let mut p = Peer::with_first_update(current_prism).await;
    let (c, s, mut events) = delegating_session(&p).await;
    delegate(&p, "call-1").await;
    p.send(json!({"type": "session.delegation.progress", "delegation_id": "call-1", "note": "still looking"}))
        .await;
    p.send(json!({"type": "session.delegation.done", "delegation_id": "call-1", "status": "handed_off"}))
        .await;
    let (delegation, ..) = started(&mut events).await;
    assert_eq!(
        ended(&mut events).await,
        (delegation, "unknown".into(), None)
    );
    let clone = s.clone();
    let task = tokio::spawn(async move {
        clone
            .update(RealtimeUpdateOptions::default().instructions("Still here."))
            .await
    });
    let q = p.next("session.update").await;
    p.send(updated(&q, json!({"id": "session-1", "voice": "test"})))
        .await;
    task.await.unwrap().unwrap();
    c.close().await;
}

#[tokio::test]
async fn more_than_128_open_delegations_fail_the_session() {
    let p = Peer::with_first_update(current_prism).await;
    let (c, _s, mut events) = delegating_session(&p).await;
    for i in 0..=128 {
        delegate(&p, &format!("call-{i}")).await;
    }
    let failure = tokio::time::timeout(Duration::from_secs(3), async {
        while let Some(item) = events.next().await {
            if let Err(error) = item {
                return error;
            }
        }
        panic!("the session ended without a failure")
    })
    .await
    .unwrap();
    assert_eq!(failure.kind(), ErrorKind::ResourceLimit);
    c.close().await;
}

fn malformed_settings() -> Vec<ClientDelegation> {
    vec![
        ClientDelegation::default().with_timeout_ms(999),
        ClientDelegation::default().with_timeout_ms(300_001),
        ClientDelegation::default().with_filler(DelegationFiller::Text(String::new())),
        ClientDelegation::default().with_filler(DelegationFiller::Text(" ".into())),
        ClientDelegation::default().with_filler(DelegationFiller::Text("a".repeat(501))),
    ]
}

#[tokio::test]
async fn malformed_settings_fail_locally() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("ws://{}/v1/realtime", listener.local_addr().unwrap());
    let client = Client::builder().api_key("test").build().unwrap();
    for settings in malformed_settings() {
        let options = RealtimeConnectOptions::default()
            .endpoint(&endpoint)
            .delegation(settings.clone());
        let error = client.realtime().connect(options).await.err().unwrap();
        assert_eq!(error.kind(), ErrorKind::Input, "{settings:?}");
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(20), listener.accept())
            .await
            .is_err()
    );
    client.close().await;

    let mut p = Peer::with_first_update(current_prism).await;
    let (c, s, _events) = delegating_session(&p).await;
    for settings in malformed_settings() {
        let error = s
            .update(RealtimeUpdateOptions::default().delegation(settings.clone()))
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Input, "{settings:?}");
    }
    p.no_request().await;
    // The limit counts characters, not bytes.
    let longest = DelegationFiller::Text("é".repeat(500));
    let clone = s.clone();
    let filler = longest.clone();
    let task = tokio::spawn(async move {
        clone
            .update(
                RealtimeUpdateOptions::default()
                    .delegation(ClientDelegation::default().with_filler(filler)),
            )
            .await
    });
    let q = p.next("session.update").await;
    let view = merged(&prism_defaults(), &q["session"]["delegation"]);
    p.send(updated(
        &q,
        json!({"id": "session-1", "voice": "test", "delegation": view}),
    ))
    .await;
    let info = task.await.unwrap().unwrap();
    assert_eq!(
        info.delegation,
        Some(Delegation::Client(delegation(120000, longest)))
    );
    c.close().await;
}
