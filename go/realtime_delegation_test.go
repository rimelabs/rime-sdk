package rime

import (
	"context"
	"encoding/json"
	"errors"
	"strings"
	"sync"
	"testing"
)

const rtAdvice = "Ask the caller for the order number, then look it up."

// rtDelegatingPrism is Prism with client delegation, as rimelabs/rime#4846
// serves it. It confirms updates with the delegation in effect, takes one
// answer per delegation and ends it, acknowledges the same answer again, and
// refuses a different one, or one after the timeout, with conflict. Without
// knowsDelegation it is an older Prism, which refuses the field it does not
// declare. Answers it receives also go to requests, so tests read them there.
type rtDelegatingPrism struct {
	*realtimePeer
	knowsDelegation bool

	mu sync.Mutex
	// updates holds each session.update's settings, in order.
	updates []rtObject
	// delegation is the delegation in effect, as the view shows it; nil when off.
	delegation rtObject
	// answers holds the answer taken for each delegation; nil before one.
	answers           map[string]*string
	timedOut          map[string]bool
	refuseAnswersWith string
}

func newRtDelegatingPrism(t *testing.T, knowsDelegation bool) *rtDelegatingPrism {
	prism := &rtDelegatingPrism{knowsDelegation: knowsDelegation, answers: map[string]*string{}, timedOut: map[string]bool{}}
	prism.realtimePeer = newRealtimePeerServing(t, false, rtObject{"id": "session-1"}, nil, prism.serve)
	return prism
}

func (prism *rtDelegatingPrism) serve(request rtObject, send func(rtObject) error) bool {
	prism.mu.Lock()
	defer prism.mu.Unlock()
	if request["type"] == "session.update" {
		_ = send(prism.update(request))
		return true
	}
	item, _ := request["item"].(map[string]any)
	if request["type"] != "conversation.item.create" || item["type"] != "function_call_output" {
		return false
	}
	prism.requests <- request
	for _, event := range prism.answer(request, item) {
		_ = send(event)
	}
	return true
}

func rtRefusal(request rtObject, code, param string) rtObject {
	fault := rtObject{"code": code, "message": code, "scope": "event", "owner": rtObject{"event_id": request["event_id"]}}
	if param != "" {
		fault["param"] = param
	}
	return rtObject{"type": "error", "error": fault}
}

func (prism *rtDelegatingPrism) update(request rtObject) rtObject {
	settings := request["session"].(map[string]any)
	prism.updates = append(prism.updates, settings)
	if given, ok := settings["delegation"].(map[string]any); ok {
		if !prism.knowsDelegation {
			return rtRefusal(request, "invalid_client_event", "session.delegation")
		}
		if len(prism.updates) > 1 && prism.delegation == nil {
			return rtRefusal(request, "session_setting_fixed", "session.delegation.type")
		}
		current := prism.delegation
		if current == nil {
			current = rtObject{"type": "client", "client": rtObject{"timeout_ms": 120000}, "filler": rtObject{"type": "default"}}
		}
		next := rtObject{"type": "client", "client": current["client"], "filler": current["filler"]}
		for _, key := range []string{"client", "filler"} {
			if value, ok := given[key]; ok {
				next[key] = value
			}
		}
		prism.delegation = next
	}
	view := rtObject{"id": "session-1", "voice": "test"}
	if prism.delegation != nil {
		view["delegation"] = prism.delegation
	}
	return rtObject{"type": "session.updated", "prism_request_event_id": request["event_id"], "session": view}
}

func (prism *rtDelegatingPrism) answer(request, item rtObject) []rtObject {
	callID, _ := item["call_id"].(string)
	output, _ := item["output"].(string)
	if prism.refuseAnswersWith != "" {
		return []rtObject{rtRefusal(request, prism.refuseAnswersWith, "")}
	}
	taken, known := prism.answers[callID]
	if !known {
		return []rtObject{rtRefusal(request, "tool_call_not_found", "")}
	}
	if (taken == nil && prism.timedOut[callID]) || (taken != nil && *taken != output) {
		return []rtObject{rtRefusal(request, "conflict", "")}
	}
	events := []rtObject{{"type": "conversation.item.created", "prism_request_event_id": request["event_id"],
		"item": rtObject{"type": "function_call_output", "id": "item-" + callID, "call_id": callID}}}
	if taken == nil {
		prism.answers[callID] = &output
		events = append(events, rtObject{"type": "session.delegation.done", "delegation_id": callID, "status": "completed", "answer": output})
	}
	return events
}

