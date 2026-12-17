package rime

import (
	"context"
	"fmt"
	"time"
)

// RealtimeTimeouts are independent of TTS. Zero selects 10s, 30s, and 10s.
type RealtimeTimeouts struct{ Connect, Ready, Request time.Duration }

// TurnDetection controls Prism's speech endpoint detection.
type TurnDetection struct {
	Eagerness          string
	EndOfTurnTimeoutMS int
	// Nil leaves the server default. Minimum silence is fixed at connection.
	EndOfTurnMinSilenceMS *int
	InterruptMinWords     *int
	// Nil omits the setting; an empty slice explicitly clears it.
	InterruptPhrases      []string
	AcknowledgmentPhrases []string
}

// TurnDetectionUpdate contains the turn settings that may change during a session.
// Nil values leave the current setting unchanged; empty lists clear it.
type TurnDetectionUpdate struct {
	InterruptMinWords     *int
	InterruptPhrases      []string
	AcknowledgmentPhrases []string
}

// ReviewRequest is one spoken chunk, possibly before its response is announced.
// A review request does not establish that its text was spoken.
type ReviewRequest struct {
	ReviewID, ResponseID, ItemID string
	Index                        uint64
	Text                         string
}

// ReviewDecision permits, replaces, or stops a chunk. Review does not undo tool calls.
type ReviewDecision interface{ reviewDecision() }

// ReviewAllow permits the chunk as written.
type ReviewAllow struct{}

// ReviewReplace replaces this chunk and ends the reply after the replacement.
type ReviewReplace struct{ Text string }

// ReviewStop omits this chunk and ends the reply after any earlier allowed chunks.
type ReviewStop struct{}

func (ReviewAllow) reviewDecision()   {}
func (ReviewReplace) reviewDecision() {}
func (ReviewStop) reviewDecision()    {}

// ReviewTimeout is the server action when no verdict arrives in time.
type ReviewTimeout interface{ reviewTimeout() }

// ReviewTimeoutStop ends the reply if its review expires.
type ReviewTimeoutStop struct{}

// ReviewTimeoutSpeak allows the original chunk if its review expires.
type ReviewTimeoutSpeak struct{}

// ReviewTimeoutSay replaces the chunk with Text if its review expires.
type ReviewTimeoutSay struct{ Text string }

func (ReviewTimeoutStop) reviewTimeout()  {}
func (ReviewTimeoutSpeak) reviewTimeout() {}
func (ReviewTimeoutSay) reviewTimeout()   {}

// Review enables review at connection. Callbacks run concurrently, independently
// of Recv, and must honor context cancellation. Close waits for them to return.
// Do not call Close from a callback. Callback errors attempt Stop and fail the session.
type Review struct {
	Callback func(context.Context, ReviewRequest) (ReviewDecision, error)
	// TimeoutMS is 100 through 5000. Zero selects the server default of 1000.
	TimeoutMS int
	// Nil selects Stop. The server remains the authority for timeout timing.
	OnTimeout ReviewTimeout
}

// ReviewSettings contains the settings confirmed by the server, without a callback.
type ReviewSettings struct {
	TimeoutMS uint64
	OnTimeout ReviewTimeout
}

// TruncationMode selects the history policy when the context fills.
type TruncationMode string

const (
	TruncationAuto           TruncationMode = "auto"
	TruncationDisabled       TruncationMode = "disabled"
	TruncationRetentionRatio TruncationMode = "retention_ratio"
)

// Truncation keeps Ratio of available history capacity in retention-ratio mode.
// Ratio must be above zero and at most one in that mode; otherwise it must be zero.
type Truncation struct {
	Mode  TruncationMode
	Ratio float64
}

// AddedLineSetting says what Prism says for a line it adds to a spoken reply
// on its own. Type "auto" is Prism's line, in the session's language, and the
// default; "text" is Text, said as given; "none" is no line. Text is only for
// "text": nonblank and at most 500 Unicode scalar values. Session info holds
// Type "unknown" for a type this SDK release does not recognize, which cannot
// be sent.
type AddedLineSetting struct {
	Type string `json:"type"`
	Text string `json:"text,omitempty"`
}

// RealtimeAudioFormat is the audio a Prism session takes and replies with.
type RealtimeAudioFormat string

