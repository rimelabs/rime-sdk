// SPDX-License-Identifier: Apache-2.0
// Prism protocol behavior adapted from the existing SDKs; see NOTICE-PRISM.
package rime

import (
	"context"
	"crypto/sha256"
	"encoding/base64"
	"errors"
	"fmt"
	"io"
	"maps"
	"math"
	"slices"
	"sync"
	"sync/atomic"
	"time"
)

var errRealtimeClosed = errors.New("realtime session closed")

const rtInterruptionPolicyLimit = 128
const rtEvictedResponseLimit = 128

type rtInterruptionPolicy struct {
	revision  uint64
	interrupt bool
	unknown   bool
}

func realtimeClosedError() error {
	return &Error{Kind: ErrCancelled, Message: "realtime session closed", Cause: errRealtimeClosed}
}

// RealtimeSession owns one Prism connection. Consume Recv concurrently with requests.
// Close waits for the worker and both socket operations. The session retains 128
// ordinary and 128 protected responses without audio. Active generation, unresolved
// tools, holds and pending operations protect metadata. Overflow fails explicitly.
type RealtimeSession struct {
	review               *Review
	reviewTasks          sync.WaitGroup
	reviewResults        chan rtReviewResult
	normalClose          atomic.Bool
	op                   *operation
	timeouts             RealtimeTimeouts
	commands             chan *rtCommand
	wake                 chan struct{}
	events               chan SessionEvent
	initialized          chan error
	done                 chan struct{}
	receiving            atomic.Bool
	mu                   sync.Mutex
	info                 SessionInfo
	interruptionPolicies []rtInterruptionPolicy
	lastSettingsRevision *uint64
	terminal             error

	// uninterruptibleGreeting is true when the caller's speech must not cut the
	// greeting: Prism keeps speaking it, so playback must too.
	uninterruptibleGreeting bool
	// audioFormat is the connect option, fixed for the session.
	audioFormat RealtimeAudioFormat
}

// audio says how this session sends and reads audio. Connect refused any
// format without a codec.
func (s *RealtimeSession) audio() rtAudioCodec {
	codec, _ := s.audioFormat.codec()
	return codec
}

// ResponseHold retains response metadata. Call Release when the owner is done.
// Multiple holds share one protected slot. A hold sends no protocol messages.
// Do not copy a ResponseHold; use the returned pointer.
type ResponseHold struct {
	released atomic.Bool
	wake     chan struct{}
}

// Release is idempotent, safe after close, and never waits for command queue space.
func (h *ResponseHold) Release() {
	if h == nil || h.released.Swap(true) {
		return
	}
	select {
	case h.wake <- struct{}{}:
	default:
	}
}

// HoldResponse protects metadata until Release or session close. Local capacity
// refusal leaves the session usable. Use defer hold.Release() after success.
func (s *RealtimeSession) HoldResponse(ctx context.Context, ref ResponseRef) (*ResponseHold, error) {
	hold := &ResponseHold{wake: s.wake}
	_, err := s.invoke(ctx, &rtCommand{kind: "hold", ref: ref, hold: hold})
	if err != nil {
		hold.Release()
		return nil, err
	}
	return hold, nil
}

type rtResult struct {
	history []HistoryItem
	info    SessionInfo
	ref     ResponseRef
	item    ItemRef
	err     error
}
type rtCommand struct {
	review *rtReviewState
	// A successful review write cancels higher-index chunks when true.
	reviewCutsOff                 bool
	reviewFailure                 error
	hold                          *ResponseHold
	epoch                         uint64
	finished                      bool
	delivered                     atomic.Bool
	converter                     *pcmInput
	admissionDeadline             time.Time
	ctx                           context.Context
	kind                          string
	body                          rtObject
	ref                           ResponseRef
	call                          ToolCallRef
	output                        OutputRef
	audio                         AudioChunk
	report                        PlaybackFinished
	result                        chan rtResult
	stop                          func() bool
	deadline                      time.Time
	id, expected, target, itemID  string
	frames                        [][]byte
	submitted, written, abandoned bool
	accepted                      *ResponseRef
	ack                           *rtWire
	digest                        [32]byte
	// uninterruptible marks a reply request with interruptible false.
	uninterruptible bool
	// delegation is the delegation a function_call_output answers; nil when it
	// answers the tool call in call.
	delegation *DelegationRef
}
type rtResponse struct {
	holds                      []*ResponseHold
	ref                        ResponseRef
	done, continued, abandoned bool
	token                      string
	calls                      map[string]*[32]byte
	outputs                    map[OutputRef]bool
}
type rtWorker struct {
	version           *string
	reviews           map[string]*rtReviewState
	reviewOrder       []string
	reviewRunning     int
	epoch             uint64
	initialized       bool
	interrupt         bool
	s                 *RealtimeSession
	pending           []*rtCommand
	responses         map[string]*rtResponse
	delegations       rtDelegations
	order             []string
	evicted           []string
	ready             bool
	latest, sessionID string
	converter         *pcmInput
	sequence          uint64
	writeBusy         bool
}

func newRealtimeSession(op *operation, t RealtimeTimeouts) *RealtimeSession {
	return &RealtimeSession{op: op, timeouts: t, commands: make(chan *rtCommand, 128), wake: make(chan struct{}, 1), events: make(chan SessionEvent, 256), initialized: make(chan error, 1), done: make(chan struct{}), reviewResults: make(chan rtReviewResult, rtReviewConcurrency)}
}

// Info returns an independent copy of the effective settings.
func (s *RealtimeSession) Info() SessionInfo {
	s.mu.Lock()
	defer s.mu.Unlock()
	return cloneSessionInfo(s.info)
}

// setInfo records only policy changes, so ordinary prompt and tool updates do
// not discard settings needed by a reply prepared before an acknowledgment.
func (s *RealtimeSession) setInfo(info SessionInfo) {
	s.mu.Lock()
	defer s.mu.Unlock()
	policies := s.interruptionPolicies
	if info.SettingsRevision != nil {
		latest := *info.SettingsRevision
		s.lastSettingsRevision = &latest
	}
	var next *rtInterruptionPolicy
	if len(policies) == 0 {
		revision := uint64(0)
		if info.SettingsRevision != nil {
			revision = *info.SettingsRevision
		}
		next = &rtInterruptionPolicy{revision: revision, interrupt: info.InterruptOnSpeech}
	} else if info.SettingsRevision == nil {
		if s.info.InterruptOnSpeech != info.InterruptOnSpeech && !policies[len(policies)-1].unknown {
			// The change happened after the last published acknowledgment, but
			// its precise revision is unknown. Do not apply an older policy there.
			revision := uint64(0)
			if s.lastSettingsRevision != nil {
				revision = *s.lastSettingsRevision + 1
			}
			next = &rtInterruptionPolicy{revision: revision, unknown: true}
		}
	} else if policies[len(policies)-1].unknown || policies[len(policies)-1].interrupt != info.InterruptOnSpeech {
		next = &rtInterruptionPolicy{revision: *info.SettingsRevision, interrupt: info.InterruptOnSpeech}
	}
	if next != nil {
		policies = append(policies, *next)
		if len(policies) > rtInterruptionPolicyLimit {
			copy(policies, policies[len(policies)-rtInterruptionPolicyLimit:])
			policies = policies[:rtInterruptionPolicyLimit]
		}
		s.interruptionPolicies = policies
	}
	s.info = info
}