// delegate hands a call to the client, as a reply that calls call_expert does.
func (prism *rtDelegatingPrism) delegate(delegationID string, fields rtObject) {
	prism.mu.Lock()
	prism.answers[delegationID] = nil
	prism.mu.Unlock()
	event := rtObject{"type": "session.delegation.created", "delegation": rtObject{"id": delegationID, "type": "delegation"}, "response_id": "reply-1"}
	for key, value := range fields {
		event[key] = value
	}
	prism.send(event)
}

func (prism *rtDelegatingPrism) timeOut(delegationID string) {
	prism.mu.Lock()
	prism.timedOut[delegationID] = true
	prism.mu.Unlock()
	prism.send(rtObject{"type": "session.delegation.done", "delegation_id": delegationID, "status": "failed"})
}

func (prism *rtDelegatingPrism) refuseAnswers(code string) {
	prism.mu.Lock()
	defer prism.mu.Unlock()
	prism.refuseAnswersWith = code
}

// sentDelegation returns the delegation the index-th session.update sent, and
// whether it sent one.
func (prism *rtDelegatingPrism) sentDelegation(t *testing.T, index int) (any, bool) {
	t.Helper()
	prism.mu.Lock()
	defer prism.mu.Unlock()
	if index >= len(prism.updates) {
		t.Fatalf("only %d session updates", len(prism.updates))
	}
	value, sent := prism.updates[index]["delegation"]
	return value, sent
}

func (prism *rtDelegatingPrism) nothingSent(t *testing.T) {
	t.Helper()
	select {
	case request := <-prism.requests:
		t.Fatalf("sent %v", request)
	default:
	}
}

// rtNextPayload skips events until one of type T, as refusals also arrive as FaultEvent.
func rtNextPayload[T RealtimeEvent](t *testing.T, s *RealtimeSession) T {
	t.Helper()
	for {
		if payload, ok := rtRecv(t, s).Payload.(T); ok {
			return payload
		}
	}
}

func rtSameJSON(t *testing.T, got, want any) {
	t.Helper()
	gotJSON, err := json.Marshal(got)
	if err != nil {
		t.Fatal(err)
	}
	wantJSON, err := json.Marshal(want)
	if err != nil {
		t.Fatal(err)
	}
	if string(gotJSON) != string(wantJSON) {
		t.Fatalf("got %s, want %s", gotJSON, wantJSON)
	}
}

func rtFault(t *testing.T, err error, code string) *RealtimeFault {
	t.Helper()
	var fault *RealtimeFault
	if !errors.As(err, &fault) || fault.Code != code {
		t.Fatalf("got %v, want a %s refusal", err, code)
	}
	return fault
}

// rtStartDelegation hands a call to the session and returns the reference the caller gets.
func rtStartDelegation(t *testing.T, prism *rtDelegatingPrism, s *RealtimeSession, delegationID string) DelegationRef {
	t.Helper()
	prism.delegate(delegationID, nil)
	started := rtNextPayload[DelegationStarted](t, s)
	if started.Delegation != (DelegationRef{"session-1", delegationID}) {
		t.Fatalf("unexpected delegation: %#v", started)
	}
	return started.Delegation
}

func TestRealtimeDelegationConnectSendsItAndReadsBackPrismsDefaults(t *testing.T) {
	prism := newRtDelegatingPrism(t, true)
	_, s := prism.setupWith(t, RealtimeConnectOptions{Delegation: &ClientDelegation{}})
	sent, _ := prism.sentDelegation(t, 0)
	rtSameJSON(t, sent, rtObject{"type": "client"})
	rtSameJSON(t, s.Info().Delegation, &ClientDelegation{TimeoutMS: 120000, Filler: &DelegationFiller{Type: "default"}})
}