const (
	// RealtimeAudioPCM16: SendAudio takes PCM16 at any PCMFormat rate, which
	// the session converts to 16 kHz mono, and replies are 24 kHz mono PCM16.
	// The zero value means this.
	RealtimeAudioPCM16 RealtimeAudioFormat = "pcm16"
	// RealtimeAudioMulaw: SendAudio takes 8 kHz mono G.711 mu-law, and replies
	// are the same. The SDK passes the bytes on as is.
	RealtimeAudioMulaw RealtimeAudioFormat = "mulaw"
)

// PrismFiller selects none, text, or auto speech during a tool call.
type PrismFiller struct {
	Type         string `json:"type"`
	Text         string `json:"text,omitempty"`
	Instructions string `json:"instructions,omitempty"`
}

// SpokenLine is one thing the assistant says: Text spoken as written, after
// normalization, or an Instruction the model follows to write it. Set exactly one.
type SpokenLine struct{ Text, Instruction string }

// Greeting has the assistant speak first, once the session starts; without
// one, Prism waits for the caller. Set exactly one of Text and Instruction.
type Greeting struct {
	Text, Instruction string
	// Interruptible nil leaves it to Prism, whose default lets the caller cut
	// in. Set it to false for words the caller must hear, such as a recording
	// notice: Prism then answers what the caller says during the greeting after
	// it ends.
	Interruptible *bool
}

// SilencePromptsThen says what the session does once the last prompt has
// played. Session info holds "unknown" for a value this SDK release does not
// recognize.
type SilencePromptsThen string

const (
	// SilencePromptsWait keeps the call open until the idle timeout.
	SilencePromptsWait SilencePromptsThen = "wait"
	// SilencePromptsEnd closes the call, so the last prompt should say goodbye.
	SilencePromptsEnd SilencePromptsThen = "end"
)

// SilencePrompts has the assistant check on a caller who goes silent. After
// AfterMS of silence, 5000 through 60000, Prism says the next of 1 through 5
// Prompts. The caller's speech, or a reply that is not a prompt or a tool
// continuation, starts them over. Prism owns these limits and refuses values
// outside them with invalid_client_event.
type SilencePrompts struct {
	AfterMS uint64
	Prompts []SpokenLine
	// Then empty leaves it to Prism, whose default is SilencePromptsWait.
	Then SilencePromptsThen
}

// SilencePromptsUpdate is a SilencePrompts, which replaces different prompts
// and starts them over, or SilencePromptsOff, which turns them off. The same
// prompts change nothing.
type SilencePromptsUpdate interface{ silencePromptsUpdate() }

// SilencePromptsOff turns the session's silence prompts off.
type SilencePromptsOff struct{}

func (SilencePrompts) silencePromptsUpdate()    {}
func (SilencePromptsOff) silencePromptsUpdate() {}

// DelegationFiller is what Prism says when a reply calls call_expert before
// saying anything. Type is "default", the model's trained line in the session's
// language such as "Let me check on that."; "text", which says Text under
// PrismFiller's text rule; or "none", which says nothing. Text is only for "text".
type DelegationFiller struct {
	Type string
	Text string
}

// Delegation is how a session hands the model's call_expert calls to an expert.
// Set it to a *ClientDelegation; read it with a type assertion or switch. A nil
// *ClientDelegation counts as no delegation, as a nil Delegation does.
type Delegation interface{ isDelegation() }

// ClientDelegation turns on client delegation: Prism offers the model
// call_expert and hands each call to your code as DelegationStarted. Ask your
// expert, then send its advice with AnswerDelegation within the timeout.
// Unset fields keep a setting: at Connect, Prism's 120000 ms and the default
// filler. Only Connect can turn delegation on; a later Update changes its
// timeout and filler.
type ClientDelegation struct {
	// TimeoutMS is 1000 through 300000. Zero keeps the current value.
	TimeoutMS int
	// Filler is nil to keep the current filler. In SessionInfo, nil means Prism
	// confirmed a filler this SDK does not know.
	Filler *DelegationFiller
}

func (*ClientDelegation) isDelegation() {}

// ToolDefinition describes an application-owned function.
type ToolDefinition struct {
	Name, Description string
	Parameters        map[string]any
	PrismFiller       *PrismFiller
}

// ReasoningEffort is the model's thinking budget before each reply. A new
// session starts at ReasoningEffortNone; a nil effort in an update keeps the
// current value. A model that does not think ignores it.
type ReasoningEffort string

// The reasoning efforts Prism takes.
const (
	ReasoningEffortNone   ReasoningEffort = "none"
	ReasoningEffortLow    ReasoningEffort = "low"
	ReasoningEffortMedium ReasoningEffort = "medium"
	ReasoningEffortMax    ReasoningEffort = "max"
)

