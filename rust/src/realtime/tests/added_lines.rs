//! The barge-in opener and the empty-reply line, through the public session.
use super::peer::Peer;
use crate::{
    realtime::{AddedLineSetting, RealtimeConnectOptions, RealtimeUpdateOptions},
    Client, ErrorKind,
};
use serde_json::json;

fn go_ahead() -> AddedLineSetting {
    AddedLineSetting::Text("Sorry, go ahead.".into())
}

#[tokio::test]
async fn added_lines_set_at_connection_reach_prism_and_info() {
    let mut p = Peer::new().await;
    let (_client, s) = p
        .setup_with(
            RealtimeConnectOptions::default()
                .barge_in_opener(go_ahead())
                .empty_reply(AddedLineSetting::None),
        )
        .await;
    let sent = p.update().await;
    assert_eq!(
        sent["barge_in_opener"],
        json!({"type": "text", "text": "Sorry, go ahead."})
    );
    assert_eq!(sent["empty_reply"], json!({"type": "none"}));
    // The peer echoes them, as Prism does.
    assert_eq!(s.info().barge_in_opener, go_ahead());
    assert_eq!(s.info().empty_reply, AddedLineSetting::None);
}

#[tokio::test]
async fn unset_added_lines_stay_out_and_read_as_auto() {
    let mut p = Peer::new().await;
    let (_client, s) = p.setup().await;
    let sent = p.update().await;
    assert!(sent.get("barge_in_opener").is_none(), "{sent}");
    assert!(sent.get("empty_reply").is_none(), "{sent}");
    // The peer leaves both out, as a Prism release before them does.
    assert_eq!(s.info().barge_in_opener, AddedLineSetting::Auto);
    assert_eq!(s.info().empty_reply, AddedLineSetting::Auto);
}

#[tokio::test]
async fn an_update_sends_only_the_added_line_it_names() {
    let mut p = Peer::new().await;
    let (_client, s) = p
        .setup_with(RealtimeConnectOptions::default().barge_in_opener(go_ahead()))
        .await;
    p.update().await;

    let clone = s.clone();
    let task = tokio::spawn(async move {
        clone
            .update(
                RealtimeUpdateOptions::default()
                    .empty_reply(AddedLineSetting::Text("Sorry, I missed that.".into())),
            )
            .await
    });
    let q = p.next("session.update").await;
    assert_eq!(
        q["session"],
        json!({"empty_reply": {"type": "text", "text": "Sorry, I missed that."}})
    );
    p.send(
        json!({"type": "session.updated", "prism_request_event_id": q["event_id"],
        "session": {"id": "session-1", "voice": "test",
            "barge_in_opener": {"type": "text", "text": "Sorry, go ahead."},
            "empty_reply": {"type": "text", "text": "Sorry, I missed that."}}}),
    )
    .await;
    let info = task.await.unwrap().unwrap();
    assert_eq!(
        info.empty_reply,
        AddedLineSetting::Text("Sorry, I missed that.".into())
    );
    assert_eq!(info.barge_in_opener, go_ahead());
    assert_eq!(s.info().empty_reply, info.empty_reply);

    let clone = s.clone();
    let task = tokio::spawn(async move {
        clone
            .update(RealtimeUpdateOptions::default().barge_in_opener(AddedLineSetting::Auto))
            .await
    });
    let q = p.next("session.update").await;
    assert_eq!(q["session"], json!({"barge_in_opener": {"type": "auto"}}));
    p.send(
        json!({"type": "session.updated", "prism_request_event_id": q["event_id"],
        "session": {"id": "session-1", "voice": "test",
            "barge_in_opener": {"type": "auto"},
            "empty_reply": {"type": "text", "text": "Sorry, I missed that."}}}),
    )
    .await;
    let info = task.await.unwrap().unwrap();
    assert_eq!(info.barge_in_opener, AddedLineSetting::Auto);
    assert_eq!(s.info().barge_in_opener, AddedLineSetting::Auto);
}

#[tokio::test]
async fn an_added_line_refusal_reaches_the_caller_and_changes_nothing() {
    let mut p = Peer::new().await;
    let (_client, s) = p
        .setup_with(RealtimeConnectOptions::default().empty_reply(AddedLineSetting::None))
        .await;
    p.update().await;
    let clone = s.clone();
    let task = tokio::spawn(async move {
        clone
            .update(RealtimeUpdateOptions::default().empty_reply(AddedLineSetting::Auto))
            .await
    });
    let q = p.next("session.update").await;
    p.send(
        json!({"type": "error", "error": {"code": "invalid_client_event", "message": "refused",
        "scope": "event", "owner": {"event_id": q["event_id"]}}}),
    )
    .await;
    let error = task.await.unwrap().unwrap_err();
    let fault = error.realtime_fault().expect("missing fault");
    assert_eq!(
        (fault.code.as_str(), fault.scope.as_str()),
        ("invalid_client_event", "event")
    );
    assert_eq!(s.info().empty_reply, AddedLineSetting::None);
}

/// Values Prism refuses that the SDK checks as it checks a filler's text, and
/// `Unknown`, which only session info holds.
fn refused_locally() -> Vec<AddedLineSetting> {
    vec![
        AddedLineSetting::Text(String::new()),
        AddedLineSetting::Text(" \u{3000}\u{85}".into()),
        AddedLineSetting::Text("a".repeat(501)),
        AddedLineSetting::Unknown,
    ]
}

#[tokio::test]
async fn malformed_added_lines_fail_before_an_update_is_sent() {
    let mut p = Peer::new().await;
    let (_client, s) = p.setup().await;
    p.update().await;
    for value in refused_locally() {
        for options in [
            RealtimeUpdateOptions::default().barge_in_opener(value.clone()),
            RealtimeUpdateOptions::default().empty_reply(value.clone()),
        ] {
            let error = s.update(options).await.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Input, "{value:?}");
        }
    }
    p.no_request().await;
    // 500 characters is within the limit.
    let clone = s.clone();
    let task = tokio::spawn(async move {
        clone
            .update(
                RealtimeUpdateOptions::default()
                    .barge_in_opener(AddedLineSetting::Text("é".repeat(500))),
            )
            .await
    });
    let q = p.next("session.update").await;
    let line = json!({"type": "text", "text": "é".repeat(500)});
    assert_eq!(q["session"], json!({"barge_in_opener": line}));
    p.send(
        json!({"type": "session.updated", "prism_request_event_id": q["event_id"],
        "session": {"id": "session-1", "voice": "test", "barge_in_opener": line}}),
    )
    .await;
    let info = task.await.unwrap().unwrap();
    assert_eq!(
        info.barge_in_opener,
        AddedLineSetting::Text("é".repeat(500))
    );
}

#[tokio::test]
async fn malformed_added_lines_fail_before_connection() {
    let client = Client::builder().api_key("test").build().unwrap();
    for value in refused_locally() {
        for options in [
            RealtimeConnectOptions::default().barge_in_opener(value.clone()),
            RealtimeConnectOptions::default().empty_reply(value.clone()),
        ] {
            // The endpoint is never dialed: settings fail first.
            let options = options.endpoint("ws://127.0.0.1:9/v1/realtime");
            let error = client.realtime().connect(options).await.err().unwrap();
            assert_eq!(error.kind(), ErrorKind::Input, "{value:?}");
        }
    }
    client.close().await;
}
