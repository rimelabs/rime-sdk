package rime

import (
	"context"
	"encoding/json"
	"errors"
	"reflect"
	"slices"
	"strings"
	"testing"
	"time"
)

// rtJSONEqual compares a received request field with the JSON a client should send.
func rtJSONEqual(t *testing.T, got any, want string) {
	t.Helper()
	encoded, err := json.Marshal(got)
	if err != nil {
		t.Fatal(err)
	}
	var gotValue, wantValue any
	if err := json.Unmarshal(encoded, &gotValue); err != nil {
		t.Fatal(err)
	}
	if err := json.Unmarshal([]byte(want), &wantValue); err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(gotValue, wantValue) {
		t.Fatalf("sent %s, want %s", encoded, want)
	}
}

func TestRealtimeGreetingAndSilencePromptsSentAtConnect(t *testing.T) {
	p := newRealtimePeer(t)
	interruptible := false
	p.setupWith(t, RealtimeConnectOptions{
		Greeting: &Greeting{Text: "This call is recorded.", Interruptible: &interruptible},
		SilencePrompts: &SilencePrompts{AfterMS: 15000, Prompts: []SpokenLine{
			{Instruction: "Ask if the caller is still there."},
			{Text: "Goodbye."},
		}, Then: SilencePromptsEnd},
	})
	settings := p.update()
	rtJSONEqual(t, settings["greeting"], `{"text":"This call is recorded.","interruptible":false}`)
	rtJSONEqual(t, settings["silence_prompts"], `{"after_ms":15000,"prompts":[{"instruction":"Ask if the caller is still there."},{"text":"Goodbye."}],"then":"end"}`)
}

func TestRealtimeGreetingAndSilencePromptsOmittedUnlessSet(t *testing.T) {
	p := newRealtimePeer(t)
	p.setup(t)
	settings := p.update()
	for _, key := range []string{"greeting", "silence_prompts"} {
		if _, ok := settings[key]; ok {
			t.Fatalf("sent unset %s: %v", key, settings)
		}
	}
}

// Prism owns the defaults of Interruptible and Then, so each is sent only when set.
func TestRealtimeGreetingInterruptibleAndSilencePromptsThenSentOnlyWhenSet(t *testing.T) {
	yes, no := true, false
	for _, scenario := range []struct {
		name          string
		interruptible *bool
		then          SilencePromptsThen
		greeting      string
		prompts       string
	}{
		{"unset", nil, "",
			`{"instruction":"Greet the caller."}`,
			`{"after_ms":5000,"prompts":[{"text":"Are you still there?"}]}`},
		{"set to Prism's defaults", &yes, SilencePromptsWait,
			`{"instruction":"Greet the caller.","interruptible":true}`,
			`{"after_ms":5000,"prompts":[{"text":"Are you still there?"}],"then":"wait"}`},
		{"set to the others", &no, SilencePromptsEnd,
			`{"instruction":"Greet the caller.","interruptible":false}`,
			`{"after_ms":5000,"prompts":[{"text":"Are you still there?"}],"then":"end"}`},
	} {
		t.Run(scenario.name, func(t *testing.T) {
			p := newRealtimePeer(t)
			p.setupWith(t, RealtimeConnectOptions{
				Greeting:       &Greeting{Instruction: "Greet the caller.", Interruptible: scenario.interruptible},
				SilencePrompts: &SilencePrompts{AfterMS: 5000, Prompts: []SpokenLine{{Text: "Are you still there?"}}, Then: scenario.then},
			})
			settings := p.update()
			rtJSONEqual(t, settings["greeting"], scenario.greeting)
			rtJSONEqual(t, settings["silence_prompts"], scenario.prompts)
		})
	}
}