// ReasoningEffortUnknown is a value Prism reported that this SDK does not
// know. It is never sent.
const ReasoningEffortUnknown ReasoningEffort = "unknown"

// RealtimeConnectOptions configure Prism independently of the parent TTS client.
type RealtimeConnectOptions struct {
	// Speed is omitted when nil. A supplied multiplier must be 0.85 through 1.3.
	Speed *float64
	// ReasoningEffort is omitted when nil.
	ReasoningEffort *ReasoningEffort
	Review          *Review
	// Truncation is nil when omitted or not published by an older server.
	Truncation                    *Truncation
	Endpoint, Voice, Instructions string
	// Language is the BCP 47 tag of the language Prism speaks and expects to
	// hear, such as "es". Empty sends none, and Prism speaks English. It cannot
	// change later in the session. Older Prism releases refuse it.
	Language          string
	Tools             []ToolDefinition
	InterruptOnSpeech *bool // Nil means true.
	TurnDetection     TurnDetection
	// ClientEndsTurns means Prism detects no turns: the session starts and ends
	// each one with StartTurn and EndTurn, and asks for replies with ReplyToTurns.
	// TurnDetection and a false InterruptOnSpeech do not apply then. This cannot
	// change later in the session.
	ClientEndsTurns bool
	Timeouts        RealtimeTimeouts
	// RequestID is sent as the upgrade's x-request-id. It must be nonblank
	// printable ASCII, or Connect returns ErrInput. Prism replaces IDs longer than
	// 128 characters. A gateway can replace shorter IDs too. Info reports the ID
	// Prism actually used.
	RequestID string
	// ResponseMetadata labels every reply, such as {"step": "3"}: at most 16,
	// keys up to 64 characters without the prism_ prefix, values up to 512.
	// Change them with SetResponseMetadata.
	ResponseMetadata map[string]string
	// BargeInOpener is what a spoken reply opens with after the caller cut the
	// previous one off; Prism's auto line is short, such as "Hmm.". EmptyReply
	// is what a spoken reply says when the model wrote nothing and called no
	// tool; auto is a line such as "Sorry, could you say that again?". With
	// EmptyReply "none", such a reply completes with empty text and no audio,
	// and after a barge-in says only the opener. A reply keeps the settings in
	// force when it starts.
	// Nil sends nothing, since older Prism releases refuse these fields.
	BargeInOpener, EmptyReply *AddedLineSetting
	// ContextTerms are words and phrases speech-to-text favors in the caller's
	// turns, such as "Skyvale". Nil sends none, since older Prism releases refuse it.
	ContextTerms []string
	// CustomLexicon says how replies say words, as Coda's custom lexicon takes it.
	// Nil sends none, since older Prism releases refuse it.
	CustomLexicon []PronunciationEntry
	// Greeting and SilencePrompts are sent only when set, since older Prism
	// releases refuse them. Only the connection sets the greeting.
	Greeting       *Greeting
	SilencePrompts *SilencePrompts
	// Delegation turns on delegation, such as &ClientDelegation{}. Nil sends
	// none, since older Prism releases refuse it.
	Delegation Delegation
	// AudioFormat is the audio SendAudio takes and AudioDelta holds, fixed for
	// the session. Zero means RealtimeAudioPCM16. RealtimeAudioMulaw needs a
	// Prism release with mu-law; older releases refuse it.
	AudioFormat RealtimeAudioFormat
}

// ReplyOptions request a proactive reply, optionally with words to say or
// about a recorded tool result.
type ReplyOptions struct {
	Instruction string
	// Say is words Prism says as written, without the model. Not with
	// Instruction or ToolCall, since the model writes a tool's report. Empty
	// means none, as for Instruction.
	Say string
	// Interruptible is nil for Prism's default, true. Set it to false to keep
	// the caller from cutting the reply off: it plays to its end, then Prism
	// answers what the caller said over it.
	Interruptible *bool
	ToolCall      *ToolCallRef
}

// ReplyRequestOptions adds labels to one typed, proactive, or continued reply.
type ReplyRequestOptions struct {
	// Metadata labels this reply. Keys shared with session labels take precedence.
	Metadata map[string]string
}

// AudioChunk contains complete frames in Format, at most 192000 bytes.
type AudioChunk struct {
	Data   []byte
	Format PCMFormat
}

// ResponseRef identifies a retained response in one session.
type ResponseRef struct{ sessionID, responseID string }

