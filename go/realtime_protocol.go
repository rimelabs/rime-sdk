package rime

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"math"
	"slices"
	"strings"
	"unicode/utf8"
)

type rtObject = map[string]any

// Application JSON must retain exact numbers and contain one complete object.
func rtJSONObject(raw []byte) (rtObject, error) {
	if !json.Valid(raw) {
		return nil, fmt.Errorf("invalid JSON object")
	}
	decoder := json.NewDecoder(bytes.NewReader(raw))
	decoder.UseNumber()
	var object rtObject
	if err := decoder.Decode(&object); err != nil {
		return nil, err
	}
	if object == nil {
		return nil, fmt.Errorf("expected JSON object")
	}
	if !rtFiniteJSON(object) {
		return nil, fmt.Errorf("JSON numbers must be finite")
	}
	return object, nil
}

func rtFiniteJSON(value any) bool {
	switch value := value.(type) {
	case json.Number:
		number, err := value.Float64()
		return err == nil && !math.IsInf(number, 0) && !math.IsNaN(number)
	case map[string]any:
		for _, child := range value {
			if !rtFiniteJSON(child) {
				return false
			}
		}
	case []any:
		for _, child := range value {
			if !rtFiniteJSON(child) {
				return false
			}
		}
	}
	return true
}

type rtWire struct {
	serverTimeMS                            *uint64
	review                                  *ReviewRequest
	history                                 []HistoryItem
	createdID                               string
	interruptKnown                          bool
	kind, eventID, requestID, target, token string
	idleReason                              string
	index                                   uint64
	idleTimeoutS                            float64
	info                                    SessionInfo
	payload                                 RealtimeEvent
}

// Keep the first validation error while reading a known event. The decoder
// returns no partially decoded event when any required field is invalid.
type rtDecoder struct{ err error }

func (decoder *rtDecoder) bad(field string) {
	if decoder.err == nil {
		decoder.err = failure(ErrStream, "invalid realtime field: "+field)
	}
}
func (decoder *rtDecoder) object(v any) rtObject {
	x, ok := v.(map[string]any)
	if !ok {
		decoder.bad("object")
	}
	return x
}
func (decoder *rtDecoder) string(v any) string {
	x, ok := v.(string)
	if !ok {
		decoder.bad("string")
	}
	return x
}
func (decoder *rtDecoder) id(v any) string {
	x := decoder.string(v)
	if x == "" {
		decoder.bad("id")
	}
	return x
}
func (decoder *rtDecoder) optional(v any) string {
	if v == nil {
		return ""
	}
	return decoder.string(v)
}
func (decoder *rtDecoder) integer(v any) uint64 {
	x, ok := v.(float64)
	if !ok || x < 0 || x > 9007199254740991 || math.Trunc(x) != x {
		decoder.bad("integer")
		return 0
	}
	return uint64(x)
}

// maxMinSilenceMS is the longest end_of_turn_min_silence_ms Prism accepts.
const maxMinSilenceMS = 5000

// Prism waits from 1 through 300 seconds for a delegation's answer.
const minDelegationTimeoutMS, maxDelegationTimeoutMS = 1000, 300000

// minSilence reads an optional end_of_turn_min_silence_ms within Prism's limit.
func (decoder *rtDecoder) minSilence(o rtObject) *uint64 {
	v, present := o["end_of_turn_min_silence_ms"]
	if !present {
		return nil
	}
	n := decoder.integer(v)
	if n > maxMinSilenceMS {
		decoder.bad("minimum silence")
	}
	return &n
}

func (decoder *rtDecoder) responseTruncation(response rtObject) *ResponseTruncation {
	v, present := response["prism_truncation"]
	if !present {
		return nil
	}
	value := decoder.object(v)
	count := decoder.integer(value["items_left_out"])
	if count == 0 {
		decoder.bad("prism_truncation.items_left_out")
	}
	var first *string
	if v, present := value["first_kept_item_id"]; present {
		text := decoder.string(v)
		first = &text
	}
	return &ResponseTruncation{ItemsLeftOut: count, FirstKeptItemID: first}
}