func (s *RealtimeSession) interruptionPolicy(revision *uint64) (bool, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if revision == nil || len(s.interruptionPolicies) == 0 {
		return s.info.InterruptOnSpeech, nil
	}
	for i := len(s.interruptionPolicies) - 1; i >= 0; i-- {
		policy := s.interruptionPolicies[i]
		if policy.revision <= *revision {
			if policy.unknown {
				return false, failure(ErrResourceLimit, "reply interruption policy has an unknown settings revision")
			}
			return policy.interrupt, nil
		}
	}
	return false, failure(ErrResourceLimit, "reply settings revision is older than retained interruption policies")
}

func cloneSessionInfo(info SessionInfo) SessionInfo {
	v := info
	if v.Speed != nil {
		n := *v.Speed
		v.Speed = &n
	}
	if v.ReasoningEffort != nil {
		effort := *v.ReasoningEffort
		v.ReasoningEffort = &effort
	}
	if v.Version != nil {
		text := *v.Version
		v.Version = &text
	}
	if v.Review != nil {
		settings := *v.Review
		v.Review = &settings
	}
	if v.Greeting != nil {
		greeting := *v.Greeting
		if greeting.Interruptible != nil {
			b := *greeting.Interruptible
			greeting.Interruptible = &b
		}
		v.Greeting = &greeting
	}
	if v.SilencePrompts != nil {
		prompts := *v.SilencePrompts
		prompts.Prompts = slices.Clone(prompts.Prompts)
		v.SilencePrompts = &prompts
	}
	if v.EndOfTurnMinSilenceMS != nil {
		n := *v.EndOfTurnMinSilenceMS
		v.EndOfTurnMinSilenceMS = &n
	}
	if v.InterruptMinWords != nil {
		n := *v.InterruptMinWords
		v.InterruptMinWords = &n
	}
	v.InterruptPhrases = slices.Clone(v.InterruptPhrases)
	v.AcknowledgmentPhrases = slices.Clone(v.AcknowledgmentPhrases)
	v.ContextTerms = slices.Clone(v.ContextTerms)
	v.CustomLexicon = slices.Clone(v.CustomLexicon)
	if d, ok := v.Delegation.(*ClientDelegation); ok && d != nil {
		delegation := *d
		if delegation.Filler != nil {
			filler := *delegation.Filler
			delegation.Filler = &filler
		}
		v.Delegation = &delegation
	}
	if v.Truncation != nil {
		t := *v.Truncation
		v.Truncation = &t
	}
	if v.SettingsRevision != nil {
		n := *v.SettingsRevision
		v.SettingsRevision = &n
	}
	if v.Eagerness != nil {
		x := *v.Eagerness
		v.Eagerness = &x
	}
	if v.EndOfTurnTimeoutMS != nil {
		x := *v.EndOfTurnTimeoutMS
		v.EndOfTurnTimeoutMS = &x
	}
	if v.ToolResultTimeoutS != nil {
		x := *v.ToolResultTimeoutS
		v.ToolResultTimeoutS = &x
	}
	if v.ToolContinuationTimeoutS != nil {
		x := *v.ToolContinuationTimeoutS
		v.ToolContinuationTimeoutS = &x
	}
	if v.RequestID != nil {
		x := *v.RequestID
		v.RequestID = &x
	}
	if v.Language != nil {
		x := *v.Language
		v.Language = &x
	}
	v.ResponseMetadata = maps.Clone(v.ResponseMetadata)
	return v
}
func (s *RealtimeSession) failure() error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.terminal != nil {
		return s.terminal
	}
	return realtimeClosedError()
}

// Close stops the connection and waits for cleanup. It is safe to repeat.
func (s *RealtimeSession) Close() error {
	s.normalClose.Store(true)
	s.op.cancel(context.Canceled)
	<-s.done
	return nil
}

// Recv permits one active consumer. Normal explicit closure returns io.EOF.
// Terminal failures take precedence over queued events and remain available to operations.
func (s *RealtimeSession) Recv(ctx context.Context) (SessionEvent, error) {
	if ctx == nil {
		return SessionEvent{}, failure(ErrInput, "context must not be nil")
	}
	if !s.receiving.CompareAndSwap(false, true) {
		return SessionEvent{}, failure(ErrInput, "only one event consumer is allowed")
	}
	defer s.receiving.Store(false)
	if ctx.Err() != nil {
		return SessionEvent{}, operationError(context.Cause(ctx), "")
	}
	select {
	case <-s.done:
		s.mu.Lock()
		err := s.terminal
		s.mu.Unlock()
		if err != nil {
			return SessionEvent{}, err
		}
	default:
	}
	select {
	case e, ok := <-s.events:
		if ok {
			s.mu.Lock()
			err := s.terminal
			s.mu.Unlock()
			if err != nil {
				return SessionEvent{}, err
			}
			return e, nil
		}
		s.mu.Lock()
		err := s.terminal
		s.mu.Unlock()
		if err != nil {
			return SessionEvent{}, err
		}
		return SessionEvent{}, io.EOF
	case <-ctx.Done():
		return SessionEvent{}, operationError(context.Cause(ctx), "")
	}
}
func (s *RealtimeSession) invoke(ctx context.Context, c *rtCommand) (rtResult, error) {
	if ctx == nil {
		return rtResult{}, failure(ErrInput, "context must not be nil")
	}
	if ctx.Err() != nil {
		return rtResult{}, operationError(context.Cause(ctx), "")
	}
	c.ctx = ctx
	c.result = make(chan rtResult, 1)
	result := c.result
	c.deadline = time.Now().Add(s.timeouts.Ready)
	c.admissionDeadline = c.deadline
	c.stop = context.AfterFunc(ctx, func() {
		select {
		case s.wake <- struct{}{}:
		default:
		}
	})
	select {
	case <-s.done:
		c.stop()
		if ctx.Err() != nil {
			return rtResult{}, operationError(context.Cause(ctx), "")
		}
		return rtResult{}, s.failure()
	default:
	}
	select {
	case s.commands <- c:
	default:
		c.stop()
		return rtResult{}, failure(ErrResourceLimit, "too many realtime operations")
	}
	select {
	case r := <-result:
		if ctx.Err() != nil {
			select {
			case s.wake <- struct{}{}:
			default:
			}
			return rtResult{}, operationError(context.Cause(ctx), "")
		}
		c.delivered.Store(true)
		select {
		case s.wake <- struct{}{}:
		default:
		}
		return r, r.err
	case <-ctx.Done():
		return rtResult{}, operationError(context.Cause(ctx), "")
	case <-s.done:
		if ctx.Err() != nil {
			return rtResult{}, operationError(context.Cause(ctx), "")
		}
		return rtResult{}, s.failure()
	}
}

