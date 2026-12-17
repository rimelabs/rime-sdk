use crate::{
    realtime::{RealtimeConnectOptions, RealtimeSession, RealtimeTimeouts, ResponseRef},
    Client,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::{net::TcpListener, sync::mpsc, task::JoinHandle};
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::{
        handshake::server::{Request, Response},
        Message,
    },
};

/// Prism's answer to the first session.update: the event to send, given the
/// update and the session view the peer would confirm.
pub(super) type FirstUpdateAnswer = fn(&Value, Value) -> Value;

/// How the peer starts a session. Default: confirm the first update as sent.
#[derive(Default)]
struct Setup {
    /// Stop reading requests after the first update.
    pause: bool,
    interrupt: Option<bool>,
    version: Option<String>,
    /// Fields the first session.updated also publishes.
    fields: Option<Value>,
    first_update: Option<FirstUpdateAnswer>,
}

pub(super) struct Peer {
    pub endpoint: String,
    send: mpsc::Sender<Value>,
    recv: mpsc::Receiver<Value>,
    /// Each session.update's settings.
    updates: mpsc::Receiver<Value>,
    /// The upgrade's x-request-id.
    request_id: Arc<Mutex<Option<String>>>,
    /// The error code that refuses automatically handled updates; None acknowledges them.
    refusal: Arc<Mutex<Option<String>>>,
    /// Pass requests after the first update that violate the schema to the
    /// test, which answers them as Prism would, instead of failing it.
    pass_invalid: Arc<AtomicBool>,
    task: JoinHandle<()>,
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.task.abort()
    }
}
impl Peer {
    #[allow(clippy::result_large_err)] // The WebSocket handshake callback fixes this error type.
    pub async fn new() -> Self {
        Self::with_paused_reads(false).await
    }
    #[allow(clippy::result_large_err)] // The WebSocket library fixes this callback type.
    pub async fn with_paused_reads(pause: bool) -> Self {
        Self::configured(Setup {
            pause,
            ..Setup::default()
        })
        .await
    }
    pub async fn with_initial_interruption(interrupt: bool) -> Self {
        Self::configured(Setup {
            interrupt: Some(interrupt),
            ..Setup::default()
        })
        .await
    }
    pub async fn with_version_on_creation(version: &str) -> Self {
        Self::configured(Setup {
            version: Some(version.into()),
            ..Setup::default()
        })
        .await
    }
    /// Echoes turn_detection null on the first update, as Prism does.
    pub async fn with_client_ended_turns() -> Self {
        Self::with_initial_session(
            json!({"turn_detection": null, "prism_effective_interrupt_response": false}),
        )
        .await
    }
    /// A peer whose first session.updated also publishes `fields`.
    pub async fn with_initial_session(fields: Value) -> Self {
        Self::configured(Setup {
            fields: Some(fields),
            ..Setup::default()
        })
        .await
    }
    /// Answers the first update as `answer` says, for settings the peer does not model.
    pub async fn with_first_update(answer: FirstUpdateAnswer) -> Self {
        Self::configured(Setup {
            first_update: Some(answer),
            ..Setup::default()
        })
        .await
    }
    #[allow(clippy::result_large_err)] // The WebSocket library fixes this callback type.
    async fn configured(
        Setup {
            pause,
            interrupt,
            version,
            fields,
            first_update,
        }: Setup,
    ) -> Self {
        super::schema::prepare();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}/v1/realtime", listener.local_addr().unwrap());
        let (send, mut incoming) = mpsc::channel::<Value>(512);
        let (out, recv) = mpsc::channel(512);
        let (update, updates) = mpsc::channel(16);
        let request_id = Arc::new(Mutex::new(None));
        let header = request_id.clone();
        let refusal = Arc::new(Mutex::new(None::<String>));
        let refusing = refusal.clone();
        let pass_invalid = Arc::new(AtomicBool::new(false));
        let passing_invalid = pass_invalid.clone();
        let task = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut ws = accept_hdr_async(socket, |r: &Request, response: Response| {
                assert_eq!(r.headers()["authorization"], "Bearer test");
                *header.lock().unwrap() = r
                    .headers()
                    .get("x-request-id")
                    .map(|v| v.to_str().unwrap().to_owned());
                Ok(response)
            })
            .await
            .unwrap();
            let mut created = json!({"type":"session.created","session":{"id":"session-1"}});
            if let Some(version) = version {
                created["session"]["version"] = json!(version);
            }
            ws.send(Message::Text(created.to_string().into()))
                .await
                .unwrap();
            let used = header
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| "server-made".into());
            let mut initialized = false;
            let mut initial_session = json!({"id":"session-1","voice":"test","request_id":used});
            if let Some(interrupt) = interrupt {
                initial_session["prism_effective_interrupt_response"] = json!(interrupt);
                initial_session["prism_settings_revision"] = json!(1);
            }
            if let Some(Value::Object(fields)) = fields {
                for (key, value) in fields {
                    initial_session[key.as_str()] = value;
                }
            }
            loop {
                tokio::select! {
                 v=incoming.recv()=>match v{Some(v)=>if ws.send(Message::Text(v.to_string().into())).await.is_err(){break},None=>break},
                 message=ws.next(), if !(pause && initialized)=>{
                    let Some(Ok(Message::Text(message)))=message else{break};
                    let v:Value=serde_json::from_str(&message).unwrap();
                    // The first update always meets the schema: only the request
                    // under test may break it.
                    if !(initialized && passing_invalid.load(Ordering::Relaxed)) {
                        super::schema::validate_request(&v);
                    }
                    if v["type"]=="session.update" && (!initialized || v["session"].get("prism_response_metadata").is_some()) {
                        let custom_answer=if initialized {None} else {first_update};
                        initialized=true;
                        let mut session=initial_session.clone();
                        if let Some(labels)=v["session"].get("prism_response_metadata"){session["prism_response_metadata"]=labels.clone()}
                        // Prism echoes the added lines the first update sets.
                        for name in ["barge_in_opener","empty_reply"]{if let Some(line)=v["session"].get(name){session[name]=line.clone()}}
                        // Prism echoes the audio formats the first update sets.
                        for name in ["input_audio_format","output_audio_format"]{if let Some(format)=v["session"].get(name){session[name]=format.clone()}}
                        let _=update.try_send(v["session"].clone());
                        let refused=refusing.lock().unwrap().clone();
                        let reply=if let Some(answer)=custom_answer{answer(&v, session)}else if let Some(code)=refused{json!({"type":"error","error":{"code":code,"scope":"event","owner":{"event_id":v["event_id"]}}})}else{json!({"type":"session.updated","prism_request_event_id":v["event_id"],"session":session})};
                        if ws.send(Message::Text(reply.to_string().into())).await.is_err(){break}
                    }else if out.send(v).await.is_err(){break}
                 }
                }
            }
        });
        Self {
            endpoint,
            send,
            recv,
            updates,
            request_id,
            refusal,
            pass_invalid,
            task,
        }
    }
    pub async fn setup(&self) -> (Client, RealtimeSession) {
        self.setup_with(RealtimeConnectOptions::default()).await
    }
    pub async fn setup_with(&self, options: RealtimeConnectOptions) -> (Client, RealtimeSession) {
        let (client, session) = self.connect_with(options).await;
        (client, session.unwrap())
    }
    /// Connect to this peer and return Connect's result, such as a refusal of
    /// the first update.
    pub async fn connect_with(
        &self,
        options: RealtimeConnectOptions,
    ) -> (Client, Result<RealtimeSession, crate::Error>) {
        let client = Client::builder()
            .api_key("test")
            .timeout(Duration::from_nanos(1))
            .build()
            .unwrap();
        let session = client
            .realtime()
            .connect(options.endpoint(&self.endpoint).timeouts(RealtimeTimeouts {
                connect: Duration::from_secs(2),
                ready: Duration::from_secs(1),
                request: Duration::from_secs(1),
            }))
            .await;
        (client, session)
    }
    pub fn refuse_updates(&self) {
        self.refuse_updates_with("invalid_session")
    }
    pub fn refuse_updates_with(&self, code: &str) {
        *self.refusal.lock().unwrap() = Some(code.into())
    }
    pub fn pass_invalid_requests(&self) {
        self.pass_invalid.store(true, Ordering::Relaxed)
    }
    pub fn request_id(&self) -> Option<String> {
        self.request_id.lock().unwrap().clone()
    }
    pub async fn update(&mut self) -> Value {
        tokio::time::timeout(Duration::from_secs(3), self.updates.recv())
            .await
            .expect("no session.update")
            .unwrap()
    }
    pub async fn send(&self, v: Value) {
        self.send.send(v).await.unwrap()
    }
    pub async fn next(&mut self, kind: &str) -> Value {
        let v = tokio::time::timeout(Duration::from_secs(3), self.recv.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(v["type"], kind, "{v}");
        v
    }
    pub async fn accept(&self, q: &Value, id: &str) {
        self.send(json!({"type":"response.created","prism_request_event_id":q["event_id"],"response":{"id":id}})).await
    }
    pub async fn ended(&self, id: &str) {
        self.send(json!({"type":"response.done","response":{"id":id,"status":"completed","metadata":{"prism_drain_token":format!("token-{id}")}}})).await
    }
    pub async fn turn(&mut self, s: &RealtimeSession, id: &str) -> ResponseRef {
        self.send(json!({"type":"prism.typed_input.ready"})).await;
        let session = s.clone();
        let result = tokio::spawn(async move { session.send_text("hello").await });
        let q = self.next("response.create").await;
        self.accept(&q, id).await;
        result.await.unwrap().unwrap()
    }
    pub async fn no_request(&mut self) {
        assert!(
            tokio::time::timeout(Duration::from_millis(40), self.recv.recv())
                .await
                .is_err()
        )
    }
    pub async fn closed_without_request(&mut self) {
        assert!(
            tokio::time::timeout(Duration::from_secs(3), self.recv.recv())
                .await
                .expect("session did not close")
                .is_none(),
            "unexpected request before closure"
        );
    }
    pub fn disconnect(&self) {
        self.task.abort()
    }
}
pub(super) async fn event(
    events: &mut crate::realtime::RealtimeEvents,
) -> crate::realtime::SessionEvent {
    tokio::time::timeout(Duration::from_secs(3), events.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
}