func TestRealtimeDelegationUpdateSendsOnlyTheSettingsItNames(t *testing.T) {
	prism := newRtDelegatingPrism(t, true)
	filler := &DelegationFiller{Type: "text", Text: "One moment while I check."}
	_, s := prism.setupWith(t, RealtimeConnectOptions{Delegation: &ClientDelegation{TimeoutMS: 60000, Filler: filler}})
	sent, _ := prism.sentDelegation(t, 0)
	rtSameJSON(t, sent, rtObject{"type": "client", "client": rtObject{"timeout_ms": 60000}, "filler": rtObject{"type": "text", "text": "One moment while I check."}})

	instructions := "Be brief."
	if _, err := s.Update(context.Background(), RealtimeUpdateOptions{Instructions: &instructions}); err != nil {
		t.Fatal(err)
	}
	if sent, present := prism.sentDelegation(t, 1); present {
		t.Fatalf("an update without delegation sent %v", sent)
	}
	info, err := s.Update(context.Background(), RealtimeUpdateOptions{Delegation: &ClientDelegation{Filler: &DelegationFiller{Type: "none"}}})
	if err != nil {
		t.Fatal(err)
	}
	sent, _ = prism.sentDelegation(t, 2)
	rtSameJSON(t, sent, rtObject{"type": "client", "filler": rtObject{"type": "none"}})
	want := &ClientDelegation{TimeoutMS: 60000, Filler: &DelegationFiller{Type: "none"}}
	rtSameJSON(t, info.Delegation, want)
	rtSameJSON(t, s.Info().Delegation, want)
	info.Delegation.(*ClientDelegation).Filler.Type = "changed"
	if s.Info().Delegation.(*ClientDelegation).Filler.Type != "none" {
		t.Fatal("returned delegation aliases stored settings")
	}
}

func TestRealtimeDelegationASessionWithoutItSendsNone(t *testing.T) {
	prism := newRtDelegatingPrism(t, false)
	_, s := prism.setup(t)
	if sent, present := prism.sentDelegation(t, 0); present {
		t.Fatalf("sent delegation %v", sent)
	}
	if info := s.Info(); info.Delegation != nil {
		t.Fatalf("a session without delegation reports %#v", info.Delegation)
	}
}

func TestRealtimeDelegationANilClientDelegationSendsNone(t *testing.T) {
	prism := newRtDelegatingPrism(t, false)
	var none *ClientDelegation
	_, s := prism.setupWith(t, RealtimeConnectOptions{Delegation: none})
	instructions := "Be brief."
	if _, err := s.Update(context.Background(), RealtimeUpdateOptions{Instructions: &instructions, Delegation: none}); err != nil {
		t.Fatal(err)
	}
	for index := range 2 {
		if sent, present := prism.sentDelegation(t, index); present {
			t.Fatalf("update %d sent delegation %v", index, sent)
		}
	}
	if info := s.Info(); info.Delegation != nil {
		t.Fatalf("a session without delegation reports %#v", info.Delegation)
	}
}

func TestRealtimeDelegationAServerTooOldRefusesItByName(t *testing.T) {
	prism := newRtDelegatingPrism(t, false)
	_, _, err := prism.connect(t, RealtimeConnectOptions{Delegation: &ClientDelegation{}}, nil)
	if fault := rtFault(t, err, "invalid_client_event"); fault.Parameter != "session.delegation" {
		t.Fatalf("refused %q, want session.delegation", fault.Parameter)
	}
}

func TestRealtimeDelegationALaterUpdateCannotTurnItOn(t *testing.T) {
	prism := newRtDelegatingPrism(t, true)
	_, s := prism.setup(t)
	_, err := s.Update(context.Background(), RealtimeUpdateOptions{Delegation: &ClientDelegation{TimeoutMS: 60000}})
	rtFault(t, err, "session_setting_fixed")
	sent, _ := prism.sentDelegation(t, 1)
	rtSameJSON(t, sent, rtObject{"type": "client", "client": rtObject{"timeout_ms": 60000}})
	if info := s.Info(); info.Delegation != nil {
		t.Fatalf("a refused update reports %#v", info.Delegation)
	}
}

