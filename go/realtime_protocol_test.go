package rime

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"reflect"
	"strings"
	"testing"
)

func TestRealtimeSharedProtocol(t *testing.T) {
	raw, err := os.ReadFile("testdata/prism/protocol.json")
	if err != nil {
		t.Fatal(err)
	}
	var cases []struct {
		Name              string          `json:"name"`
		Event             json.RawMessage `json:"event"`
		Invalid           bool            `json:"invalid"`
		Expected          string          `json:"expected_kind"`
		BargeInOpener     json.RawMessage `json:"expected_barge_in_opener"`
		EmptyReply        json.RawMessage `json:"expected_empty_reply"`
		Usage             json.RawMessage `json:"expected_usage"`
		InstructionItemID *string         `json:"expected_instruction_item_id"`
		IdleTimeoutS      *float64        `json:"expected_idle_timeout_s"`
		KeptText          *string         `json:"expected_kept_text"`
		MinSilenceMS      json.RawMessage `json:"expected_min_silence_ms"`
		ContextTerms      json.RawMessage `json:"expected_context_terms"`
		CustomLexicon     json.RawMessage `json:"expected_custom_lexicon"`
		Language          json.RawMessage `json:"expected_language"`
		InputAudioFormat  *string         `json:"expected_input_audio_format"`
		OutputAudioFormat *string         `json:"expected_output_audio_format"`
		Reason            *string         `json:"expected_reason"`
		IdleReason        *string         `json:"expected_idle_reason"`
		Cause             *string         `json:"expected_cause"`
		Greeting          json.RawMessage `json:"expected_greeting"`
		SilencePrompts    json.RawMessage `json:"expected_silence_prompts"`
		Fault             *struct {
			Code       string `json:"code"`
			Scope      string `json:"scope"`
			ReviewID   string `json:"review_id"`
			ResponseID string `json:"response_id"`
		} `json:"expected_fault"`
		Truncation *struct {
			ItemsLeftOut    uint64  `json:"items_left_out"`
			FirstKeptItemID *string `json:"first_kept_item_id"`
		} `json:"expected_truncation"`
		// DelegationSettings is the session view's delegation as sent, or null.
		DelegationSettings json.RawMessage `json:"expected_delegation_settings"`
		Delegation         *struct {
			DelegationID string  `json:"delegation_id"`
			ResponseID   string  `json:"response_id"`
			Expert       *string `json:"expert"`
			Status       string  `json:"status"`
			Answer       *string `json:"answer"`
		} `json:"expected_delegation"`
	}
	if err = json.Unmarshal(raw, &cases); err != nil {
		t.Fatal(err)
	}
	for _, c := range cases {
		t.Run(c.Name, func(t *testing.T) {
			e, err := decodeRealtime(c.Event, "session-1", RealtimeAudioPCM16)
			if c.Invalid {
				if err == nil {
					t.Fatal("accepted malformed event")
				}
				return
			}
			if err != nil {
				t.Fatal(err)
			}
			kind := "ignored"
			if e != nil {
				kind = e.kind
			}
			if kind != c.Expected {
				t.Fatalf("got %s, want %s", kind, c.Expected)
			}
			if c.Fault != nil {
				fault := e.payload.(FaultEvent).Fault
				if fault.Code != c.Fault.Code || fault.Scope != c.Fault.Scope || fault.ReviewID != c.Fault.ReviewID || fault.ResponseID != c.Fault.ResponseID {
					t.Fatalf("unexpected fault: %#v", fault)
				}
			}
			if c.MinSilenceMS != nil {
				var want *uint64
				if err := json.Unmarshal(c.MinSilenceMS, &want); err != nil {
					t.Fatal(err)
				}
				payload, ok := e.payload.(SpeechStopped)
				if !ok || !reflect.DeepEqual(payload.EndOfTurnMinSilenceMS, want) {
					t.Fatalf("unexpected minimum silence: %#v", e.payload)
				}
			}
			if c.ContextTerms != nil {
				var want []string
				if err := json.Unmarshal(c.ContextTerms, &want); err != nil {
					t.Fatal(err)
				}
				if !reflect.DeepEqual(e.info.ContextTerms, want) {
					t.Fatalf("unexpected context terms: %#v", e.info.ContextTerms)
				}
			}
			if c.Language != nil {
				var want *string
				if err := json.Unmarshal(c.Language, &want); err != nil {
					t.Fatal(err)
				}
				if !reflect.DeepEqual(e.info.Language, want) {
					t.Fatalf("unexpected language: %#v", e.info.Language)
				}
			}
			if c.CustomLexicon != nil {
				var want []PronunciationEntry
				if err := json.Unmarshal(c.CustomLexicon, &want); err != nil {
					t.Fatal(err)
				}
				if !reflect.DeepEqual(e.info.CustomLexicon, want) {
					t.Fatalf("unexpected custom lexicon: %#v", e.info.CustomLexicon)
				}
			}
			if c.BargeInOpener != nil {
				rtExpectAddedLine(t, "barge-in opener", c.BargeInOpener, e.info.BargeInOpener)
			}
			if c.EmptyReply != nil {
				rtExpectAddedLine(t, "empty reply", c.EmptyReply, e.info.EmptyReply)
			}
			if c.DelegationSettings != nil {
				var view *struct {
					Client struct {
						TimeoutMS int `json:"timeout_ms"`
					} `json:"client"`
					Filler DelegationFiller `json:"filler"`
				}
				if err := json.Unmarshal(c.DelegationSettings, &view); err != nil {
					t.Fatal(err)
				}
				// A view without client delegation reads as no Delegation at all,
				// not as a nil *ClientDelegation inside one.
				var want Delegation
				if view != nil {
					want = &ClientDelegation{TimeoutMS: view.Client.TimeoutMS, Filler: &view.Filler}
				}
				if !reflect.DeepEqual(e.info.Delegation, want) {
					t.Fatalf("unexpected delegation settings: %#v", e.info.Delegation)
				}
			}
			if want := c.Delegation; want != nil {
				ref := DelegationRef{"session-1", want.DelegationID}
				switch p := e.payload.(type) {
				case DelegationStarted:
					if p.Delegation != ref || p.Response != (ResponseRef{"session-1", want.ResponseID}) || p.Expert != rtOptional(want.Expert) {
						t.Fatalf("unexpected delegation start: %#v", p)
					}
				case DelegationEnded:
					if p.Delegation != ref || p.Status != want.Status || p.Answer != rtOptional(want.Answer) {
						t.Fatalf("unexpected delegation end: %#v", p)
					}
				default:
					t.Fatalf("not a delegation event: %#v", e.payload)
				}
			}
			if c.InputAudioFormat != nil {
				rtExpectAudioFormat(t, "input", *c.InputAudioFormat, e.info.InputAudioFormat)
			}
			if c.OutputAudioFormat != nil {
				rtExpectAudioFormat(t, "output", *c.OutputAudioFormat, e.info.OutputAudioFormat)
			}
			if c.Reason != nil {
				payload, ok := e.payload.(ResponseEnded)
				if !ok || payload.Reason != *c.Reason {
					t.Fatalf("unexpected response end reason: %#v", e.payload)
				}
			}
			if kind == "item.truncated" {
				payload, ok := e.payload.(ItemTruncated)
				if !ok || !reflect.DeepEqual(payload.KeptText, c.KeptText) || payload.ItemID != "retained-item" || payload.ContentIndex != 0 || payload.AudioEndMS != 1200 {
					t.Fatalf("unexpected truncation: %#v", e.payload)
				}
			}
			if kind == "response.ended" {
				var want *ResponseTruncation
				if c.Truncation != nil {
					want = &ResponseTruncation{ItemsLeftOut: c.Truncation.ItemsLeftOut, FirstKeptItemID: c.Truncation.FirstKeptItemID}
				}
				if !reflect.DeepEqual(e.payload.(ResponseEnded).Truncation, want) {
					t.Fatalf("unexpected response truncation: %#v", e.payload)
				}
				if c.Usage != nil {
					var expected *ResponseUsage
					if err := json.Unmarshal(c.Usage, &expected); err != nil {
						t.Fatal(err)
					}
					if !reflect.DeepEqual(e.payload.(ResponseEnded).Usage, expected) {
						t.Fatalf("unexpected response usage: %#v", e.payload)
					}
				}
			}
			if c.InstructionItemID != nil {
				if e.payload.(ResponseStarted).InstructionItemID != *c.InstructionItemID {
					t.Fatalf("unexpected instruction ID: %#v", e.payload)
				}
			}
			if c.IdleTimeoutS != nil && e.idleTimeoutS != *c.IdleTimeoutS {
				t.Fatalf("unexpected idle timeout: %#v", e)
			}
			if c.IdleReason != nil && e.idleReason != *c.IdleReason {
				t.Fatalf("unexpected idle reason: %#v", e)
			}
			if c.Cause != nil {
				if payload, ok := e.payload.(ResponseStarted); !ok || payload.Cause != *c.Cause {
					t.Fatalf("unexpected cause: %#v", e.payload)
				}
			}
			if c.Greeting != nil {
				if want := rtExpectedGreeting(t, c.Greeting); !reflect.DeepEqual(e.info.Greeting, want) {
					t.Fatalf("unexpected greeting: %#v, want %#v", e.info.Greeting, want)
				}
			}
			if c.SilencePrompts != nil {
				if want := rtExpectedSilencePrompts(t, c.SilencePrompts); !reflect.DeepEqual(e.info.SilencePrompts, want) {
					t.Fatalf("unexpected silence prompts: %#v, want %#v", e.info.SilencePrompts, want)
				}
			}
		})
	}
}

