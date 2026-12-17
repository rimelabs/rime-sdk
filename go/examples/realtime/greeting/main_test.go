package main

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"errors"
	"os"
	"reflect"
	"testing"
	"time"

	rime "github.com/rimelabs/rime-sdk/go"
	"github.com/rimelabs/rime-sdk/go/examples/realtime/internal/testpeer"
)

func TestCallEndsAfterTheSilencePrompts(t *testing.T) {
	t.Chdir(t.TempDir())
	p := testpeer.New(t)
	done := testpeer.Run(run)
	settings := p.Update()["session"].(map[string]any)
	sentJSON(t, settings["greeting"], `{"text":"Thanks for calling Skyvale. How can I help?"}`)
	sentJSON(t, settings["silence_prompts"], `{"after_ms":15000,"prompts":[{"instruction":"Ask if the caller is still there."},{"text":"I'll end the call now. Goodbye."}],"then":"end"}`)
	// Each reply has its own audio, so the file shows all three in order.
	for i, cause := range []string{"greeting", "silence_prompt", "silence_prompt"} {
		id := cause + string(rune('0'+i))
		p.Send(testpeer.Object{"type": "response.created", "response": testpeer.Object{"id": id, "metadata": testpeer.Object{"prism_cause": cause}}})
		p.Send(testpeer.Object{"type": "response.output_item.added", "response_id": id, "output_index": 0, "item": testpeer.Object{"type": "message", "id": id}})
		p.Send(testpeer.Object{"type": "response.audio.delta", "response_id": id, "item_id": id, "output_index": 0, "content_index": 0, "delta": base64.StdEncoding.EncodeToString([]byte{byte(i + 1), 0})})
		p.Send(testpeer.Object{"type": "response.done", "response": testpeer.Object{"id": id, "status": "completed"}})
	}
	// A failure is reported before queued events, so wait until the example
	// has written every reply's audio.
	for deadline := time.Now().Add(4 * time.Second); ; time.Sleep(5 * time.Millisecond) {
		if info, err := os.Stat("greeting.pcm"); err == nil && info.Size() == 6 {
			break
		}
		if time.Now().After(deadline) {
			t.Fatal("the example did not write every reply's audio")
		}
	}
	p.Send(testpeer.Object{"type": "session.idle_timeout", "reason": "silence_prompts", "idle_timeout_s": 15})
	if err := testpeer.Result(t, done); err != nil {
		t.Fatalf("error = %v, want the call to end cleanly", err)
	}
	if saved, err := os.ReadFile("greeting.pcm"); err != nil || !bytes.Equal(saved, []byte{1, 0, 2, 0, 3, 0}) {
		t.Fatalf("greeting.pcm = %v, %v, want the three replies' audio in order", saved, err)
	}
}

func TestIdleTimeoutRemainsAnError(t *testing.T) {
	t.Chdir(t.TempDir())
	p := testpeer.New(t)
	done := testpeer.Run(run)
	p.Update()
	p.Send(testpeer.Object{"type": "session.idle_timeout", "reason": "idle_timeout", "idle_timeout_s": 300})
	var idle *rime.RealtimeIdleTimeout
	if err := testpeer.Result(t, done); !errors.As(err, &idle) || idle.Reason != "idle_timeout" {
		t.Fatalf("error = %v, want the idle timeout", err)
	}
}

func sentJSON(t *testing.T, got any, want string) {
	t.Helper()
	encoded, err := json.Marshal(got)
	if err != nil {
		t.Fatal(err)
	}
	var gotValue, wantValue any
	if json.Unmarshal(encoded, &gotValue) != nil || json.Unmarshal([]byte(want), &wantValue) != nil || !reflect.DeepEqual(gotValue, wantValue) {
		t.Fatalf("sent %s, want %s", encoded, want)
	}
}
