// SPDX-License-Identifier: Apache-2.0
// Prism protocol behavior adapted from the existing SDKs; see NOTICE-PRISM.
use super::{
    client::{request_metadata, text},
    protocol::{self, Wire},
    transport::{Transport, Write},
    types::*,
};
use crate::{
    client::Inner,
    pcm::{InputAudio, SOURCE_BYTES},
    Error, ErrorKind,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_core::Stream;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    pin::Pin,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc, Mutex, Weak,
    },
    task::{Context, Poll},
};
use tokio::{
    sync::{mpsc, oneshot, Notify},
    time::Instant,
};
use tokio_util::sync::CancellationToken;

struct Lease(CancellationToken);
impl Drop for Lease {
    fn drop(&mut self) {
        self.0.cancel()
    }
}
struct CallGuard {
    status: Arc<AtomicU8>,
    wake: Arc<Notify>,
    cancelled: CancellationToken,
}
impl Drop for CallGuard {
    fn drop(&mut self) {
        if self.status.load(Ordering::Acquire) == 0 {
            self.status.store(2, Ordering::Release)
        }
        if self.status.load(Ordering::Acquire) == 2 {
            self.cancelled.cancel();
        }
        self.wake.notify_one()
    }
}
#[derive(Default)]
struct InterruptPolicies {
    changes: VecDeque<(u64, bool, bool)>,
    current: bool,
    last_revision: Option<u64>,
}
impl InterruptPolicies {
    fn record(&mut self, revision: Option<u64>, interrupt: bool) {
        match self.changes.back() {
            None => self
                .changes
                .push_back((revision.unwrap_or(0), interrupt, false)),
            Some((_, _, unknown)) => match revision {
                None if interrupt != self.current && !unknown => {
                    // Earlier published revisions stay known. Later replies
                    // are ambiguous until a new acknowledgment has a revision.
                    let start = self.last_revision.map_or(0, |value| value + 1);
                    self.changes.push_back((start, interrupt, true));
                }
                Some(revision) if *unknown || interrupt != self.current => {
                    self.changes.push_back((revision, interrupt, false));
                }
                _ => {}
            },
        }
        if revision.is_some() {
            self.last_revision = revision;
        }
        if self.changes.len() > 128 {
            self.changes.pop_front();
        }
        self.current = interrupt;
    }
    fn resolve(&self, revision: Option<u64>, fallback: bool) -> Result<bool, Error> {
        let Some(revision) = revision else {
            return Ok(fallback);
        };
        self.changes
            .iter()
            .rev()
            .find(|(start, _, _)| *start <= revision)
            .ok_or_else(|| {
                Error::new(
                    ErrorKind::ResourceLimit,
                    "response interruption policy revision expired",
                )
            })
            .and_then(|(_, value, unknown)| {
                if *unknown {
                    Err(Error::new(
                        ErrorKind::ResourceLimit,
                        "response settings revision crosses an unreported interruption policy change",
                    ))
                } else {
                    Ok(*value)
                }
            })
    }
}

/// A local metadata hold. Drop releases it without sending protocol messages.
/// Holds do not keep the session's last-handle lease alive.
#[must_use = "keep the guard until all operations using the response are complete"]
pub struct ResponseHold {
    owner: Option<Arc<()>>,
    wake: Arc<Notify>,
}
impl Drop for ResponseHold {
    fn drop(&mut self) {
        self.owner.take();
        self.wake.notify_one();
    }
}

