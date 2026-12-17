use super::peer::Peer;
use crate::{
    realtime::{client, RealtimeConnectOptions, RealtimeUpdateOptions},
    ErrorKind,
};
use serde_json::json;

#[tokio::test]
async fn language_is_sent_only_when_given() {
    for language in [None, Some("es"), Some("de-DE")] {
        let mut p = Peer::new().await;
        let mut options = RealtimeConnectOptions::default();
        if let Some(language) = language {
            options = options.language(language);
        }
        let (_client, s) = p.setup_with(options).await;
        let sent = p.update().await;
        assert_eq!(
            sent.get("language").and_then(|v| v.as_str()),
            language,
            "{sent}"
        );
        // The test server's session.updated names no language, as servers before the field do.
        assert_eq!(s.info().language, None);
    }
}

#[tokio::test]
async fn session_reports_the_resolved_language() {
    // Prism resolves "es-MX" to "es" and publishes it with every update.
    let mut p = Peer::with_initial_session(json!({"language": "es"})).await;
    let (_client, s) = p
        .setup_with(RealtimeConnectOptions::default().language("es-MX"))
        .await;
    assert_eq!(p.update().await["language"], "es-MX");
    assert_eq!(s.info().language.as_deref(), Some("es"));

    let clone = s.clone();
    let task = tokio::spawn(async move {
        clone
            .update(RealtimeUpdateOptions::default().instructions("Billing"))
            .await
    });
    let q = p.next("session.update").await;
    // The first update fixes the language, so a later update leaves it out.
    assert_eq!(q["session"], json!({"instructions": "Billing"}));
    p.send(
        json!({"type": "session.updated", "prism_request_event_id": q["event_id"],
        "session": {"id": "session-1", "voice": "test", "language": "es"}}),
    )
    .await;
    let info = task.await.unwrap().unwrap();
    assert_eq!(info.language.as_deref(), Some("es"));
    assert_eq!(s.info().language.as_deref(), Some("es"));
}

#[tokio::test]
async fn a_language_the_deployment_does_not_speak_is_refused() {
    let mut p = Peer::new().await;
    p.refuse_updates_with("invalid_language");
    let (_client, result) = p
        .connect_with(RealtimeConnectOptions::default().language("xx"))
        .await;
    let error = result.err().expect("a refused language connected");
    assert_eq!(error.realtime_fault().unwrap().code, "invalid_language");
    assert_eq!(p.update().await["language"], "xx");
}

#[test]
fn blank_language_is_refused_locally() {
    for language in ["", " ", "\t\n"] {
        let error =
            client::settings(&RealtimeConnectOptions::default().language(language)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Input, "{language:?}");
    }
}
