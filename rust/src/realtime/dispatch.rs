// SPDX-License-Identifier: Apache-2.0
// Private session state transitions; see NOTICE-PRISM.
use super::*;

impl Worker {
    pub(super) fn complete(&mut self, i: usize, e: Wire) -> Result<(), Error> {
        let c = &mut self.pending[i];
        if c.expected != e.kind {
            return Err(failure("unexpected request acknowledgment"));
        }
        let mut answer = Answer::default();
        if let Some(RealtimeEvent::ResponseStarted { response, .. }) = &e.payload {
            c.accepted = Some(response.clone());
            answer.response = Some(response.clone())
        }
        match c.kind {
            Kind::HistoryGet => answer.history = e.history,
            Kind::HistoryDelete => {
                if c.target != e.target {
                    return Err(failure("deletion acknowledgment names another item"));
                }
            }
            Kind::History | Kind::HistoryResult => {
                let id = e
                    .created_id
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| failure("history acknowledgment has no item ID"))?;
                if let Some(want) = c.body["item"]["id"].as_str() {
                    if want != id {
                        return Err(failure("history acknowledgment names another item"));
                    }
                }
                if c.kind == Kind::HistoryResult {
                    if c.target != e.target {
                        return Err(failure("result acknowledgment names another call"));
                    }
                    for response in self.responses.values_mut() {
                        if matches!(response.calls.get(&c.target), Some(None)) {
                            response.calls.insert(c.target.clone(), c.digest);
                        }
                    }
                }
                answer.item = Some(ItemRef {
                    session_id: self.id.clone(),
                    item_id: id,
                });
            }
            Kind::Tool => {
                if e.target != c.target {
                    return Err(failure("tool acknowledgment names another call"));
                }
                match c.answers.as_ref().expect("answered call") {
                    AnsweredCall::Tool(call) => {
                        self.responses
                            .get_mut(&call.response.response_id)
                            .expect("tool response")
                            .calls
                            .insert(c.target.clone(), c.digest);
                    }
                    AnsweredCall::Delegation(delegation) => self
                        .delegations
                        .answered(&delegation.delegation_id, c.digest.expect("answer digest")),
                }
            }
            Kind::Clear => self.converter = None,
            Kind::Update | Kind::Labels => {
                let mut info = e.info.ok_or_else(|| failure("missing session view"))?;
                if info.version.is_none() {
                    info.version = self
                        .info
                        .lock()
                        .expect("session info mutex")
                        .as_ref()
                        .and_then(|previous| previous.version.clone());
                }
                info.session_id = self.id.clone();
                // Only the first update decides this, so a later view cannot undo it.
                info.client_ends_turns |= self
                    .info
                    .lock()
                    .expect("session info mutex")
                    .as_ref()
                    .is_some_and(|previous| previous.client_ends_turns);
                if !e.interrupt_known {
                    info.interrupt_on_speech = c.body["session"]["turn_detection"]
                        ["interrupt_response"]
                        .as_bool()
                        .unwrap_or(self.interrupt)
                }
                self.interrupt = info.interrupt_on_speech;
                self.interrupt_policies
                    .record(info.settings_revision, self.interrupt);
                *self.info.lock().expect("session info mutex") = Some(info.clone());
                answer.info = Some(info.clone());
                if let Some(tx) = self.initialized.take() {
                    let _ = tx.send(Ok(info));
                }
            }
            _ => {}
        }
        let abandoned = if c.abandoned() {
            c.accepted.take()
        } else {
            None
        };
        c.finish(Ok(answer));
        if let Some(r) = abandoned {
            self.abandon(r)?
        }
        Ok(())
    }
    pub(super) fn dispatch(&mut self, mut e: Wire) -> Result<(), Error> {
        if let Some(request) = e.review.take() {
            return self.reviews.start(request);
        }
        let mut matched = vec![];
        for (i, c) in self.pending.iter_mut().enumerate() {
            if c.finished || !c.submitted {
                continue;
            }
            let mut matching = e.request_id.as_deref() == Some(&format!("evt_{}", c.id));
            if c.kind == Kind::Clear && e.kind == "audio.cleared" {
                matching = true
            }
            // Commits wait for one another, so at most one waits for this answer.
            if c.kind == Kind::Commit && !c.expected.is_empty() && e.kind == "input.committed" {
                matching = true
            }
            if c.kind == Kind::Truncate
                && e.kind == "item.truncated"
                && e.target == c.target
                && e.index == 0
            {
                matching = true
            }
            if let Some(RealtimeEvent::ResponseEnded { response, .. }) = &e.payload {
                if c.kind == Kind::Cancel && response.response_id == c.target {
                    matching = true
                }
            }
            if matching && e.kind != "error" {
                if c.kind == Kind::Text && e.kind == "item.created" {
                    c.item_id = e.target.clone();
                    continue;
                }
                if c.expected != e.kind {
                    return Err(failure("unexpected request acknowledgment"));
                }
                if c.kind == Kind::Tool && c.target != e.target {
                    return Err(failure("tool acknowledgment names another call"));
                }
                matched.push(i)
            }
        }
        // An acknowledgment can arrive before the transport confirms its write.
        // Capture accepted policy before a subsequent response is dispatched.
        if e.kind == "session.updated" {
            if let Some(&i) = matched.first() {
                let info = e
                    .info
                    .as_mut()
                    .ok_or_else(|| failure("missing session view"))?;
                if !e.interrupt_known {
                    info.interrupt_on_speech = self.pending[i].body["session"]["turn_detection"]
                        ["interrupt_response"]
                        .as_bool()
                        .unwrap_or(self.interrupt);
                }
                self.interrupt = info.interrupt_on_speech;
                self.interrupt_policies
                    .record(info.settings_revision, self.interrupt);
                e.interrupt_known = true;
            }
        }
        if let Some(p) = &e.payload {
            use RealtimeEvent::*;
            match p {
                InputReady => {
                    self.epoch += 1;
                    self.ready = true
                }
                SpeechStarted { .. } => {
                    self.epoch += 1;
                    self.ready = false;
                    self.latest.clear()
                }
                ResponseStarted {
                    response,
                    settings_revision,
                    cause,
                    ..
                } => {
                    // Prism keeps speaking a greeting or a reply that is not
                    // interruptible, so playback must not cut it either. The
                    // request decides before any settings revision does.
                    let uninterruptible = matched
                        .iter()
                        .any(|&i| self.pending[i].body["response"]["interruptible"] == false);
                    let on_speech = if uninterruptible
                        || (cause == "greeting" && !self.greeting_interruptible)
                    {
                        OnSpeech::Protected
                    } else if self
                        .interrupt_policies
                        .resolve(*settings_revision, self.interrupt)?
                    {
                        OnSpeech::Cut
                    } else {
                        OnSpeech::PlayOn
                    };
                    self.epoch += 1;
                    let id = &response.response_id;
                    if self.responses.contains_key(id) || self.evicted_responses.contains(id) {
                        return Err(failure("duplicate response.created"));
                    }
                    if self.protected_count() >= 128 {
                        return Err(Error::new(
                            ErrorKind::ResourceLimit,
                            "too many protected realtime responses",
                        ));
                    }
                    self.order.push_back(id.clone());
                    self.response_policies
                        .lock()
                        .expect("response policy mutex")
                        .insert(response.clone(), on_speech);
                    self.responses.insert(
                        id.clone(),
                        Response {
                            holds: vec![],
                            reference: response.clone(),
                            done: false,
                            continued: false,
                            abandoned: false,
                            token: None,
                            calls: HashMap::new(),
                            outputs: HashSet::new(),
                        },
                    );
                    self.latest = id.clone();
                    self.ready = false;
                }
                ResponseEnded { response, .. } => {
                    self.stop_reviews(&response.response_id, None);
                    let Some(r) = self.responses.get_mut(&response.response_id) else {
                        return if self.evicted_responses.contains(&response.response_id) {
                            Ok(())
                        } else {
                            Err(failure("event refers to an unknown response"))
                        };
                    };
                    if r.done {
                        return Ok(());
                    }
                    r.done = true;
                    r.token = e.token.clone()
                }
                ToolCall { call, .. } => {
                    let r = self
                        .responses
                        .get(&call.response.response_id)
                        .ok_or_else(|| failure("unknown tool response"))?;
                    if r.calls.contains_key(&call.call_id) {
                        return Ok(());
                    }
                    if self
                        .responses
                        .values()
                        .any(|r| r.calls.contains_key(&call.call_id))
                    {
                        return Err(failure("tool call ID reused"));
                    }
                    self.admit_protection(r)?;
                    let r = self
                        .responses
                        .get_mut(&call.response.response_id)
                        .expect("tool response");
                    if r.calls.len() >= 128 {
                        return Err(Error::new(ErrorKind::ResourceLimit, "too many tool calls"));
                    }
                    r.calls.insert(call.call_id.clone(), None);
                }
                DelegationStarted { delegation, .. } => {
                    self.delegations.start(&delegation.delegation_id)?
                }
                DelegationEnded { delegation, .. } => {
                    self.delegations.end(&delegation.delegation_id)
                }
                MessageStarted { output } => {
                    let r = self
                        .responses
                        .get_mut(&output.response.response_id)
                        .ok_or_else(|| failure("unknown output response"))?;
                    if r.outputs.len() >= 128 {
                        return Err(Error::new(ErrorKind::ResourceLimit, "too many outputs"));
                    }
                    r.outputs.insert(output.clone());
                }
                TextDelta { output, .. }
                | TextDone { output, .. }
                | AudioDelta { output, .. }
                | AudioDone { output } => {
                    if !self.responses.contains_key(&output.response.response_id) {
                        return Err(failure("unknown response"));
                    }
                }
                Fault(f) => {
                    if f.scope == "session" {
                        return Err(protocol::fault_error(f.clone()));
                    }
                    let busy = f.scope == "event"
                        && [
                            "typed_turn_busy",
                            "instructions_busy",
                            "proactive_unavailable",
                            "conversation_already_has_active_response",
                        ]
                        .contains(&f.code.as_str());
                    if busy {
                        self.ready = false
                    }
                    for c in &mut self.pending {
                        if c.finished {
                            continue;
                        }
                        // Prism refuses a commit over its pending audio budget
                        // without naming it.
                        let overflow = f.code == "pending_speech_overflow"
                            && f.request_id.is_none()
                            && c.submitted
                            && c.kind == Kind::Commit
                            && !c.expected.is_empty();
                        if (c.submitted
                            && f.request_id.as_deref() == Some(&format!("evt_{}", c.id)))
                            || overflow
                            || (f.code == "typed_turn_superseded"
                                && f.item_id
                                    .as_ref()
                                    .is_some_and(|s| !s.is_empty() && s == &c.item_id))
                        {
                            if let Some(error) = c.error_after_write.take() {
                                return Err(error);
                            }
                            if busy && matches!(c.kind, Kind::Text | Kind::Reply) && !c.abandoned()
                            {
                                c.id = 0;
                                c.frames.clear();
                                c.submitted = false;
                                c.written = false;
                                c.deadline = c.admission_deadline
                            } else {
                                // Validation consumed no turn. Preserve any newer
                                // speech, response, or readiness transition.
                                if matches!(c.kind, Kind::Text | Kind::Reply)
                                    && f.scope == "event"
                                    && matches!(
                                        f.code.as_str(),
                                        "invalid_typed_input" | "invalid_instruction"
                                    )
                                    && c.epoch == self.epoch
                                {
                                    self.ready = true;
                                }
                                if c.kind == Kind::Continue
                                    && f.code == "tool_continuation_not_ready"
                                {
                                    if let Some(r) = c
                                        .reference
                                        .as_ref()
                                        .and_then(|r| self.responses.get_mut(&r.response_id))
                                    {
                                        r.continued = false
                                    }
                                }
                                if c.kind == Kind::Update && self.initialized.is_some() {
                                    return Err(protocol::fault_error(f.clone()));
                                }
                                c.finish(Err(protocol::fault_error(f.clone())))
                            }
                        }
                    }
                }
                _ => {}
            }
            if let RealtimeEvent::ResponseEnded { response, .. } = p {
                if let Some(usage) = &e.usage {
                    self.publish(
                        RealtimeEvent::ResponseUsageRecorded {
                            response: response.clone(),
                            usage: usage.clone(),
                        },
                        String::new(),
                        e.request_id.clone(),
                        None,
                    )?;
                }
            }
            self.publish(
                p.clone(),
                e.event_id.clone(),
                e.request_id.clone(),
                e.server_time_ms,
            )?;
            if let RealtimeEvent::ResponseStarted { response, .. } = p {
                if let Some(item_id) = &e.instruction_item_id {
                    self.publish(
                        RealtimeEvent::ResponseInstructionSaved {
                            response: response.clone(),
                            item_id: item_id.clone(),
                        },
                        String::new(),
                        e.request_id.clone(),
                        None,
                    )?;
                }
            }
        }
        // Only uncorrelated controls can match several waiters; they are serialized.
        if let Some(&i) = matched.first() {
            if self.pending[i].written {
                self.complete(i, e)?
            } else {
                if let Some(RealtimeEvent::ResponseStarted { response, .. }) = &e.payload {
                    self.pending[i].accepted = Some(response.clone())
                }
                self.pending[i].ack = Some(e)
            }
        }
        self.prune_responses()
    }
}
