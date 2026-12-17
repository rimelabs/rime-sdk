use super::peer::Peer;
use crate::realtime::{
    RealtimeAudioFormat, RealtimeConnectOptions, RealtimeUpdateOptions, ReasoningEffort,
};
use crate::ErrorKind;
use serde_json::json;

#[tokio::test]
async fn connect_sends_each_effort_and_leaves_unreported_effort_unset() {
    for (value, wire) in [
        (ReasoningEffort::None, "none"),
        (ReasoningEffort::Low, "low"),
        (ReasoningEffort::Medium, "medium"),
        (ReasoningEffort::Max, "max"),
    ] {
        let mut p = Peer::new().await;
        let (c, s) = p
            .setup_with(RealtimeConnectOptions::default().reasoning_effort(value))
            .await;
        assert_eq!(p.update().await["reasoning"], json!({"effort": wire}));
        // The test server's session.updated publishes no effort.
        assert!(s.info().reasoning_effort.is_none());
        c.close().await;
    }
}

#[tokio::test]
async fn connect_reports_the_effort_the_server_publishes() {
    let p = Peer::with_initial_session(json!({"reasoning": {"effort": "none"}})).await;
    let (c, s) = p.setup().await;
    assert_eq!(s.info().reasoning_effort, Some(ReasoningEffort::None));
    c.close().await;
}

#[tokio::test]
async fn the_session_reports_the_echoed_effort() {
    let max = RealtimeUpdateOptions::default().reasoning_effort(ReasoningEffort::Max);
    let asked = json!({"reasoning": {"effort": "max"}});
    for (requested, sent, echoed, reported) in [
        // The server's value wins, whatever was asked.
        (max.clone(), asked.clone(), "low", ReasoningEffort::Low),
        (
            RealtimeUpdateOptions::default().reasoning_effort(ReasoningEffort::Low),
            json!({"reasoning": {"effort": "low"}}),
            "medium",
            ReasoningEffort::Medium,
        ),
        (
            RealtimeUpdateOptions::default().reasoning_effort(ReasoningEffort::None),
            json!({"reasoning": {"effort": "none"}}),
            "max",
            ReasoningEffort::Max,
        ),
        // An update of another setting sends no effort and reports the one in force.
        (
            RealtimeUpdateOptions::default().instructions("Be brief."),
            json!({"instructions": "Be brief."}),
            "none",
            ReasoningEffort::None,
        ),
        // A value this SDK does not know.
        (max, asked, "turbo", ReasoningEffort::Unknown),
    ] {
        let mut p = Peer::new().await;
        let (c, s) = p.setup().await;
        let clone = s.clone();
        let task = tokio::spawn(async move { clone.update(requested).await });
        let q = p.next("session.update").await;
        assert_eq!(q["session"], sent);
        p.send(json!({"type":"session.updated","prism_request_event_id":q["event_id"],"session":{"id":"session-1","reasoning":{"effort":echoed}}})).await;
        assert_eq!(
            task.await.unwrap().unwrap().reasoning_effort,
            Some(reported)
        );
        assert_eq!(s.info().reasoning_effort, Some(reported));
        c.close().await;
    }
}

#[test]
fn an_omitted_or_unknown_effort_is_not_sent() {
    assert!(
        crate::realtime::client::settings(&RealtimeConnectOptions::default())
            .unwrap()
            .get("reasoning")
            .is_none()
    );
    assert!(
        crate::realtime::client::patch(RealtimeUpdateOptions::default())
            .unwrap()
            .get("reasoning")
            .is_none()
    );
    let unknown = RealtimeUpdateOptions::default().reasoning_effort(ReasoningEffort::Unknown);
    assert_eq!(
        crate::realtime::client::patch(unknown).unwrap_err().kind(),
        ErrorKind::Input
    );
}

#[test]
fn a_malformed_echoed_effort_is_refused() {
    for reasoning in [
        json!(null),
        json!("low"),
        json!([]),
        json!({}),
        json!({"effort": 1}),
        json!({"effort": null}),
    ] {
        let wire = json!({"type": "session.created",
            "session": {"id": "session-1", "reasoning": reasoning}});
        assert!(
            crate::realtime::protocol::decode(&wire.to_string(), "", RealtimeAudioFormat::Pcm16)
                .is_err(),
            "{reasoning}"
        );
    }
}
