package rime

import (
	"context"
	"encoding/json"
	"math"
	"net/url"
	"reflect"
	"strconv"
	"strings"
	"time"
	"unicode/utf8"
)

// RealtimeService connects to Prism. It does not use TTS model or timeout defaults.
type RealtimeService struct{ client *Client }

func rtText(s string, limit int) error {
	if rtInputText(s) != nil || utf8.RuneCountInString(s) > limit {
		return failure(ErrInput, "text must be valid, nonblank UTF-8 within the character limit")
	}
	return nil
}

// rtLineText checks text Prism says or has the model follow: a tool or
// delegation filler, a review timeout line or an added line. Prism holds the
// same rule and has the final say.
func rtLineText(s string) error { return rtText(s, 500) }

func rtInputText(s string) error {
	if !utf8.ValidString(s) || strings.TrimSpace(s) == "" {
		return failure(ErrInput, "text must be valid, nonblank UTF-8")
	}
	return nil
}

func rtSpeed(speed float64) error {
	if math.IsNaN(speed) || math.IsInf(speed, 0) || speed < 0.85 || speed > 1.3 {
		return failure(ErrInput, "speed must be finite and from 0.85 through 1.3")
	}
	return nil
}

func rtReasoningEffort(effort ReasoningEffort) error {
	switch effort {
	case ReasoningEffortNone, ReasoningEffortLow, ReasoningEffortMedium, ReasoningEffortMax:
		return nil
	}
	return failure(ErrInput, "reasoning effort must be none, low, medium, or max")
}

func rtInterruptSettings(d rtObject, words *int, interrupts, acknowledgments []string) error {
	if words != nil {
		if *words < 1 || *words > 10 {
			return failure(ErrInput, "interrupt minimum must be from 1 through 10")
		}
		d["interrupt_min_words"] = *words
	}
	for key, phrases := range map[string][]string{"interrupt_phrases": interrupts, "acknowledgment_phrases": acknowledgments} {
		if phrases == nil {
			continue
		}
		if len(phrases) > 100 {
			return failure(ErrInput, "at most 100 interrupt or acknowledgment phrases are allowed")
		}
		for _, phrase := range phrases {
			if !utf8.ValidString(phrase) {
				return failure(ErrInput, "phrases must be valid UTF-8")
			}
		}
		d[key] = append([]string{}, phrases...)
	}
	return nil
}

// Inspect strings before encoding/json can replace invalid UTF-8. Remember
// containers so cyclic input reaches json.Marshal's normal cycle rejection.
func rtJSONStringsValid(value any) bool {
	type reference struct {
		typeOf  reflect.Type
		pointer uintptr
		length  int
	}
	seen := map[reference]bool{}
	var valid func(reflect.Value) bool
	valid = func(v reflect.Value) bool {
		if !v.IsValid() {
			return true
		}
		switch v.Kind() {
		case reflect.String:
			return utf8.ValidString(v.String())
		case reflect.Interface:
			return v.IsNil() || valid(v.Elem())
		case reflect.Pointer, reflect.Map, reflect.Slice:
			if v.IsNil() {
				return true
			}
			key := reference{typeOf: v.Type(), pointer: uintptr(v.UnsafePointer())}
			if v.Kind() == reflect.Slice {
				key.length = v.Len()
			}
			if seen[key] {
				return true
			}
			seen[key] = true
		}
		switch v.Kind() {
		case reflect.Pointer:
			return valid(v.Elem())
		case reflect.Map:
			for entries := v.MapRange(); entries.Next(); {
				if !valid(entries.Key()) || !valid(entries.Value()) {
					return false
				}
			}
		case reflect.Array, reflect.Slice:
			for i := 0; i < v.Len(); i++ {
				if !valid(v.Index(i)) {
					return false
				}
			}
		case reflect.Struct:
			for i := 0; i < v.NumField(); i++ {
				field := v.Type().Field(i)
				if (field.PkgPath == "" || field.Anonymous) && strings.Split(field.Tag.Get("json"), ",")[0] != "-" && !valid(v.Field(i)) {
					return false
				}
			}
		}
		return true
	}
	return valid(reflect.ValueOf(value))
}