func (r ResponseRef) SessionID() string  { return r.sessionID }
func (r ResponseRef) ResponseID() string { return r.responseID }

// ItemRef identifies a history message.
type ItemRef struct{ sessionID, itemID string }

func (r ItemRef) SessionID() string { return r.sessionID }
func (r ItemRef) ItemID() string    { return r.itemID }

// ToolCallRef identifies a tool call in one response.
type ToolCallRef struct {
	ResponseRef
	callID string
}

func (r ToolCallRef) CallID() string { return r.callID }

// DelegationRef identifies a call to call_expert that Prism handed to your code.
type DelegationRef struct{ sessionID, delegationID string }

func (r DelegationRef) SessionID() string    { return r.sessionID }
func (r DelegationRef) DelegationID() string { return r.delegationID }

// OutputRef identifies an assistant message's audio content.
type OutputRef struct {
	response                  ResponseRef
	itemID                    string
	outputIndex, contentIndex uint64
}

func (r OutputRef) Response() ResponseRef { return r.response }
func (r OutputRef) ItemID() string        { return r.itemID }
func (r OutputRef) OutputIndex() uint64   { return r.outputIndex }
func (r OutputRef) ContentIndex() uint64  { return r.contentIndex }

// RealtimeUpdateOptions change only supplied settings on the existing connection.
// Nil fields keep their values. An empty string clears instructions; an empty,
// non-nil Tools, ContextTerms or CustomLexicon slice clears that list. A
// supplied list replaces the complete list.
type RealtimeUpdateOptions struct {
	Speed *float64
	// ReasoningEffort applies from the next reply; a reply under way keeps its
	// effort.
	ReasoningEffort *ReasoningEffort
	TurnDetection   *TurnDetectionUpdate
	// Truncation is nil when omitted or not published by an older server.
	Truncation        *Truncation
	Instructions      *string
	Tools             []ToolDefinition
	ContextTerms      []string
	CustomLexicon     []PronunciationEntry
	BargeInOpener     *AddedLineSetting
	EmptyReply        *AddedLineSetting
	Voice             *string
	InterruptOnSpeech *bool
	// SilencePrompts replaces the silence prompts, or turns them off with
	// SilencePromptsOff{}; nil keeps them.
	SilencePrompts SilencePromptsUpdate
	// Delegation changes the settings of later delegated calls. Prism refuses it
	// with session_setting_fixed when the session was opened without delegation.
	Delegation Delegation
}

// SessionInfo contains the settings returned by Prism. Nil fields were not published.
type SessionInfo struct {
	// Nil means the older server did not publish the value.
	Speed *float64
	// ReasoningEffort is the effort for the next reply, ReasoningEffortUnknown
	// for a value this SDK does not know; nil when the server did not publish
	// it.
	ReasoningEffort       *ReasoningEffort
	Version               *string
	Review                *ReviewSettings
	EndOfTurnMinSilenceMS *uint64
	InterruptMinWords     *uint64
	InterruptPhrases      []string
	AcknowledgmentPhrases []string
	// Truncation is nil when omitted or not published by an older server.
	Truncation *Truncation
	// SettingsRevision is nil when the server did not publish it.
	SettingsRevision                             *uint64
	SessionID, Model, Voice                      string
	InterruptOnSpeech                            bool
	ToolResultTimeoutS, ToolContinuationTimeoutS *float64
	Eagerness                                    *string
	EndOfTurnTimeoutMS                           *uint64
	// RequestID is the x-request-id Prism's logs name the session by.
	RequestID *string
	// ResponseMetadata holds the labels replies carry, as Prism last confirmed them.
	ResponseMetadata map[string]string
	// ClientEndsTurns is true when the client starts and ends each user turn;
	// Prism then detects none.
	ClientEndsTurns bool
	// BargeInOpener and EmptyReply are the added lines Prism last confirmed. A
	// server that does not publish them uses auto, so they read as auto then.
	BargeInOpener, EmptyReply AddedLineSetting
	// ContextTerms holds the words speech-to-text favors, as Prism last confirmed
	// them; nil when the server does not publish them.
	ContextTerms []string
	// CustomLexicon holds how replies say words, as Prism last confirmed it; nil
	// when the server does not publish it.
	CustomLexicon []PronunciationEntry
	// Greeting and SilencePrompts are nil when the session has none or the
	// server does not publish them. Prism fills in Interruptible and Then.
	Greeting       *Greeting
	SilencePrompts *SilencePrompts
	// Language is the language replies are spoken in, as Prism resolved the
	// session's tag ("es-MX" is "es"); nil when the server does not publish it.
	// It does not change during the session.
	Language *string
	// Delegation is how the session delegates, with Prism's defaults filled in:
	// a *ClientDelegation, or nil when it does not delegate or delegates in a way
	// this SDK does not know.
	Delegation Delegation
	// InputAudioFormat and OutputAudioFormat are the formats Prism confirmed.
	// A server that does not publish one uses PCM16, so it reads as
	// RealtimeAudioPCM16 then.
	InputAudioFormat, OutputAudioFormat RealtimeAudioFormat
}