func TestRealtimeSilencePromptsUpdateReplacesAndTurnsOff(t *testing.T) {
	p := newRealtimePeer(t)
	_, s := p.setup(t)
	// Prism confirms the prompts with its default Then filled in.
	view := rtObject{"id": "session-1", "voice": "test",
		"silence_prompts": rtObject{"after_ms": 20000, "prompts": []any{rtObject{"text": "Still there?"}}, "then": "wait"}}
	for _, scenario := range []struct {
		name   string
		update SilencePromptsUpdate
		sent   string
		view   rtObject
		want   *SilencePrompts
	}{
		{name: "replace", update: SilencePrompts{AfterMS: 20000, Prompts: []SpokenLine{{Text: "Still there?"}}},
			sent: `{"silence_prompts":{"after_ms":20000,"prompts":[{"text":"Still there?"}]}}`, view: view,
			want: &SilencePrompts{AfterMS: 20000, Prompts: []SpokenLine{{Text: "Still there?"}}, Then: SilencePromptsWait}},
		{name: "off", update: SilencePromptsOff{}, sent: `{"silence_prompts":null}`,
			view: rtObject{"id": "session-1", "voice": "test"}},
		{name: "off by pointer", update: &SilencePromptsOff{}, sent: `{"silence_prompts":null}`,
			view: rtObject{"id": "session-1", "voice": "test"}},
	} {
		t.Run(scenario.name, func(t *testing.T) {
			done := make(chan error, 1)
			go func() {
				_, err := s.Update(context.Background(), RealtimeUpdateOptions{SilencePrompts: scenario.update})
				done <- err
			}()
			request := p.next("session.update")
			rtJSONEqual(t, request["session"], scenario.sent)
			p.send(rtObject{"type": "session.updated", "prism_request_event_id": request["event_id"], "session": scenario.view})
			rtWait(t, done)
			if got := s.Info().SilencePrompts; !reflect.DeepEqual(got, scenario.want) {
				t.Fatalf("info silence prompts = %#v, want %#v", got, scenario.want)
			}
		})
	}
}

func TestRealtimeGreetingAndSilencePromptsRefuseInvalidInput(t *testing.T) {
	for name, options := range map[string]RealtimeConnectOptions{
		"greeting with text and instruction": {Greeting: &Greeting{Text: "Hi.", Instruction: "Greet."}},
		"greeting without a line":            {Greeting: &Greeting{}},
		"greeting with invalid UTF-8":        {Greeting: &Greeting{Text: "\xff"}},
		"prompt with text and instruction":   {SilencePrompts: &SilencePrompts{AfterMS: 15000, Prompts: []SpokenLine{{Text: "Hi.", Instruction: "Ask."}}}},
		"prompt without a line":              {SilencePrompts: &SilencePrompts{AfterMS: 15000, Prompts: []SpokenLine{{}}}},
		"prompt with invalid UTF-8":          {SilencePrompts: &SilencePrompts{AfterMS: 15000, Prompts: []SpokenLine{{Instruction: "\xff"}}}},
	} {
		t.Run(name, func(t *testing.T) {
			if _, _, _, err := rtSettings(options); !errors.Is(err, ErrInput) {
				t.Fatalf("connect settings error = %v, want ErrInput", err)
			}
		})
	}

	// A refused update sends nothing: the next request is the one that follows it.
	p := newRealtimePeer(t)
	_, s := p.setup(t)
	var missing *SilencePrompts
	for name, update := range map[string]SilencePromptsUpdate{
		"typed nil prompts": missing,
		"prompt line":       SilencePrompts{AfterMS: 15000, Prompts: []SpokenLine{{}}},
	} {
		if _, err := s.Update(context.Background(), RealtimeUpdateOptions{SilencePrompts: update}); !errors.Is(err, ErrInput) {
			t.Fatalf("%s: update error = %v, want ErrInput", name, err)
		}
	}
	speed := 1.1
	done := make(chan error, 1)
	go func() {
		_, err := s.Update(context.Background(), RealtimeUpdateOptions{Speed: &speed})
		done <- err
	}()
	request := p.next("session.update")
	rtJSONEqual(t, request["session"], `{"speed":1.1}`)
	p.send(rtObject{"type": "session.updated", "prism_request_event_id": request["event_id"], "session": rtObject{"id": "session-1", "voice": "test"}})
	rtWait(t, done)
}

