package rime

import (
	"context"
	"encoding/json"
	"errors"
	"reflect"
	"strings"
	"testing"
)

var (
	rtGoAhead     = AddedLineSetting{Type: "text", Text: "Sorry, go ahead."}
	rtMissedThat  = AddedLineSetting{Type: "text", Text: "Sorry, I missed that."}
	rtNoLine      = AddedLineSetting{Type: "none"}
	rtPrismsLine  = AddedLineSetting{Type: "auto"}
	rtGoAheadWire = rtObject{"type": "text", "text": "Sorry, go ahead."}
)

// rtUpdateAddedLines sends an update the test acknowledges by hand, and
// returns the session settings Prism received.
func rtUpdateAddedLines(t *testing.T, p *realtimePeer, s *RealtimeSession, o RealtimeUpdateOptions, view rtObject) (rtObject, SessionInfo) {
	t.Helper()
	results := make(chan SessionInfo, 1)
	done := make(chan error, 1)
	go func() {
		info, err := s.Update(context.Background(), o)
		results <- info
		done <- err
	}()
	q := p.next("session.update")
	p.send(rtObject{"type": "session.updated", "prism_request_event_id": q["event_id"], "session": view})
	rtWait(t, done)
	return q["session"].(map[string]any), <-results
}

func TestRealtimeAddedLinesAreSentAndReadBack(t *testing.T) {
	p := newRealtimePeerWithSession(t, false, rtObject{"id": "session-1", "voice": "test",
		"barge_in_opener": rtGoAheadWire, "empty_reply": rtObject{"type": "none"}})
	_, s := p.setupWith(t, RealtimeConnectOptions{BargeInOpener: &rtGoAhead, EmptyReply: &rtNoLine})
	sent := p.update()
	if !reflect.DeepEqual(sent["barge_in_opener"], map[string]any(rtGoAheadWire)) || !reflect.DeepEqual(sent["empty_reply"], map[string]any{"type": "none"}) {
		t.Fatalf("unexpected initial settings: %v", sent)
	}
	if info := s.Info(); info.BargeInOpener != rtGoAhead || info.EmptyReply != rtNoLine {
		t.Fatalf("unexpected confirmed settings: %#v", info)
	}

	// An update sends only the setting it names; the info is what Prism echoes.
	sent, info := rtUpdateAddedLines(t, p, s, RealtimeUpdateOptions{EmptyReply: &rtMissedThat}, rtObject{"id": "session-1", "voice": "test",
		"barge_in_opener": rtGoAheadWire, "empty_reply": rtObject{"type": "text", "text": "Sorry, I missed that."}})
	if want := (map[string]any{"empty_reply": map[string]any{"type": "text", "text": "Sorry, I missed that."}}); !reflect.DeepEqual(sent, want) {
		t.Fatalf("got %v, want %v", sent, want)
	}
	if info.BargeInOpener != rtGoAhead || info.EmptyReply != rtMissedThat || !reflect.DeepEqual(s.Info(), info) {
		t.Fatalf("unexpected confirmed update: %#v", info)
	}

	sent, info = rtUpdateAddedLines(t, p, s, RealtimeUpdateOptions{BargeInOpener: &rtPrismsLine}, rtObject{"id": "session-1", "voice": "test",
		"barge_in_opener": rtObject{"type": "auto"}, "empty_reply": rtObject{"type": "text", "text": "Sorry, I missed that."}})
	if want := (map[string]any{"barge_in_opener": map[string]any{"type": "auto"}}); !reflect.DeepEqual(sent, want) {
		t.Fatalf("got %v, want %v", sent, want)
	}
	if info.BargeInOpener != rtPrismsLine || info.EmptyReply != rtMissedThat {
		t.Fatalf("unexpected confirmed update: %#v", info)
	}
}

func TestRealtimeOmittedAddedLinesStayOutOfTheRequest(t *testing.T) {
	p := newRealtimePeer(t)
	_, s := p.setup(t)
	sent := p.update()
	for _, key := range []string{"barge_in_opener", "empty_reply"} {
		if _, present := sent[key]; present {
			t.Fatalf("sent %s: %v", key, sent)
		}
	}
	// A Prism release without these fields uses its own lines, as auto does.
	if info := s.Info(); info.BargeInOpener != rtPrismsLine || info.EmptyReply != rtPrismsLine {
		t.Fatalf("unpublished settings do not read as auto: %#v", info)
	}
}

