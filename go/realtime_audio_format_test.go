package rime

import (
	"bytes"
	"context"
	"encoding/base64"
	"errors"
	"io"
	"strings"
	"testing"
	"time"
)

var rtMulaw8kMono = PCMFormat{SampleRate: 8000, Channels: 1, Encoding: PCMMulaw}

// rtMulawSession connects a mu-law session to a peer that confirms both formats.
func rtMulawSession(t *testing.T) (*realtimePeer, *RealtimeSession) {
	t.Helper()
	p := newRealtimePeerWithSession(t, false, rtObject{"id": "session-1", "voice": "test",
		"input_audio_format": "audio/PCMU", "output_audio_format": "audio/PCMU"})
	_, s := p.setupWith(t, RealtimeConnectOptions{AudioFormat: RealtimeAudioMulaw})
	return p, s
}

// rtSendAudio sends one chunk and returns the audio of the count appends it
// became, as Prism decodes them.
func rtSendAudio(t *testing.T, p *realtimePeer, s *RealtimeSession, chunk AudioChunk, count int) [][]byte {
	t.Helper()
	done := make(chan error, 1)
	go func() { done <- s.SendAudio(context.Background(), chunk) }()
	appends := make([][]byte, count)
	for i := range appends {
		q := p.next("input_audio_buffer.append")
		audio, err := base64.StdEncoding.DecodeString(q["audio"].(string))
		if err != nil {
			t.Fatal(err)
		}
		appends[i] = audio
	}
	rtWait(t, done)
	return appends
}

// rtAudioDeltaEvent sends a reply with one audio delta holding audio.
func rtAudioDeltaEvent(p *realtimePeer, audio []byte) {
	p.send(rtObject{"type": "response.created", "response": rtObject{"id": "reply-1"}})
	p.send(rtObject{"type": "response.output_item.added", "response_id": "reply-1", "output_index": 0, "item": rtObject{"type": "message", "id": "message-1"}})
	p.send(rtObject{"type": "response.audio.delta", "response_id": "reply-1", "item_id": "message-1", "output_index": 0, "content_index": 0, "delta": base64.StdEncoding.EncodeToString(audio)})
}

// rtReceiveAudio returns the next audio chunk Recv delivers.
func rtReceiveAudio(t *testing.T, s *RealtimeSession) AudioChunk {
	t.Helper()
	for {
		if delta, ok := rtRecv(t, s).Payload.(AudioDelta); ok {
			return delta.Audio
		}
	}
}

func TestRealtimeMulawSessionAsksForPCMU(t *testing.T) {
	p, s := rtMulawSession(t)
	sent := p.update()
	if sent["input_audio_format"] != "audio/PCMU" || sent["output_audio_format"] != "audio/PCMU" {
		t.Fatalf("unexpected audio formats: %v", sent)
	}
	if info := s.Info(); info.InputAudioFormat != RealtimeAudioMulaw || info.OutputAudioFormat != RealtimeAudioMulaw {
		t.Fatalf("unexpected confirmed formats: %q, %q", info.InputAudioFormat, info.OutputAudioFormat)
	}
}

func TestRealtimeDefaultSessionSendsPCM16InputOnly(t *testing.T) {
	// A Prism release before mu-law publishes input_audio_format only.
	p := newRealtimePeerWithSession(t, false, rtObject{"id": "session-1", "voice": "test", "input_audio_format": "pcm16"})
	_, s := p.setup(t)
	sent := p.update()
	if sent["input_audio_format"] != "pcm16" {
		t.Fatalf("unexpected input format: %v", sent)
	}
	// Such a release refuses output_audio_format, so the default never sends it.
	if _, present := sent["output_audio_format"]; present {
		t.Fatalf("sent output_audio_format: %v", sent)
	}
	if info := s.Info(); info.InputAudioFormat != RealtimeAudioPCM16 || info.OutputAudioFormat != RealtimeAudioPCM16 {
		t.Fatalf("unexpected confirmed formats: %q, %q", info.InputAudioFormat, info.OutputAudioFormat)
	}
}

func TestRealtimeMulawAudioIsSentAsIsIn40msAppends(t *testing.T) {
	p, s := rtMulawSession(t)
	audio := make([]byte, 800)
	for i := range audio {
		audio[i] = byte(i * 7)
	}
	appends := rtSendAudio(t, p, s, AudioChunk{Data: audio, Format: rtMulaw8kMono}, 3)
	for i, want := range []int{320, 320, 160} {
		if len(appends[i]) != want {
			t.Fatalf("append %d holds %d bytes, want %d", i, len(appends[i]), want)
		}
	}
	if !bytes.Equal(bytes.Join(appends, nil), audio) {
		t.Fatal("appended audio differs from the chunk")
	}
	// Every mu-law byte is a sample: an odd count is whole, and zero fields
	// mean 8 kHz mono.
	odd := []byte{0x00, 0x7f, 0xff}
	if appended := rtSendAudio(t, p, s, AudioChunk{Data: odd, Format: PCMFormat{Encoding: PCMMulaw}}, 1); !bytes.Equal(appended[0], odd) {
		t.Fatalf("appended %v, want %v", appended[0], odd)
	}
}

func TestRealtimeMulawAudioDeltaKeepsItsBytes(t *testing.T) {
	p, s := rtMulawSession(t)
	delta := []byte{0xff, 0x7f, 0x00}
	rtAudioDeltaEvent(p, delta)
	if chunk := rtReceiveAudio(t, s); !bytes.Equal(chunk.Data, delta) || chunk.Format != rtMulaw8kMono {
		t.Fatalf("unexpected audio: %v in %#v", chunk.Data, chunk.Format)
	}
}