// rtExpectedLine reads a shared case's spoken line in wire form.
type rtExpectedLine struct {
	Text        string `json:"text"`
	Instruction string `json:"instruction"`
}

func rtExpectedGreeting(t *testing.T, raw json.RawMessage) *Greeting {
	t.Helper()
	var wire *struct {
		rtExpectedLine
		Interruptible *bool `json:"interruptible"`
	}
	if err := json.Unmarshal(raw, &wire); err != nil {
		t.Fatal(err)
	}
	if wire == nil {
		return nil
	}
	return &Greeting{Text: wire.Text, Instruction: wire.Instruction, Interruptible: wire.Interruptible}
}

func rtExpectedSilencePrompts(t *testing.T, raw json.RawMessage) *SilencePrompts {
	t.Helper()
	var wire *struct {
		AfterMS uint64           `json:"after_ms"`
		Prompts []rtExpectedLine `json:"prompts"`
		Then    string           `json:"then"`
	}
	if err := json.Unmarshal(raw, &wire); err != nil {
		t.Fatal(err)
	}
	if wire == nil {
		return nil
	}
	prompts := make([]SpokenLine, 0, len(wire.Prompts))
	for _, line := range wire.Prompts {
		prompts = append(prompts, SpokenLine(line))
	}
	return &SilencePrompts{AfterMS: wire.AfterMS, Prompts: prompts, Then: SilencePromptsThen(wire.Then)}
}