// Prism owns the limits on the silence prompts: the SDK sends values outside
// them as given, and Prism's refusal reaches the caller.
func TestRealtimeSilencePromptLimitsBelongToPrism(t *testing.T) {
	hello := SpokenLine{Text: "Hello?"}
	for _, scenario := range []struct {
		name    string
		prompts SilencePrompts
		sent    string
	}{
		{"short wait", SilencePrompts{AfterMS: 1000, Prompts: []SpokenLine{hello}},
			`{"silence_prompts":{"after_ms":1000,"prompts":[{"text":"Hello?"}]}}`},
		{"long wait", SilencePrompts{AfterMS: 90000, Prompts: []SpokenLine{hello}},
			`{"silence_prompts":{"after_ms":90000,"prompts":[{"text":"Hello?"}]}}`},
		{"no prompts", SilencePrompts{AfterMS: 15000},
			`{"silence_prompts":{"after_ms":15000,"prompts":[]}}`},
		{"six prompts", SilencePrompts{AfterMS: 15000, Prompts: slices.Repeat([]SpokenLine{hello}, 6)},
			`{"silence_prompts":{"after_ms":15000,"prompts":[{"text":"Hello?"},{"text":"Hello?"},{"text":"Hello?"},{"text":"Hello?"},{"text":"Hello?"},{"text":"Hello?"}]}}`},
		{"unknown then", SilencePrompts{AfterMS: 15000, Prompts: []SpokenLine{hello}, Then: "hang_up"},
			`{"silence_prompts":{"after_ms":15000,"prompts":[{"text":"Hello?"}],"then":"hang_up"}}`},
	} {
		t.Run(scenario.name, func(t *testing.T) {
			p := newRealtimePeer(t)
			p.passInvalid.Store(true)
			_, s := p.setup(t)
			done := make(chan error, 1)
			go func() {
				_, err := s.Update(context.Background(), RealtimeUpdateOptions{SilencePrompts: scenario.prompts})
				done <- err
			}()
			request := p.next("session.update")
			rtJSONEqual(t, request["session"], scenario.sent)
			if rtValidateRequest(request) == nil {
				t.Fatalf("the schema accepts %v, so Prism would too", request)
			}
			p.send(rtObject{"type": "error", "error": rtObject{"code": "invalid_client_event", "scope": "event", "owner": rtObject{"event_id": request["event_id"]}}})
			var fault *RealtimeFault
			if err := <-done; !errors.As(err, &fault) || fault.Code != "invalid_client_event" {
				t.Fatalf("update error = %v, want Prism's invalid_client_event", err)
			}
			if info := s.Info(); info.SilencePrompts != nil {
				t.Fatalf("refused prompts reached session info: %#v", info.SilencePrompts)
			}
		})
	}
}

func TestRealtimeSessionInfoCarriesGreetingAndSilencePrompts(t *testing.T) {
	p := newRealtimePeerWithSession(t, false, rtObject{"id": "session-1", "voice": "test",
		"greeting":        rtObject{"instruction": "Greet the caller.", "interruptible": true},
		"silence_prompts": rtObject{"after_ms": 15000, "prompts": []any{rtObject{"instruction": "Ask if the caller is still there."}, rtObject{"text": "Goodbye."}}, "then": "end"}})
	_, s := p.setupWith(t, RealtimeConnectOptions{Greeting: &Greeting{Instruction: "Greet the caller."}})
	info := s.Info()
	interruptible := true
	if want := (&Greeting{Instruction: "Greet the caller.", Interruptible: &interruptible}); !reflect.DeepEqual(info.Greeting, want) {
		t.Fatalf("greeting = %#v, want %#v", info.Greeting, want)
	}
	want := &SilencePrompts{AfterMS: 15000, Prompts: []SpokenLine{{Instruction: "Ask if the caller is still there."}, {Text: "Goodbye."}}, Then: SilencePromptsEnd}
	if !reflect.DeepEqual(info.SilencePrompts, want) {
		t.Fatalf("silence prompts = %#v, want %#v", info.SilencePrompts, want)
	}
	// Info returns copies the caller may change.
	*info.Greeting.Interruptible = false
	info.SilencePrompts.Prompts[0].Text = "changed"
	if again := s.Info(); !*again.Greeting.Interruptible || again.SilencePrompts.Prompts[0].Text != "" {
		t.Fatalf("Info shares state: %#v", again)
	}
}

func TestRealtimeGreetingAndSilencePromptCauses(t *testing.T) {
	p := newRealtimePeer(t)
	_, s := p.setup(t)
	for _, cause := range []string{"greeting", "silence_prompt"} {
		p.send(rtObject{"type": "response.created", "response": rtObject{"id": "reply-" + cause, "metadata": rtObject{"prism_cause": cause}}})
		started, ok := rtRecv(t, s).Payload.(ResponseStarted)
		if !ok || started.Cause != cause {
			t.Fatalf("payload = %#v, want cause %s", started, cause)
		}
	}
}