func rtTools(tools []ToolDefinition) ([]any, error) {
	ts := []any{}
	names := make(map[string]struct{}, len(tools))
	for _, tool := range tools {
		if rtText(tool.Name, 4000) != nil || tool.Parameters == nil {
			return nil, failure(ErrInput, "tools require a name and parameters object")
		}
		if !utf8.ValidString(tool.Description) {
			return nil, failure(ErrInput, "tool descriptions must be valid UTF-8")
		}
		if !rtJSONStringsValid(tool.Parameters) {
			return nil, failure(ErrInput, "tool schema strings and keys must be valid UTF-8")
		}
		if _, exists := names[tool.Name]; exists {
			return nil, failure(ErrInput, "tool names must be unique")
		}
		names[tool.Name] = struct{}{}
		v := rtObject{"type": "function", "function": rtObject{"name": tool.Name, "description": tool.Description, "parameters": tool.Parameters}}
		if f := tool.PrismFiller; f != nil {
			valid := false
			switch f.Type {
			case "none":
				valid = f.Text == "" && f.Instructions == ""
			case "text":
				valid = f.Instructions == "" && rtLineText(f.Text) == nil
			case "auto":
				valid = f.Text == "" && (f.Instructions == "" || rtLineText(f.Instructions) == nil)
			}
			if !valid {
				return nil, failure(ErrInput, "invalid tool filler")
			}
			v["prism_filler"] = f
		}
		ts = append(ts, v)
	}
	return ts, nil
}

// rtDelegationSettings encodes the delegation one update sets; nil when it sets
// none. Unset settings stay out, so Prism keeps them.
func rtDelegationSettings(delegation Delegation) (rtObject, error) {
	switch d := delegation.(type) {
	case nil:
		return nil, nil
	case *ClientDelegation:
		if d == nil {
			return nil, nil
		}
		return rtClientDelegation(*d)
	default:
		// A caller's type that embeds Delegation also satisfies it.
		return nil, failure(ErrInput, "delegation must be a *ClientDelegation")
	}
}

func rtClientDelegation(delegation ClientDelegation) (rtObject, error) {
	settings := rtObject{"type": "client"}
	if n := delegation.TimeoutMS; n != 0 {
		if n < minDelegationTimeoutMS || n > maxDelegationTimeoutMS {
			return nil, failure(ErrInput, "delegation timeout must be from 1000 through 300000 ms")
		}
		settings["client"] = rtObject{"timeout_ms": n}
	}
	if f := delegation.Filler; f != nil {
		filler := rtObject{"type": f.Type}
		switch f.Type {
		case "default", "none":
			if f.Text != "" {
				return nil, failure(ErrInput, "delegation filler text is only for type text")
			}
		case "text":
			if err := rtLineText(f.Text); err != nil {
				return nil, err
			}
			filler["text"] = f.Text
		default:
			return nil, failure(ErrInput, "delegation filler type must be default, text, or none")
		}
		settings["filler"] = filler
	}
	return settings, nil
}

// rtContextTerms copies the terms in order. Prism refuses an update that breaks
// speech-to-text's limits, so only what JSON would silently alter is refused here.
func rtContextTerms(terms []string) ([]string, error) {
	for _, term := range terms {
		if !utf8.ValidString(term) {
			return nil, failure(ErrInput, "context terms must be valid UTF-8")
		}
	}
	return append([]string{}, terms...), nil
}

// rtCustomLexicon copies the entries in order. Prism refuses an update over its
// limits or with bad X-SAMPA.
func rtCustomLexicon(lexicon []PronunciationEntry) ([]rtObject, error) {
	entries, err := snapshotLexicon(lexicon)
	if err != nil {
		return nil, err
	}
	wire := make([]rtObject, 0, len(entries))
	for _, entry := range entries {
		wire = append(wire, rtObject{"spelling": entry.Spelling, "pronunciation": entry.Pronunciation})
	}
	return wire, nil
}

// rtAddedLines puts the added line settings the caller set into settings,
// with the same checks as a tool's PrismFiller. Unset ones stay out, since
// older Prism releases refuse these fields.
func rtAddedLines(settings rtObject, bargeInOpener, emptyReply *AddedLineSetting) error {
	for _, line := range []struct {
		key, option string
		setting     *AddedLineSetting
	}{{"barge_in_opener", "BargeInOpener", bargeInOpener}, {"empty_reply", "EmptyReply", emptyReply}} {
		if line.setting == nil {
			continue
		}
		valid := false
		switch line.setting.Type {
		case "auto", "none":
			valid = line.setting.Text == ""
		case "text":
			valid = rtLineText(line.setting.Text) == nil
		}
		if !valid {
			return failure(ErrInput, line.option+" must be auto, none, or text with a nonblank line of at most 500 characters")
		}
		settings[line.key] = *line.setting
	}
	return nil
}