// rtOptional reads an absent fixture string as the empty string the SDK reports.
func rtOptional(value *string) string {
	if value == nil {
		return ""
	}
	return *value
}

func TestRealtimeReviewFaultRequiresOwnerID(t *testing.T) {
	for _, owner := range []string{`null`, `{}`, `{"review_id":null}`, `{"review_id":""}`} {
		raw := []byte(`{"type":"error","error":{"scope":"review","code":"review_timeout","owner":` + owner + `}}`)
		if _, err := decodeRealtime(raw, "session-1", RealtimeAudioPCM16); !errors.Is(err, ErrStream) {
			t.Fatalf("accepted review fault owner %s: %v", owner, err)
		}
	}
	for _, scope := range []string{"event", "response", "session"} {
		raw := []byte(`{"type":"error","error":{"scope":"` + scope + `","code":"future_error"}}`)
		if _, err := decodeRealtime(raw, "session-1", RealtimeAudioPCM16); err != nil {
			t.Fatalf("legacy %s fault rejected: %v", scope, err)
		}
	}
}

func TestRealtimeNudgeInstructionAndUsage(t *testing.T) {
	p := newRealtimePeer(t)
	_, s := p.setup(t)
	p.send(rtObject{"type": "prism.typed_input.ready"})
	result := make(chan ResponseRef, 1)
	done := make(chan error, 1)
	go func() {
		ref, err := s.RequestReply(context.Background(), ReplyOptions{Instruction: "Check in."})
		result <- ref
		done <- err
	}()
	q := p.next("response.create")
	p.send(rtObject{"type": "response.created", "prism_request_event_id": q["event_id"], "response": rtObject{"id": "reply-1", "metadata": rtObject{"prism_cause": "proactive", "prism_instruction_item_id": "item-instruction"}}})
	rtWait(t, done)
	rtRecv(t, s)
	started := rtRecv(t, s).Payload.(ResponseStarted)
	if started.Response != <-result || started.InstructionItemID != "item-instruction" {
		t.Fatal(started)
	}
	p.send(rtObject{"type": "response.done", "response": rtObject{"id": "reply-1", "status": "completed", "usage": rtObject{"input_tokens": 10, "output_tokens": 3, "total_tokens": 13, "context_window": 65536}}})
	ended := rtRecv(t, s).Payload.(ResponseEnded)
	if !reflect.DeepEqual(ended.Usage, &ResponseUsage{InputTokens: 10, OutputTokens: 3, TotalTokens: 13, ContextWindow: 65536}) {
		t.Fatal(ended)
	}
	go func() { done <- s.DeleteItem(context.Background(), started.InstructionItemID) }()
	q = p.next("conversation.item.delete")
	if q["item_id"] != "item-instruction" {
		t.Fatal(q)
	}
	p.send(rtObject{"type": "conversation.item.deleted", "prism_request_event_id": q["event_id"], "item_id": "item-instruction"})
	rtWait(t, done)
}