// Update applies supplied settings and waits for the server acknowledgment.
// Replies already started keep their settings. Cancellation after submission
// does not undo an accepted update.
func (s *RealtimeSession) Update(ctx context.Context, options RealtimeUpdateOptions) (SessionInfo, error) {
	if s.Info().ClientEndsTurns && (options.TurnDetection != nil || options.InterruptOnSpeech != nil) {
		return SessionInfo{}, failure(ErrInput, "turn settings do not apply with ClientEndsTurns")
	}
	settings, err := rtPatch(options)
	if err != nil {
		return SessionInfo{}, err
	}
	result, err := s.invoke(ctx, &rtCommand{kind: "update", body: rtObject{"session": settings}})
	return result.info, err
}

// SendText waits for admission and requests a reply to a typed user turn.
func (s *RealtimeSession) SendText(ctx context.Context, text string) (ResponseRef, error) {
	return s.SendTextWithOptions(ctx, text, ReplyRequestOptions{})
}

// SendTextWithOptions requests a typed reply with labels for this request.
func (s *RealtimeSession) SendTextWithOptions(ctx context.Context, text string, options ReplyRequestOptions) (ResponseRef, error) {
	if e := rtInputText(text); e != nil {
		return ResponseRef{}, e
	}
	metadata, err := rtRequestMetadata(options.Metadata, rtObject{"prism_cause": "user_text"})
	if err != nil {
		return ResponseRef{}, err
	}
	r, e := s.invoke(ctx, &rtCommand{kind: "text", body: rtObject{"response": rtObject{"prism_input_text": text, "metadata": metadata}}})
	return r.ref, e
}

// AddMessage adds history without requesting a response.
func (s *RealtimeSession) AddMessage(ctx context.Context, role, text string) (ItemRef, error) {
	if role != "user" && role != "assistant" {
		return ItemRef{}, failure(ErrInput, "history role must be user or assistant")
	}
	if e := rtInputText(text); e != nil {
		return ItemRef{}, e
	}
	return s.CreateItem(ctx, HistoryItem{Type: HistoryMessage, Role: role, Text: text}, "")
}
func (s *RealtimeSession) RequestReply(ctx context.Context, o ReplyOptions) (ResponseRef, error) {
	return s.RequestReplyWithOptions(ctx, o, ReplyRequestOptions{})
}

// RequestReplyWithOptions requests a proactive reply with labels for this reply.
func (s *RealtimeSession) RequestReplyWithOptions(ctx context.Context, o ReplyOptions, options ReplyRequestOptions) (ResponseRef, error) {
	metadata, err := rtRequestMetadata(options.Metadata, rtObject{"prism_cause": "proactive"})
	if err != nil {
		return ResponseRef{}, err
	}
	b := rtObject{"metadata": metadata}
	if o.Instruction != "" {
		if e := rtInputText(o.Instruction); e != nil {
			return ResponseRef{}, e
		}
		b["prism_instruction"] = o.Instruction
	}
	if o.Say != "" {
		if o.Instruction != "" {
			return ResponseRef{}, failure(ErrInput, "set either Say or Instruction, not both")
		}
		if o.ToolCall != nil {
			return ResponseRef{}, failure(ErrInput, "Say cannot report a tool call: the model writes the report")
		}
		if e := rtInputText(o.Say); e != nil {
			return ResponseRef{}, e
		}
		b["say"] = o.Say
	}
	if o.Interruptible != nil {
		b["interruptible"] = *o.Interruptible
	}
	c := &rtCommand{kind: "reply", body: rtObject{"response": b}, uninterruptible: o.Interruptible != nil && !*o.Interruptible}
	if o.ToolCall != nil {
		c.call = *o.ToolCall
		b["prism_call_id"] = c.call.callID
	}
	r, e := s.invoke(ctx, c)
	return r.ref, e
}
func (s *RealtimeSession) ContinueReply(ctx context.Context, parent ResponseRef) (ResponseRef, error) {
	return s.ContinueReplyWithOptions(ctx, parent, ReplyRequestOptions{})
}

// ContinueReplyWithOptions requests a tool continuation with labels for this reply.
func (s *RealtimeSession) ContinueReplyWithOptions(ctx context.Context, parent ResponseRef, options ReplyRequestOptions) (ResponseRef, error) {
	metadata, err := rtRequestMetadata(options.Metadata, rtObject{"prism_cause": "tool_continuation", "prism_parent_response_id": parent.responseID})
	if err != nil {
		return ResponseRef{}, err
	}
	r, e := s.invoke(ctx, &rtCommand{kind: "continue", ref: parent, body: rtObject{"response": rtObject{"metadata": metadata}}})
	return r.ref, e
}
func (s *RealtimeSession) SubmitToolResult(ctx context.Context, call ToolCallRef, output string) error {
	c := rtCallOutput(call.callID, output)
	c.call, c.ref = call, call.ResponseRef
	_, e := s.invoke(ctx, c)
	return e
}

// AnswerDelegation sends your expert's advice for a delegation and returns once
// Prism takes it. output is the advice as text, {"answer": "..."}, or
// {"status": "failed"} when the expert has none; it goes as the call's tool
// result. The same answer again sends nothing; a different one returns ErrInput.
// Prism refuses advice after the delegation timed out with a *RealtimeFault
// whose code is conflict.
func (s *RealtimeSession) AnswerDelegation(ctx context.Context, ref DelegationRef, output string) error {
	c := rtCallOutput(ref.delegationID, output)
	c.delegation = &ref
	_, e := s.invoke(ctx, c)
	return e
}

// rtCallOutput is the request that sends a call's result, as tool results and
// delegation answers both go: one result per call, acknowledged by call_id.
func rtCallOutput(callID, output string) *rtCommand {
	return &rtCommand{kind: "tool", target: callID, digest: sha256.Sum256([]byte(output)), body: rtObject{"item": rtObject{"type": "function_call_output", "call_id": callID, "output": output}}}
}
func (s *RealtimeSession) Cancel(ctx context.Context, ref ResponseRef) error {
	_, e := s.invoke(ctx, &rtCommand{kind: "cancel", ref: ref, body: rtObject{"response_id": ref.responseID}})
	return e
}

// SetResponseMetadata replaces the labels later replies carry; a reply already
// started keeps its own. It returns once Prism confirms the change.
func (s *RealtimeSession) SetResponseMetadata(ctx context.Context, labels map[string]string) error {
	if e := rtLabelsValid(labels); e != nil {
		return e
	}
	labels = maps.Clone(labels)
	if labels == nil {
		labels = map[string]string{}
	}
	_, e := s.invoke(ctx, &rtCommand{kind: "labels", body: rtObject{"session": rtObject{"prism_response_metadata": labels}}})
	return e
}
func (s *RealtimeSession) ClearAudio(ctx context.Context) error {
	_, e := s.invoke(ctx, &rtCommand{kind: "clear", body: rtObject{}})
	return e
}