// rtAudioCodec holds everything that differs between session audio formats.
type rtAudioCodec struct {
	// settings select the format in the connect-time session.update.
	settings rtObject
	// names are what Prism may call the format in session info.
	names []string
	// input is the encoding SendAudio takes.
	input PCMEncoding
	// appendBytes is 40 ms of wire audio, the most one append carries.
	appendBytes int
	// output is the format of every response.audio.delta.
	output PCMFormat
}

var rtAudioCodecs = map[RealtimeAudioFormat]rtAudioCodec{
	// PCM16 sends what the SDK sent before mu-law, since older Prism releases
	// refuse output_audio_format. Output keeps a zero Encoding, as before.
	RealtimeAudioPCM16: {
		settings:    rtObject{"input_audio_format": "pcm16"},
		names:       []string{"pcm16", "audio/L16"},
		input:       PCMS16LE,
		appendBytes: 1280,
		output:      PCMFormat{SampleRate: 24000, Channels: 1},
	},
	RealtimeAudioMulaw: {
		settings:    rtObject{"input_audio_format": "audio/PCMU", "output_audio_format": "audio/PCMU"},
		names:       []string{"audio/PCMU"},
		input:       PCMMulaw,
		appendBytes: 320,
		output:      PCMFormat{SampleRate: 8000, Channels: 1, Encoding: PCMMulaw},
	},
}

// codec says how a session in this format sends and reads audio. The zero
// value is PCM16; known is false for a format this SDK does not have.
func (f RealtimeAudioFormat) codec() (codec rtAudioCodec, known bool) {
	if f == "" {
		f = RealtimeAudioPCM16
	}
	codec, known = rtAudioCodecs[f]
	return codec, known
}

func rtTruncation(value Truncation) (any, error) {
	switch value.Mode {
	case TruncationAuto, TruncationDisabled:
		if value.Ratio == 0 {
			return string(value.Mode), nil
		}
	case TruncationRetentionRatio:
		if value.Ratio > 0 && value.Ratio <= 1 {
			return rtObject{"type": "retention_ratio", "retention_ratio": value.Ratio}, nil
		}
	}
	return nil, failure(ErrInput, "invalid truncation mode or ratio")
}

// rtSpokenLine encodes a line as {"text"} or {"instruction"}. Prism refuses
// blank or overlong text itself.
func rtSpokenLine(text, instruction string) (rtObject, error) {
	if (text == "") == (instruction == "") {
		return nil, failure(ErrInput, "a spoken line needs exactly one of text and instruction")
	}
	if !utf8.ValidString(text) || !utf8.ValidString(instruction) {
		return nil, failure(ErrInput, "spoken lines must be valid UTF-8")
	}
	if text != "" {
		return rtObject{"text": text}, nil
	}
	return rtObject{"instruction": instruction}, nil
}

// rtGreeting leaves an unset Interruptible out, so Prism's default applies.
func rtGreeting(greeting Greeting) (rtObject, error) {
	result, err := rtSpokenLine(greeting.Text, greeting.Instruction)
	if err != nil {
		return nil, err
	}
	if greeting.Interruptible != nil {
		result["interruptible"] = *greeting.Interruptible
	}
	return result, nil
}

// rtSilencePrompts encodes the prompts as given. Prism owns the limits on
// AfterMS, the number of prompts and Then, and refuses values outside them
// with invalid_client_event. An empty Then stays out, so Prism's default
// applies.
func rtSilencePrompts(value SilencePrompts) (rtObject, error) {
	prompts := make([]any, 0, len(value.Prompts))
	for _, line := range value.Prompts {
		prompt, err := rtSpokenLine(line.Text, line.Instruction)
		if err != nil {
			return nil, err
		}
		prompts = append(prompts, prompt)
	}
	result := rtObject{"after_ms": value.AfterMS, "prompts": prompts}
	if value.Then != "" {
		result["then"] = string(value.Then)
	}
	return result, nil
}

// rtSilencePromptsUpdate returns the prompts to set, or nil, sent as null, to
// turn them off.
func rtSilencePromptsUpdate(update SilencePromptsUpdate) (any, error) {
	// Value-receiver variants also implement the interface as pointers.
	// Leave typed nil pointers unchanged so the switch below rejects them.
	switch value := update.(type) {
	case *SilencePrompts:
		if value != nil {
			update = *value
		}
	case *SilencePromptsOff:
		if value != nil {
			update = *value
		}
	}
	switch value := update.(type) {
	case SilencePrompts:
		return rtSilencePrompts(value)
	case SilencePromptsOff:
		return nil, nil
	}
	return nil, failure(ErrInput, "silence prompts update must be SilencePrompts or SilencePromptsOff")
}