func TestRealtimeRequestMetadata(t *testing.T) {
	for _, kind := range []string{"text", "nudge"} {
		t.Run(kind, func(t *testing.T) {
			p := newRealtimePeer(t)
			_, s := p.setup(t)
			p.send(rtObject{"type": "prism.typed_input.ready"})
			labels := map[string]string{"step": "one"}
			done := make(chan error, 1)
			cause := "user_text"
			if kind == "text" {
				go func() {
					_, err := s.SendTextWithOptions(context.Background(), "hello", ReplyRequestOptions{Metadata: labels})
					done <- err
				}()
			} else {
				cause = "proactive"
				go func() {
					_, err := s.RequestReplyWithOptions(context.Background(), ReplyOptions{}, ReplyRequestOptions{Metadata: labels})
					done <- err
				}()
			}
			q := p.next("response.create")
			metadata := q["response"].(map[string]any)["metadata"]
			want := map[string]any{"step": "one", "prism_cause": cause}
			if !reflect.DeepEqual(metadata, want) || labels["step"] != "one" {
				t.Fatal(q, labels)
			}
			p.accept(q, "reply-1")
			rtWait(t, done)
		})
	}
}

func TestRealtimeReservedRequestMetadataIsRejected(t *testing.T) {
	p := newRealtimePeer(t)
	_, s := p.setup(t)
	_, err := s.RequestReplyWithOptions(context.Background(), ReplyOptions{}, ReplyRequestOptions{Metadata: map[string]string{"prism_cause": "user_text"}})
	if !errors.Is(err, ErrInput) {
		t.Fatal(err)
	}
	select {
	case q := <-p.requests:
		t.Fatal(q)
	default:
	}
}