// RealtimeFault preserves structured service fault details. Use errors.As.
type RealtimeFault struct {
	Code, Message, Scope, RequestID, ResponseID, ItemID, CorrelationID, Parameter string
	// ReviewID identifies the reviewed chunk; empty when the fault has no review owner.
	ReviewID string
	CallIDs  []string
}

// RealtimeIdleTimeout reports why the server closed an idle conversation.
type RealtimeIdleTimeout struct {
	// IdleTimeoutS is the deployment's idle limit, or with Reason
	// "silence_prompts" the session's silence before each prompt.
	IdleTimeoutS float64
	// Reason is "idle_timeout", or "silence_prompts" when the caller stayed
	// silent through every silence prompt with SilencePromptsEnd.
	Reason string
}

func (e *RealtimeIdleTimeout) Error() string {
	if e.Reason == "silence_prompts" {
		return "realtime caller stayed silent through every silence prompt"
	}
	return fmt.Sprintf("realtime session idle for %g seconds", e.IdleTimeoutS)
}

func (f *RealtimeFault) Error() string { return f.Code + ": " + f.Message }

// Retryable reports whether the same request, unchanged, may succeed on another
// attempt. Only capacity_exceeded, unavailable, and response_timeout return true.
// Unknown codes return false. The application owns retry timing, limits, and
// recovery after partial output; this method does not replay a request.
func (f *RealtimeFault) Retryable() bool {
	switch f.Code {
	case "capacity_exceeded", "unavailable", "response_timeout":
		return true
	default:
		return false
	}
}

// RealtimeEvent is one typed event payload. Unknown server events are ignored.
type RealtimeEvent interface{ isRealtimeEvent() }

// SessionEvent carries protocol correlation and a typed payload.
type SessionEvent struct {
	SessionID, EventID, RequestID string
	Payload                       RealtimeEvent
	// ServerTimeMS is the server's Unix time in milliseconds; nil if absent.
	ServerTimeMS *uint64
}
type InputReady struct{}
type SpeechHint struct{ AudioStartMS uint64 }
type SpeechStarted struct {
	ItemID       string
	AudioStartMS uint64
}
type SpeechStopped struct {
	ItemID     string
	AudioEndMS uint64
	// EndReason is semantic, timeout, silence, max_duration, detector_changed,
	// client_commit (the client's EndTurn), unknown, or empty when not published.
	EndReason string
	// EndOfTurnMinSilenceMS is the minimum silence in force when the turn ended,
	// or nil when the server did not publish it. With eagerness "auto" and no
	// configured minimum, Prism adjusts it during the call.
	EndOfTurnMinSilenceMS *uint64
}
type InputCommitted struct{ ItemID string }
type TranscriptDelta struct {
	ItemID, Delta string
	// Transcript replaces accumulated captions when present, including empty text.
	Transcript *string
}
type TranscriptFinal struct{ ItemID, Text string }
type TranscriptFailed struct {
	ItemID string
	Fault  *RealtimeFault
}
type ResponseStarted struct {
	onSpeech rtOnSpeech
	// SettingsRevision names the settings this reply began with, if published.
	SettingsRevision *uint64
	Response         ResponseRef
	Cause            string
	Parent           *ResponseRef
	InputItemID      string
	// InstructionItemID names a saved nudge instruction that DeleteItem can remove.
	InstructionItemID string
	// Metadata holds the session's labels when the reply began.
	Metadata map[string]string
	// InputItemIDs names the user items the reply answers; empty when Prism names none.
	InputItemIDs []string
}
type ResponseAbandoned struct{ Response ResponseRef }
type MessageStarted struct{ Output OutputRef }
type TextDelta struct {
	Output OutputRef
	Delta  string
}
type TextDone struct {
	Output OutputRef
	Text   string
}
type AudioDelta struct {
	Output OutputRef
	Audio  AudioChunk
}
type AudioDone struct{ Output OutputRef }
type ToolCall struct {
	Call         ToolCallRef
	ItemID, Name string
	Arguments    map[string]any
}