func TestRealtimeAddedLineRefusalReachesTheCaller(t *testing.T) {
	p := newRealtimePeerWithSession(t, false, rtObject{"id": "session-1", "voice": "test", "barge_in_opener": rtGoAheadWire})
	_, s := p.setupWith(t, RealtimeConnectOptions{BargeInOpener: &rtGoAhead})
	done := make(chan error, 1)
	go func() {
		_, err := s.Update(context.Background(), RealtimeUpdateOptions{BargeInOpener: &rtNoLine, EmptyReply: &rtMissedThat})
		done <- err
	}()
	q := p.next("session.update")
	p.send(rtObject{"type": "error", "error": rtObject{"code": "invalid_client_event", "message": "the text is blank", "scope": "event", "owner": rtObject{"event_id": q["event_id"]}}})
	var fault *RealtimeFault
	if err := <-done; !errors.As(err, &fault) || fault.Code != "invalid_client_event" || fault.Scope != "event" || fault.Message != "the text is blank" {
		t.Fatalf("unexpected refusal: %v", err)
	}
	if info := s.Info(); info.BargeInOpener != rtGoAhead || info.EmptyReply != rtPrismsLine {
		t.Fatalf("refused update changed settings: %#v", info)
	}
}

func TestRealtimeMalformedAddedLinesFailBeforeSending(t *testing.T) {
	malformed := map[string]AddedLineSetting{
		"unknown type":      {Type: "unknown"},
		"another type":      {Type: "instructions", Text: "Apologize."},
		"no type":           {},
		"text without text": {Type: "text"},
		"text beside auto":  {Type: "auto", Text: "Hmm."},
		"text beside none":  {Type: "none", Text: "Hmm."},
		"blank text":        {Type: "text", Text: " \u3000\t"},
		"501 characters":    {Type: "text", Text: strings.Repeat("é", 501)},
		"invalid UTF-8":     {Type: "text", Text: "Sorry\xff"},
	}
	client, err := NewClient(Config{APIKey: "test"})
	if err != nil {
		t.Fatal(err)
	}
	defer client.Close()
	p := newRealtimePeer(t)
	_, s := p.setup(t)
	for name, setting := range malformed {
		t.Run(name, func(t *testing.T) {
			for _, o := range []RealtimeUpdateOptions{{BargeInOpener: &setting}, {EmptyReply: &setting}} {
				if _, err := s.Update(context.Background(), o); !errors.Is(err, ErrInput) {
					t.Fatalf("update accepted %#v: %v", setting, err)
				}
			}
			// Nothing listens here: a connect that skipped the check fails without ErrInput.
			for _, o := range []RealtimeConnectOptions{{BargeInOpener: &setting}, {EmptyReply: &setting}} {
				o.Endpoint = "ws://127.0.0.1:1/v1/realtime"
				if _, err := client.Realtime.Connect(context.Background(), o); !errors.Is(err, ErrInput) {
					t.Fatalf("connect accepted %#v: %v", setting, err)
				}
			}
		})
	}
	select {
	case q := <-p.requests:
		t.Fatalf("sent %v", q)
	default:
	}

	// The limit counts characters, not bytes.
	longest := AddedLineSetting{Type: "text", Text: strings.Repeat("é", 500)}
	sent, _ := rtUpdateAddedLines(t, p, s, RealtimeUpdateOptions{EmptyReply: &longest}, rtObject{"id": "session-1", "voice": "test"})
	if want := (map[string]any{"empty_reply": map[string]any{"type": "text", "text": longest.Text}}); !reflect.DeepEqual(sent, want) {
		t.Fatalf("got %v, want %v", sent, want)
	}
}

// rtExpectAddedLine compares a decoded added line with a shared protocol
// case's, given in wire form; "unknown" is the SDK's value for a type it does
// not recognize.
func rtExpectAddedLine(t *testing.T, name string, raw json.RawMessage, got AddedLineSetting) {
	t.Helper()
	var want AddedLineSetting
	if err := json.Unmarshal(raw, &want); err != nil {
		t.Fatal(err)
	}
	if got != want {
		t.Fatalf("unexpected %s: %#v, want %#v", name, got, want)
	}
}
