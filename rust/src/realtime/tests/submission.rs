use super::*;
use crate::realtime::{session::OnSpeech, transport::write_frames};
use futures_util::{future::BoxFuture, FutureExt, Sink};
use std::{
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};
use tokio_tungstenite::tungstenite::Message;

fn worker() -> (
    Worker,
    mpsc::Sender<Write>,
    mpsc::Receiver<Write>,
    mpsc::Receiver<SessionEvent>,
) {
    let (_, commands) = mpsc::channel(128);
    let (events, receiver) = mpsc::channel(16);
    let (writes, jobs) = mpsc::channel(1);
    (
        Worker {
            reviews: crate::realtime::review::Reviews::new(None),
            epoch: 0,
            commands,
            events,
            pending: vec![],
            responses: HashMap::new(),
            order: VecDeque::new(),
            evicted_responses: VecDeque::new(),
            ready: true,
            latest: String::new(),
            id: "session-1".into(),
            sequence: 0,
            converter: None,
            audio_format: RealtimeAudioFormat::Pcm16,
            timeouts: RealtimeTimeouts::default(),
            interrupt: true,
            interrupt_policies: InterruptPolicies::default(),
            greeting_interruptible: true,
            delegations: Default::default(),
            initialized: None,
            info: Arc::new(Mutex::new(None)),
            response_policies: Arc::new(Mutex::new(HashMap::new())),
        },
        writes,
        jobs,
        receiver,
    )
}
fn queue_text(worker: &mut Worker) -> CallGuard {
    let mut command = Command::new(
        Kind::Text,
        json!({"response":{"prism_input_text":"hello","metadata":{"prism_cause":"user_text"}}}),
    );
    command.deadline = Instant::now() + Duration::from_secs(1);
    command.admission_deadline = command.deadline;
    let guard = CallGuard {
        status: command.status.clone(),
        wake: Arc::new(Notify::new()),
        cancelled: command.cancelled.clone(),
    };
    worker.pending.push(command);
    guard
}
struct Gate {
    sent: mpsc::Sender<Message>,
    release: BoxFuture<'static, ()>,
}
impl Sink<Message> for Gate {
    type Error = ();
    fn poll_ready(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), ()>> {
        Poll::Ready(Ok(()))
    }
    fn start_send(self: Pin<&mut Self>, item: Message) -> Result<(), ()> {
        self.sent.try_send(item).map_err(|_| ())
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), ()>> {
        self.release.as_mut().poll(cx).map(|()| Ok(()))
    }
    fn poll_close(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), ()>> {
        self.poll_flush(cx)
    }
}
fn gate() -> (Gate, mpsc::Receiver<Message>, CancellationToken) {
    let (sent, receiver) = mpsc::channel(4);
    let release = CancellationToken::new();
    (
        Gate {
            sent,
            release: release.clone().cancelled_owned().boxed(),
        },
        receiver,
        release,
    )
}
fn dispatch(worker: &mut Worker, event: Value) {
    let event = protocol::decode(&event.to_string(), "session-1", RealtimeAudioFormat::Pcm16)
        .unwrap()
        .unwrap();
    worker.dispatch(event).unwrap();
}

#[tokio::test(start_paused = true)]
async fn expired_review_does_not_cut_off_later_chunks() {
    for decision in [
        ReviewDecision::Stop,
        ReviewDecision::Replace("Replacement.".into()),
    ] {
        for handed_to_writer in [false, true] {
            let (mut worker, writes, mut jobs, _) = worker();
            worker.reviews = crate::realtime::review::Reviews::new(Some(
                Review::new(|_| async { Ok(ReviewDecision::Allow) })
                    .on_timeout(ReviewTimeout::Speak),
            ));
            let request = ReviewRequest {
                review_id: "first".into(),
                response_id: "reply".into(),
                item_id: "speech".into(),
                index: 0,
                text: "Proposed speech.".into(),
            };
            let later = ReviewRequest {
                review_id: "later".into(),
                index: 1,
                ..request.clone()
            };
            let _guard = if handed_to_writer {
                None
            } else {
                let guard = queue_text(&mut worker);
                worker.advance(&writes).unwrap();
                let _outstanding = jobs.recv().await.unwrap();
                Some(guard)
            };
            worker
                .review_completed(crate::realtime::review::Completed {
                    request,
                    deadline: Instant::now() + Duration::from_millis(100),
                    decision: Some(Ok(decision.clone())),
                })
                .unwrap();
            worker.advance(&writes).unwrap();
            let job = if handed_to_writer {
                Some(jobs.recv().await.unwrap())
            } else {
                None
            };
            tokio::time::advance(Duration::from_millis(100)).await;
            worker.advance(&writes).unwrap();
            if let Some(job) = job {
                let (mut sink, mut sent, _) = gate();
                let result = write_frames(&mut sink, job, Duration::from_secs(1)).await;
                assert!(result.skipped);
                assert!(sent.try_recv().is_err());
                worker.written(result).unwrap();
            }
            assert!(jobs.try_recv().is_err());
            assert!(
                worker.reviews.allows(&later),
                "an unsent review cutoff refused a later review"
            );
            worker.reviews.start(later).unwrap();
            assert!(worker.reviews.has_jobs());
            worker.reviews.close().await;
        }
    }
}