// StartTurn starts the user's turn here, for example as a push-to-talk button
// goes down. It needs ClientEndsTurns. Audio sent before it is not part of the
// turn. Prism announces the turn with SpeechStarted and cuts off any reply.
// Prism sends no acknowledgment; a refusal arrives as a FaultEvent.
func (s *RealtimeSession) StartTurn(ctx context.Context) error {
	if e := s.requireClientTurns(); e != nil {
		return e
	}
	_, e := s.invoke(ctx, &rtCommand{kind: "start", body: rtObject{}})
	return e
}

// EndTurn ends the user's turn at the audio sent so far, for example as a
// button goes up. With ClientEndsTurns, it returns once Prism commits the turn,
// and returns a *RealtimeFault error if Prism refuses it, as it refuses a press
// under 100 ms; Prism then waits for ReplyToTurns. Otherwise Prism replies as
// when it ends the turn itself; it sends no acknowledgment, and a refusal
// arrives as a FaultEvent.
func (s *RealtimeSession) EndTurn(ctx context.Context) error {
	_, e := s.invoke(ctx, &rtCommand{kind: "commit", body: rtObject{}})
	return e
}

// ReplyToTurns asks for the reply to the conversation as it is, after EndTurn.
// It needs ClientEndsTurns. The reply answers every turn ended since the last
// reply. It first waits until the last reply has ended and finished playing,
// for at most the Ready timeout, then returns an error matching ErrTimeout.
// Each call asks for a reply, so two calls get two replies.
func (s *RealtimeSession) ReplyToTurns(ctx context.Context) (ResponseRef, error) {
	return s.ReplyToTurnsWithOptions(ctx, ReplyRequestOptions{})
}

// ReplyToTurnsWithOptions is ReplyToTurns with labels for this reply.
func (s *RealtimeSession) ReplyToTurnsWithOptions(ctx context.Context, options ReplyRequestOptions) (ResponseRef, error) {
	if e := s.requireClientTurns(); e != nil {
		return ResponseRef{}, e
	}
	b := rtObject{}
	if options.Metadata != nil {
		metadata, err := rtRequestMetadata(options.Metadata, rtObject{})
		if err != nil {
			return ResponseRef{}, err
		}
		b["metadata"] = metadata
	}
	r, e := s.invoke(ctx, &rtCommand{kind: "reply", body: rtObject{"response": b}})
	return r.ref, e
}
func (s *RealtimeSession) requireClientTurns() error {
	if !s.Info().ClientEndsTurns {
		return failure(ErrInput, "this needs a session opened with ClientEndsTurns")
	}
	return nil
}