func TestRealtimeDelegationReachesTheCallerAndItsAnswerReachesPrism(t *testing.T) {
	prism := newRtDelegatingPrism(t, true)
	_, s := prism.setupWith(t, RealtimeConnectOptions{Delegation: &ClientDelegation{}})
	prism.delegate("call_6aad71312c2946fab1210919", rtObject{"expert": "expert-1"})
	started := rtNextPayload[DelegationStarted](t, s)
	if started.Delegation != (DelegationRef{"session-1", "call_6aad71312c2946fab1210919"}) ||
		started.Response != (ResponseRef{"session-1", "reply-1"}) || started.Expert != "expert-1" {
		t.Fatalf("unexpected delegation: %#v", started)
	}
	if started.Delegation.SessionID() != "session-1" || started.Delegation.DelegationID() != "call_6aad71312c2946fab1210919" {
		t.Fatalf("unexpected reference: %#v", started.Delegation)
	}

	advice, _ := json.Marshal(rtObject{"answer": rtAdvice})
	if err := s.AnswerDelegation(context.Background(), started.Delegation, string(advice)); err != nil {
		t.Fatal(err)
	}
	answer := prism.next("conversation.item.create")
	rtSameJSON(t, answer["item"], rtObject{"type": "function_call_output", "call_id": "call_6aad71312c2946fab1210919", "output": string(advice)})
	ended := rtNextPayload[DelegationEnded](t, s)
	if ended != (DelegationEnded{Delegation: started.Delegation, Status: "completed", Answer: string(advice)}) {
		t.Fatalf("unexpected end: %#v", ended)
	}
}

func TestRealtimeDelegationTheSameAnswerTwiceIsSentOnceAndADifferentOneIsRefused(t *testing.T) {
	prism := newRtDelegatingPrism(t, true)
	_, s := prism.setupWith(t, RealtimeConnectOptions{Delegation: &ClientDelegation{}})
	ref := rtStartDelegation(t, prism, s, "call-1")
	for range 2 {
		if err := s.AnswerDelegation(context.Background(), ref, rtAdvice); err != nil {
			t.Fatal(err)
		}
	}
	if answer := prism.next("conversation.item.create"); answer["item"].(map[string]any)["output"] != rtAdvice {
		t.Fatalf("unexpected answer %v", answer)
	}
	prism.nothingSent(t)
	if err := s.AnswerDelegation(context.Background(), ref, "Something else."); !errors.Is(err, ErrInput) {
		t.Fatalf("a changed answer returned %v", err)
	}
	prism.nothingSent(t)
	if ended := rtNextPayload[DelegationEnded](t, s); ended.Status != "completed" || ended.Answer != rtAdvice {
		t.Fatalf("unexpected end: %#v", ended)
	}
}

func TestRealtimeDelegationAnswerAfterTheTimeoutGetsPrismsConflict(t *testing.T) {
	prism := newRtDelegatingPrism(t, true)
	_, s := prism.setupWith(t, RealtimeConnectOptions{Delegation: &ClientDelegation{}})
	ref := rtStartDelegation(t, prism, s, "call-1")
	prism.timeOut("call-1")
	if ended := rtNextPayload[DelegationEnded](t, s); ended != (DelegationEnded{Delegation: ref, Status: "failed"}) {
		t.Fatalf("unexpected end: %#v", ended)
	}
	rtFault(t, s.AnswerDelegation(context.Background(), ref, rtAdvice), "conflict")
	if answer := prism.next("conversation.item.create"); answer["item"].(map[string]any)["call_id"] != "call-1" {
		t.Fatalf("unexpected answer %v", answer)
	}
}

func TestRealtimeDelegationARefusedAnswerIsNotRecordedAndCanBeSentAgain(t *testing.T) {
	prism := newRtDelegatingPrism(t, true)
	_, s := prism.setupWith(t, RealtimeConnectOptions{Delegation: &ClientDelegation{}})
	ref := rtStartDelegation(t, prism, s, "call-1")
	prism.refuseAnswers("tool_call_not_found")
	rtFault(t, s.AnswerDelegation(context.Background(), ref, rtAdvice), "tool_call_not_found")
	prism.refuseAnswers("")
	if err := s.AnswerDelegation(context.Background(), ref, rtAdvice); err != nil {
		t.Fatal(err)
	}
	for range 2 {
		if answer := prism.next("conversation.item.create"); answer["item"].(map[string]any)["output"] != rtAdvice {
			t.Fatalf("unexpected answer %v", answer)
		}
	}
	if ended := rtNextPayload[DelegationEnded](t, s); ended.Delegation != ref || ended.Status != "completed" {
		t.Fatalf("unexpected end: %#v", ended)
	}
}