#[tokio::test]
async fn cancelled_queued_review_preserves_callback_failure() {
    for cutoff in [None, Some(0)] {
        let (mut worker, writes, mut jobs, _) = worker();
        let _guard = queue_text(&mut worker);
        worker.advance(&writes).unwrap();
        // Keep another write outstanding so the review result remains queued.
        let _outstanding = jobs.recv().await.unwrap();
        let request = ReviewRequest {
            review_id: "failed-review".into(),
            response_id: "provisional".into(),
            item_id: "speech".into(),
            index: 1,
            text: "Proposed speech.".into(),
        };
        worker
            .review_completed(crate::realtime::review::Completed {
                request,
                deadline: Instant::now() + Duration::from_secs(1),
                decision: Some(Err(Error::input(std::io::Error::other("policy failed")))),
            })
            .unwrap();
        worker.advance(&writes).unwrap();
        assert!(jobs.try_recv().is_err());
        // Response completion or an earlier Stop can cancel that queued result.
        worker.stop_reviews("provisional", cutoff);
        let error = worker.advance(&writes).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Input);
        assert_eq!(
            std::error::Error::source(&error).unwrap().to_string(),
            "policy failed"
        );
        assert!(jobs.try_recv().is_err());
    }
}

#[tokio::test]
async fn cancellation_before_writer_entry_waits_for_confirmed_skip() {
    let (mut worker, writes, mut jobs, _) = worker();
    let guard = queue_text(&mut worker);
    worker.advance(&writes).unwrap();
    let job = jobs.recv().await.unwrap();
    drop(guard);
    worker.advance(&writes).unwrap();
    assert!(!worker.ready);
    assert!(!worker.pending[0].finished);
    let (mut sink, mut sent, _) = gate();
    let result = write_frames(&mut sink, job, Duration::from_secs(1)).await;
    assert!(result.skipped);
    assert!(sent.try_recv().is_err());
    worker.written(result).unwrap();
    assert!(worker.ready);
    let _next = queue_text(&mut worker);
    worker.advance(&writes).unwrap();
    assert!(jobs.try_recv().is_ok());
}
#[tokio::test]
async fn early_acknowledgment_and_future_drop_cancel_exactly_once() {
    for cancel_first in [false, true] {
        let (mut worker, writes, mut jobs, mut events) = worker();
        let mut guard = Some(queue_text(&mut worker));
        worker.advance(&writes).unwrap();
        let job = jobs.recv().await.unwrap();
        let id = job.id;
        let (mut sink, mut sent, release) = gate();
        let writer =
            tokio::spawn(async move { write_frames(&mut sink, job, Duration::from_secs(1)).await });
        sent.recv().await.unwrap();
        if cancel_first {
            drop(guard.take());
            worker.advance(&writes).unwrap();
        }
        dispatch(
            &mut worker,
            json!({"type":"response.created","prism_request_event_id":format!("evt_{id}"),"response":{"id":"accepted"}}),
        );
        assert!(worker.pending[0].ack.is_some());
        assert!(!worker.pending[0].finished);
        drop(guard.take());
        worker.advance(&writes).unwrap();
        assert!(worker.responses["accepted"].abandoned);
        release.cancel();
        worker.written(writer.await.unwrap()).unwrap();
        worker.advance(&writes).unwrap();
        let cancellation = jobs.recv().await.unwrap();
        assert_eq!(cancellation.frames.len(), 1);
        let frame: Value = serde_json::from_str(&cancellation.frames[0]).unwrap();
        assert_eq!(frame["type"], "response.cancel");
        assert_eq!(frame["response_id"], "accepted");
        worker
            .written(Written {
                id: cancellation.id,
                skipped: false,
                result: Ok(()),
            })
            .unwrap();
        dispatch(
            &mut worker,
            json!({"type":"response.done","response":{"id":"accepted","status":"cancelled"}}),
        );
        worker.advance(&writes).unwrap();
        assert!(jobs.try_recv().is_err());
        let mut abandoned = 0;
        while let Ok(event) = events.try_recv() {
            if matches!(event.payload, RealtimeEvent::ResponseAbandoned { .. }) {
                abandoned += 1
            }
        }
        assert_eq!(abandoned, 1);
    }
}