// ResponseTruncation describes history items excluded from a reply's prompt.
// These items remain in conversation history. Already hidden items are not counted.
type ResponseTruncation struct {
	// ItemsLeftOut counts excluded items, not turns.
	ItemsLeftOut uint64
	// FirstKeptItemID is nil when no earlier item was retained.
	FirstKeptItemID *string
}

// ResponseUsage contains the model tokens counted for a reply.
type ResponseUsage struct {
	InputTokens   uint64 `json:"input_tokens"`
	OutputTokens  uint64 `json:"output_tokens"`
	TotalTokens   uint64 `json:"total_tokens"`
	ContextWindow uint64 `json:"context_window"`
}
type ResponseEnded struct {
	// SettingsRevision names the settings this reply began with, if published.
	SettingsRevision *uint64
	Response         ResponseRef
	Status, Reason   string
	// Truncation is nil when the server reports no exclusions or the information is unavailable.
	Truncation *ResponseTruncation
	// Usage is nil when Prism did not count tokens.
	Usage *ResponseUsage
}
type FaultEvent struct{ Fault *RealtimeFault }

// DelegationStarted means the model called call_expert. Ask your expert and
// answer with AnswerDelegation. The call is in no reply's output and opens no
// tool round; Prism says the advice itself once it arrives.
type DelegationStarted struct {
	Delegation DelegationRef
	Response   ResponseRef
	// Expert names the expert the model chose; empty when it named none.
	Expert string
}

// DelegationEnded says how a delegation ended. Status is completed, failed,
// cancelled, or unknown for a status this SDK does not know. A delegation fails
// when the expert had no advice or none came within the timeout; Prism then
// refuses later advice with conflict. It is cancelled when you deleted the call
// while it waited: stop asking your expert, as Prism refuses later advice with
// conflict.
type DelegationEnded struct {
	Delegation DelegationRef
	Status     string
	// Answer is the advice; empty unless Status is completed.
	Answer string
}

// ItemTruncated records a playback report and the text retained in history.
// Without a reported transcript, replies with tool calls retain all words,
// which can differ from audible text.
type ItemTruncated struct {
	ItemID       string
	ContentIndex uint64
	AudioEndMS   uint64
	// KeptText is nil when unavailable, including during generation, and points
	// to an empty string when no words remain.
	KeptText *string
}

func (ItemTruncated) isRealtimeEvent() {}

func (InputReady) isRealtimeEvent()        {}
func (SpeechHint) isRealtimeEvent()        {}
func (SpeechStarted) isRealtimeEvent()     {}
func (SpeechStopped) isRealtimeEvent()     {}
func (InputCommitted) isRealtimeEvent()    {}
func (TranscriptDelta) isRealtimeEvent()   {}
func (TranscriptFinal) isRealtimeEvent()   {}
func (TranscriptFailed) isRealtimeEvent()  {}
func (ResponseStarted) isRealtimeEvent()   {}
func (ResponseAbandoned) isRealtimeEvent() {}
func (MessageStarted) isRealtimeEvent()    {}
func (TextDelta) isRealtimeEvent()         {}
func (TextDone) isRealtimeEvent()          {}
func (AudioDelta) isRealtimeEvent()        {}
func (AudioDone) isRealtimeEvent()         {}
func (ToolCall) isRealtimeEvent()          {}
func (ResponseEnded) isRealtimeEvent()     {}
func (FaultEvent) isRealtimeEvent()        {}
func (DelegationStarted) isRealtimeEvent() {}
func (DelegationEnded) isRealtimeEvent()   {}

// PlaybackReport reports device measurements, not received audio duration.
type PlaybackReport interface{ isPlaybackReport() }
type PlaybackInterrupted struct {
	Output     OutputRef
	AudioEndMS uint32
	// AudioTranscript holds the words the caller heard, nil when unknown. Send
	// only words that have played. Prism keeps them, trimmed, as the reply's
	// text, and ignores them when blank or when AudioEndMS is 0.
	AudioTranscript *string
}
type PlaybackFinished struct {
	Response                ResponseRef
	PlayedMS, AudibleTailMS *float64
}

func (PlaybackInterrupted) isPlaybackReport() {}
func (PlaybackFinished) isPlaybackReport()    {}