func TestRealtimeIdleTimeoutAfterSilencePrompts(t *testing.T) {
	p := newRealtimePeer(t)
	_, s := p.setup(t)
	p.send(rtObject{"type": "session.idle_timeout", "reason": "silence_prompts", "idle_timeout_s": 15})
	_, err := s.Recv(context.Background())
	var idle *RealtimeIdleTimeout
	if !errors.Is(err, ErrTimeout) || !errors.As(err, &idle) || idle.Reason != "silence_prompts" || idle.IdleTimeoutS != 15 {
		t.Fatalf("error = %v, want silence prompts idle timeout", err)
	}
	if !strings.Contains(err.Error(), "silence prompt") {
		t.Fatalf("message %q does not name the silence prompts", err.Error())
	}
	if (&RealtimeIdleTimeout{IdleTimeoutS: 300, Reason: "idle_timeout"}).Error() != "realtime session idle for 300 seconds" {
		t.Fatal("idle timeout message changed")
	}
}

// Prism keeps speaking a greeting that is not interruptible, so the runner must
// keep playing it when the caller starts talking, and report nothing.
func TestRealtimeRunnerKeepsGreetingThatIsNotInterruptible(t *testing.T) {
	for _, scenario := range []struct {
		name          string
		interruptible *bool
		cut           bool
	}{
		{name: "default greeting is cut", cut: true},
		{name: "greeting that is not interruptible plays on", interruptible: new(bool)},
	} {
		t.Run(scenario.name, func(t *testing.T) {
			p := newRealtimePeerWithSession(t, false, rtObject{"id": "session-1", "voice": "test", "prism_settings_revision": 1, "prism_effective_interrupt_response": true})
			_, s := p.setupWith(t, RealtimeConnectOptions{Greeting: &Greeting{Text: "This call is recorded.", Interruptible: scenario.interruptible}})
			source := &rtControlledSource{stopped: make(chan struct{})}
			playback := &rtControlledPlayback{opened: make(chan *rtControlledOutput, 4), outputs: map[OutputRef]*rtControlledOutput{}}
			ctx, cancel := context.WithCancel(context.Background())
			defer cancel()
			seen := make(chan SessionEvent, 32)
			done := make(chan error, 1)
			go func() {
				done <- (&ConversationRunner{Session: s, Source: source, Playback: playback, OnEvent: func(e SessionEvent) error { seen <- e; return nil }}).Run(ctx)
			}()
			p.send(rtObject{"type": "response.created", "response": rtObject{"id": "greeting", "prism_settings_revision": 1, "metadata": rtObject{"prism_cause": "greeting"}}})
			rtEmitOutput(p, "greeting", "i1")
			o := rtOutput(t, playback)
			rtAwaitRunnerEvent(t, seen, func(e RealtimeEvent) bool { _, ok := e.(AudioDelta); return ok })
			p.send(rtObject{"type": "input_audio_buffer.speech_started", "item_id": "speech", "audio_start_ms": 0})
			rtAwaitRunnerEvent(t, seen, func(e RealtimeEvent) bool { _, ok := e.(SpeechStarted); return ok })
			if got := playback.interrupts.Load(); (got != 0) != scenario.cut {
				t.Fatalf("interrupt calls = %d, want cut %v", got, scenario.cut)
			}
			if scenario.cut {
				q := p.next("conversation.item.truncate")
				p.send(rtObject{"type": "conversation.item.truncated", "item_id": q["item_id"], "audio_end_ms": 12, "content_index": 0})
			} else {
				if o.writes.Load() != 1 {
					t.Fatal("greeting playback lost audio")
				}
				select {
				case q := <-p.requests:
					t.Fatalf("sent %v for a greeting that is not interruptible", q)
				case <-time.After(50 * time.Millisecond):
				}
			}
			cancel()
			select {
			case err := <-done:
				if err != nil && !errors.Is(err, ErrCancelled) {
					t.Fatal(err)
				}
			case <-time.After(3 * time.Second):
				t.Fatal("runner did not stop")
			}
		})
	}
}