func rtPatch(o RealtimeUpdateOptions) (rtObject, error) {
	settings := rtObject{}
	if o.SilencePrompts != nil {
		value, err := rtSilencePromptsUpdate(o.SilencePrompts)
		if err != nil {
			return nil, err
		}
		settings["silence_prompts"] = value
	}
	if o.Speed != nil {
		if err := rtSpeed(*o.Speed); err != nil {
			return nil, err
		}
		settings["speed"] = *o.Speed
	}
	if o.ReasoningEffort != nil {
		if err := rtReasoningEffort(*o.ReasoningEffort); err != nil {
			return nil, err
		}
		settings["reasoning"] = rtObject{"effort": string(*o.ReasoningEffort)}
	}
	if o.Truncation != nil {
		value, err := rtTruncation(*o.Truncation)
		if err != nil {
			return nil, err
		}
		settings["truncation"] = value
	}
	for k, v := range map[string]*string{"voice": o.Voice, "instructions": o.Instructions} {
		if v != nil {
			if !utf8.ValidString(*v) {
				return nil, failure(ErrInput, "invalid "+k)
			}
			settings[k] = *v
		}
	}
	if o.Tools != nil {
		tools, err := rtTools(o.Tools)
		if err != nil {
			return nil, err
		}
		settings["tools"] = tools
	}
	if o.ContextTerms != nil {
		terms, err := rtContextTerms(o.ContextTerms)
		if err != nil {
			return nil, err
		}
		settings["context_terms"] = terms
	}
	if o.CustomLexicon != nil {
		lexicon, err := rtCustomLexicon(o.CustomLexicon)
		if err != nil {
			return nil, err
		}
		settings["custom_lexicon"] = lexicon
	}
	if err := rtAddedLines(settings, o.BargeInOpener, o.EmptyReply); err != nil {
		return nil, err
	}
	if delegation, err := rtDelegationSettings(o.Delegation); err != nil {
		return nil, err
	} else if delegation != nil {
		settings["delegation"] = delegation
	}
	detection := rtObject{}
	if o.InterruptOnSpeech != nil {
		detection["interrupt_response"] = *o.InterruptOnSpeech
	}
	if d := o.TurnDetection; d != nil {
		if err := rtInterruptSettings(detection, d.InterruptMinWords, d.InterruptPhrases, d.AcknowledgmentPhrases); err != nil {
			return nil, err
		}
	}
	if len(detection) > 0 {
		settings["turn_detection"] = detection
	}
	b, err := json.Marshal(settings)
	if err != nil || !utf8.Valid(b) {
		return nil, failure(ErrInput, "invalid tool schema")
	}
	result, err := rtJSONObject(b)
	if err != nil {
		return nil, failure(ErrInput, "invalid tool schema")
	}
	return result, nil
}

// rtLabelsValid refuses labels that JSON would silently alter.
func rtLabelsValid(labels map[string]string) error {
	for k, v := range labels {
		if !utf8.ValidString(k) || !utf8.ValidString(v) {
			return failure(ErrInput, "response metadata must be valid UTF-8")
		}
	}
	return nil
}
func rtRequestMetadata(labels map[string]string, reserved rtObject) (rtObject, error) {
	if err := rtLabelsValid(labels); err != nil {
		return nil, err
	}
	metadata := rtObject{}
	for key, value := range labels {
		if strings.HasPrefix(key, "prism_") {
			return nil, failure(ErrInput, "request metadata keys cannot start with prism_")
		}
		metadata[key] = value
	}
	for key, value := range reserved {
		metadata[key] = value
	}
	return metadata, nil
}