// SendAudio submits input in the session's AudioFormat: PCM16 is converted to
// 16 kHz mono and mu-law is sent as is. Cancellation before submission sends
// nothing. Cancellation during socket submission closes the session without replay.
func (s *RealtimeSession) SendAudio(ctx context.Context, chunk AudioChunk) error {
	format, e := resolvePCMFormat(chunk.Format)
	if e != nil {
		return e
	}
	if input := s.audio().input; format.Encoding != input {
		return failure(ErrAudioFormat, "this session takes "+string(input)+" audio")
	}
	if len(chunk.Data) > 192000 || len(chunk.Data)%format.frameBytes() != 0 {
		return failure(ErrAudioFormat, "audio must have complete frames and at most 192000 bytes")
	}
	chunk.Format = format
	chunk.Data = append([]byte(nil), chunk.Data...)
	_, e = s.invoke(ctx, &rtCommand{kind: "audio", audio: chunk})
	return e
}
func (s *RealtimeSession) ReportPlayback(ctx context.Context, report PlaybackReport) error {
	var c *rtCommand
	switch r := report.(type) {
	case PlaybackInterrupted:
		body := rtObject{"item_id": r.Output.itemID, "content_index": r.Output.contentIndex, "audio_end_ms": r.AudioEndMS}
		if r.AudioTranscript != nil {
			body["audio_transcript"] = *r.AudioTranscript
		}
		c = &rtCommand{kind: "truncate", ref: r.Output.response, output: r.Output, body: body}
	case PlaybackFinished:
		for _, p := range []*float64{r.PlayedMS, r.AudibleTailMS} {
			if p != nil && (math.IsNaN(*p) || math.IsInf(*p, 0) || *p < 0) {
				return failure(ErrInput, "playback times must be finite and nonnegative")
			}
		}
		if r.PlayedMS != nil {
			x := *r.PlayedMS
			r.PlayedMS = &x
		}
		if r.AudibleTailMS != nil {
			x := *r.AudibleTailMS
			r.AudibleTailMS = &x
		}
		c = &rtCommand{kind: "drain", ref: r.Response, report: r}
	default:
		return failure(ErrInput, "unknown playback report")
	}
	_, e := s.invoke(ctx, c)
	return e
}
func (s *RealtimeSession) run(address, key, requestID string, settings rtObject) {
	var terminal error
	var socketDone sync.WaitGroup
	ctx, cancel := context.WithCancel(s.op.ctx)
	defer func() {
		cancel()
		socketDone.Wait()
		s.reviewTasks.Wait()
		s.mu.Lock()
		s.terminal = terminal
		s.mu.Unlock()
		select {
		case s.initialized <- s.failureOr(terminal):
		default:
		}
		s.op.close()
		s.op.client.mu.Lock()
		delete(s.op.client.realtimeSessions, s)
		s.op.client.mu.Unlock()
		close(s.events)
		close(s.done)
	}()
	connectionDeadline := time.Now().Add(s.timeouts.Connect)
	connectCtx, stop := context.WithDeadline(ctx, connectionDeadline)
	conn, err := rtDial(connectCtx, address, key, requestID, s.op.client.realtimeTransport)
	stop()
	if err != nil {
		terminal = err
		return
	}
	defer conn.CloseNow()
	reads := make(chan rtRead, 1)
	writes := make(chan rtWrite, 1)
	written := make(chan rtWritten, 1)
	socketDone.Add(2)
	go func() { defer socketDone.Done(); rtReadLoop(ctx, conn, reads) }()
	go func() { defer socketDone.Done(); rtWriteLoop(ctx, conn, writes, written, s.timeouts.Request) }()
	interrupt := false
	if detection, ok := settings["turn_detection"].(map[string]any); ok {
		interrupt = detection["interrupt_response"].(bool)
	}
	w := rtWorker{s: s, responses: map[string]*rtResponse{}, interrupt: interrupt}
	defer w.cancelReviews("")
	initDeadline := time.NewTimer(time.Until(connectionDeadline))
	defer initDeadline.Stop()
	tick := time.NewTimer(time.Hour)
	defer tick.Stop()
	defer func() {
		for _, c := range w.pending {
			w.finish(c, rtResult{err: s.failureOr(terminal)})
		}
		for {
			select {
			case c := <-s.commands:
				w.finish(c, rtResult{err: s.failureOr(terminal)})
			default:
				return
			}
		}
	}()
	for {
		if ctx.Err() != nil {
			if !s.normalClose.Load() {
				terminal = operationError(context.Cause(s.op.ctx), "")
			}
			return
		}
		if err := w.advance(writes); err != nil {
			terminal = err
			return
		}
		deadline := time.Now().Add(time.Hour)
		for _, state := range w.reviews {
			if !state.settled && state.deadline.Before(deadline) {
				deadline = state.deadline
			}
		}
		for _, c := range w.pending {
			if !c.finished && c.deadline.Before(deadline) {
				deadline = c.deadline
			}
		}
		if !tick.Stop() {
			select {
			case <-tick.C:
			default:
			}
		}
		tick.Reset(time.Until(deadline))

		select {
		case <-ctx.Done():
			if cause := context.Cause(s.op.ctx); !s.normalClose.Load() {
				terminal = operationError(cause, "")
			}
			return
		case <-initDeadline.C:
			if w.sessionID != "" {
				continue
			}
			terminal = failure(ErrTimeout, "realtime initialization timed out")
			return
		case <-tick.C:
		case <-s.wake:
		case result := <-s.reviewResults:
			if err := w.reviewResult(result); err != nil {
				terminal = err
				return
			}
		case c := <-s.commands:
			if c.kind == "hold" {
				w.finish(c, rtResult{err: w.acquireHold(c)})
			} else if err := w.admitCommand(c); err != nil {
				w.finish(c, rtResult{err: err})
			} else if len(w.pending) >= 128 {
				w.finish(c, rtResult{err: failure(ErrResourceLimit, "too many pending realtime operations")})
			} else {
				w.pending = append(w.pending, c)
			}
		case result := <-written:
			if ctx.Err() != nil {
				if !s.normalClose.Load() {
					terminal = operationError(context.Cause(s.op.ctx), "")
				}
				return
			}
			if err := w.written(result); err != nil {
				terminal = err
				return
			}
		case read := <-reads:
			if ctx.Err() != nil {
				if !s.normalClose.Load() {
					terminal = operationError(context.Cause(s.op.ctx), "")
				}
				return
			}
			if read.err != nil {
				terminal = read.err
				return
			}
			event, e := decodeRealtime(read.data, w.sessionID, s.audioFormat)
			if e != nil {
				terminal = e
				return
			}
			if event == nil {
				continue
			}
			if event.kind == "session.created" {
				if w.sessionID == "" {
					w.sessionID = event.info.SessionID
					w.version = event.info.Version
					initDeadline.Stop()
					c := &rtCommand{ctx: ctx, kind: "update", body: rtObject{"session": settings}, deadline: time.Now().Add(s.timeouts.Request), result: make(chan rtResult, 1)}
					w.pending = append(w.pending, c)
				}
				continue
			}
			if e = w.dispatch(event); e != nil {
				terminal = e
				return
			}

		}
	}
}
func (s *RealtimeSession) failureOr(e error) error {
	if e != nil {
		return e
	}
	return realtimeClosedError()
}
func (w *rtWorker) finish(c *rtCommand, r rtResult) {
	if c.review != nil {
		c.review.settled = true
		c.review.cancel()
	}
	if c.kind == "update" && !w.initialized && r.err != nil {
		select {
		case w.s.initialized <- r.err:
		default:
		}
	}
	if c.result != nil {
		select {
		case c.result <- r:
		default:
		}
		c.result = nil
	}
	if c.stop != nil && c.accepted == nil {
		c.stop()
		c.stop = nil
	}
	c.finished = true
}
func (w *rtWorker) response(ref ResponseRef) (*rtResponse, error) {
	if ref.sessionID != w.sessionID {
		return nil, failure(ErrInput, "reference belongs to another session")
	}
	r := w.responses[ref.responseID]
	if r == nil {
		return nil, failure(ErrInput, "unknown or expired response reference")
	}
	return r, nil
}
func (w *rtWorker) publish(payload RealtimeEvent, eventID, requestID string, serverTimeMS *uint64) error {
	select {
	case w.s.events <- SessionEvent{SessionID: w.sessionID, EventID: eventID, RequestID: requestID, Payload: payload, ServerTimeMS: serverTimeMS}:
		return nil
	default:
		return failure(ErrResourceLimit, "realtime event consumer is too slow")
	}
}
func (w *rtWorker) abandon(ref ResponseRef) error {
	r := w.responses[ref.responseID]
	if r == nil || r.abandoned {
		return nil
	}
	r.abandoned = true
	if e := w.publish(ResponseAbandoned{ref}, "", "", nil); e != nil {
		return e
	}
	if !r.done {
		if len(w.pending) >= 128 {
			return failure(ErrResourceLimit, "too many cancellation requests")
		}
		w.pending = append(w.pending, &rtCommand{ctx: w.s.op.ctx, kind: "cancel", ref: ref, body: rtObject{"response_id": ref.responseID}, deadline: time.Now().Add(w.s.timeouts.Ready)})
	}
	return nil
}
func (w *rtWorker) advance(writes chan<- rtWrite) error {
	w.expireReviews()
	kept := w.pending[:0]
	for _, c := range w.pending {
		if !c.finished || (c.accepted != nil && !c.delivered.Load()) {
			kept = append(kept, c)
		} else if c.stop != nil {
			c.stop()
		}
	}
	w.pending = kept
	for _, c := range w.pending {
		if c.ctx.Err() != nil {
			if !c.submitted {
				w.finish(c, rtResult{err: operationError(context.Cause(c.ctx), "")})
				if c.reviewFailure != nil {
					return c.reviewFailure
				}
				continue
			}
			c.abandoned = true
			if c.accepted != nil {
				if e := w.abandon(*c.accepted); e != nil {
					return e
				}
				c.accepted = nil
				if c.stop != nil {
					c.stop()
				}
			}
		}
		if c.finished {
			continue
		}
		if time.Now().After(c.deadline) {
			if c.submitted {
				return failure(ErrTimeout, "realtime request timed out; outcome unknown")
			}
			w.finish(c, rtResult{err: failure(ErrTimeout, "realtime admission timed out")})
			if c.reviewFailure != nil {
				return c.reviewFailure
			}
			continue
		}
		if c.submitted || w.writeBusy {
			continue
		}
		wait, e := w.prepare(c)
		if e != nil {
			w.finish(c, rtResult{err: e})
			continue
		}
		if wait || c.finished {
			continue
		}
		select {
		case writes <- rtWrite{id: c.id, frames: c.frames, caller: c.ctx, audio: c.kind == "audio"}:
			// Retain tracking conservatively from writer handoff. The worker cannot
			// dispatch an acknowledgment or cancellation until this transition ends.
			// Only a writer-confirmed skip can release tracking without a write.
			c.submitted = true
			c.epoch = w.epoch
			c.deadline = time.Now().Add(w.s.timeouts.Request)
			w.writeBusy = true
			if c.kind == "text" || c.kind == "reply" {
				w.ready = false
			}
			if c.kind == "continue" {
				w.responses[c.ref.responseID].continued = true
			}
		default:
		}
	}
	return w.pruneResponses()
}