// Prism has finished the greeting, but its audio still plays here when the
// caller speaks over the next reply. Only the next reply is cut.
func TestRealtimeRunnerCutsNewerReplyButNotGreetingStillPlaying(t *testing.T) {
	p := newRealtimePeerWithSession(t, false, rtObject{"id": "session-1", "voice": "test", "prism_settings_revision": 1, "prism_effective_interrupt_response": true})
	_, s := p.setupWith(t, RealtimeConnectOptions{Greeting: &Greeting{Text: "This call is recorded.", Interruptible: new(bool)}})
	source := &rtControlledSource{stopped: make(chan struct{})}
	playback := &rtControlledPlayback{opened: make(chan *rtControlledOutput, 4), outputs: map[OutputRef]*rtControlledOutput{}}
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	seen := make(chan SessionEvent, 64)
	done := make(chan error, 1)
	go func() {
		done <- (&ConversationRunner{Session: s, Source: source, Playback: playback, OnEvent: func(e SessionEvent) error { seen <- e; return nil }}).Run(ctx)
	}()
	p.send(rtObject{"type": "response.created", "response": rtObject{"id": "greeting", "prism_settings_revision": 1, "metadata": rtObject{"prism_cause": "greeting"}}})
	rtEmitOutput(p, "greeting", "greeting-audio")
	greeting := rtOutput(t, playback)
	p.ended("greeting")
	p.send(rtObject{"type": "response.created", "response": rtObject{"id": "next", "prism_settings_revision": 1}})
	rtEmitOutput(p, "next", "next-audio")
	next := rtOutput(t, playback)
	p.send(rtObject{"type": "input_audio_buffer.speech_started", "item_id": "speech", "audio_start_ms": 0})
	rtAwaitRunnerEvent(t, seen, func(e RealtimeEvent) bool { _, ok := e.(SpeechStarted); return ok })
	if got := playback.cutOutputs(); !reflect.DeepEqual(got, []OutputRef{next.ref}) {
		t.Fatalf("cut outputs = %v, want only %v", got, next.ref)
	}
	q := p.next("conversation.item.truncate")
	if q["item_id"] != "next-audio" || q["audio_end_ms"] != float64(12) {
		t.Fatalf("truncate = %v, want next-audio at 12 ms", q)
	}
	p.send(rtObject{"type": "conversation.item.truncated", "item_id": q["item_id"], "audio_end_ms": 12, "content_index": 0, "prism_request_event_id": q["event_id"]})
	greeting.receipt <- 40
	q = p.next("prism.playback.drained")
	if q["response_id"] != "greeting" || q["played_ms"] != float64(40) {
		t.Fatalf("drained = %v, want the greeting at 40 ms", q)
	}
	cancel()
	select {
	case err := <-done:
		if err != nil && !errors.Is(err, ErrCancelled) {
			t.Fatal(err)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("runner did not stop")
	}
}

func TestRealtimeRequestReplySendsSayAndInterruptible(t *testing.T) {
	no := false
	for name, scenario := range map[string]struct {
		options ReplyOptions
		want    string
	}{
		"say that is not interruptible":         {ReplyOptions{Say: "I'm transferring you now.", Interruptible: &no}, `{"say":"I'm transferring you now.","interruptible":false}`},
		"say":                                   {ReplyOptions{Say: "One moment."}, `{"say":"One moment."}`},
		"instruction that is not interruptible": {ReplyOptions{Instruction: "Read the disclosure.", Interruptible: &no}, `{"prism_instruction":"Read the disclosure.","interruptible":false}`},
		"only not interruptible":                {ReplyOptions{Interruptible: &no}, `{"interruptible":false}`},
		"instruction":                           {ReplyOptions{Instruction: "Ask if the caller is still there."}, `{"prism_instruction":"Ask if the caller is still there."}`},
	} {
		t.Run(name, func(t *testing.T) {
			p := newRealtimePeer(t)
			_, s := p.setup(t)
			p.send(rtObject{"type": "prism.typed_input.ready"})
			done := make(chan error, 1)
			go func() {
				_, err := s.RequestReply(context.Background(), scenario.options)
				done <- err
			}()
			request := p.next("response.create")
			response := request["response"].(map[string]any)
			if cause := response["metadata"].(map[string]any)["prism_cause"]; cause != "proactive" {
				t.Fatalf("prism_cause = %v, want proactive", cause)
			}
			delete(response, "metadata")
			rtJSONEqual(t, response, scenario.want)
			p.accept(request, "reply-1")
			rtWait(t, done)
		})
	}
}

func TestRealtimeRequestReplyRefusesInvalidSay(t *testing.T) {
	p := newRealtimePeer(t)
	_, s := p.setup(t)
	// A tool call with its result recorded, so a report request for it is
	// otherwise valid.
	_ = p.turn(s, "reply-1")
	rtRecv(t, s)
	rtRecv(t, s)
	p.send(rtObject{"type": "response.function_call_arguments.done", "response_id": "reply-1", "item_id": "call-item", "call_id": "call-1", "name": "lookup", "arguments": "{}"})
	call := rtRecv(t, s).Payload.(ToolCall).Call
	p.ended("reply-1")
	rtRecv(t, s)
	done := make(chan error, 1)
	go func() { done <- s.SubmitToolResult(context.Background(), call, "shipped") }()
	q := p.next("conversation.item.create")
	p.send(rtObject{"type": "conversation.item.created", "prism_request_event_id": q["event_id"], "item": rtObject{"type": "function_call_output", "call_id": "call-1"}})
	rtWait(t, done)
	p.send(rtObject{"type": "prism.typed_input.ready"})

	no := false
	for name, options := range map[string]ReplyOptions{
		"say and instruction":    {Say: "Hi.", Instruction: "Greet the caller."},
		"say with a tool call":   {Say: "Your order shipped.", ToolCall: &call},
		"blank say":              {Say: " "},
		"say with invalid UTF-8": {Say: "\xff"},
	} {
		if _, err := s.RequestReply(context.Background(), options); !errors.Is(err, ErrInput) {
			t.Fatalf("%s: error = %v, want ErrInput", name, err)
		}
	}
	rtNoWrites(t, p)

	go func() {
		_, err := s.RequestReply(context.Background(), ReplyOptions{Instruction: "Tell the caller the order shipped.", Interruptible: &no, ToolCall: &call})
		done <- err
	}()
	q = p.next("response.create")
	response := q["response"].(map[string]any)
	if response["prism_call_id"] != "call-1" || response["interruptible"] != false {
		t.Fatalf("report request = %v", response)
	}
	p.accept(q, "report")
	rtWait(t, done)
}

func TestRealtimeRunnerKeepsSayThatIsNotInterruptible(t *testing.T) {
	for _, scenario := range []struct {
		name          string
		interruptible bool
	}{
		{name: "interruptible say is cut", interruptible: true},
		{name: "say that is not interruptible plays on"},
	} {
		t.Run(scenario.name, func(t *testing.T) {
			p := newRealtimePeerWithSession(t, false, rtObject{"id": "session-1", "voice": "test", "prism_settings_revision": 1, "prism_effective_interrupt_response": true})
			_, s := p.setup(t)
			source := &rtControlledSource{stopped: make(chan struct{})}
			playback := &rtControlledPlayback{opened: make(chan *rtControlledOutput, 4), outputs: map[OutputRef]*rtControlledOutput{}}
			ctx, cancel := context.WithCancel(context.Background())
			defer cancel()
			seen := make(chan SessionEvent, 32)
			done := make(chan error, 1)
			go func() {
				done <- (&ConversationRunner{Session: s, Source: source, Playback: playback, OnEvent: func(e SessionEvent) error { seen <- e; return nil }}).Run(ctx)
			}()
			p.send(rtObject{"type": "prism.typed_input.ready"})
			replied := make(chan error, 1)
			go func() {
				_, err := s.RequestReply(ctx, ReplyOptions{Say: "I'm transferring you to billing now.", Interruptible: &scenario.interruptible})
				replied <- err
			}()
			q := p.next("response.create")
			p.send(rtObject{"type": "response.created", "prism_request_event_id": q["event_id"], "response": rtObject{"id": "say", "prism_settings_revision": 1, "metadata": rtObject{"prism_cause": "proactive"}}})
			rtWait(t, replied)
			rtEmitOutput(p, "say", "i1")
			o := rtOutput(t, playback)
			rtAwaitRunnerEvent(t, seen, func(e RealtimeEvent) bool { _, ok := e.(AudioDelta); return ok })
			p.send(rtObject{"type": "input_audio_buffer.speech_started", "item_id": "speech", "audio_start_ms": 0})
			rtAwaitRunnerEvent(t, seen, func(e RealtimeEvent) bool { _, ok := e.(SpeechStarted); return ok })
			if got := playback.interrupts.Load(); (got != 0) != scenario.interruptible {
				t.Fatalf("interrupt calls = %d, want cut %v", got, scenario.interruptible)
			}
			if scenario.interruptible {
				q := p.next("conversation.item.truncate")
				p.send(rtObject{"type": "conversation.item.truncated", "item_id": q["item_id"], "audio_end_ms": 12, "content_index": 0})
			} else if o.writes.Load() != 1 {
				t.Fatal("say playback lost audio")
			}
			cancel()
			select {
			case err := <-done:
				if err != nil && !errors.Is(err, ErrCancelled) {
					t.Fatal(err)
				}
			case <-time.After(3 * time.Second):
				t.Fatal("runner did not stop")
			}
		})
	}
}
