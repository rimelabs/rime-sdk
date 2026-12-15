package rime

import (
	"context"
	"encoding/json"
	"errors"
	"reflect"
	"testing"
)

func TestRealtimeReasoningEffortIsSentOnlyWhenSupplied(t *testing.T) {
	for _, effort := range []ReasoningEffort{"", ReasoningEffortNone, ReasoningEffortLow, ReasoningEffortMedium, ReasoningEffortMax} {
		options := RealtimeConnectOptions{}
		if effort != "" {
			options.ReasoningEffort = &effort
		}
		_, settings, _, err := rtSettings(options)
		if err != nil {
			t.Fatal(effort, err)
		}
		reasoning, present := settings["reasoning"]
		if effort == "" {
			if present {
				t.Fatal("sent an omitted effort")
			}
			continue
		}
		if !reflect.DeepEqual(reasoning, rtObject{"effort": string(effort)}) {
			t.Fatal(effort, reasoning)
		}
	}
}

func TestRealtimeUnknownReasoningEffortIsRefusedLocally(t *testing.T) {
	for _, effort := range []ReasoningEffort{"high", "minimal", "None", ReasoningEffortUnknown} {
		if _, _, _, err := rtSettings(RealtimeConnectOptions{ReasoningEffort: &effort}); !errors.Is(err, ErrInput) {
			t.Fatal(effort, err)
		}
		if _, err := rtPatch(RealtimeUpdateOptions{ReasoningEffort: &effort}); !errors.Is(err, ErrInput) {
			t.Fatal(effort, err)
		}
	}
}

func TestRealtimeSessionReportsTheEchoedReasoningEffort(t *testing.T) {
	none, low, max := ReasoningEffortNone, ReasoningEffortLow, ReasoningEffortMax
	instructions := "Be brief."
	asked := rtObject{"reasoning": rtObject{"effort": "max"}}
	for _, scenario := range []struct {
		request  RealtimeUpdateOptions
		sent     rtObject
		echoed   string
		reported ReasoningEffort
	}{
		// The server's value wins, whatever was asked.
		{RealtimeUpdateOptions{ReasoningEffort: &max}, asked, "low", ReasoningEffortLow},
		{RealtimeUpdateOptions{ReasoningEffort: &low}, rtObject{"reasoning": rtObject{"effort": "low"}}, "medium", ReasoningEffortMedium},
		{RealtimeUpdateOptions{ReasoningEffort: &none}, rtObject{"reasoning": rtObject{"effort": "none"}}, "max", ReasoningEffortMax},
		// An update of another setting sends no effort and reports the one in force.
		{RealtimeUpdateOptions{Instructions: &instructions}, rtObject{"instructions": instructions}, "none", ReasoningEffortNone},
		// A value this SDK does not know.
		{RealtimeUpdateOptions{ReasoningEffort: &max}, asked, "turbo", ReasoningEffortUnknown},
	} {
		p := newRealtimePeer(t)
		_, s := p.setup(t)
		if s.Info().ReasoningEffort != nil {
			t.Fatal("an effort the server did not publish")
		}
		done := make(chan error, 1)
		result := make(chan SessionInfo, 1)
		go func() {
			info, err := s.Update(context.Background(), scenario.request)
			result <- info
			done <- err
		}()
		q := p.next("session.update")
		if !reflect.DeepEqual(q["session"], scenario.sent) {
			t.Fatal(q)
		}
		p.send(rtObject{"type": "session.updated", "prism_request_event_id": q["event_id"], "session": rtObject{"id": "session-1", "reasoning": rtObject{"effort": scenario.echoed}}})
		rtWait(t, done)
		info := <-result
		if info.ReasoningEffort == nil || *info.ReasoningEffort != scenario.reported {
			t.Fatal(scenario.echoed, info.ReasoningEffort)
		}
		*info.ReasoningEffort = ReasoningEffortMedium
		if stored := s.Info().ReasoningEffort; stored == nil || *stored != scenario.reported {
			t.Fatal("returned effort aliases session state")
		}
	}
}

func TestRealtimeConnectReportsThePublishedReasoningEffort(t *testing.T) {
	p := newRealtimePeerWithViews(t, false, rtObject{"id": "session-1"}, rtObject{"id": "session-1", "voice": "test", "reasoning": rtObject{"effort": "none"}})
	_, s := p.setup(t)
	if effort := s.Info().ReasoningEffort; effort == nil || *effort != ReasoningEffortNone {
		t.Fatal(effort)
	}
}

func TestRealtimeMalformedReasoningEffortEcho(t *testing.T) {
	for _, reasoning := range []any{nil, "low", []any{}, rtObject{}, rtObject{"effort": 1}, rtObject{"effort": nil}} {
		wire, _ := json.Marshal(rtObject{"type": "session.created", "session": rtObject{"id": "session-1", "reasoning": reasoning}})
		if _, err := decodeRealtime(wire, "", RealtimeAudioPCM16); err == nil {
			t.Fatalf("accepted reasoning %#v", reasoning)
		}
	}
}