// rtAudioOrdered names the commands that reach Prism in the order the caller sent
// them, so a turn's start and end fall where the caller put them in its audio.
func rtAudioOrdered(kind string) bool {
	return kind == "audio" || kind == "clear" || kind == "start" || kind == "commit"
}
func (w *rtWorker) prepare(c *rtCommand) (bool, error) {
	// Serialize uncorrelated controls and tool results without blocking the worker.
	for _, p := range w.pending {
		if p == c {
			break
		}
		if !p.finished && (p.kind == c.kind || (rtAudioOrdered(p.kind) && rtAudioOrdered(c.kind))) && (c.kind == "tool" || c.kind == "truncate" || rtAudioOrdered(c.kind) || c.kind == "cancel") {
			return true, nil
		}
	}
	wire := ""
	switch c.kind {
	case "review":
		wire = "prism.review.result"
	case "text", "reply":
		if c.call.callID != "" {
			r, e := w.response(c.call.ResponseRef)
			if e != nil {
				return false, e
			}
			d, ok := r.calls[c.call.callID]
			if !ok || d == nil {
				return false, failure(ErrInput, "record the tool result before requesting its report")
			}
		}
		if !w.ready {
			return true, nil
		}
		wire = "response.create"
		c.expected = "response.started"
	case "tool":
		recorded, e := w.recordedCallOutput(c)
		if e != nil {
			return false, e
		}
		if recorded != nil {
			if *recorded != c.digest {
				return false, failure(ErrInput, "a recorded tool result cannot change")
			}
			w.finish(c, rtResult{})
			return false, nil
		}
		wire = "conversation.item.create"
		c.expected = "tool.result.created"
	case "continue", "cancel", "truncate", "drain":
		r, e := w.response(c.ref)
		if e != nil {
			return false, e
		}
		switch c.kind {
		case "continue":
			if w.latest != c.ref.responseID || r.continued {
				return false, failure(ErrInput, "tool round is superseded or already continued")
			}
			if !r.done {
				return true, nil
			}
			if len(r.calls) == 0 {
				return false, failure(ErrInput, "response has no tool calls")
			}
			for _, d := range r.calls {
				if d == nil {
					return true, nil
				}
			}
			wire = "response.create"
			c.expected = "response.started"
		case "cancel":
			if r.done {
				w.finish(c, rtResult{})
				return false, nil
			}
			wire = "response.cancel"
			c.expected = "response.ended"
			c.target = c.ref.responseID
		case "truncate":
			if !r.outputs[c.output] {
				return false, failure(ErrInput, "unknown output reference")
			}
			wire = "conversation.item.truncate"
			c.expected = "item.truncated"
			c.target = c.output.itemID
		case "drain":
			if !r.done {
				return true, nil
			}
			if r.token == "" {
				w.finish(c, rtResult{})
				return false, nil
			}
			wire = "prism.playback.drained"
			c.body = rtObject{"response_id": r.ref.responseID, "drain_token": r.token, "played_ms": c.report.PlayedMS, "audible_tail_ms": c.report.AudibleTailMS}
		}
	case "history_get":
		wire = "prism.conversation.get"
		c.expected = "history.listed"
	case "history_delete":
		wire = "conversation.item.delete"
		c.expected = "item.deleted"
	case "history_result":
		wire = "conversation.item.create"
		c.expected = "tool.result.created"
	case "history":
		wire = "conversation.item.create"
		c.expected = "item.created"
	case "update", "labels":
		wire = "session.update"
		c.expected = "session.updated"
	case "clear":
		wire = "input_audio_buffer.clear"
		c.expected = "audio.cleared"
	case "audio":
		wire = "input_audio_buffer.append"
	// Prism answers a start only with a correlated error, which reaches Recv.
	case "start":
		wire = "prism.input_audio_buffer.start"
	case "commit":
		wire = "input_audio_buffer.commit"
		// With client-ended turns, only a commit commits a turn. With turn
		// detection, a commit just after Prism ended the turn gets no answer.
		if w.s.Info().ClientEndsTurns {
			c.expected = "input.committed"
		}
	}
	if c.id != "" {
		return false, nil
	}
	w.sequence++
	c.id = fmt.Sprintf("evt_%d", w.sequence)
	if c.kind == "audio" {
		// Mu-law chunks are Prism's 8 kHz mono already; only PCM16 is converted.
		wireAudio := c.audio.Data
		if c.audio.Format.Encoding == PCMS16LE {
			previous := w.converter
			if previous == nil || previous.format != c.audio.Format {
				previous = newPCMInput(c.audio.Format)
			}
			next := *previous
			next.pending = append([]byte(nil), previous.pending...)
			var converted []byte
			e := next.feed(c.ctx, c.audio.Data, func(b []byte) error { converted = append(converted, b...); return nil })
			if e != nil {
				return false, e
			}
			wireAudio = converted
			c.converter = &next
		}
		appendBytes := w.s.audio().appendBytes
		for len(wireAudio) > 0 {
			n := min(appendBytes, len(wireAudio))
			b, e := rtEncode(c.id, wire, rtObject{"audio": base64.StdEncoding.EncodeToString(wireAudio[:n])})
			if e != nil {
				return false, e
			}
			c.frames = append(c.frames, b)
			wireAudio = wireAudio[n:]
		}
	} else {
		b, e := rtEncode(c.id, wire, c.body)
		if e != nil {
			return false, e
		}
		c.frames = [][]byte{b}
	}
	return false, nil
}
func (w *rtWorker) complete(c *rtCommand, e *rtWire) error {
	if e.kind != c.expected {
		return failure(ErrStream, "unexpected request acknowledgment")
	}
	if (c.kind == "tool" || c.kind == "history_result" || c.kind == "history_delete") && e.target != c.target {
		return failure(ErrStream, "tool acknowledgment names another call")
	}
	result := rtResult{}
	switch p := e.payload.(type) {
	case ResponseStarted:
		w.epoch++
		result.ref = p.Response
		if c.ctx.Err() != nil || c.abandoned {
			if err := w.abandon(p.Response); err != nil {
				return err
			}
		}
	}
	if c.kind == "update" || c.kind == "labels" {
		result.info = cloneSessionInfo(e.info)
		if !w.initialized {
			w.initialized = true
			w.s.initialized <- nil
		}
	}
	if c.kind == "history_get" {
		result.history = e.history
	}
	if c.kind == "history" || c.kind == "history_result" {
		id := e.createdID
		if id == "" || (c.kind == "history" && c.target != "" && c.target != id) {
			return failure(ErrStream, "history acknowledgment names an invalid item")
		}
		if item, ok := c.body["item"].(rtObject); ok {
			if want, ok := item["id"].(string); ok && want != id {
				return failure(ErrStream, "history acknowledgment names another item")
			}
		}
		result.item = ItemRef{w.sessionID, id}
	}
	if c.kind == "history_result" {
		for _, response := range w.responses {
			if previous, ok := response.calls[c.target]; ok && previous == nil {
				digest := c.digest
				response.calls[c.target] = &digest
			}
		}
		// Prism takes a function result naming a delegation as its answer.
		w.delegations.answered(c.target, c.digest)
	}
	if c.kind == "tool" {
		w.recordCallOutput(c)
	}
	if c.kind == "clear" {
		w.converter = nil
	}
	w.finish(c, result)
	return nil
}