func TestRealtimePCM16AudioDeltaIsUnchanged(t *testing.T) {
	p := newRealtimePeer(t)
	_, s := p.setup(t)
	delta := []byte{0x01, 0x02}
	rtAudioDeltaEvent(p, delta)
	if chunk := rtReceiveAudio(t, s); !bytes.Equal(chunk.Data, delta) || chunk.Format != (PCMFormat{SampleRate: 24000, Channels: 1}) {
		t.Fatalf("unexpected audio: %v in %#v", chunk.Data, chunk.Format)
	}
	// An odd byte count is half a PCM16 sample: the session fails.
	p.send(rtObject{"type": "response.audio.delta", "response_id": "reply-1", "item_id": "message-1", "output_index": 0, "content_index": 0, "delta": base64.StdEncoding.EncodeToString([]byte{0x01, 0x02, 0x03})})
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	for {
		_, err := s.Recv(ctx)
		if err == nil {
			continue
		}
		if !errors.Is(err, ErrStream) {
			t.Fatalf("odd PCM16 delta: %v", err)
		}
		break
	}
}

func TestRealtimeAudioInTheOtherFormatIsRefusedBeforeSending(t *testing.T) {
	pcm16 := AudioChunk{Data: make([]byte, 640), Format: PCMFormat{SampleRate: 16000, Channels: 1}}
	mulaw := AudioChunk{Data: []byte{1, 2, 3, 4}, Format: rtMulaw8kMono}
	sessions := map[string]struct {
		connect          func(*testing.T) (*realtimePeer, *RealtimeSession)
		refused, allowed AudioChunk
		appended         []byte
	}{
		"PCM16 chunk in a mu-law session": {rtMulawSession, pcm16, mulaw, mulaw.Data},
		"mu-law chunk in a PCM16 session": {func(t *testing.T) (*realtimePeer, *RealtimeSession) {
			p := newRealtimePeer(t)
			_, s := p.setup(t)
			return p, s
		}, mulaw, pcm16, make([]byte, 640)},
	}
	for name, c := range sessions {
		t.Run(name, func(t *testing.T) {
			p, s := c.connect(t)
			if err := s.SendAudio(context.Background(), c.refused); !errors.Is(err, ErrAudioFormat) {
				t.Fatalf("sent audio in the other format: %v", err)
			}
			// Requests leave in order, so the next append would be the refused chunk's.
			if appended := rtSendAudio(t, p, s, c.allowed, 1); !bytes.Equal(appended[0], c.appended) {
				t.Fatalf("appended %v, want %v", appended[0], c.appended)
			}
		})
	}
}

func TestRealtimeMulawChunkMustBe8kHzMono(t *testing.T) {
	p, s := rtMulawSession(t)
	for _, format := range []PCMFormat{
		{SampleRate: 16000, Channels: 1, Encoding: PCMMulaw},
		{SampleRate: 8000, Channels: 2, Encoding: PCMMulaw},
		{SampleRate: 24000, Encoding: PCMMulaw},
		{SampleRate: 8000, Channels: 1, Encoding: "alaw"},
	} {
		if err := s.SendAudio(context.Background(), AudioChunk{Data: []byte{1, 2}, Format: format}); !errors.Is(err, ErrAudioFormat) {
			t.Fatalf("accepted %#v: %v", format, err)
		}
	}
	if appended := rtSendAudio(t, p, s, AudioChunk{Data: []byte{9}, Format: rtMulaw8kMono}, 1); !bytes.Equal(appended[0], []byte{9}) {
		t.Fatalf("a refused chunk was sent: %v", appended[0])
	}
}

func TestRealtimeUnknownAudioFormatFailsBeforeConnecting(t *testing.T) {
	client, err := NewClient(Config{APIKey: "test"})
	if err != nil {
		t.Fatal(err)
	}
	defer client.Close()
	// Nothing listens here: a connect that skipped the check fails without ErrInput.
	for _, format := range []RealtimeAudioFormat{"g711_ulaw", "audio/PCMU", "PCM16"} {
		o := RealtimeConnectOptions{AudioFormat: format, Endpoint: "ws://127.0.0.1:1/v1/realtime"}
		if _, err := client.Realtime.Connect(context.Background(), o); !errors.Is(err, ErrInput) {
			t.Fatalf("connect accepted %q: %v", format, err)
		}
	}
}

func TestTranscriptionRefusesMulaw(t *testing.T) {
	client, service := setupRecognition(t, recognizeSilence)
	source := func(context.Context) ([]byte, error) {
		t.Error("read a refused source")
		return nil, io.EOF
	}
	// Mu-law at another rate gets the same answer, not mu-law's own rule, which
	// would point to a format speech-to-text then refuses.
	for _, format := range []PCMFormat{rtMulaw8kMono, {Encoding: PCMMulaw}, {SampleRate: 16000, Encoding: PCMMulaw}} {
		_, err := client.STT.Stream(context.Background(), source, TranscriptionOptions{Language: "en", InputFormat: format})
		if !errors.Is(err, ErrAudioFormat) || !strings.Contains(err.Error(), "speech-to-text takes PCM16") {
			t.Fatalf("speech-to-text with %#v: %v", format, err)
		}
	}
	if calls := service.calls.Load(); calls != 0 {
		t.Fatalf("speech-to-text was called %d times", calls)
	}
}

// rtExpectAudioFormat compares a decoded audio format with a shared protocol
// case's, given in the SDK's names.
func rtExpectAudioFormat(t *testing.T, name, want string, got RealtimeAudioFormat) {
	t.Helper()
	if got != RealtimeAudioFormat(want) {
		t.Fatalf("unexpected %s audio format: %q, want %q", name, got, want)
	}
}