func TestRealtimeIdleTimeoutIsTerminal(t *testing.T) {
	p := newRealtimePeer(t)
	_, s := p.setup(t)
	done := make(chan error, 1)
	go func() {
		_, err := s.AddMessage(context.Background(), "user", "history")
		done <- err
	}()
	p.next("conversation.item.create")
	p.send(rtObject{"type": "session.idle_timeout", "reason": "idle_timeout", "idle_timeout_s": 300})
	err := <-done
	var idle *RealtimeIdleTimeout
	if !errors.Is(err, ErrTimeout) || !errors.As(err, &idle) || idle.IdleTimeoutS != 300 {
		t.Fatal(err)
	}
	_, err = s.Recv(context.Background())
	if !errors.As(err, &idle) || idle.IdleTimeoutS != 300 {
		t.Fatal(err)
	}
}

func TestRealtimeDuplicateToolNamesDoNotConnect(t *testing.T) {
	p := newRealtimePeer(t)
	client, err := NewClient(Config{APIKey: "test"})
	if err != nil {
		t.Fatal(err)
	}
	defer client.Close()
	_, err = client.Realtime.Connect(context.Background(), RealtimeConnectOptions{
		Endpoint: "ws" + strings.TrimPrefix(p.server.URL, "http") + "/v1/realtime",
		Tools: []ToolDefinition{
			{Name: "lookup", Parameters: map[string]any{"type": "object"}},
			{Name: "lookup", Parameters: map[string]any{"type": "string"}},
		},
	})
	if !errors.Is(err, ErrInput) {
		t.Fatal(err)
	}
	select {
	case <-p.conn:
		t.Fatal("invalid options opened a connection")
	default:
	}
}

func TestRealtimeOptionsValidateBeforeConnection(t *testing.T) {
	client, e := NewClient(Config{APIKey: "test"})
	if e != nil {
		t.Fatal(e)
	}
	defer client.Close()
	cases := []RealtimeConnectOptions{
		{Endpoint: "ws://example.com/v1/realtime"}, {Endpoint: "wss://example.com/wrong"}, {Endpoint: "wss://user:password@example.com/v1/realtime"},
		{TurnDetection: TurnDetection{Eagerness: "invalid"}}, {TurnDetection: TurnDetection{EndOfTurnTimeoutMS: 999}},
		{Tools: []ToolDefinition{{Name: "tool", Parameters: map[string]any{}, PrismFiller: &PrismFiller{Type: "text", Text: " "}}}},
		{Tools: []ToolDefinition{{Name: "tool", Parameters: map[string]any{}, PrismFiller: &PrismFiller{Type: "none", Text: "invalid"}}}},
		{RequestID: "  "}, {RequestID: "line\nbreak"}, {RequestID: "é"},
		{ResponseMetadata: map[string]string{"step": "\xff"}},
	}
	for _, options := range cases {
		if _, e := client.Realtime.Connect(context.Background(), options); !errors.Is(e, ErrInput) {
			t.Fatalf("%+v: %v", options, e)
		}
	}
}

func TestRealtimeResponseStartedLabelsAndInputs(t *testing.T) {
	started := func(response rtObject) ResponseStarted {
		t.Helper()
		response["id"] = "reply-1"
		b, _ := json.Marshal(rtObject{"type": "response.created", "response": response})
		w, e := decodeRealtime(b, "session-1", RealtimeAudioPCM16)
		if e != nil {
			t.Fatal(e)
		}
		return w.payload.(ResponseStarted)
	}
	r := started(rtObject{"metadata": rtObject{"prism_cause": "user_text", "prism_input_item_id": "item-3", "step": "3", "nested": rtObject{"a": 1}}})
	if !reflect.DeepEqual(r.Metadata, map[string]string{"step": "3"}) || !reflect.DeepEqual(r.InputItemIDs, []string{"item-3"}) {
		t.Fatalf("%+v", r)
	}
	if r = started(rtObject{"prism_input_item_ids": []string{"item-1", "item-2"}}); !reflect.DeepEqual(r.InputItemIDs, []string{"item-1", "item-2"}) {
		t.Fatalf("%+v", r)
	}
	if r = started(rtObject{}); len(r.Metadata) != 0 || len(r.InputItemIDs) != 0 {
		t.Fatalf("%+v", r)
	}
}