// recordedCallOutput returns the digest of the result Prism already took for the
// call c answers, nil before one, or ErrInput when c cannot answer it.
func (w *rtWorker) recordedCallOutput(c *rtCommand) (*[32]byte, error) {
	if c.delegation != nil {
		if c.delegation.sessionID != w.sessionID {
			return nil, failure(ErrInput, "reference belongs to another session")
		}
		digest, known := w.delegations.answer(c.delegation.delegationID)
		if !known {
			return nil, failure(ErrInput, "unknown or expired delegation reference")
		}
		return digest, nil
	}
	r, e := w.response(c.ref)
	if e != nil {
		return nil, e
	}
	digest, known := r.calls[c.call.callID]
	if !known {
		return nil, failure(ErrInput, "unknown tool call")
	}
	return digest, nil
}

// recordCallOutput records the result Prism acknowledged for the call c answers.
func (w *rtWorker) recordCallOutput(c *rtCommand) {
	if c.delegation != nil {
		w.delegations.answered(c.target, c.digest)
		return
	}
	digest := c.digest
	w.responses[c.ref.responseID].calls[c.call.callID] = &digest
}

func (w *rtWorker) applySessionInfo(c *rtCommand, e *rtWire) {
	info := e.info
	info.SessionID = w.sessionID
	if info.Version == nil {
		info.Version = w.version
	} else {
		w.version = info.Version
	}
	if !e.interruptKnown {
		info.InterruptOnSpeech = w.interrupt
		if settings, ok := c.body["session"].(rtObject); ok {
			if detection, ok := settings["turn_detection"].(map[string]any); ok {
				if value, ok := detection["interrupt_response"].(bool); ok {
					info.InterruptOnSpeech = value
				}
			}
		}
	}
	// Only the first update decides this, so a later view cannot undo it.
	info.ClientEndsTurns = info.ClientEndsTurns || w.s.Info().ClientEndsTurns
	w.interrupt = info.InterruptOnSpeech
	w.s.setInfo(info)
	e.info = info
}
func (w *rtWorker) dispatch(e *rtWire) error {
	if e.review != nil {
		return w.beginReview(*e.review)
	}
	if e.kind == "session.idle_timeout" {
		timeout := &RealtimeIdleTimeout{IdleTimeoutS: e.idleTimeoutS, Reason: e.idleReason}
		return &Error{Kind: ErrTimeout, Message: timeout.Error(), Cause: timeout}
	}
	var matched []*rtCommand
	for _, c := range w.pending {
		if c.finished || !c.submitted {
			continue
		}
		match := e.requestID != "" && e.requestID == c.id
		if e.kind == "audio.cleared" && c.kind == "clear" {
			match = true
		}
		// Commits wait for one another, so at most one waits for this answer.
		if e.kind == "input.committed" && c.kind == "commit" && c.expected != "" {
			match = true
		}
		if e.kind == "item.truncated" && c.kind == "truncate" && c.target == e.target && e.index == 0 {
			match = true
		}
		if p, ok := e.payload.(ResponseEnded); ok && c.kind == "cancel" && c.target == p.Response.responseID {
			match = true
		}
		if match && e.kind != "error" {
			if c.kind == "text" && e.kind == "item.created" {
				c.itemID = e.target
				continue
			}
			if e.kind != c.expected {
				return failure(ErrStream, "unexpected request acknowledgment")
			}
			if c.kind == "tool" && c.target != e.target {
				return failure(ErrStream, "tool acknowledgment names another call")
			}
			matched = append(matched, c)
		}
	}
	switch p := e.payload.(type) {
	case InputReady:
		w.epoch++
		w.ready = true
	case SpeechStarted:
		w.epoch++
		w.ready = false
		w.latest = ""
	case ResponseStarted:
		// Prism plays a greeting or a reply that cannot be interrupted to its
		// end, so local playback keeps it too. The request decides before any
		// settings revision does.
		p.onSpeech = rtOnSpeechProtected
		if !(p.Cause == "greeting" && w.s.uninterruptibleGreeting) && !slices.ContainsFunc(matched, func(c *rtCommand) bool { return c.uninterruptible }) {
			interrupt, err := w.s.interruptionPolicy(p.SettingsRevision)
			if err != nil {
				return err
			}
			p.onSpeech = rtSessionOnSpeech(interrupt)
		}
		e.payload = p
		w.epoch++
		id := p.Response.responseID
		if w.responses[id] != nil || slices.Contains(w.evicted, id) {
			return failure(ErrStream, "duplicate response.created")
		}
		if w.protectedCount() >= 128 {
			return failure(ErrResourceLimit, "too many protected realtime responses")
		}
		w.order = append(w.order, id)
		w.responses[id] = &rtResponse{ref: p.Response, calls: map[string]*[32]byte{}, outputs: map[OutputRef]bool{}}
		w.latest = id
		w.ready = false
	case ResponseEnded:
		w.cancelReviews(p.Response.responseID)
		r := w.responses[p.Response.responseID]
		if r == nil {
			if slices.Contains(w.evicted, p.Response.responseID) {
				return nil
			}
			return failure(ErrStream, "event refers to unknown response")
		}
		if r.done {
			return nil
		}
		r.done = true
		r.token = e.token
	case ToolCall:
		r := w.responses[p.Call.responseID]
		if r == nil {
			return failure(ErrStream, "unknown tool response")
		}
		if _, ok := r.calls[p.Call.callID]; ok {
			return nil
		}
		for _, other := range w.responses {
			if _, ok := other.calls[p.Call.callID]; ok {
				return failure(ErrStream, "tool call ID reused")
			}
		}
		if len(r.calls) >= 128 {
			return failure(ErrResourceLimit, "too many tool calls")
		}
		if err := w.admitProtection(r); err != nil {
			return err
		}
		r.calls[p.Call.callID] = nil
	case DelegationStarted:
		if err := w.delegations.start(p.Delegation.delegationID); err != nil {
			return err
		}
	case DelegationEnded:
		w.delegations.end(p.Delegation.delegationID)
	case MessageStarted:
		r := w.responses[p.Output.response.responseID]
		if r == nil {
			return failure(ErrStream, "unknown output response")
		}
		if len(r.outputs) >= 128 {
			return failure(ErrResourceLimit, "too many outputs")
		}
		r.outputs[p.Output] = true
	case TextDelta:
		if w.responses[p.Output.response.responseID] == nil {
			return failure(ErrStream, "unknown response")
		}
	case TextDone:
		if w.responses[p.Output.response.responseID] == nil {
			return failure(ErrStream, "unknown response")
		}
	case AudioDelta:
		if w.responses[p.Output.response.responseID] == nil {
			return failure(ErrStream, "unknown response")
		}
	case AudioDone:
		if w.responses[p.Output.response.responseID] == nil {
			return failure(ErrStream, "unknown response")
		}
	case FaultEvent:
		f := p.Fault
		if f.Scope == "session" {
			return rtFaultError(f)
		}
		busy := f.Scope == "event" && (f.Code == "typed_turn_busy" || f.Code == "instructions_busy" || f.Code == "proactive_unavailable" || f.Code == "conversation_already_has_active_response")
		if busy {
			w.ready = false
		}
		for _, c := range w.pending {
			if c.finished {
				continue
			}
			// Prism refuses a commit over its pending audio budget without naming it.
			overflow := f.Code == "pending_speech_overflow" && f.RequestID == "" && c.submitted && c.kind == "commit" && c.expected != ""
			if (c.submitted && f.RequestID != "" && c.id == f.RequestID) || (f.Code == "typed_turn_superseded" && f.ItemID != "" && c.itemID == f.ItemID) || overflow {
				if busy && (c.kind == "text" || c.kind == "reply") && c.ctx.Err() == nil {
					c.id = ""
					c.frames = nil
					c.submitted = false
					c.written = false
					c.deadline = c.admissionDeadline
				} else {
					// Validation refused the request without consuming a server turn.
					// Do not override a newer speech, response, or ready event.
					if (c.kind == "text" || c.kind == "reply") && f.Scope == "event" &&
						(f.Code == "invalid_typed_input" || f.Code == "invalid_instruction") && c.epoch == w.epoch {
						w.ready = true
					}
					if c.kind == "continue" && f.Code == "tool_continuation_not_ready" {
						w.responses[c.ref.responseID].continued = false
					}
					w.finish(c, rtResult{err: rtFaultError(f)})
					if c.reviewFailure != nil {
						return c.reviewFailure
					}
				}
			}
		}
	}
	// Publish acceptance before a possible local abandonment event.
	if e.payload != nil {
		if err := w.publish(e.payload, e.eventID, e.requestID, e.serverTimeMS); err != nil {
			return err
		}
	}
	for _, c := range matched {
		if c.kind == "update" || c.kind == "labels" {
			w.applySessionInfo(c, e)
		}
		c.ack = e
		if p, ok := e.payload.(ResponseStarted); ok {
			r := p.Response
			c.accepted = &r
		}
		if c.written {
			if err := w.complete(c, e); err != nil {
				return err
			}
		}
	}
	return w.pruneResponses()
}

