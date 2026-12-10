// Command greeting opens a Prism call that speaks first and checks on a silent
// caller, then saves the audio to greeting.pcm. It sends no audio, so the call
// ends after the last silence prompt. Set RIME_API_KEY.
package main

import (
	"context"
	"errors"
	"fmt"
	rime "github.com/rimelabs/rime-sdk/go"
	"log"
	"os"
	"time"
)

func run() error {
	// The greeting and two prompts 15 seconds apart take well under a minute.
	ctx, cancel := context.WithTimeout(context.Background(), 90*time.Second)
	defer cancel()
	client, e := rime.NewClient(rime.Config{})
	if e != nil {
		return e
	}
	defer client.Close()
	session, e := client.Realtime.Connect(ctx, rime.RealtimeConnectOptions{
		Endpoint: os.Getenv("PRISM_URL"),
		Greeting: &rime.Greeting{Text: "Thanks for calling Skyvale. How can I help?"},
		SilencePrompts: &rime.SilencePrompts{AfterMS: 15000, Prompts: []rime.SpokenLine{
			{Instruction: "Ask if the caller is still there."},
			{Text: "I'll end the call now. Goodbye."},
		}, Then: rime.SilencePromptsEnd},
	})
	if e != nil {
		return e
	}
	output, e := os.Create("greeting.pcm")
	if e != nil {
		return e
	}
	defer output.Close()
	for {
		event, e := session.Recv(ctx)
		if e != nil {
			var idle *rime.RealtimeIdleTimeout
			if errors.As(e, &idle) && idle.Reason == "silence_prompts" {
				fmt.Println("Prism ended the call. Saved greeting.pcm: mono 24 kHz signed little-endian PCM16.")
				return nil
			}
			return e
		}
		switch p := event.Payload.(type) {
		case rime.ResponseStarted:
			// "greeting" for the greeting, "silence_prompt" for each prompt.
			fmt.Printf("[%s] ", p.Cause)
		case rime.TextDone:
			fmt.Println(p.Text)
		case rime.AudioDelta:
			if _, e := output.Write(p.Audio.Data); e != nil {
				return e
			}
		case rime.ResponseEnded:
			if p.Status != "completed" {
				return fmt.Errorf("response %s: %s", p.Status, p.Reason)
			}
		case rime.FaultEvent:
			return p.Fault
		}
	}
}

func main() {
	if e := run(); e != nil {
		log.Fatal(e)
	}
}