// rtLabels keeps the client's own labels in metadata: string values under keys
// without Prism's prism_ prefix.
func rtLabels(metadata rtObject) map[string]string {
	labels := map[string]string{}
	for k, v := range metadata {
		if s, ok := v.(string); ok && !strings.HasPrefix(k, "prism_") {
			labels[k] = s
		}
	}
	return labels
}

// addedLine reads an added line setting as Prism confirmed it. Absent reads
// as auto, as Prism reads it, and a type this release does not recognize as
// "unknown". Prism owns the text rule, so the text is kept as sent.
func (decoder *rtDecoder) addedLine(view rtObject, key string) AddedLineSetting {
	value, present := view[key]
	if !present {
		return AddedLineSetting{Type: "auto"}
	}
	setting, ok := value.(map[string]any)
	if !ok {
		decoder.bad("session." + key)
	}
	kind, ok := setting["type"].(string)
	if !ok {
		decoder.bad("session." + key + ".type")
	}
	result := AddedLineSetting{Type: rtEnum(kind, "auto", "text", "none")}
	if result.Type == "text" {
		if result.Text, ok = setting["text"].(string); !ok {
			decoder.bad("session." + key + ".text")
		}
	}
	return result
}

func rtEnum(s string, values ...string) string {
	for _, v := range values {
		if s == v {
			return s
		}
	}
	return "unknown"
}

// spokenLine reads {"text"} or {"instruction"}, exactly one, nonempty.
func (decoder *rtDecoder) spokenLine(o rtObject, field string) SpokenLine {
	text, hasText := o["text"]
	instruction, hasInstruction := o["instruction"]
	var line SpokenLine
	switch {
	case hasText && !hasInstruction:
		line.Text = decoder.string(text)
	case hasInstruction && !hasText:
		line.Instruction = decoder.string(instruction)
	}
	if line.Text == "" && line.Instruction == "" {
		decoder.bad(field)
	}
	return line
}

func (decoder *rtDecoder) greeting(v any) *Greeting {
	o := decoder.object(v)
	line := decoder.spokenLine(o, "session.greeting")
	greeting := &Greeting{Text: line.Text, Instruction: line.Instruction}
	// Prism fills in interruptible. The SDK holds no default, so an absent one
	// stays nil.
	if value, present := o["interruptible"]; present {
		b, ok := value.(bool)
		if !ok {
			decoder.bad("session.greeting.interruptible")
		}
		greeting.Interruptible = &b
	}
	return greeting
}

// silencePrompts reads the prompts as Prism confirmed them. Prism owns their
// limits, so values outside today's are kept.
func (decoder *rtDecoder) silencePrompts(v any) *SilencePrompts {
	o := decoder.object(v)
	result := &SilencePrompts{AfterMS: decoder.integer(o["after_ms"])}
	prompts, ok := o["prompts"].([]any)
	if !ok {
		decoder.bad("session.silence_prompts.prompts")
	}
	for _, prompt := range prompts {
		result.Prompts = append(result.Prompts, decoder.spokenLine(decoder.object(prompt), "session.silence_prompts.prompts"))
	}
	// Prism fills in then. The SDK holds no default, so an absent one stays
	// empty.
	if value, present := o["then"]; present {
		result.Then = SilencePromptsThen(rtEnum(decoder.string(value), string(SilencePromptsWait), string(SilencePromptsEnd)))
	}
	return result
}

// audioFormat reads a format Prism confirmed. Absent reads as PCM16, the only
// format of servers that do not publish it. Another name fails the event: the
// SDK could not play that audio.
func (decoder *rtDecoder) audioFormat(view rtObject, key string) RealtimeAudioFormat {
	value, present := view[key]
	if !present {
		return RealtimeAudioPCM16
	}
	if name, ok := value.(string); ok {
		for format, codec := range rtAudioCodecs {
			if slices.Contains(codec.names, name) {
				return format
			}
		}
	}
	decoder.bad("session." + key)
	return ""
}