// rtTurnDetectionEmpty reports whether no turn setting was supplied.
func rtTurnDetectionEmpty(d TurnDetection) bool {
	return d.Eagerness == "" && d.EndOfTurnTimeoutMS == 0 && d.EndOfTurnMinSilenceMS == nil &&
		d.InterruptMinWords == nil && d.InterruptPhrases == nil && d.AcknowledgmentPhrases == nil
}
func rtSettings(o RealtimeConnectOptions) (string, rtObject, RealtimeTimeouts, error) {
	t := o.Timeouts
	for _, p := range []*time.Duration{&t.Connect, &t.Ready, &t.Request} {
		if *p < 0 {
			return "", nil, t, failure(ErrInput, "timeouts must be positive")
		}
	}
	if t.Connect == 0 {
		t.Connect = 10 * time.Second
	}
	if t.Ready == 0 {
		t.Ready = 30 * time.Second
	}
	if t.Request == 0 {
		t.Request = 10 * time.Second
	}
	address := o.Endpoint
	if address == "" {
		address = "wss://prism.api.rime.ai/v1/realtime"
	}
	u, e := url.Parse(address)
	if e != nil || u.Hostname() == "" || (u.Scheme != "ws" && u.Scheme != "wss") || u.User != nil || u.Fragment != "" || strings.TrimRight(u.Path, "/") != "/v1/realtime" {
		return "", nil, t, failure(ErrInput, "endpoint must be a ws or wss URL ending in /v1/realtime")
	}
	if port := u.Port(); port != "" {
		if _, err := strconv.ParseUint(port, 10, 16); err != nil {
			return "", nil, t, failure(ErrInput, "invalid endpoint port")
		}
	}
	if u.Scheme == "ws" && u.Hostname() != "localhost" && u.Hostname() != "127.0.0.1" && u.Hostname() != "::1" {
		return "", nil, t, failure(ErrInput, "use wss outside localhost")
	}
	interrupt := true
	if o.InterruptOnSpeech != nil {
		interrupt = *o.InterruptOnSpeech
	}
	d := rtObject{"interrupt_response": interrupt}
	if err := rtInterruptSettings(d, o.TurnDetection.InterruptMinWords, o.TurnDetection.InterruptPhrases, o.TurnDetection.AcknowledgmentPhrases); err != nil {
		return "", nil, t, err
	}
	if n := o.TurnDetection.EndOfTurnMinSilenceMS; n != nil {
		if *n < 0 || *n > maxMinSilenceMS {
			return "", nil, t, failure(ErrInput, "minimum silence must be from 0 through 5000 ms")
		}
		d["end_of_turn_min_silence_ms"] = *n
	}
	if s := o.TurnDetection.Eagerness; s != "" {
		if rtEnum(s, "low", "medium", "high", "auto") == "unknown" {
			return "", nil, t, failure(ErrInput, "invalid turn eagerness")
		}
		d["eagerness"] = s
	}
	if n := o.TurnDetection.EndOfTurnTimeoutMS; n != 0 {
		if n < 1000 || n > 10000 {
			return "", nil, t, failure(ErrInput, "turn timeout must be 1000 to 10000 ms")
		}
		d["prism_end_of_turn_timeout_ms"] = n
	}
	ts, e := rtTools(o.Tools)
	if e != nil {
		return "", nil, t, e
	}
	if id := o.RequestID; id != "" && (strings.TrimSpace(id) == "" || strings.IndexFunc(id, func(r rune) bool { return r < 0x20 || r > 0x7e }) >= 0) {
		return "", nil, t, failure(ErrInput, "request ID must be nonblank printable ASCII")
	}
	audio, known := o.AudioFormat.codec()
	if !known {
		return "", nil, t, failure(ErrInput, "AudioFormat must be pcm16 or mulaw")
	}
	settings := rtObject{"modalities": []string{"text", "audio"}, "turn_detection": d, "tools": ts}
	for key, value := range audio.settings {
		settings[key] = value
	}
	if o.ClientEndsTurns {
		if !rtTurnDetectionEmpty(o.TurnDetection) || (o.InterruptOnSpeech != nil && !*o.InterruptOnSpeech) {
			return "", nil, t, failure(ErrInput, "turn settings do not apply with ClientEndsTurns")
		}
		settings["turn_detection"] = nil
	}
	if o.Speed != nil {
		if err := rtSpeed(*o.Speed); err != nil {
			return "", nil, t, err
		}
		settings["speed"] = *o.Speed
	}
	if o.ReasoningEffort != nil {
		if err := rtReasoningEffort(*o.ReasoningEffort); err != nil {
			return "", nil, t, err
		}
		settings["reasoning"] = rtObject{"effort": string(*o.ReasoningEffort)}
	}
	if o.Review != nil {
		review, err := rtReviewSettings(*o.Review)
		if err != nil {
			return "", nil, t, err
		}
		settings["prism_review"] = review
	}
	if o.Truncation != nil {
		value, err := rtTruncation(*o.Truncation)
		if err != nil {
			return "", nil, t, err
		}
		settings["truncation"] = value
	}
	if o.Greeting != nil {
		greeting, err := rtGreeting(*o.Greeting)
		if err != nil {
			return "", nil, t, err
		}
		settings["greeting"] = greeting
	}
	if o.SilencePrompts != nil {
		prompts, err := rtSilencePrompts(*o.SilencePrompts)
		if err != nil {
			return "", nil, t, err
		}
		settings["silence_prompts"] = prompts
	}
	if e := rtLabelsValid(o.ResponseMetadata); e != nil {
		return "", nil, t, e
	}
	if o.ResponseMetadata != nil {
		settings["prism_response_metadata"] = o.ResponseMetadata
	}
	if o.ContextTerms != nil {
		terms, err := rtContextTerms(o.ContextTerms)
		if err != nil {
			return "", nil, t, err
		}
		settings["context_terms"] = terms
	}
	if o.CustomLexicon != nil {
		lexicon, err := rtCustomLexicon(o.CustomLexicon)
		if err != nil {
			return "", nil, t, err
		}
		settings["custom_lexicon"] = lexicon
	}
	if err := rtAddedLines(settings, o.BargeInOpener, o.EmptyReply); err != nil {
		return "", nil, t, err
	}
	if delegation, err := rtDelegationSettings(o.Delegation); err != nil {
		return "", nil, t, err
	} else if delegation != nil {
		settings["delegation"] = delegation
	}
	for k, v := range map[string]string{"voice": o.Voice, "language": o.Language, "instructions": o.Instructions} {
		if v != "" {
			if !utf8.ValidString(v) || strings.TrimSpace(v) == "" {
				return "", nil, t, failure(ErrInput, "invalid "+k)
			}
			settings[k] = v
		}
	}
	// Snapshot nested schemas before any network operation.
	b, e := json.Marshal(settings)
	if e != nil || !utf8.Valid(b) {
		return "", nil, t, failure(ErrInput, "invalid tool schema")
	}
	settings, e = rtJSONObject(b)
	if e != nil {
		return "", nil, t, failure(ErrInput, "invalid tool schema")
	}
	return address, settings, t, nil
}