func TestRealtimeDelegationAFailedAnswerReachesPrismAsWritten(t *testing.T) {
	prism := newRtDelegatingPrism(t, true)
	_, s := prism.setupWith(t, RealtimeConnectOptions{Delegation: &ClientDelegation{}})
	ref := rtStartDelegation(t, prism, s, "call-1")
	if err := s.AnswerDelegation(context.Background(), ref, `{"status": "failed"}`); err != nil {
		t.Fatal(err)
	}
	answer := prism.next("conversation.item.create")
	rtSameJSON(t, answer["item"], rtObject{"type": "function_call_output", "call_id": "call-1", "output": `{"status": "failed"}`})
}

func TestRealtimeDelegationUnknownOrForeignReferencesAreRefusedBeforeSending(t *testing.T) {
	prism := newRtDelegatingPrism(t, true)
	_, s := prism.setupWith(t, RealtimeConnectOptions{Delegation: &ClientDelegation{}})
	rtStartDelegation(t, prism, s, "call-1")
	for _, ref := range []DelegationRef{{"session-1", "call-never"}, {"session-2", "call-1"}, {}} {
		if err := s.AnswerDelegation(context.Background(), ref, rtAdvice); !errors.Is(err, ErrInput) {
			t.Fatalf("%#v: %v", ref, err)
		}
	}
	prism.nothingSent(t)
}

func TestRealtimeDelegationWhoseCallWasDeletedEndsCancelled(t *testing.T) {
	prism := newRtDelegatingPrism(t, true)
	_, s := prism.setupWith(t, RealtimeConnectOptions{Delegation: &ClientDelegation{}})
	prism.delegate("call-1", nil)
	started := rtNextPayload[DelegationStarted](t, s)
	prism.send(rtObject{"type": "session.delegation.done", "delegation_id": "call-1", "status": "cancelled"})
	if ended := rtNextPayload[DelegationEnded](t, s); ended != (DelegationEnded{Delegation: started.Delegation, Status: "cancelled"}) {
		t.Fatalf("unexpected end: %#v", ended)
	}
}

func TestRealtimeDelegationUnknownStatusesAndEventsDoNotFailTheSession(t *testing.T) {
	prism := newRtDelegatingPrism(t, true)
	_, s := prism.setupWith(t, RealtimeConnectOptions{Delegation: &ClientDelegation{}})
	prism.delegate("call-1", nil)
	prism.send(rtObject{"type": "session.delegation.progress", "delegation_id": "call-1", "note": "still looking"})
	prism.send(rtObject{"type": "session.delegation.done", "delegation_id": "call-1", "status": "handed_off"})
	rtNextPayload[DelegationStarted](t, s)
	if ended := rtNextPayload[DelegationEnded](t, s); ended != (DelegationEnded{Delegation: DelegationRef{"session-1", "call-1"}, Status: "unknown"}) {
		t.Fatalf("unexpected end: %#v", ended)
	}
	instructions := "Still here."
	if _, err := s.Update(context.Background(), RealtimeUpdateOptions{Instructions: &instructions}); err != nil {
		t.Fatal(err)
	}
}

func TestRealtimeDelegationAnsweredThroughHistoryIsRecorded(t *testing.T) {
	prism := newRtDelegatingPrism(t, true)
	_, s := prism.setupWith(t, RealtimeConnectOptions{Delegation: &ClientDelegation{}})
	ref := rtStartDelegation(t, prism, s, "call-1")
	if _, err := s.CreateItem(context.Background(), HistoryItem{Type: HistoryFunctionResult, CallID: "call-1", Output: rtAdvice}, ""); err != nil {
		t.Fatal(err)
	}
	prism.next("conversation.item.create")
	if err := s.AnswerDelegation(context.Background(), ref, rtAdvice); err != nil {
		t.Fatal(err)
	}
	if err := s.AnswerDelegation(context.Background(), ref, "Something else."); !errors.Is(err, ErrInput) {
		t.Fatalf("a changed answer returned %v", err)
	}
	prism.nothingSent(t)
}