struct WaitingSource;
impl crate::realtime::ConversationSource for WaitingSource {
    async fn read(&mut self, stop: CancellationToken) -> Result<Option<AudioChunk>, Error> {
        stop.cancelled().await;
        Err(Error::cancelled())
    }
}
struct SilentPlayback;
impl crate::realtime::ConversationOutput for SilentPlayback {
    fn write(&self, _: AudioChunk) -> Result<(), Error> {
        unreachable!("this response has no audio")
    }
    fn end(&self) -> Result<(), Error> {
        unreachable!("this response has no audio")
    }
    async fn completion(&self, _: CancellationToken) -> Result<f64, Error> {
        unreachable!("this response has no audio")
    }
}
impl crate::realtime::ConversationPlayback for SilentPlayback {
    type Output = Self;
    fn open(&mut self, _: &OutputRef) -> Result<Arc<Self>, Error> {
        unreachable!("this response has no audio")
    }
    fn interrupt(&mut self, _: &[OutputRef]) -> Result<(), Error> {
        unreachable!("this response has no audio")
    }
    async fn stop(&mut self, _: CancellationToken) -> Result<(), Error> {
        Ok(())
    }
}

#[tokio::test]
async fn runner_speech_preserves_queued_drain_and_active_write() {
    use crate::realtime::ConversationRunner;
    for submitted in [false, true] {
        let (mut worker, writes, mut jobs, receiver) = worker();
        let (commands, command_receiver) = mpsc::channel(128);
        worker.commands = command_receiver;
        let terminal = Arc::new(Mutex::new(None));
        let done = CancellationToken::new();
        let session = RealtimeSession {
            lease: Arc::new(Lease(CancellationToken::new())),
            commands,
            events: Arc::new(Mutex::new(Some(RealtimeEvents {
                receiver,
                response_policies: worker.response_policies.clone(),
                previous_response: None,
                terminal: terminal.clone(),
                ended: false,
            }))),
            info: Arc::new(Mutex::new(
                protocol::decode(
                    r#"{"type":"session.created","session":{"id":"session-1"}}"#,
                    "session-1",
                    RealtimeAudioFormat::Pcm16,
                )
                .unwrap()
                .unwrap()
                .info,
            )),
            response_policies: worker.response_policies.clone(),
            budgets: RealtimeTimeouts::default(),
            audio_format: RealtimeAudioFormat::Pcm16,
            done: done.clone(),
            wake: Arc::new(Notify::new()),
            terminal,
        };
        let stop = CancellationToken::new();
        let interrupted = CancellationToken::new();
        let observed = interrupted.clone();
        let runner = tokio::spawn(
            ConversationRunner::new(session, WaitingSource, SilentPlayback)
                .on_event(move |event| {
                    if matches!(event.payload, RealtimeEvent::SpeechStarted { .. }) {
                        observed.cancel();
                    }
                    Ok(())
                })
                .run(stop.clone()),
        );
        dispatch(
            &mut worker,
            json!({"type":"response.created","response":{"id":"r1"}}),
        );
        dispatch(
            &mut worker,
            json!({"type":"response.done","response":{"id":"r1","status":"completed","metadata":{"prism_drain_token":"drain-r1"}}}),
        );
        let mut hold = tokio::time::timeout(Duration::from_secs(1), worker.commands.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(hold.kind == Kind::Hold);
        let answer = worker.acquire_hold(&hold, &Arc::new(Notify::new()));
        hold.finish(answer);
        let command = tokio::time::timeout(Duration::from_secs(1), worker.commands.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(command.kind == Kind::Drain);
        let cancelled = command.cancelled.clone();
        worker.pending.push(command);
        let active = if submitted {
            worker.advance(&writes).unwrap();
            let job = jobs.recv().await.unwrap();
            let (mut sink, mut sent, release) = gate();
            let writer =
                tokio::spawn(
                    async move { write_frames(&mut sink, job, Duration::from_secs(1)).await },
                );
            sent.recv().await.unwrap();
            Some((writer, release))
        } else {
            None
        };
        dispatch(
            &mut worker,
            json!({"type":"input_audio_buffer.speech_started","item_id":"speech","audio_start_ms":0}),
        );
        tokio::time::timeout(Duration::from_secs(1), interrupted.cancelled())
            .await
            .unwrap();
        assert!(
            !cancelled.is_cancelled(),
            "speech must preserve the finished report for fully drained playback"
        );
        if let Some((writer, release)) = active {
            release.cancel();
            let result = writer.await.unwrap();
            assert!(!result.skipped, "a submitted control write must complete");
            worker.written(result).unwrap();
        } else {
            worker.advance(&writes).unwrap();
            let job = tokio::time::timeout(Duration::from_secs(1), jobs.recv())
                .await
                .unwrap()
                .expect("the queued finished report must reach the writer");
            assert_eq!(job.frames.len(), 1);
            let frame: Value = serde_json::from_str(&job.frames[0]).unwrap();
            assert_eq!(frame["type"], "prism.playback.drained");
            let (mut sink, mut sent, release) = gate();
            release.cancel();
            let result = write_frames(&mut sink, job, Duration::from_secs(1)).await;
            assert!(!result.skipped, "the queued finished report must be sent");
            assert!(sent.try_recv().is_ok());
            worker.written(result).unwrap();
        }
        worker.advance(&writes).unwrap();
        assert!(
            jobs.try_recv().is_err(),
            "speech must not create an interruption report for drained playback"
        );
        done.cancel();
        stop.cancel();
        let error = tokio::time::timeout(Duration::from_secs(1), runner)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Cancelled);
    }
}

#[tokio::test]
async fn update_acknowledgment_captures_policy_before_write_confirmation() {
    let (mut worker, writes, mut jobs, _events) = worker();
    worker.interrupt_policies.record(Some(1), true);
    let mut update = Command::new(
        Kind::Update,
        json!({"session":{"turn_detection":{"interrupt_response":false}}}),
    );
    update.deadline = Instant::now() + Duration::from_secs(1);
    update.admission_deadline = update.deadline;
    worker.pending.push(update);
    worker.advance(&writes).unwrap();
    let writing = jobs.recv().await.unwrap();
    worker.dispatch(protocol::decode(&json!({"type":"session.updated","prism_request_event_id":format!("evt_{}",writing.id),
        "session":{"id":"session-1","voice":"test","prism_effective_interrupt_response":false,"prism_settings_revision":2}}).to_string(),"session-1", RealtimeAudioFormat::Pcm16).unwrap().unwrap()).unwrap();
    assert!(!worker.pending[0].written);
    worker.dispatch(protocol::decode(&json!({"type":"response.created","response":{"id":"before-write-confirmation","prism_settings_revision":2}}).to_string(),"session-1", RealtimeAudioFormat::Pcm16).unwrap().unwrap()).unwrap();
    let reference = ResponseRef {
        session_id: "session-1".into(),
        response_id: "before-write-confirmation".into(),
    };
    assert_eq!(
        worker.response_policies.lock().unwrap().get(&reference),
        Some(&OnSpeech::PlayOn)
    );
}

#[tokio::test]
async fn dropping_event_stream_releases_queued_and_failed_publish_policies() {
    let (mut worker, _writes, _jobs, receiver) = worker();
    let events = RealtimeEvents {
        receiver,
        response_policies: worker.response_policies.clone(),
        previous_response: None,
        terminal: Arc::new(Mutex::new(None)),
        ended: false,
    };
    let first = protocol::decode(
        r#"{"type":"response.created","response":{"id":"queued-first"}}"#,
        "session-1",
        RealtimeAudioFormat::Pcm16,
    )
    .unwrap()
    .unwrap();
    worker.dispatch(first).unwrap();
    assert_eq!(worker.response_policies.lock().unwrap().len(), 1);
    drop(events);
    assert!(worker.response_policies.lock().unwrap().is_empty());
    let next = protocol::decode(
        r#"{"type":"response.created","response":{"id":"after-drop"}}"#,
        "session-1",
        RealtimeAudioFormat::Pcm16,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        worker.dispatch(next).unwrap_err().kind(),
        ErrorKind::ResourceLimit
    );
    assert!(worker.response_policies.lock().unwrap().is_empty());
}

#[tokio::test]
async fn hold_cancelled_delivery_full_queue_and_shutdown() {
    for cancelled in [false, true] {
        let (mut worker, _, _, receiver) = worker();
        let (commands, command_receiver) = mpsc::channel(128);
        worker.commands = command_receiver;
        let wake = Arc::new(Notify::new());
        let terminal = Arc::new(Mutex::new(None));
        let session = RealtimeSession {
            lease: Arc::new(Lease(CancellationToken::new())),
            commands,
            events: Arc::new(Mutex::new(Some(RealtimeEvents {
                receiver,
                response_policies: worker.response_policies.clone(),
                previous_response: None,
                terminal: terminal.clone(),
                ended: false,
            }))),
            info: Arc::new(Mutex::new(None)),
            response_policies: worker.response_policies.clone(),
            budgets: RealtimeTimeouts::default(),
            audio_format: RealtimeAudioFormat::Pcm16,
            done: CancellationToken::new(),
            wake: wake.clone(),
            terminal,
        };
        dispatch(
            &mut worker,
            json!({"type":"response.created","response":{"id":"held"}}),
        );
        dispatch(
            &mut worker,
            json!({"type":"response.done","response":{"id":"held","status":"completed"}}),
        );
        let reference = worker.responses["held"].reference.clone();
        let mut future = Box::pin(session.hold_response(&reference));
        assert!(futures_util::poll!(future.as_mut()).is_pending());
        let mut command = worker.commands.recv().await.unwrap();
        let answer = worker.acquire_hold(&command, &wake).unwrap();
        if cancelled {
            // Acquisition succeeded but the oneshot receiver is dropped before delivery.
            drop(future);
            command.finish(Ok(answer));
        } else {
            command.finish(Ok(answer));
            let hold = future.await.unwrap();
            for _ in 0..128 {
                session
                    .commands
                    .try_send(Command::new(Kind::Clear, json!({})))
                    .ok()
                    .unwrap();
            }
            assert_eq!(
                session
                    .hold_response(&reference)
                    .await
                    .err()
                    .unwrap()
                    .kind(),
                ErrorKind::ResourceLimit
            );
            drop(hold); // Must not require space in the bounded command queue.
        }
        worker.prune_responses().unwrap();
        assert_eq!(worker.protected_count(), 0);
        assert!(worker.responses["held"].holds.is_empty());
        // A hold released after worker teardown must also be harmless.
        let mut command = Command::new(Kind::Hold, json!({}));
        command.reference = Some(reference);
        let answer = worker.acquire_hold(&command, &wake).unwrap();
        drop(worker);
        drop(session);
        drop(answer);
    }
}

#[tokio::test]
async fn pending_operation_keeps_response_after_last_hold() {
    let (mut worker, writes, mut jobs, mut events) = worker();
    dispatch(
        &mut worker,
        json!({"type":"response.created","response":{"id":"held"}}),
    );
    dispatch(
        &mut worker,
        json!({"type":"response.done","response":{"id":"held","status":"completed","metadata":{"prism_drain_token":"drain"}}}),
    );
    let reference = worker.responses["held"].reference.clone();
    let mut hold = Command::new(Kind::Hold, json!({}));
    hold.reference = Some(reference.clone());
    let answer = worker
        .acquire_hold(&hold, &Arc::new(Notify::new()))
        .unwrap();
    let mut command = Command::new(Kind::Drain, json!({"response_id":"held"}));
    command.reference = Some(reference.clone());
    command.deadline = Instant::now() + Duration::from_secs(1);
    worker.admit_command(&command).unwrap();
    worker.pending.push(command);
    drop(answer);
    for i in 0..140 {
        while events.try_recv().is_ok() {}
        let id = format!("later-{i}");
        dispatch(
            &mut worker,
            json!({"type":"response.created","response":{"id":id}}),
        );
        dispatch(
            &mut worker,
            json!({"type":"response.done","response":{"id":id,"status":"completed"}}),
        );
    }
    assert!(worker.response(&reference).is_ok());
    worker.advance(&writes).unwrap();
    let job = jobs.recv().await.unwrap();
    assert_eq!(job.frames.len(), 1);
    let (mut sink, mut sent, release) = gate();
    release.cancel();
    worker
        .written(write_frames(&mut sink, job, Duration::from_secs(1)).await)
        .unwrap();
    assert!(sent.try_recv().is_ok());
    worker.advance(&writes).unwrap();
    assert!(worker.response(&reference).is_err());
    assert!(jobs.try_recv().is_err(), "accepted report replayed");
}
