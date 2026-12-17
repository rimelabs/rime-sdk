// SPDX-License-Identifier: Apache-2.0
// Private session state transitions; see NOTICE-PRISM.
use super::*;
use crate::realtime::transport::Written;

impl Worker {
    pub(super) async fn run(
        &mut self,
        address: &str,
        key: &str,
        request_id: Option<&str>,
        settings: Value,
        stop: CancellationToken,
        wake: Arc<Notify>,
    ) -> Result<(), Error> {
        let connection_deadline = Instant::now() + self.timeouts.connect;
        let mut transport = tokio::select! {
            _ = stop.cancelled() => return Ok(()),
            result = tokio::time::timeout_at(
                connection_deadline,
                Transport::connect(address, key, request_id, self.timeouts.request, stop.clone()),
            ) => result.map_err(|_| Error::new(ErrorKind::Timeout, "realtime handshake timed out"))??,
        };
        let result = self
            .connected(&mut transport, settings, &stop, wake, connection_deadline)
            .await;
        transport.close().await;
        result
    }
    async fn connected(
        &mut self,
        transport: &mut Transport,
        settings: Value,
        stop: &CancellationToken,
        wake: Arc<Notify>,
        connection_deadline: Instant,
    ) -> Result<(), Error> {
        let initialization = tokio::time::sleep_until(connection_deadline);
        tokio::pin!(initialization);
        loop {
            if stop.is_cancelled() {
                return Ok(());
            }
            self.advance(&transport.writes)?;
            let deadline = self
                .pending
                .iter()
                .filter(|c| !c.finished)
                .map(|c| {
                    if !c.written && !c.cancelled.is_cancelled() {
                        c.review
                            .as_ref()
                            .map_or(c.deadline, |(_, deadline)| c.deadline.min(*deadline))
                    } else {
                        c.deadline
                    }
                })
                .min()
                .unwrap_or_else(|| Instant::now() + std::time::Duration::from_secs(3600));
            tokio::select! {
                _ = stop.cancelled() => return Ok(()),
                _ = &mut initialization, if self.id.is_empty() => {
                    return Err(Error::new(ErrorKind::Timeout, "realtime initialization timed out"));
                }
                _ = wake.notified() => {},
                _ = tokio::time::sleep_until(deadline) => {},
                completed = self.reviews.next(), if self.reviews.has_jobs() => {
                    if let Some(completed) = completed? { self.review_completed(completed)?; }
                }
                command = self.commands.recv() => {
                    if let Some(mut command) = command {
                        if command.kind == Kind::Hold {
                            let result = self.acquire_hold(&command, &wake);
                            command.finish(result);
                        } else if let Err(error) = self.admit_command(&command) {
                            command.finish(Err(error));
                        } else if self.pending.len() >= 128 {
                            command.finish(Err(Error::new(ErrorKind::ResourceLimit, "too many pending operations")));
                        } else {
                            self.pending.push(command);
                        }
                    }
                }
                result = transport.written.recv() => {
                    if stop.is_cancelled() { return Ok(()); }
                    self.written(result.ok_or_else(|| failure("realtime writer stopped"))?)?;
                }
                result = transport.reads.recv() => {
                    if stop.is_cancelled() { return Ok(()); }
                    let raw = result.ok_or_else(|| failure("realtime reader stopped"))??;
                    if let Some(event) = protocol::decode(&raw, &self.id, self.audio_format)? {
                        if event.kind == "session.created" {
                            if self.id.is_empty() {
                                self.id = event.info.as_ref().expect("session view").session_id.clone();
                                *self.info.lock().expect("session info mutex") = event.info;
                                let mut command = Command::new(Kind::Update, json!({"session": settings}));
                                command.deadline = Instant::now() + self.timeouts.request;
                                command.admission_deadline = command.deadline;
                                self.pending.push(command);
                            }
                        } else if event.kind == "session.idle_timeout" {
                            let idle = event.idle_timeout.expect("validated idle timeout");
                            return Err(Error::new(ErrorKind::Timeout, idle.to_string()).caused_by(idle));
                        } else {
                            self.dispatch(event)?;
                        }
                    }
                }
            }
        }
    }
    fn written(&mut self, result: Written) -> Result<(), Error> {
        result.result?;
        let Some(index) = self.pending.iter().position(|c| c.id == result.id) else {
            return Ok(());
        };
        let command = &mut self.pending[index];
        if result.skipped {
            if matches!(command.kind, Kind::Text | Kind::Reply) && command.epoch == self.epoch {
                self.ready = true;
            }
            if command.kind == Kind::Continue {
                if let Some(response) = command
                    .reference
                    .as_ref()
                    .and_then(|reference| self.responses.get_mut(&reference.response_id))
                {
                    response.continued = false;
                }
            }
            command.finish(Err(Error::new(
                ErrorKind::Cancelled,
                "operation cancelled before submission",
            )));
        } else {
            command.written = true;
            if command.kind == Kind::Audio {
                self.converter = command.converter.take();
            }
            if command.expected.is_empty() {
                command.finish(Ok(Answer::default()));
            } else if let Some(event) = command.ack.take() {
                self.complete(index, event)?;
            }
        }
        if !result.skipped && self.pending[index].review_cuts_off {
            let (request, _) = self.pending[index]
                .review
                .as_ref()
                .expect("review cutoff has a request");
            let response_id = request.response_id.clone();
            let cutoff = request.index;
            self.stop_reviews(&response_id, Some(cutoff));
        }
        if let Some(error) = self.pending[index].error_after_write.take() {
            return Err(error);
        }
        Ok(())
    }
    fn review_completed(
        &mut self,
        completed: crate::realtime::review::Completed,
    ) -> Result<(), Error> {
        let Some(decision) = completed.decision else {
            return Ok(());
        };
        let (decision, error) = match decision {
            Ok(ReviewDecision::Replace(text)) if text.trim().is_empty() => (
                ReviewDecision::Stop,
                Some(Error::new(
                    ErrorKind::Stream,
                    "speech review callback returned blank replacement",
                )),
            ),
            Ok(decision) => (decision, None),
            Err(error) => (ReviewDecision::Stop, Some(error)),
        };
        if self
            .pending
            .iter()
            .filter(|command| !command.finished)
            .count()
            >= 128
        {
            return Err(Error::new(
                ErrorKind::ResourceLimit,
                "too many pending review results",
            ));
        }
        let mut body = json!({"review_id": completed.request.review_id});
        body["action"] = match &decision {
            ReviewDecision::Allow => json!("allow"),
            ReviewDecision::Replace(text) => {
                body["text"] = json!(text);
                json!("replace")
            }
            ReviewDecision::Stop => json!("stop"),
        };
        let mut command = Command::new(Kind::Review, body);
        command.review = Some((completed.request, completed.deadline));
        command.review_cuts_off = !matches!(decision, ReviewDecision::Allow);
        command.deadline = completed.deadline;
        command.admission_deadline = completed.deadline;
        command.error_after_write = error;
        self.pending.push(command);
        Ok(())
    }
    pub(super) fn stop_reviews(&mut self, response_id: &str, index: Option<u64>) {
        self.reviews.stop_after(response_id, index);
        for command in &mut self.pending {
            if command.review.as_ref().is_some_and(|(request, _)| {
                request.response_id == response_id && index.is_none_or(|i| request.index > i)
            }) {
                command.status.store(2, Ordering::Release);
                command.cancelled.cancel();
            }
        }
    }
    pub(super) fn publish(
        &self,
        payload: RealtimeEvent,
        event_id: String,
        request_id: Option<String>,
        server_time_ms: Option<u64>,
    ) -> Result<(), Error> {
        self.events
            .try_send(SessionEvent {
                server_time_ms,
                session_id: self.id.clone(),
                event_id,
                request_id,
                payload,
            })
            .map_err(|error| {
                if let RealtimeEvent::ResponseStarted { response, .. } = error.into_inner().payload
                {
                    self.response_policies
                        .lock()
                        .expect("response policy mutex")
                        .remove(&response);
                }
                Error::new(
                    ErrorKind::ResourceLimit,
                    "realtime event consumer is too slow",
                )
            })
    }
    fn protected(&self, r: &Response) -> bool {
        !r.done
            || r.holds.iter().any(|hold| hold.strong_count() > 0)
            || r.calls.values().any(Option::is_none)
            || self.pending.iter().any(|c| {
                (!c.finished
                    && (c.reference.as_ref() == Some(&r.reference)
                        || c.call
                            .as_ref()
                            .is_some_and(|call| call.response == r.reference)))
                    || (c.accepted.as_ref() == Some(&r.reference)
                        && c.status.load(Ordering::Acquire) != 1)
            })
    }
    pub(super) fn protected_count(&self) -> usize {
        self.responses
            .values()
            .filter(|r| self.protected(r))
            .count()
    }
    pub(super) fn admit_protection(&self, r: &Response) -> Result<(), Error> {
        if !self.protected(r) && self.protected_count() >= 128 {
            return Err(Error::new(
                ErrorKind::ResourceLimit,
                "too many protected realtime responses",
            ));
        }
        Ok(())
    }
    fn admit_command(&self, c: &Command) -> Result<(), Error> {
        if let Some(reference) = c
            .reference
            .as_ref()
            .or(c.call.as_ref().map(|call| &call.response))
        {
            if let Ok(r) = self.response(reference) {
                self.admit_protection(r)?;
            }
        }
        Ok(())
    }
    fn acquire_hold(&mut self, c: &Command, wake: &Arc<Notify>) -> Result<Answer, Error> {
        self.prune_responses()?;
        if c.abandoned() {
            return Err(Error::cancelled());
        }
        let reference = c.reference.as_ref().expect("hold reference");
        let r = self.response(reference)?;
        self.admit_protection(r)?;
        let owner = Arc::new(());
        self.responses
            .get_mut(&reference.response_id)
            .expect("hold response")
            .holds
            .push(Arc::downgrade(&owner));
        Ok(Answer {
            hold: Some(ResponseHold {
                owner: Some(owner),
                wake: wake.clone(),
            }),
            ..Answer::default()
        })
    }
    pub(super) fn prune_responses(&mut self) -> Result<(), Error> {
        let protected = self.protected_count();
        if protected > 128 {
            return Err(Error::new(
                ErrorKind::ResourceLimit,
                "too many protected realtime responses",
            ));
        }
        let mut ordinary = self.responses.len() - protected;
        let mut kept = VecDeque::new();
        while let Some(id) = self.order.pop_front() {
            let r = self.responses.get_mut(&id).expect("response order");
            r.holds.retain(|hold| hold.strong_count() > 0);
            if ordinary > 128 && !self.protected(&self.responses[&id]) {
                self.responses.remove(&id);
                self.evicted_responses.push_back(id);
                if self.evicted_responses.len() > 128 {
                    self.evicted_responses.pop_front();
                }
                ordinary -= 1;
            } else {
                kept.push_back(id);
            }
        }
        self.order = kept;
        Ok(())
    }
    pub(super) fn response(&self, r: &ResponseRef) -> Result<&Response, Error> {
        if r.session_id != self.id {
            return Err(Error::new(
                ErrorKind::Input,
                "reference belongs to another session",
            ));
        }
        self.responses
            .get(&r.response_id)
            .ok_or_else(|| Error::new(ErrorKind::Input, "unknown or expired response reference"))
    }
    /// The digest of the answer Prism acknowledged for a delegation of this
    /// session, if any. A foreign or forgotten reference is an input error.
    fn delegation_answer(&self, d: &DelegationRef) -> Result<Option<[u8; 32]>, Error> {
        if d.session_id != self.id {
            return Err(Error::new(
                ErrorKind::Input,
                "reference belongs to another session",
            ));
        }
        self.delegations
            .answer_digest(&d.delegation_id)
            .ok_or_else(|| Error::new(ErrorKind::Input, "unknown or expired delegation reference"))
    }
    pub(super) fn abandon(&mut self, r: ResponseRef) -> Result<(), Error> {
        let Some(state) = self.responses.get_mut(&r.response_id) else {
            return Ok(());
        };
        if state.abandoned {
            return Ok(());
        }
        state.abandoned = true;
        let done = state.done;
        self.publish(
            RealtimeEvent::ResponseAbandoned {
                response: r.clone(),
            },
            String::new(),
            None,
            None,
        )?;
        if !done {
            if self.pending.len() >= 128 {
                return Err(Error::new(
                    ErrorKind::ResourceLimit,
                    "too many cancellation requests",
                ));
            }
            let mut c = Command::new(Kind::Cancel, json!({"response_id":r.response_id}));
            c.reference = Some(r);
            c.deadline = Instant::now() + self.timeouts.ready;
            c.admission_deadline = c.deadline;
            self.pending.push(c)
        }
        Ok(())
    }
    fn advance(&mut self, writes: &mpsc::Sender<Write>) -> Result<(), Error> {
        // Keep accepted results until the future has received them or its drop guard fires.
        self.pending.retain(|c| {
            !c.finished || (c.accepted.is_some() && c.status.load(Ordering::Acquire) != 1)
        });
        let mut i = 0;
        while i < self.pending.len() {
            if self.pending[i]
                .review
                .as_ref()
                .is_some_and(|(_, deadline)| Instant::now() >= *deadline)
            {
                if !self.pending[i].submitted {
                    if let Some(error) = self.pending[i].error_after_write.take() {
                        return Err(error);
                    }
                }
                self.pending[i].status.store(2, Ordering::Release);
                self.pending[i].cancelled.cancel();
            }
            if self.pending[i].abandoned() {
                if let Some(r) = self.pending[i].accepted.take() {
                    self.abandon(r)?
                }
                if !self.pending[i].submitted {
                    if let Some(error) = self.pending[i].error_after_write.take() {
                        return Err(error);
                    }
                    self.pending[i].finish(Err(Error::new(
                        ErrorKind::Cancelled,
                        "operation cancelled before submission",
                    )))
                }
            }
            if self.pending[i].finished {
                i += 1;
                continue;
            }
            if Instant::now() >= self.pending[i].deadline {
                if self.pending[i].submitted {
                    return Err(Error::new(
                        ErrorKind::Timeout,
                        "realtime request timed out; outcome unknown",
                    ));
                }
                self.pending[i].finish(Err(Error::new(
                    ErrorKind::Timeout,
                    "realtime admission timed out",
                )));
                i += 1;
                continue;
            }
            // One active write at a time, while reads and acknowledgments keep progressing.
            if self.pending[i].submitted
                || self
                    .pending
                    .iter()
                    .any(|c| c.submitted && !c.written && !c.finished)
            {
                i += 1;
                continue;
            }
            let mut c = self.pending.remove(i);
            let prepared = self.prepare(&mut c);
            match prepared {
                Err(e) => c.finish(Err(e)),
                Ok(true) => {}
                Ok(false) if !c.finished => {
                    if writes
                        .try_send(Write {
                            id: c.id,
                            frames: c.frames.clone(),
                            status: c.status.clone(),
                            cancelled: c.cancelled.clone(),
                            audio: c.kind == Kind::Audio,
                        })
                        .is_err()
                    {
                        self.pending.insert(i, c);
                        i += 1;
                        continue;
                    }
                    // Retain tracking from writer handoff. There is no await
                    // before this command is reinserted, so incoming events and
                    // cancellation cannot observe a partially registered request.
                    // Only a writer-confirmed skip can undo this reservation.
                    c.submitted = true;
                    c.epoch = self.epoch;
                    c.deadline = Instant::now() + self.timeouts.request;
                    if matches!(c.kind, Kind::Text | Kind::Reply) {
                        self.ready = false
                    }
                    if c.kind == Kind::Continue {
                        self.responses
                            .get_mut(&c.reference.as_ref().expect("parent").response_id)
                            .expect("parent state")
                            .continued = true
                    }
                }
                _ => {}
            }
            self.pending.insert(i, c);
            i += 1;
        }
        self.prune_responses()
    }
    fn prepare(&mut self, c: &mut Command) -> Result<bool, Error> {
        if self.pending.iter().any(|p| {
            !p.finished
                && p.submitted
                && (p.kind == c.kind || (audio_ordered(p.kind) && audio_ordered(c.kind)))
                && (audio_ordered(c.kind)
                    || matches!(c.kind, Kind::Tool | Kind::Truncate | Kind::Cancel))
        }) {
            return Ok(true);
        }
        let wire = match c.kind {
            Kind::Hold => unreachable!("holds are admitted without a wire command"),
            Kind::Text | Kind::Reply => {
                if let Some(call) = &c.call {
                    let r = self.response(&call.response)?;
                    if !matches!(r.calls.get(&call.call_id), Some(Some(_))) {
                        return Err(Error::new(
                            ErrorKind::Input,
                            "record the tool result before requesting its report",
                        ));
                    }
                }
                if !self.ready {
                    return Ok(true);
                }
                c.expected = "response.started";
                "response.create"
            }
            Kind::Tool => {
                let answers = c.answers.as_ref().expect("answered call");
                let recorded = match answers {
                    AnsweredCall::Tool(call) => *self
                        .response(&call.response)?
                        .calls
                        .get(&call.call_id)
                        .ok_or_else(|| Error::new(ErrorKind::Input, "unknown tool call"))?,
                    AnsweredCall::Delegation(delegation) => self.delegation_answer(delegation)?,
                };
                // Prism keeps the first result: the same one again sends nothing.
                if let Some(recorded) = recorded {
                    if Some(recorded) != c.digest {
                        return Err(Error::new(
                            ErrorKind::Input,
                            "a recorded tool result cannot change",
                        ));
                    }
                    c.finish(Ok(Answer::default()));
                    return Ok(false);
                }
                c.expected = "tool.result.created";
                c.target = answers.call_id().to_owned();
                "conversation.item.create"
            }
            Kind::Continue | Kind::Cancel | Kind::Truncate | Kind::Drain => {
                let r = self.response(c.reference.as_ref().expect("reference"))?;
                match c.kind {
                    Kind::Continue => {
                        if self.latest != r.reference.response_id || r.continued {
                            return Err(Error::new(
                                ErrorKind::Input,
                                "tool round is superseded or already continued",
                            ));
                        }
                        if !r.done {
                            return Ok(true);
                        }
                        if r.calls.is_empty() {
                            return Err(Error::new(ErrorKind::Input, "response has no tool calls"));
                        }
                        if r.calls.values().any(Option::is_none) {
                            return Ok(true);
                        }
                        c.expected = "response.started";
                        "response.create"
                    }
                    Kind::Cancel => {
                        if r.done {
                            c.finish(Ok(Answer::default()));
                            return Ok(false);
                        }
                        c.expected = "response.ended";
                        c.target = r.reference.response_id.clone();
                        "response.cancel"
                    }
                    Kind::Truncate => {
                        let output = c.output.as_ref().expect("output");
                        if !r.outputs.contains(output) {
                            return Err(Error::new(ErrorKind::Input, "unknown output reference"));
                        }
                        c.expected = "item.truncated";
                        c.target = output.item_id.clone();
                        "conversation.item.truncate"
                    }
                    Kind::Drain => {
                        if !r.done {
                            return Ok(true);
                        }
                        let Some(token) = &r.token else {
                            c.finish(Ok(Answer::default()));
                            return Ok(false);
                        };
                        c.body["drain_token"] = json!(token);
                        "prism.playback.drained"
                    }
                    _ => unreachable!(),
                }
            }
            Kind::HistoryGet => {
                c.expected = "history.listed";
                "prism.conversation.get"
            }
            Kind::HistoryDelete => {
                c.expected = "item.deleted";
                "conversation.item.delete"
            }
            Kind::HistoryResult => {
                c.expected = "tool.result.created";
                "conversation.item.create"
            }
            Kind::History => {
                c.expected = "item.created";
                "conversation.item.create"
            }
            Kind::Update | Kind::Labels => {
                c.expected = "session.updated";
                "session.update"
            }
            Kind::Clear => {
                c.expected = "audio.cleared";
                "input_audio_buffer.clear"
            }
            Kind::Audio => "input_audio_buffer.append",
            Kind::Start => "prism.input_audio_buffer.start",
            Kind::Commit => {
                // With client-ended turns, only a commit commits a turn. With turn
                // detection, a commit just after Prism ended the turn gets no answer.
                if self.client_ends_turns() {
                    c.expected = "input.committed";
                }
                "input_audio_buffer.commit"
            }
            Kind::Review => "prism.review.result",
        };
        if c.kind == Kind::Cancel {
            self.stop_reviews(&c.target, None);
        }
        if c.id != 0 {
            return Ok(false);
        }
        self.sequence += 1;
        c.id = self.sequence;
        if c.kind == Kind::Audio {
            let a = c.audio.as_ref().expect("audio");
            let data = match self.audio_format {
                RealtimeAudioFormat::Pcm16 => {
                    let mut converter = match &self.converter {
                        Some((f, v)) if *f == a.format => v.clone(),
                        _ => InputAudio::new(a.format),
                    };
                    let mut data = vec![];
                    for bytes in a.data.chunks(SOURCE_BYTES) {
                        data.extend(converter.feed(bytes))
                    }
                    c.converter = Some((a.format, converter));
                    data.into()
                }
                // Prism takes mu-law as the caller sends it.
                RealtimeAudioFormat::Mulaw => a.data.clone(),
            };
            for chunk in data.chunks(self.audio_format.append_bytes()) {
                c.frames.push(json!({"type":wire,"event_id":format!("evt_{}",c.id),"audio":STANDARD.encode(chunk)}).to_string())
            }
        } else {
            c.body["type"] = json!(wire);
            c.body["event_id"] = json!(format!("evt_{}", c.id));
            c.frames.push(c.body.to_string())
        }
        Ok(false)
    }
}

#[cfg(test)]
#[path = "tests/submission.rs"]
mod submission_tests;

impl Worker {
    fn client_ends_turns(&self) -> bool {
        self.info
            .lock()
            .expect("session info mutex")
            .as_ref()
            .is_some_and(|info| info.client_ends_turns)
    }
}

/// The commands that reach Prism in the order the caller sent them, so a turn's
/// start and end fall where the caller put them in its audio.
fn audio_ordered(kind: Kind) -> bool {
    matches!(kind, Kind::Audio | Kind::Clear | Kind::Start | Kind::Commit)
}