func (w *rtWorker) protected(r *rtResponse) bool {
	if !r.done || w.referencesPending(r.ref) {
		return true
	}
	for _, hold := range r.holds {
		if !hold.released.Load() {
			return true
		}
	}
	for _, result := range r.calls {
		if result == nil {
			return true
		}
	}
	return false
}
func (w *rtWorker) protectedCount() int {
	count := 0
	for _, r := range w.responses {
		if w.protected(r) {
			count++
		}
	}
	return count
}
func (w *rtWorker) admitProtection(r *rtResponse) error {
	if !w.protected(r) && w.protectedCount() >= 128 {
		return failure(ErrResourceLimit, "too many protected realtime responses")
	}
	return nil
}
func (w *rtWorker) admitCommand(c *rtCommand) error {
	ref := c.ref
	if c.call.callID != "" {
		ref = c.call.ResponseRef
	}
	if r := w.responses[ref.responseID]; r != nil && r.ref == ref {
		return w.admitProtection(r)
	}
	return nil
}
func (w *rtWorker) acquireHold(c *rtCommand) error {
	if err := w.pruneResponses(); err != nil {
		return err
	}
	r, err := w.response(c.ref)
	if c.ctx.Err() != nil {
		err = operationError(context.Cause(c.ctx), "")
	}
	if err == nil {
		err = w.admitProtection(r)
	}
	if err == nil && !c.hold.released.Load() {
		r.holds = append(r.holds, c.hold)
	}
	return err
}
func (w *rtWorker) pruneResponses() error {
	protected := w.protectedCount()
	if protected > 128 {
		return failure(ErrResourceLimit, "too many protected realtime responses")
	}
	ordinary := len(w.responses) - protected
	kept := w.order[:0]
	for _, id := range w.order {
		r := w.responses[id]
		holds := r.holds[:0]
		for _, hold := range r.holds {
			if !hold.released.Load() {
				holds = append(holds, hold)
			}
		}
		clear(r.holds[len(holds):])
		r.holds = holds
		if ordinary > 128 && !w.protected(r) {
			delete(w.responses, id)
			if len(w.evicted) == rtEvictedResponseLimit {
				copy(w.evicted, w.evicted[1:])
				w.evicted[len(w.evicted)-1] = id
			} else {
				w.evicted = append(w.evicted, id)
			}
			ordinary--
		} else {
			kept = append(kept, id)
		}
	}
	clear(w.order[len(kept):])
	w.order = kept
	return nil
}

func (w *rtWorker) referencesPending(ref ResponseRef) bool {
	for _, c := range w.pending {
		if c.accepted != nil && *c.accepted == ref && !c.delivered.Load() {
			return true
		}
		if !c.finished && (c.ref == ref || c.call.ResponseRef == ref) {
			return true
		}
	}
	return false
}

func (w *rtWorker) written(result rtWritten) error {
	w.writeBusy = false
	for _, c := range w.pending {
		if c.id == result.id {
			if result.skipped {
				if (c.kind == "text" || c.kind == "reply") && c.epoch == w.epoch {
					w.ready = true
				}
				if c.kind == "continue" {
					w.responses[c.ref.responseID].continued = false
				}
				w.finish(c, rtResult{err: result.err})
				if c.reviewFailure != nil {
					return c.reviewFailure
				}
				break
			}
			if result.err != nil {
				return result.err
			}
			c.written = true
			if c.kind == "cancel" {
				w.cancelReviews(c.ref.responseID)
			}
			if c.kind == "audio" {
				w.converter = c.converter
			}
			if state := c.review; state != nil && c.reviewCutsOff {
				state.cutsOff = true
				for _, other := range w.reviews {
					if other.request.ResponseID == state.request.ResponseID && other.request.Index > state.request.Index {
						other.settled = true
						other.cancel()
					}
				}
			}
			if c.expected == "" {
				w.finish(c, rtResult{})
				if c.reviewFailure != nil {
					return c.reviewFailure
				}
			} else if c.ack != nil {
				if err := w.complete(c, c.ack); err != nil {
					return err
				}
			}
			break
		}
	}
	return nil
}