// rtCallersDelegation is a caller's own type: embedding Delegation satisfies it.
type rtCallersDelegation struct{ Delegation }

func TestRealtimeDelegationMalformedSettingsFailLocally(t *testing.T) {
	prism := newRtDelegatingPrism(t, true)
	_, s := prism.setupWith(t, RealtimeConnectOptions{Delegation: &ClientDelegation{}})
	client, err := NewClient(Config{APIKey: "test"})
	if err != nil {
		t.Fatal(err)
	}
	defer client.Close()
	for name, delegation := range map[string]Delegation{
		"timeout below its range":           &ClientDelegation{TimeoutMS: 999},
		"timeout above its range":           &ClientDelegation{TimeoutMS: 300001},
		"negative timeout":                  &ClientDelegation{TimeoutMS: -1},
		"tool filler type":                  &ClientDelegation{Filler: &DelegationFiller{Type: "auto"}},
		"text filler without text":          &ClientDelegation{Filler: &DelegationFiller{Type: "text"}},
		"blank text filler":                 &ClientDelegation{Filler: &DelegationFiller{Type: "text", Text: " "}},
		"text filler too long":              &ClientDelegation{Filler: &DelegationFiller{Type: "text", Text: strings.Repeat("a", 501)}},
		"invalid UTF-8 text":                &ClientDelegation{Filler: &DelegationFiller{Type: "text", Text: "\xff"}},
		"text without type text":            &ClientDelegation{Filler: &DelegationFiller{Type: "none", Text: "One moment."}},
		"a delegation type of the caller's": rtCallersDelegation{&ClientDelegation{}},
	} {
		t.Run(name, func(t *testing.T) {
			_, err := client.Realtime.Connect(context.Background(), RealtimeConnectOptions{
				Endpoint:   "ws" + strings.TrimPrefix(prism.server.URL, "http") + "/v1/realtime",
				Delegation: delegation,
			})
			if !errors.Is(err, ErrInput) {
				t.Fatalf("connect returned %v", err)
			}
			if _, err := s.Update(context.Background(), RealtimeUpdateOptions{Delegation: delegation}); !errors.Is(err, ErrInput) {
				t.Fatalf("update returned %v", err)
			}
		})
	}
	select {
	case <-prism.conn:
		t.Fatal("invalid delegation opened a connection")
	default:
	}
	prism.mu.Lock()
	defer prism.mu.Unlock()
	if len(prism.updates) != 1 {
		t.Fatalf("sent %d updates, want only the first", len(prism.updates))
	}
}

func TestRealtimeDelegationsStayBounded(t *testing.T) {
	var delegations rtDelegations
	id := func(n int) string { return "call-" + strings.Repeat("x", n) }
	for n := range rtDelegationLimit {
		if err := delegations.start(id(n)); err != nil {
			t.Fatal(err)
		}
	}
	if err := delegations.start("one-too-many"); !errors.Is(err, ErrResourceLimit) {
		t.Fatalf("an open delegation past the limit returned %v", err)
	}
	if err := delegations.start(id(0)); err != nil {
		t.Fatalf("a repeated delegation returned %v", err)
	}
	for n := range rtDelegationLimit {
		delegations.end(id(n))
	}
	if err := delegations.start("next"); err != nil {
		t.Fatal(err)
	}
	delegations.end("next")
	if _, known := delegations.answer(id(0)); known {
		t.Fatal("kept the oldest ended delegation past the limit")
	}
	if _, known := delegations.answer(id(1)); !known {
		t.Fatal("forgot an ended delegation within the limit")
	}
	if len(delegations.byID) != rtDelegationLimit || len(delegations.order) != rtDelegationLimit {
		t.Fatalf("kept %d delegations in %d places", len(delegations.byID), len(delegations.order))
	}
}