/// A cloneable Prism session handle. Dropping the last handle requests cleanup.
/// Retains 128 ordinary and 128 protected responses without audio. Active
/// generations, unresolved tools, holds and pending operations protect metadata.
#[derive(Clone)]
pub struct RealtimeSession {
    lease: Arc<Lease>,
    commands: mpsc::Sender<Command>,
    events: Arc<Mutex<Option<RealtimeEvents>>>,
    info: Arc<Mutex<Option<SessionInfo>>>,
    response_policies: Arc<Mutex<HashMap<ResponseRef, OnSpeech>>>,
    budgets: RealtimeTimeouts,
    /// Fixed at connection: the chunks `send_audio` takes.
    audio_format: RealtimeAudioFormat,
    done: CancellationToken,
    wake: Arc<Notify>,
    terminal: Arc<Mutex<Option<Error>>>,
}
/// What the caller's speech does to a reply's local playback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OnSpeech {
    Cut,
    /// The session's setting keeps replies playing through speech.
    PlayOn,
    /// A greeting or reply that is not interruptible, which Prism plays to its
    /// end.
    Protected,
}
/// The session's single owned event stream. Normal closure ends the stream.
/// A terminal failure takes precedence over queued events, then ends the stream.
pub struct RealtimeEvents {
    receiver: mpsc::Receiver<SessionEvent>,
    response_policies: Arc<Mutex<HashMap<ResponseRef, OnSpeech>>>,
    previous_response: Option<ResponseRef>,
    terminal: Arc<Mutex<Option<Error>>>,
    ended: bool,
}
impl Stream for RealtimeEvents {
    type Item = Result<SessionEvent, Error>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        // Keep a delivered response's policy until the consumer asks for another event.
        if let Some(previous) = self.previous_response.take() {
            self.response_policies
                .lock()
                .expect("response policy mutex")
                .remove(&previous);
        }
        if self.ended {
            return Poll::Ready(None);
        }
        let error = self.terminal.lock().expect("terminal mutex").clone();
        if let Some(e) = error {
            self.ended = true;
            return Poll::Ready(Some(Err(e)));
        }
        match self.receiver.poll_recv(cx) {
            Poll::Ready(Some(e)) => {
                if let RealtimeEvent::ResponseStarted { response, .. } = &e.payload {
                    self.previous_response = Some(response.clone());
                }
                Poll::Ready(Some(Ok(e)))
            }
            Poll::Ready(None) => {
                self.ended = true;
                // Failure can be published after the first check but before the
                // worker drops the sender. Do not turn that race into normal EOF.
                let error = self.terminal.lock().expect("terminal mutex").clone();
                Poll::Ready(error.map(Err))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}
impl Drop for RealtimeEvents {
    fn drop(&mut self) {
        // Closing first makes concurrent publication fail and release its policy.
        self.receiver.close();
        self.response_policies
            .lock()
            .expect("response policy mutex")
            .clear();
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Hold,
    Text,
    Reply,
    History,
    HistoryGet,
    HistoryDelete,
    HistoryResult,
    Continue,
    /// A `function_call_output`: a tool result or a delegation answer.
    Tool,
    Cancel,
    Clear,
    Audio,
    /// Start the user's turn: Prism answers only with a correlated error.
    Start,
    /// End the user's turn: Prism answers only with a correlated error.
    Commit,
    Truncate,
    Drain,
    Update,
    Labels,
    Review,
}
/// The call a `function_call_output` answers. Prism matches tool results and
/// delegation answers by call ID alone and keeps the first for each, so both
/// go as `Kind::Tool` and share its ordering, acknowledgment, and repeat check.
#[derive(Clone)]
enum AnsweredCall {
    Tool(ToolCallRef),
    Delegation(DelegationRef),
}
impl AnsweredCall {
    fn call_id(&self) -> &str {
        match self {
            Self::Tool(call) => &call.call_id,
            Self::Delegation(delegation) => &delegation.delegation_id,
        }
    }
}
struct Command {
    review: Option<(ReviewRequest, Instant)>,
    /// Whether a successful review write cancels higher-index chunks.
    review_cuts_off: bool,
    error_after_write: Option<Error>,
    epoch: u64,
    kind: Kind,
    body: Value,
    reference: Option<ResponseRef>,
    /// The tool call a reply reports on.
    call: Option<ToolCallRef>,
    /// The call a `Kind::Tool` command answers.
    answers: Option<AnsweredCall>,
    output: Option<OutputRef>,
    audio: Option<AudioChunk>,
    digest: Option<[u8; 32]>,
    converter: Option<(crate::PcmFormat, InputAudio)>,
    status: Arc<AtomicU8>,
    cancelled: CancellationToken,
    result: Option<oneshot::Sender<Result<Answer, Error>>>,
    deadline: Instant,
    id: u64,
    expected: &'static str,
    target: String,
    item_id: String,
    frames: Vec<String>,
    submitted: bool,
    written: bool,
    finished: bool,
    accepted: Option<ResponseRef>,
    ack: Option<Wire>,
    admission_deadline: Instant,
}
#[derive(Default)]
struct Answer {
    hold: Option<ResponseHold>,
    history: Vec<super::HistoryItem>,
    info: Option<SessionInfo>,
    response: Option<ResponseRef>,
    item: Option<ItemRef>,
}
impl Command {
    fn new(kind: Kind, body: Value) -> Self {
        Self {
            review: None,
            review_cuts_off: false,
            error_after_write: None,
            epoch: 0,
            kind,
            body,
            reference: None,
            call: None,
            answers: None,
            output: None,
            audio: None,
            digest: None,
            converter: None,
            status: Arc::new(AtomicU8::new(0)),
            cancelled: CancellationToken::new(),
            result: None,
            deadline: Instant::now(),
            admission_deadline: Instant::now(),
            id: 0,
            expected: "",
            target: String::new(),
            item_id: String::new(),
            frames: vec![],
            submitted: false,
            written: false,
            finished: false,
            accepted: None,
            ack: None,
        }
    }
    /// A call's result, with the digest that lets the same result again send nothing.
    fn call_output(answers: AnsweredCall, output: String) -> Self {
        let digest = Sha256::digest(output.as_bytes()).into();
        let mut c = Command::new(
            Kind::Tool,
            json!({"item":{"type":"function_call_output","call_id":answers.call_id(),"output":output}}),
        );
        c.digest = Some(digest);
        c.answers = Some(answers);
        c
    }
    fn finish(&mut self, r: Result<Answer, Error>) {
        if let Some(tx) = self.result.take() {
            let _ = tx.send(r);
        }
        self.finished = true;
    }
    fn abandoned(&self) -> bool {
        self.status.load(Ordering::Acquire) == 2
    }
}
struct Response {
    holds: Vec<Weak<()>>,
    reference: ResponseRef,
    done: bool,
    continued: bool,
    abandoned: bool,
    token: Option<String>,
    calls: HashMap<String, Option<[u8; 32]>>,
    outputs: HashSet<OutputRef>,
}
struct Worker {
    reviews: super::review::Reviews,
    epoch: u64,
    commands: mpsc::Receiver<Command>,
    events: mpsc::Sender<SessionEvent>,
    pending: Vec<Command>,
    responses: HashMap<String, Response>,
    order: VecDeque<String>,
    evicted_responses: VecDeque<String>,
    ready: bool,
    latest: String,
    id: String,
    sequence: u64,
    converter: Option<(crate::PcmFormat, InputAudio)>,
    /// Fixed at connection: how input audio is sent and reply audio decoded.
    audio_format: RealtimeAudioFormat,
    timeouts: RealtimeTimeouts,
    interrupt: bool,
    interrupt_policies: InterruptPolicies,
    /// Whether the caller's speech may stop the greeting. Fixed at connection.
    /// Only false keeps it playing: unset, Prism lets the caller cut it off.
    greeting_interruptible: bool,
    delegations: super::delegation::Delegations,
    initialized: Option<oneshot::Sender<Result<SessionInfo, Error>>>,
    info: Arc<Mutex<Option<SessionInfo>>>,
    response_policies: Arc<Mutex<HashMap<ResponseRef, OnSpeech>>>,
}
pub(super) async fn connect(
    inner: Arc<Inner>,
    options: RealtimeConnectOptions,
    settings: Value,
) -> Result<RealtimeSession, Error> {
    let budgets = options.timeouts;
    let audio_format = options.audio_format;
    let stop = inner.cancellation.child_token();
    let lease = Arc::new(Lease(stop.clone()));
    let done = CancellationToken::new();
    let finished = done.clone();
    let terminal = Arc::new(Mutex::new(None));
    let error_slot = terminal.clone();
    let (writes, commands) = mpsc::channel(128);
    let (events, receiver) = mpsc::channel(256);
    let (tx, rx) = oneshot::channel();
    let info = Arc::new(Mutex::new(None));
    let worker_info = info.clone();
    let response_policies = Arc::new(Mutex::new(HashMap::new()));
    let worker_response_policies = response_policies.clone();
    let wake = Arc::new(Notify::new());
    let notify = wake.clone();
    let authorization = inner
        .authorization
        .to_str()
        .map_err(|_| Error::new(ErrorKind::Authentication, "invalid credentials"))?
        .to_owned();
    inner.spawn(async move {
        let mut worker = Worker {
            reviews: super::review::Reviews::new(options.review.clone()),
            epoch: 0,
            commands,
            events,
            pending: vec![],
            responses: HashMap::new(),
            order: VecDeque::new(),
            evicted_responses: VecDeque::new(),
            ready: false,
            latest: String::new(),
            id: String::new(),
            sequence: 0,
            converter: None,
            audio_format,
            timeouts: options.timeouts,
            interrupt: options.interrupt && !options.client_ends_turns,
            interrupt_policies: InterruptPolicies::default(),
            greeting_interruptible: options
                .greeting
                .as_ref()
                .is_none_or(|g| g.interruptible != Some(false)),
            delegations: Default::default(),
            initialized: Some(tx),
            info: worker_info,
            response_policies: worker_response_policies,
        };
        let result = worker
            .run(
                &options.endpoint,
                &authorization,
                options.request_id.as_deref(),
                settings,
                stop.clone(),
                notify,
            )
            .await;
        worker.reviews.close().await;
        if let Err(e) = &result {
            *error_slot.lock().expect("terminal mutex") = Some(e.clone())
        }
        stop.cancel();
        let failure = result.err().unwrap_or_else(Error::realtime_closed);
        if let Some(tx) = worker.initialized.take() {
            let _ = tx.send(Err(failure.clone()));
        }
        for c in &mut worker.pending {
            c.finish(Err(failure.clone()))
        }
        while let Ok(mut c) = worker.commands.try_recv() {
            c.finish(Err(failure.clone()))
        }
        drop(worker);
        finished.cancel();
    })?;
    rx.await
        .map_err(|_| Error::new(ErrorKind::Stream, "realtime worker stopped"))??;
    Ok(RealtimeSession {
        lease,
        commands: writes,
        events: Arc::new(Mutex::new(Some(RealtimeEvents {
            receiver,
            response_policies: response_policies.clone(),
            previous_response: None,
            terminal: terminal.clone(),
            ended: false,
        }))),
        info,
        response_policies,
        budgets,
        audio_format,
        done,
        wake,
        terminal,
    })
}
impl RealtimeSession {
    /// Protect response metadata until the returned guard is dropped or the
    /// session closes. Nested holds share one slot. Local refusal is nonfatal.
    pub async fn hold_response(&self, reference: &ResponseRef) -> Result<ResponseHold, Error> {
        let mut command = Command::new(Kind::Hold, json!({}));
        command.reference = Some(reference.clone());
        self.invoke(command)
            .await?
            .hold
            .ok_or_else(|| failure("missing response hold"))
    }

    /// An owned snapshot of the current acknowledged server settings.
    pub fn info(&self) -> SessionInfo {
        self.info
            .lock()
            .expect("session info mutex")
            .as_ref()
            .expect("initialized session")
            .clone()
    }
    pub(super) fn response_on_speech(&self, response: &ResponseRef) -> Result<OnSpeech, Error> {
        self.response_policies
            .lock()
            .expect("response policy mutex")
            .get(response)
            .copied()
            .ok_or_else(|| {
                Error::new(
                    ErrorKind::ResourceLimit,
                    "response interruption policy expired",
                )
            })
    }
    /// Apply supplied settings and wait for acknowledgment. Replies already
    /// started keep their settings. Dropping the future after submission does
    /// not undo an accepted update.
    pub async fn update(&self, options: RealtimeUpdateOptions) -> Result<SessionInfo, Error> {
        if self.info().client_ends_turns
            && (options.detection.is_some() || options.interrupt.is_some())
        {
            return Err(Error::new(
                ErrorKind::Input,
                "turn settings do not apply with client_ends_turns",
            ));
        }
        let settings = super::client::patch(options)?;
        self.invoke(Command::new(Kind::Update, json!({"session": settings})))
            .await?
            .info
            .ok_or_else(|| failure("missing acknowledged settings"))
    }
    /// Take the only owned event stream. A second call fails.
    pub fn events(&self) -> Result<RealtimeEvents, Error> {
        self.events
            .lock()
            .expect("events mutex")
            .take()
            .ok_or_else(|| Error::new(ErrorKind::Input, "event stream already taken"))
    }
    /// Request shutdown and wait for socket and worker cleanup.
    pub async fn close(&self) {
        self.lease.0.cancel();
        self.done.cancelled().await
    }
    async fn invoke(&self, mut c: Command) -> Result<Answer, Error> {
        if self.lease.0.is_cancelled() {
            return Err(self.failure());
        }
        let (tx, rx) = oneshot::channel();
        c.result = Some(tx);
        let guard = CallGuard {
            status: c.status.clone(),
            wake: self.wake.clone(),
            cancelled: c.cancelled.clone(),
        };
        c.deadline = Instant::now() + self.budgets.ready;
        c.admission_deadline = c.deadline;
        self.commands.try_send(c).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => {
                Error::new(ErrorKind::ResourceLimit, "too many realtime operations")
            }
            mpsc::error::TrySendError::Closed(_) => self.failure(),
        })?;
        let answer = rx.await.map_err(|_| self.failure())?;
        guard.status.store(1, Ordering::Release);
        drop(guard);
        answer
    }
    fn failure(&self) -> Error {
        self.terminal
            .lock()
            .expect("terminal mutex")
            .clone()
            .unwrap_or_else(Error::realtime_closed)
    }
    /// Request a response to a typed user turn after admission.
    pub async fn send_text(&self, value: impl Into<String>) -> Result<ResponseRef, Error> {
        self.send_text_with_options(value, ReplyRequestOptions::default())
            .await
    }
    /// Request a typed reply with labels for this request.
    pub async fn send_text_with_options(
        &self,
        value: impl Into<String>,
        options: ReplyRequestOptions,
    ) -> Result<ResponseRef, Error> {
        let value = value.into();
        text(&value, usize::MAX)?;
        let metadata = request_metadata(&options.metadata, &[("prism_cause", "user_text")])?;
        let a = self
            .invoke(Command::new(
                Kind::Text,
                json!({"response":{"prism_input_text":value,"metadata":metadata}}),
            ))
            .await?;
        a.response
            .ok_or_else(|| Error::new(ErrorKind::Stream, "missing accepted response"))
    }
    /// Read the items the next reply would see, in server order.
    pub async fn get_history(&self) -> Result<Vec<super::HistoryItem>, Error> {
        Ok(self
            .invoke(Command::new(Kind::HistoryGet, json!({})))
            .await?
            .history)
    }
    /// Hide an item from future replies. A call and its result are hidden together.
    pub async fn delete_item(&self, item_id: &str) -> Result<(), Error> {
        if item_id.is_empty() {
            return Err(Error::new(ErrorKind::Input, "item ID must not be empty"));
        }
        let mut command = Command::new(Kind::HistoryDelete, json!({"item_id":item_id}));
        command.target = item_id.into();
        self.invoke(command).await?;
        Ok(())
    }
    /// Add history without a reply. Omit the anchor to append, use root to insert
    /// first, or an item ID to follow its whole turn. Results cannot take an anchor.
    pub async fn create_item(
        &self,
        item: super::HistoryItem,
        previous_item_id: Option<&str>,
    ) -> Result<ItemRef, Error> {
        let value = super::history::settings(&item)?;
        let mut body = json!({"item":value});
        if let Some(anchor) = previous_item_id {
            if anchor.is_empty() || matches!(item, super::HistoryItem::FunctionResult { .. }) {
                return Err(Error::new(ErrorKind::Input, "invalid history anchor"));
            }
            body["previous_item_id"] = json!(anchor);
        }
        let mut command = Command::new(Kind::History, body);
        command.target = item.id().unwrap_or_default().into();
        if let super::HistoryItem::FunctionResult {
            call_id, output, ..
        } = item
        {
            command.kind = Kind::HistoryResult;
            command.target = call_id;
            command.digest = Some(Sha256::digest(output.as_bytes()).into());
        }
        Ok(self
            .invoke(command)
            .await?
            .item
            .expect("history acknowledgment"))
    }
    /// Add a user or assistant message without requesting a reply.
    pub async fn add_message(
        &self,
        role: &str,
        value: impl Into<String>,
    ) -> Result<ItemRef, Error> {
        let value = value.into();
        text(&value, usize::MAX)?;
        let role = match role {
            "user" => super::HistoryRole::User,
            "assistant" => super::HistoryRole::Assistant,
            _ => {
                return Err(Error::new(
                    ErrorKind::Input,
                    "history role must be user or assistant",
                ))
            }
        };
        self.create_item(
            super::HistoryItem::Message {
                id: None,
                role,
                text: value,
            },
            None,
        )
        .await
    }
    /// Request a proactive reply, optionally about a recorded tool result.
    pub async fn request_reply(&self, options: ReplyOptions) -> Result<ResponseRef, Error> {
        let metadata = request_metadata(&options.metadata, &[("prism_cause", "proactive")])?;
        let mut body = json!({"response":{"metadata":metadata}});
        if let Some(s) = &options.say {
            if options.instruction.is_some() {
                return Err(Error::new(
                    ErrorKind::Input,
                    "set either say or instruction, not both",
                ));
            }
            if options.tool_call.is_some() {
                return Err(Error::new(
                    ErrorKind::Input,
                    "say cannot report a tool call: the model writes the report",
                ));
            }
            text(s, usize::MAX)?;
            body["response"]["say"] = json!(s)
        }
        if let Some(s) = options.instruction {
            text(&s, usize::MAX)?;
            body["response"]["prism_instruction"] = json!(s)
        }
        if let Some(interruptible) = options.interruptible {
            body["response"]["interruptible"] = json!(interruptible)
        }
        if let Some(c) = &options.tool_call {
            body["response"]["prism_call_id"] = json!(c.call_id)
        }
        let mut c = Command::new(Kind::Reply, body);
        c.call = options.tool_call;
        self.invoke(c)
            .await?
            .response
            .ok_or_else(|| Error::new(ErrorKind::Stream, "missing response"))
    }
    /// Continue the latest completed tool round once all tool results are recorded.
    pub async fn continue_reply(&self, parent: &ResponseRef) -> Result<ResponseRef, Error> {
        self.continue_reply_with_options(parent, ReplyRequestOptions::default())
            .await
    }
    /// Continue a tool round with labels for this reply.
    pub async fn continue_reply_with_options(
        &self,
        parent: &ResponseRef,
        options: ReplyRequestOptions,
    ) -> Result<ResponseRef, Error> {
        let metadata = request_metadata(
            &options.metadata,
            &[
                ("prism_cause", "tool_continuation"),
                ("prism_parent_response_id", &parent.response_id),
            ],
        )?;
        let mut c = Command::new(Kind::Continue, json!({"response":{"metadata":metadata}}));
        c.reference = Some(parent.clone());
        self.invoke(c)
            .await?
            .response
            .ok_or_else(|| Error::new(ErrorKind::Stream, "missing continuation"))
    }
    /// Record an application tool result. Repeating the same result is harmless.
    pub async fn submit_tool_result(
        &self,
        call: &ToolCallRef,
        output: impl Into<String>,
    ) -> Result<(), Error> {
        let mut c = Command::call_output(AnsweredCall::Tool(call.clone()), output.into());
        // The pending result protects its response's metadata.
        c.reference = Some(call.response.clone());
        self.invoke(c).await.map(|_| ())
    }
    /// Send your expert's advice for a delegation; return when Prism takes it.
    ///
    /// `output` is the advice as text, `{"answer": "..."}`, or
    /// `{"status": "failed"}` when the expert has none. It goes as the call's
    /// tool result. The same answer again sends nothing; a different one
    /// returns `ErrorKind::Input`. Prism refuses advice after the delegation
    /// timed out with the fault code `conflict`.
    pub async fn answer_delegation(
        &self,
        delegation: &DelegationRef,
        output: impl Into<String>,
    ) -> Result<(), Error> {
        let c = Command::call_output(AnsweredCall::Delegation(delegation.clone()), output.into());
        self.invoke(c).await.map(|_| ())
    }
    /// Cancel a response. Repeated cancellation after completion is harmless.
    pub async fn cancel(&self, reference: &ResponseRef) -> Result<(), Error> {
        let mut c = Command::new(Kind::Cancel, json!({"response_id":reference.response_id}));
        c.reference = Some(reference.clone());
        self.invoke(c).await.map(|_| ())
    }
    /// Replace the labels later replies carry; a reply already started keeps
    /// its own. Returns once Prism confirms the change.
    pub async fn set_response_metadata(&self, labels: Labels) -> Result<(), Error> {
        let c = Command::new(
            Kind::Labels,
            json!({"session": {"prism_response_metadata": labels}}),
        );
        self.invoke(c).await.map(|_| ())
    }
    /// Clear input audio and reset its converter after acknowledgment.
    pub async fn clear_audio(&self) -> Result<(), Error> {
        self.invoke(Command::new(Kind::Clear, json!({})))
            .await
            .map(|_| ())
    }
    /// Start the user's turn here, for example as a push-to-talk button goes
    /// down. Needs `client_ends_turns`. Audio sent before it is not part of the
    /// turn. Prism announces the turn with `SpeechStarted` and cuts off any
    /// reply. Prism sends no acknowledgment; a refusal arrives as a
    /// `RealtimeEvent::Fault`.
    pub async fn start_turn(&self) -> Result<(), Error> {
        self.require_client_turns()?;
        self.invoke(Command::new(Kind::Start, json!({})))
            .await
            .map(|_| ())
    }
    /// End the user's turn at the audio sent so far, for example as a button
    /// goes up. With `client_ends_turns`, this returns once Prism commits the
    /// turn, and returns an error carrying a `RealtimeFault` if Prism refuses
    /// it, as it refuses a press under 100 ms; Prism then waits for
    /// `reply_to_turns`. Otherwise Prism replies as when it ends the turn
    /// itself; it sends no acknowledgment, and a refusal arrives as a
    /// `RealtimeEvent::Fault`.
    pub async fn end_turn(&self) -> Result<(), Error> {
        self.invoke(Command::new(Kind::Commit, json!({})))
            .await
            .map(|_| ())
    }
    /// Ask for the reply to the conversation as it is, after `end_turn`.
    /// Needs `client_ends_turns`. The reply answers every turn ended since the
    /// last reply. This first waits until the last reply has ended and finished
    /// playing, for at most the `ready` timeout, then returns
    /// `ErrorKind::Timeout`. Each call asks for a reply, so two calls get two
    /// replies.
    pub async fn reply_to_turns(&self) -> Result<ResponseRef, Error> {
        self.reply_to_turns_with_options(ReplyRequestOptions::default())
            .await
    }
    /// Ask for the reply to client-ended turns, with labels for this reply.
    pub async fn reply_to_turns_with_options(
        &self,
        options: ReplyRequestOptions,
    ) -> Result<ResponseRef, Error> {
        self.require_client_turns()?;
        let response = if options.metadata.is_empty() {
            json!({})
        } else {
            json!({"metadata": request_metadata(&options.metadata, &[])?})
        };
        self.invoke(Command::new(Kind::Reply, json!({"response": response})))
            .await?
            .response
            .ok_or_else(|| Error::new(ErrorKind::Stream, "missing response"))
    }
    fn require_client_turns(&self) -> Result<(), Error> {
        if self.info().client_ends_turns {
            Ok(())
        } else {
            Err(Error::new(
                ErrorKind::Input,
                "this needs a session opened with client_ends_turns",
            ))
        }
    }
    /// Submit a bounded chunk of complete frames: PCM16, which the SDK
    /// converts, or mu-law in a mu-law session, sent as is.
    /// Dropping this future before submission sends nothing. Dropping it during
    /// socket submission closes the session without replaying the audio.
    pub async fn send_audio(&self, audio: AudioChunk) -> Result<(), Error> {
        audio.format.validate()?;
        self.audio_format.check_input(audio.format)?;
        if audio.data.len() > 192000 || !audio.data.len().is_multiple_of(audio.format.frame_bytes())
        {
            return Err(Error::new(
                ErrorKind::AudioFormat,
                "audio must have complete frames and at most 192000 bytes",
            ));
        }
        let mut c = Command::new(Kind::Audio, json!({}));
        c.audio = Some(audio);
        self.invoke(c).await.map(|_| ())
    }
    /// Report measured playback completion or interruption.
    pub async fn report_playback(&self, report: PlaybackReport) -> Result<(), Error> {
        let c = match report {
            PlaybackReport::Interrupted {
                output,
                audio_end_ms,
                audio_transcript,
            } => {
                let mut body = json!({"item_id":output.item_id,"content_index":output.content_index,"audio_end_ms":audio_end_ms});
                if let Some(words) = audio_transcript {
                    body["audio_transcript"] = json!(words);
                }
                let mut c = Command::new(Kind::Truncate, body);
                c.reference = Some(output.response.clone());
                c.output = Some(output);
                c
            }
            PlaybackReport::Finished {
                response,
                played_ms,
                audible_tail_ms,
            } => {
                for v in [played_ms, audible_tail_ms].into_iter().flatten() {
                    if !v.is_finite() || v < 0.0 {
                        return Err(Error::new(
                            ErrorKind::Input,
                            "playback times must be finite and nonnegative",
                        ));
                    }
                }
                let mut c = Command::new(
                    Kind::Drain,
                    json!({"response_id":response.response_id,"played_ms":played_ms,"audible_tail_ms":audible_tail_ms}),
                );
                c.reference = Some(response);
                c
            }
        };
        self.invoke(c).await.map(|_| ())
    }
}
fn failure(message: &'static str) -> Error {
    Error::new(ErrorKind::Stream, message)
}

#[path = "dispatch.rs"]
mod dispatch;
#[path = "worker.rs"]
mod worker;