func (decoder *rtDecoder) view(v any) SessionInfo {
	o := decoder.object(v)
	s := SessionInfo{SessionID: decoder.id(o["id"]), Model: "prism", InterruptOnSpeech: true}
	if value, present := o["version"]; present {
		text := decoder.string(value)
		s.Version = &text
	}
	if value, present := o["speed"]; present {
		speed, ok := value.(float64)
		if !ok || rtSpeed(speed) != nil {
			decoder.bad("session.speed")
		}
		s.Speed = &speed
	}
	if value, present := o["reasoning"]; present {
		effort, ok := decoder.object(value)["effort"].(string)
		if !ok {
			decoder.bad("session.reasoning.effort")
		}
		reasoning := ReasoningEffort(effort)
		if rtReasoningEffort(reasoning) != nil {
			reasoning = ReasoningEffortUnknown
		}
		s.ReasoningEffort = &reasoning
	}
	if value, present := o["prism_review"]; present {
		review := decoder.object(value)
		timeout := decoder.integer(review["timeout_ms"])
		if timeout < 100 || timeout > 5000 {
			decoder.bad("session.prism_review.timeout_ms")
		}
		var policy ReviewTimeout
		switch decoder.string(review["on_timeout"]) {
		case "stop":
			policy = ReviewTimeoutStop{}
		case "speak":
			policy = ReviewTimeoutSpeak{}
		case "say":
			text := decoder.string(review["timeout_line"])
			if rtLineText(text) != nil {
				decoder.bad("session.prism_review.timeout_line")
			}
			policy = ReviewTimeoutSay{Text: text}
		default:
			decoder.bad("session.prism_review.on_timeout")
		}
		s.Review = &ReviewSettings{TimeoutMS: timeout, OnTimeout: policy}
	}
	if v, ok := o["truncation"]; ok {
		t := Truncation{}
		if mode, ok := v.(string); ok {
			t.Mode = TruncationMode(mode)
		} else {
			ratio := decoder.object(v)
			t.Mode = TruncationMode(decoder.string(ratio["type"]))
			t.Ratio, ok = ratio["retention_ratio"].(float64)
			if !ok || t.Mode != TruncationRetentionRatio {
				decoder.bad("session.truncation")
			}
		}
		if _, err := rtTruncation(t); err != nil {
			decoder.bad("session.truncation")
		}
		s.Truncation = &t
	}
	if v, ok := o["language"]; ok {
		language := decoder.string(v)
		s.Language = &language
	}
	if v, ok := o["voice"]; ok {
		s.Voice = decoder.string(v)
	}
	if v := o["request_id"]; v != nil {
		x := decoder.string(v)
		s.RequestID = &x
	}
	if v, ok := o["prism_response_metadata"]; ok {
		s.ResponseMetadata = rtLabels(decoder.object(v))
	}
	s.BargeInOpener = decoder.addedLine(o, "barge_in_opener")
	s.EmptyReply = decoder.addedLine(o, "empty_reply")
	s.InputAudioFormat = decoder.audioFormat(o, "input_audio_format")
	s.OutputAudioFormat = decoder.audioFormat(o, "output_audio_format")
	if v, ok := o["context_terms"]; ok {
		terms, ok := v.([]any)
		if !ok {
			decoder.bad("session.context_terms")
		}
		s.ContextTerms = make([]string, 0, len(terms))
		for _, term := range terms {
			s.ContextTerms = append(s.ContextTerms, decoder.string(term))
		}
	}
	if v, ok := o["custom_lexicon"]; ok {
		entries, ok := v.([]any)
		if !ok {
			decoder.bad("session.custom_lexicon")
		}
		s.CustomLexicon = make([]PronunciationEntry, 0, len(entries))
		for _, value := range entries {
			entry := decoder.object(value)
			s.CustomLexicon = append(s.CustomLexicon, PronunciationEntry{
				Spelling:      decoder.string(entry["spelling"]),
				Pronunciation: decoder.string(entry["pronunciation"]),
			})
		}
	}
	if v, ok := o["greeting"]; ok {
		s.Greeting = decoder.greeting(v)
	}
	// An off update leaves the prompts absent; null means the same.
	if v := o["silence_prompts"]; v != nil {
		s.SilencePrompts = decoder.silencePrompts(v)
	}
	if v, ok := o["delegation"]; ok {
		s.Delegation = decoder.delegation(v)
	}
	if v, ok := o["prism_effective_interrupt_response"]; ok {
		b, ok := v.(bool)
		if !ok {
			decoder.bad("interrupt")
		}
		s.InterruptOnSpeech = b
	}
	// turn_detection null: the client ends every turn, and there is no detection to report.
	if v, ok := o["turn_detection"]; ok && v == nil {
		s.ClientEndsTurns = true
	} else if ok {
		d := decoder.object(v)
		s.EndOfTurnMinSilenceMS = decoder.minSilence(d)
		if v, present := d["interrupt_min_words"]; present {
			n := decoder.integer(v)
			if n < 1 || n > 10 {
				decoder.bad("interrupt minimum")
			}
			s.InterruptMinWords = &n
		}
		for key, target := range map[string]*[]string{"interrupt_phrases": &s.InterruptPhrases, "acknowledgment_phrases": &s.AcknowledgmentPhrases} {
			if value, present := d[key]; present {
				values, ok := value.([]any)
				if !ok || len(values) > 100 {
					decoder.bad(key)
				}
				*target = make([]string, 0, len(values))
				for _, phrase := range values {
					*target = append(*target, decoder.string(phrase))
				}
			}
		}
		if v, ok := d["eagerness"]; ok {
			x := rtEnum(decoder.string(v), "low", "medium", "high", "auto")
			s.Eagerness = &x
		}
		if v, ok := d["prism_end_of_turn_timeout_ms"]; ok {
			x := decoder.integer(v)
			if x < 1000 || x > 10000 {
				decoder.bad("turn timeout")
			}
			s.EndOfTurnTimeoutMS = &x
		}
	}
	if v, ok := o["prism_tool_waits"]; ok {
		d := decoder.object(v)
		ptrs := []**float64{&s.ToolResultTimeoutS, &s.ToolContinuationTimeoutS}
		for i, k := range []string{"result_timeout_s", "continuation_timeout_s"} {
			v, ok := d[k]
			if !ok {
				decoder.bad(k)
			}
			if v != nil {
				x, ok := v.(float64)
				if !ok || x <= 0 || math.IsInf(x, 0) {
					decoder.bad(k)
				}
				*ptrs[i] = &x
			}
		}
	}
	s.SettingsRevision = decoder.revision(o)
	return s
}

