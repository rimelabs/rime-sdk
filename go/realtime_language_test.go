package rime

import (
	"context"
	"errors"
	"testing"
)

func TestRealtimeLanguageIsSentOnlyWhenSupplied(t *testing.T) {
	for _, language := range []string{"", "es", "de-DE"} {
		p := newRealtimePeer(t)
		_, s := p.setupWith(t, RealtimeConnectOptions{Language: language})
		settings := <-p.updates
		sent, present := settings["language"]
		if language == "" && present {
			t.Fatal("sent an omitted language")
		}
		if language != "" && sent != language {
			t.Fatal(language, sent)
		}
		// The test server's session.updated names no language, as servers before the field do.
		if s.Info().Language != nil {
			t.Fatal("a language the server did not publish", *s.Info().Language)
		}
	}
}

func TestRealtimeSessionReportsTheResolvedLanguage(t *testing.T) {
	// Prism resolves "es-MX" to "es" and publishes it with every update.
	p := newRealtimePeerWithSession(t, false, rtObject{"id": "session-1", "voice": "test", "language": "es"})
	_, s := p.setupWith(t, RealtimeConnectOptions{Language: "es-MX"})
	if settings := <-p.updates; settings["language"] != "es-MX" {
		t.Fatal(settings)
	}
	if language := s.Info().Language; language == nil || *language != "es" {
		t.Fatal(language)
	}
	instructions := "Billing"
	done := make(chan error, 1)
	result := make(chan SessionInfo, 1)
	go func() {
		info, err := s.Update(context.Background(), RealtimeUpdateOptions{Instructions: &instructions})
		result <- info
		done <- err
	}()
	q := p.next("session.update")
	// The first update fixes the language, so a later update leaves it out.
	if _, present := q["session"].(map[string]any)["language"]; present {
		t.Fatal(q)
	}
	p.send(rtObject{"type": "session.updated", "prism_request_event_id": q["event_id"], "session": rtObject{"id": "session-1", "voice": "test", "language": "es"}})
	rtWait(t, done)
	info := <-result
	if info.Language == nil || *info.Language != "es" {
		t.Fatal(info.Language)
	}
	*info.Language = "de"
	if stored := s.Info().Language; stored == nil || *stored != "es" {
		t.Fatal("returned language aliases session state")
	}
}

func TestRealtimeLanguageTheDeploymentDoesNotSpeakIsRefused(t *testing.T) {
	p := newRealtimePeer(t)
	refusal := "invalid_language"
	p.refusal.Store(&refusal)
	_, _, err := p.connect(t, RealtimeConnectOptions{Language: "xx"}, nil)
	var fault *RealtimeFault
	if !errors.As(err, &fault) || fault.Code != "invalid_language" {
		t.Fatal(err)
	}
	if settings := <-p.updates; settings["language"] != "xx" {
		t.Fatal(settings)
	}
}

func TestRealtimeBlankLanguageIsRefusedLocally(t *testing.T) {
	for _, language := range []string{" ", "\t\n", "\xff"} {
		if _, _, _, err := rtSettings(RealtimeConnectOptions{Language: language}); !errors.Is(err, ErrInput) {
			t.Fatalf("%q: %v", language, err)
		}
	}
}
