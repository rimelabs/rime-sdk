package rime

import (
	"context"
	"errors"
	"testing"
	"time"

	pb "github.com/rimelabs/rime-api/go"
	"google.golang.org/grpc"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/metadata"
	"google.golang.org/grpc/status"
)

func TestStreamPreservesContextCauseBeforeTransportFailure(t *testing.T) {
	for _, cause := range []error{context.Canceled, context.DeadlineExceeded} {
		t.Run(cause.Error(), func(t *testing.T) {
			ctx, cancel := context.WithCancelCause(context.Background())
			defer cancel(nil)
			stream := &AudioStream{op: &operation{ctx: ctx, cancel: cancel}, queue: newAudioQueue()}
			cancel(cause)
			// Force the transport worker to report cancellation before watch or
			// the reader handles the context. gRPC status errors do not unwrap
			// to the original context error.
			stream.fail(status.Error(codes.Canceled, "transport cancelled"))
			_, err := stream.queue.get(ctx)
			kind := ErrCancelled
			if cause == context.DeadlineExceeded {
				kind = ErrTimeout
			}
			if !errors.Is(err, cause) || !errors.Is(err, kind) {
				t.Fatalf("context cause lost: got %v (cause %v), want %v and %v", err, errors.Unwrap(err), cause, kind)
			}
		})
	}
}

func TestStreamPreservesServiceFailureWithoutContextCancellation(t *testing.T) {
	ctx, cancel := context.WithCancelCause(context.Background())
	defer cancel(nil)
	stream := &AudioStream{op: &operation{ctx: ctx, cancel: cancel}, queue: newAudioQueue()}
	serviceErr := status.Error(codes.Unavailable, "service unavailable")
	stream.fail(serviceErr)
	// Cleanup cancellation must not overwrite a failure already reported.
	stream.fail(context.Canceled)
	_, err := stream.queue.get(ctx)
	if !errors.Is(err, serviceErr) || !errors.Is(err, ErrUnavailable) {
		t.Fatalf("service failure lost: %v", err)
	}
}

// lateTimerContext reports a deadline but ends only when fired is closed,
// like a context whose timer runs after its deadline has passed.
type lateTimerContext struct {
	context.Context
	deadline time.Time
	fired    chan struct{}
}

func (c *lateTimerContext) Deadline() (time.Time, bool) { return c.deadline, true }
func (c *lateTimerContext) Done() <-chan struct{}       { return c.fired }
func (c *lateTimerContext) Err() error {
	select {
	case <-c.fired:
		return context.DeadlineExceeded
	default:
		return nil
	}
}

func TestStreamReportsDeadlineThatServiceEnforcesFirst(t *testing.T) {
	// gRPC sends the deadline to the service, which ends the RPC when it passes.
	// On a fast connection that status can arrive before the caller's context
	// timer runs. The caller must still receive the deadline.
	service := &testService{synthesis: func(rpc grpc.BidiStreamingServer[pb.StreamingSynthesisRequest, pb.SynthesisResponseStream]) error {
		if err := rpc.SendHeader(metadata.Pairs("x-rime-audio-content-type", "audio/pcm")); err != nil {
			return err
		}
		if err := rpc.Send(audioResponse([]byte{1, 0})); err != nil {
			return err
		}
		<-rpc.Context().Done()
		return rpc.Context().Err()
	}}
	client := setupClient(t, service)
	// The timer never fires during the test, so only the service can end the RPC.
	ctx := &lateTimerContext{Context: context.Background(), deadline: time.Now().Add(500 * time.Millisecond), fired: make(chan struct{})}
	defer close(ctx.fired)
	first := true
	stream, err := client.TTS.Stream(ctx, func(ctx context.Context) (string, error) {
		if first {
			first = false
			return "Hello.", nil
		}
		<-ctx.Done()
		return "", ctx.Err()
	}, SynthesisOptions{})
	if err != nil {
		t.Fatal(err)
	}
	defer stream.Close()
	if _, err := drain(stream); !errors.Is(err, ErrTimeout) || !errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("got %v (cause %v), want %v and %v", err, errors.Unwrap(err), ErrTimeout, context.DeadlineExceeded)
	}
}