// delegation reads the session's delegation; nil for a type this SDK does not
// know. The view always fills in the timeout and filler.
func (decoder *rtDecoder) delegation(v any) Delegation {
	view := decoder.object(v)
	if decoder.string(view["type"]) != "client" {
		return nil
	}
	timeout := decoder.integer(decoder.object(view["client"])["timeout_ms"])
	if timeout < minDelegationTimeoutMS || timeout > maxDelegationTimeoutMS {
		decoder.bad("session.delegation.client.timeout_ms")
	}
	delegation := &ClientDelegation{TimeoutMS: int(timeout)}
	filler := decoder.object(view["filler"])
	switch kind := decoder.string(filler["type"]); kind {
	case "default", "none":
		if _, present := filler["text"]; present {
			decoder.bad("session.delegation.filler.text")
		}
		delegation.Filler = &DelegationFiller{Type: kind}
	case "text":
		text := decoder.string(filler["text"])
		if rtLineText(text) != nil {
			decoder.bad("session.delegation.filler.text")
		}
		delegation.Filler = &DelegationFiller{Type: kind, Text: text}
	}
	return delegation
}
func (decoder *rtDecoder) revision(o rtObject) *uint64 {
	if v, ok := o["prism_settings_revision"]; ok {
		n := decoder.integer(v)
		return &n
	}
	return nil
}
func (decoder *rtDecoder) fault(v any) *RealtimeFault {
	o := decoder.object(v)
	f := &RealtimeFault{Code: "unknown", Scope: "unknown"}
	if v, ok := o["code"]; ok {
		f.Code = decoder.string(v)
	}
	if v, ok := o["message"]; ok {
		f.Message = decoder.string(v)
	}
	if v, ok := o["scope"]; ok {
		f.Scope = rtEnum(decoder.string(v), "event", "utterance", "response", "tool_roundtrip", "review", "session")
	}
	f.CorrelationID = decoder.optional(o["correlation_id"])
	f.Parameter = decoder.optional(o["param"])
	if o["owner"] != nil {
		d := decoder.object(o["owner"])
		f.RequestID = decoder.optional(d["event_id"])
		f.ResponseID = decoder.optional(d["response_id"])
		f.ReviewID = decoder.optional(d["review_id"])
		f.ItemID = decoder.optional(d["item_id"])
		if d["call_ids"] != nil {
			a, ok := d["call_ids"].([]any)
			if !ok {
				decoder.bad("call_ids")
			}
			for _, v := range a {
				f.CallIDs = append(f.CallIDs, decoder.id(v))
			}
		}
	}
	if f.Scope == "review" && f.ReviewID == "" {
		decoder.bad("review fault owner.review_id")
	}
	return f
}