// Connect authenticates, waits for session.created, and applies settings.
// ctx owns the connection lifetime. Each later operation has its own context.
func (r *RealtimeService) Connect(ctx context.Context, options RealtimeConnectOptions) (*RealtimeSession, error) {
	if ctx == nil {
		return nil, failure(ErrInput, "context must not be nil")
	}
	address, settings, t, err := rtSettings(options)
	if err != nil {
		return nil, err
	}
	zero := time.Duration(0)
	op, err := r.client.operation(ctx, &zero, 0)
	if err != nil {
		return nil, err
	}
	s := newRealtimeSession(op, t)
	// Only the first update sets the greeting, so the connect option is final.
	// Only false keeps it playing: unset, Prism lets the caller cut it off.
	s.uninterruptibleGreeting = options.Greeting != nil && options.Greeting.Interruptible != nil && !*options.Greeting.Interruptible
	s.audioFormat = options.AudioFormat
	if options.Review != nil {
		review := *options.Review
		if review.TimeoutMS == 0 {
			review.TimeoutMS = 1000
		}
		s.review = &review
	}
	r.client.mu.Lock()
	if r.client.closed {
		r.client.mu.Unlock()
		op.close()
		return nil, failure(ErrCancelled, "client is closed")
	}
	if r.client.realtimeSessions == nil {
		r.client.realtimeSessions = map[*RealtimeSession]struct{}{}
	}
	r.client.realtimeSessions[s] = struct{}{}
	key := r.client.key
	r.client.mu.Unlock()
	go s.run(address, key, options.RequestID, settings)
	return s.awaitInitialization(ctx)
}

func (s *RealtimeSession) awaitInitialization(ctx context.Context) (*RealtimeSession, error) {
	select {
	case result := <-s.initialized:
		// Initialization and cancellation can both be ready. Apply the same
		// cancellation precedence as operation result delivery.
		if ctx.Err() != nil {
			_ = s.Close()
			return nil, operationError(context.Cause(ctx), "")
		}
		if result != nil {
			_ = s.Close()
			return nil, result
		}
		return s, nil
	case <-ctx.Done():
		_ = s.Close()
		return nil, operationError(context.Cause(ctx), "")
	}
}