// decodeRealtime reads one server event for a session in the given audio
// format, which decides how audio deltas decode.
func decodeRealtime(raw []byte, sessionID string, audioFormat RealtimeAudioFormat) (w *rtWire, err error) {
	decoder := &rtDecoder{}
	defer func() {
		if decoder.err != nil {
			w = nil
			err = decoder.err
		}
	}()
	if !utf8.Valid(raw) {
		return nil, failure(ErrStream, "invalid JSON UTF-8")
	}
	var value any
	if json.Unmarshal(raw, &value) != nil {
		return nil, failure(ErrStream, "invalid realtime JSON")
	}
	o := decoder.object(value)
	k := decoder.string(o["type"])
	w = &rtWire{}
	ref := func(v any) ResponseRef {
		if sessionID == "" {
			decoder.bad("event before session.created")
		}
		return ResponseRef{sessionID, decoder.id(v)}
	}
	delegationRef := func(v any) DelegationRef {
		if sessionID == "" {
			decoder.bad("event before session.created")
		}
		return DelegationRef{sessionID, decoder.id(v)}
	}
	switch k {
	case "prism.review.requested":
		w.kind = "review.requested"
		w.review = &ReviewRequest{ReviewID: decoder.id(o["review_id"]), ResponseID: decoder.id(o["response_id"]), ItemID: decoder.id(o["item_id"]), Index: decoder.integer(o["index"]), Text: decoder.string(o["text"])}
	case "session.created", "session.updated":
		w.kind = k
		w.info = decoder.view(o["session"])
		_, w.interruptKnown = decoder.object(o["session"])["prism_effective_interrupt_response"]
	case "conversation.item.created":
		if item := decoder.object(o["item"]); item["id"] != nil {
			w.createdID = decoder.id(item["id"])
		}
		d := decoder.object(o["item"])
		if d["type"] == "function_call_output" {
			w.kind = "tool.result.created"
			w.target = decoder.id(d["call_id"])
		} else {
			if v, ok := d["type"]; ok && v != "message" && v != "function_call" {
				decoder.bad("item.type")
			}
			w.kind = "item.created"
			w.target = decoder.id(d["id"])
		}
	case "prism.conversation":
		w.kind = "history.listed"
		items, ok := o["items"].([]any)
		if !ok {
			decoder.bad("items")
		}
		w.history = make([]HistoryItem, 0, len(items))
		for _, item := range items {
			w.history = append(w.history, decoder.historyItem(item))
		}
	case "conversation.item.deleted":
		w.kind = "item.deleted"
		w.target = decoder.id(o["item_id"])
	case "input_audio_buffer.cleared":
		w.kind = "audio.cleared"
	case "session.idle_timeout":
		w.idleReason = decoder.string(o["reason"])
		if w.idleReason != "idle_timeout" && w.idleReason != "silence_prompts" {
			decoder.bad("reason")
		}
		timeout, ok := o["idle_timeout_s"].(float64)
		if !ok || math.IsNaN(timeout) || math.IsInf(timeout, 0) || timeout < 1 {
			decoder.bad("idle_timeout_s")
		}
		w.kind = "session.idle_timeout"
		w.idleTimeoutS = timeout
	case "conversation.item.truncated":
		w.kind = "item.truncated"
		w.target = decoder.id(o["item_id"])
		w.index = decoder.integer(o["content_index"])
		var keptText *string
		if value, present := o["prism_kept_text"]; present {
			text := decoder.string(value)
			keptText = &text
		}
		w.payload = ItemTruncated{ItemID: w.target, ContentIndex: w.index, AudioEndMS: decoder.integer(o["audio_end_ms"]), KeptText: keptText}
	case "prism.typed_input.ready":
		w.kind = "input.ready"
		w.payload = InputReady{}
	case "prism.input_audio_buffer.speech_hint":
		w.kind = "speech.hint"
		w.payload = SpeechHint{decoder.integer(o["audio_start_ms"])}
	case "input_audio_buffer.speech_started":
		w.kind = "speech.started"
		w.payload = SpeechStarted{decoder.id(o["item_id"]), decoder.integer(o["audio_start_ms"])}
	case "input_audio_buffer.speech_stopped":
		w.kind = "speech.stopped"
		reason := ""
		if v, ok := o["prism_end_reason"]; ok {
			reason = rtEnum(decoder.string(v), "semantic", "timeout", "silence", "max_duration", "detector_changed", "client_commit")
		}
		w.payload = SpeechStopped{
			ItemID:                decoder.id(o["item_id"]),
			AudioEndMS:            decoder.integer(o["audio_end_ms"]),
			EndReason:             reason,
			EndOfTurnMinSilenceMS: decoder.minSilence(o),
		}
	case "input_audio_buffer.committed":
		w.kind = "input.committed"
		w.payload = InputCommitted{decoder.id(o["item_id"])}
	case "conversation.item.input_audio_transcription.delta":
		w.kind = "transcript.delta"
		var transcript *string
		if value, present := o["transcript"]; present {
			text := decoder.string(value)
			transcript = &text
		}
		w.payload = TranscriptDelta{ItemID: decoder.id(o["item_id"]), Delta: decoder.string(o["delta"]), Transcript: transcript}
	case "conversation.item.input_audio_transcription.completed":
		w.kind = "transcript.final"
		w.payload = TranscriptFinal{decoder.id(o["item_id"]), decoder.string(o["transcript"])}
	case "conversation.item.input_audio_transcription.failed":
		w.kind = "transcript.failed"
		d := decoder.object(o["error"])
		id := decoder.id(o["item_id"])
		w.payload = TranscriptFailed{id, &RealtimeFault{Code: decoder.string(d["code"]), Message: decoder.string(d["message"]), Scope: "utterance", ItemID: id}}
	case "response.created", "response.done":
		d := decoder.object(o["response"])
		r := ref(d["id"])
		m := rtObject{}
		if d["metadata"] != nil {
			m = decoder.object(d["metadata"])
		}
		if k == "response.created" {
			w.kind = "response.started"
			cause := "speech"
			if v, ok := m["prism_cause"]; ok {
				switch decoder.string(v) {
				case "user_text":
					cause = "text"
				case "tool_continuation":
					cause = "tools"
				case "proactive":
					cause = "proactive"
				case "greeting":
					cause = "greeting"
				case "silence_prompt":
					cause = "silence_prompt"
				default:
					cause = "unknown"
				}
			}
			var parent *ResponseRef
			if id := decoder.optional(m["prism_parent_response_id"]); id != "" {
				r := ref(id)
				parent = &r
			}
			input := decoder.optional(m["prism_input_item_id"])
			inputs := []string{}
			if v := d["prism_input_item_ids"]; v != nil {
				a, ok := v.([]any)
				if !ok {
					decoder.bad("prism_input_item_ids")
				}
				for _, v := range a {
					inputs = append(inputs, decoder.id(v))
				}
			} else if input != "" {
				inputs = append(inputs, input)
			}
			instruction := ""
			if m["prism_instruction_item_id"] != nil {
				instruction = decoder.id(m["prism_instruction_item_id"])
			}
			w.payload = ResponseStarted{Response: r, Cause: cause, Parent: parent, InputItemID: input, InstructionItemID: instruction, Metadata: rtLabels(m), InputItemIDs: inputs, SettingsRevision: decoder.revision(d)}
		} else {
			w.kind = "response.ended"
			details := rtObject{}
			if d["status_details"] != nil {
				details = decoder.object(d["status_details"])
			}
			w.token = decoder.optional(m["prism_drain_token"])
			var usage *ResponseUsage
			if value := d["usage"]; value != nil {
				counts := decoder.object(value)
				usage = &ResponseUsage{
					InputTokens:   decoder.integer(counts["input_tokens"]),
					OutputTokens:  decoder.integer(counts["output_tokens"]),
					TotalTokens:   decoder.integer(counts["total_tokens"]),
					ContextWindow: decoder.integer(counts["context_window"]),
				}
			}
			w.payload = ResponseEnded{Response: r, Status: rtEnum(decoder.string(d["status"]), "completed", "cancelled", "failed"), Reason: decoder.optional(details["reason"]), SettingsRevision: decoder.revision(d), Truncation: decoder.responseTruncation(d), Usage: usage}
		}
	case "response.function_call_arguments.done":
		w.kind = "tool.call"
		args, err := rtJSONObject([]byte(decoder.string(o["arguments"])))
		if err != nil {
			decoder.bad("arguments")
		}
		w.payload = ToolCall{ToolCallRef{ref(o["response_id"]), decoder.id(o["call_id"])}, decoder.id(o["item_id"]), decoder.string(o["name"]), decoder.object(args)}
	case "response.output_item.added", "response.text.delta", "response.text.done", "response.audio.delta", "response.audio.done":
		var item string
		var index uint64
		if k == "response.output_item.added" {
			d := decoder.object(o["item"])
			if decoder.string(d["type"]) != "message" {
				return nil, nil
			}
			item = decoder.id(d["id"])
			if v, ok := o["content_index"]; ok {
				index = decoder.integer(v)
			}
		} else {
			item = decoder.id(o["item_id"])
			index = decoder.integer(o["content_index"])
		}
		if index != 0 {
			decoder.bad("content_index must be zero")
		}
		out := OutputRef{ref(o["response_id"]), item, decoder.integer(o["output_index"]), index}
		switch k {
		case "response.output_item.added":
			w.kind = "message.started"
			w.payload = MessageStarted{out}
		case "response.text.delta":
			w.kind = "text.delta"
			w.payload = TextDelta{out, decoder.string(o["delta"])}
		case "response.text.done":
			w.kind = "text.done"
			w.payload = TextDone{out, decoder.string(o["text"])}
		case "response.audio.done":
			w.kind = "audio.done"
			w.payload = AudioDone{out}
		case "response.audio.delta":
			w.kind = "audio.delta"
			s := decoder.string(o["delta"])
			audio, _ := audioFormat.codec()
			b, e := base64.StdEncoding.Strict().DecodeString(s)
			if e != nil || len(b)%audio.output.frameBytes() != 0 || base64.StdEncoding.EncodeToString(b) != s {
				decoder.bad("audio.delta")
			}
			w.payload = AudioDelta{out, AudioChunk{Data: b, Format: audio.output}}
		}
	case "session.delegation.created":
		w.kind = "delegation.started"
		w.payload = DelegationStarted{
			Delegation: delegationRef(decoder.object(o["delegation"])["id"]),
			Response:   ref(o["response_id"]),
			Expert:     decoder.optional(o["expert"]),
		}
	case "session.delegation.done":
		w.kind = "delegation.ended"
		w.payload = DelegationEnded{
			Delegation: delegationRef(o["delegation_id"]),
			Status:     rtEnum(decoder.string(o["status"]), "completed", "failed", "cancelled"),
			Answer:     decoder.optional(o["answer"]),
		}
	case "error":
		w.kind = "error"
		w.payload = FaultEvent{decoder.fault(o["error"])}
	default:
		return nil, nil
	}
	if v, ok := o["event_id"]; ok {
		w.eventID = decoder.string(v)
	}
	if v, present := o["server_time_ms"]; present {
		n := decoder.integer(v)
		w.serverTimeMS = &n
	}
	w.requestID = decoder.optional(o["prism_request_event_id"])
	return w, nil
}
func rtFaultError(f *RealtimeFault) error {
	return &Error{Kind: ErrRealtime, Message: f.Error(), RequestID: f.RequestID, Cause: f}
}
func rtEncode(id, kind string, body rtObject) ([]byte, error) {
	v := rtObject{"event_id": id, "type": kind}
	for k, x := range body {
		v[k] = x
	}
	b, e := json.Marshal(v)
	if e != nil {
		return nil, failure(ErrInput, fmt.Sprint("invalid realtime request: ", e))
	}
	return b, nil
}
