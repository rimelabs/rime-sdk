# Prism protocol tests

This directory contains shared fixtures for the Python, TypeScript, Rust, and Go realtime
tests. The schema uses AsyncAPI 3.0.0 and describes protocol version 1.0.0.
Prism events and fields use `prism.` and `prism_`. The SDK does not send or
recognize the former `prsm` names.

## Source

The fixtures follow `interfaces/speech_to_speech.asyncapi.yaml` in
`rimelabs/rime` at `31e7b1d5e155c9da6b98bb5f13b49eeb2aebce57`, the latest change
to that file when they were last updated. Update this one pin when you bring in
newer server changes. The fixture differs from that file on purpose in these ways:

- **Not yet supported by the SDK.** Recording controls: `prism_recording`,
  `prism_effective_recording`, and `recording_not_allowed`. Decoders pass the
  error code through and ignore the recording fields.
- **Optional for older images.** Fields current servers always send stay
  optional here: `server_time_ms`, the cumulative `transcript` on transcription
  deltas, the session's `request_id`, `speed`, `version`, `truncation`,
  `prism_settings_revision`, `prism_response_metadata`, `context_terms`,
  `custom_lexicon`, `reasoning`, `barge_in_opener`, `empty_reply`, and
  `output_audio_format`, the turn detection interrupt settings, the response's
  `prism_settings_revision`, and `end_of_turn_min_silence_ms` on
  `input_audio_buffer.speech_stopped`.
- **SDK rules.** Line text (fillers, review replacements and added lines) uses
  the nonblank-text rule described below. The error codes `invalid_request` and
  `session_already_initialized` remain for older servers.
- **Not yet reconciled.** The engine contract has since dropped `minLength` on
  some item and call IDs, merged the function call output item shape, and limits
  `requestMetadata` values to strings of at most 512 code points under keys of at
  most 64. Review these before the next pin.
- **Ahead of the pin.** `barge_in_opener`, `empty_reply`, and the `lineText`
  name (formerly `fillerText`) follow `rimelabs/rime#5067`, merged as
  `ec20b47ef0d7453af91746afea573401b8d1d14c`.
- **Ahead of the pin.** `audio_transcript` on `conversation.item.truncate`
  follows `rimelabs/rime#4621` (`2d4915412ce7b829580fd94e529b6001f1d1d090`).
  The fixture takes only that field from the server changes after the pin.
- **Ahead of the pin.** Client delegation follows `rimelabs/rime#5199`, merged
  as `0aa4c986ab005033b3ff107c2e1a35a7be83a5a7`: the session's `delegation`, its
  view, and the `session.delegation.created` and `session.delegation.done`
  events. `rimelabs/rime#5200` (`cd6c639aba35e5d9db250735a2ed6174e6e97050`)
  changed only their descriptions.
- **Ahead of the pin.** The audio format names, `output_audio_format`, and the
  `response.audio.delta` pattern that allows an odd byte count follow
  `rimelabs/rime#3562`, merged as `5509115f301851b9dd75eda08ef3bc365ea80b5f`.
  The same canonical base64 rule on `input_audio_buffer.append` follows
  `rimelabs/rime#5194`, merged as `00bfa4ea52f28b1da08722b7a49a60cd09f652f5`.

- `speech_to_speech.asyncapi.yaml` contains message shapes and validation rules.
  It is a test fixture. Descriptive annotations and server connection settings
  are omitted.
  The line text, context term, and lexicon spelling schemas share a
  nonblank-text rule that spells out Unicode `White_Space` to match the
  engine's Rust validation in both Python and JavaScript. Their `\S` patterns
  use different whitespace sets. The SDKs apply the rule to line text only;
  Prism refuses blank context terms and spellings. SDK tests
  also reject invalid UTF-8 before connection setup, as required by the engine's
  JSON parser.
- `schema.json` checks whether values match the current protocol schema,
  including rejection of requests with the former prefix.
- `protocol.json` checks all four SDK decoders, including malformed messages,
  unknown events, extra fields, unknown enum values, response usage, saved nudge
  instruction IDs, and idle timeouts.
- `error-retry.json` checks retry classification for every code in the schema
  fixture and unknown codes. The classification and `context_length_exceeded`
  follow `rimelabs/rime#3356`. Only `capacity_exceeded`,
  `unavailable`, and `response_timeout` are retryable. This is SDK metadata,
  derived from the code, not a field sent by Prism. Existing error codes in this
  fixture remain supported even if newer contracts replace them.

The schema describes known protocol values. The decoders tolerate unknown
server events, fields, and enum values for forward compatibility. Separate
decoder tests check that behavior without relaxing client request validation.
A future server value can fail the current schema check and still be accepted
by the SDK decoder. The SDK does not use this fixture to reject incoming events.

Review faults carry scope `review` and name their chunk in `owner.review_id`,
alongside `owner.response_id`. A review timeout applies the
session's timeout policy; `speak` and `say` can still complete the response.

Each SDK runs the cases in `schema.json` against the schema fixture. Local test
peers also validate outgoing SDK requests against the message schemas, including
initialization, tools, audio, and playback reports. Rust and Go use package-local
fixture copies; CI checks that these copies match this directory.

All four SDKs report terminal session failures before queued events. Normal
closure ends event consumption without a terminal error. Canceling audio before
socket submission
sends nothing. Canceling an active audio submission closes the session because
the submitted audio can have an unknown outcome; it is never replayed.

Session tests use local WebSocket peers to check request acknowledgments,
readiness, typed input, tool calls, cancellation, and playback reports. Audio
tests use the shared conversion samples in `../pcm-input.json`.

Rust and Go use these request states:

| State | Tracking and cancellation |
| --- | --- |
| Queued | The operation waits for admission. Cancellation sends nothing. |
| Writer handoff | The worker retains request matching before it can process incoming acknowledgments or cancellation. Its internal `submitted` flag is conservative: it also covers this handoff. Only a writer-confirmed skip releases the reservation without a write. |
| Submitted | The writer commits to the write when its final cancellation check succeeds, immediately before transport entry. Reply, control, and tool-result matching remains active after caller cancellation. |
| Settled | The write outcome and required acknowledgment are known. Accepted replies remain tracked until caller delivery or cancellation is observed. |

The handoff is one synchronous worker transition. A writer can start on another
task or goroutine, but the worker cannot process its results halfway through
that transition. An acknowledgment can arrive before write completion; the
worker retains it and cancels an abandoned accepted reply exactly once.
Controlled private writers test cancellation on both sides of submission.

Cancellation flags, tokens, and wake signals do not use the bounded work queues.
Queue saturation tests cover future drop, last-handle drop, and socket shutdown.
Runner tests cover receipt waits concurrent with playback operations, dropped
Rust run futures during playback and stop confirmation, and the cooperative
cleanup contract for application adapters.

For SDK usage and connection settings, see the
[Python realtime guide](../../python/docs/realtime.md) or the
[Node.js realtime guide](../../typescript/docs/realtime.md).

The fixture includes `prism_settings_revision` on session and response views,
and `session_setting_fixed`. Revision fields remain optional here so the same
fixture can validate messages from older servers. Decoder cases reject malformed
revisions. Session tests cover partial updates, clearing, request matching,
refusals, cancellation, and updates during tool rounds.

Revision fields in the wire schema follow the server contract and have no
JavaScript safe-integer maximum. All four SDK decoders accept revisions only
from 0 through 9,007,199,254,740,991 so they use the same exact numeric range.
The schema and decoder fixtures test these separate constraints.

## Deployed request IDs

Local peers verify that the SDK sends `x-request-id` and reports the ID from
Prism's session info. A gateway can replace the header before Prism sees it.
Use the returned ID when you search service logs.

With `RIME_API_KEY` set, run this check from the repository root:

```sh
RIME_PRISM_LIVE=1 uv run --project python pytest -q -s python/tests/test_prism_gateway.py
```

Each of four connections prints the supplied and returned IDs, then closes
without requesting a reply. Set `PRISM_URL` to check another endpoint.
To require preservation, also set `RIME_PRISM_REQUIRE_REQUEST_ID=1`. A failure
then identifies a server or gateway behavior that a local peer cannot test.

The optional `prism_kept_text` field on `conversation.item.truncated` follows
`rimelabs/rime#3622`. The shared cases distinguish absent, empty, and nonempty
text and reject non-string values. All four SDKs expose this acknowledgment as a
public session event, including when no response reference remains.

The optional `response.prism_truncation` summary on `response.done` follows
`rimelabs/rime#3623`. Its `items_left_out` is a positive item count; the optional
`first_kept_item_id` names the oldest retained item. Decoders preserve absence,
reject malformed known fields, and accept unknown fields for forward compatibility.
This reports prompt exclusions and does not remove stored conversation history.

## Response lifetime

The [response lifetime contract](response-lifetime.md) records the common
ownership rules and links to executable language tests. It does not change the
Prism wire schema.

The schema keeps newer server fields optional so older image fixtures remain
valid. Typed input, proactive instructions, and history text have no local
4,000-character limit. New client settings remain absent unless requested.

`input_audio_buffer.speech_stopped` carries `end_of_turn_min_silence_ms`, the
minimum silence in force when the turn ended (`rimelabs/rime#4323`). With
eagerness `auto` and no configured minimum, Prism adjusts it during the call, and
the session's `turn_detection` then omits it. The shared cases distinguish
absent from `0` and reject values outside 0 through 5000, fractions, `null`, and
strings. `response.done` reasons now include `max_output_tokens`, `audio_cut`,
`review_stopped`, and `review_timeout`; decoders pass every reason through as
sent, including future ones.

The engine schema requires nonempty cumulative transcript text but permits an
empty delta for a correction. SDK decoders also accept an empty cumulative
transcript and adapters clear the caption in that case. That defensive behavior
is tested separately from the engine schema, like other forward-compatible
server values.

Review results permit an omitted `event_id` in the engine contract. SDK writers
still supply one for error correlation. The fixture follows the engine's optional
field rule rather than making the SDK's stricter sending convention mandatory.

## Context terms and custom lexicon

`session.update` and the session view carry `context_terms` and
`custom_lexicon` (`rimelabs/rime#4430`, `rimelabs/rime#4431`). The SDKs send
each list only when the caller supplies one, because older Prism releases refuse
fields they do not declare. Prism owns the limits: the 1024-byte term budget,
blank terms, 500 entries, and X-SAMPA checks. The SDKs return its refusal as
sent. The shared cases distinguish an absent list from an empty one and accept
unknown fields in a lexicon entry.

## Greeting and silence prompts

`session.update` and the session view carry `greeting` and `silence_prompts`
(`rimelabs/rime#4331`, `rimelabs/rime#4356`). Each line is `{"text"}` or
`{"instruction"}`, never both. Prism checks that itself and refuses with
`invalid_session`; the fixture states it as a `oneOf` so local peers catch an
SDK that sends both. A later update may set `silence_prompts` to `null` to turn
the prompts off, the only session field besides `turn_detection` that accepts
`null`. Replies Prism starts for them carry `prism_cause` `greeting` or
`silence_prompt`. With `then` `end`, the session ends after the last prompt with
`session.idle_timeout` reason `silence_prompts`, whose `idle_timeout_s` is the
prompts' `after_ms` in seconds. Decoders still reject other idle reasons.

A nudge's `response.create` carries `say` and `interruptible`
(`rimelabs/rime#4526`). Prism refuses `say` with `prism_instruction` or
`prism_call_id`; the SDKs refuse both pairs before sending.

The SDKs send each of these only when the caller sets it, because older Prism
releases refuse fields they do not declare. An unset `interruptible` or `then`
stays out too, so Prism's default applies, and decoders leave one that Prism
leaves out unset. Prism owns the limits: `after_ms`
(5000 to 60000), the number of prompts (1 to 5), `then`, and the blank and
length checks on a line. The SDKs send what the caller sets and return Prism's
refusal as sent. Decoders keep values outside today's limits and report an
unknown `then` as `unknown`.

## Barge-in opener and empty reply

`session.update` and the session view carry `barge_in_opener`, what a spoken
reply opens with after the caller cut the previous one off, and `empty_reply`,
what a spoken reply says when the model wrote nothing and called no tool
(`rimelabs/rime#5067`). Each is `{"type": "auto"}`, Prism's line and the
default; `{"type": "text", "text": "..."}`; or `{"type": "none"}`. Prism
refuses `null`, another type, blank or overlong text, and a field beside `type`
with `invalid_client_event`.

The SDKs send each only when the caller sets it, because older Prism releases
refuse fields they do not declare. Prism echoes both on every session view;
decoders read an absent one as `auto`, as Prism does, and a type they do not
recognize as `unknown`. They reject `null` and a `text` setting without text,
and ignore other fields beside `type`.

## Session language

`session.update` and the session view carry `language`
(`rimelabs/rime#4421`), a BCP 47 tag such as `es`. The SDKs send it only at
connection and only when the caller sets it, because older Prism releases refuse
fields they do not declare. Prism fixes the language with the first update, so
later updates leave it out. The view reports the language Prism resolved, `es`
for `es-MX`; decoders keep a tag they do not know, read an absent one as unset,
and reject `null` and non-strings. Prism refuses a language it does not speak
with `invalid_language` and names `session.language`.

## Client delegation

`session.update` and the session view carry `delegation`
(`rimelabs/rime#5199`). With `{"type": "client"}`, Prism offers the model
`call_expert` and sends `session.delegation.created` for each call. The client
answers with a `function_call_output` whose `call_id` is the delegation's ID,
and Prism ends the delegation with `session.delegation.done`. The SDKs send
`delegation` only when the caller supplies one, because older Prism releases
refuse fields they do not declare. The view fills in Prism's defaults. Decoders
read a delegation type they do not know as no delegation, an unknown
`session.delegation.done` status as `unknown`, and ignore unknown
`session.delegation.*` events.
## Audio formats

`session.update` and the session view carry `input_audio_format` and
`output_audio_format` (`rimelabs/rime#3562`): `pcm16` or its other name
`audio/L16`, 16 kHz in and 24 kHz out, or `audio/PCMU`, 8 kHz G.711 mu-law
both ways. Prism fixes the formats with the first update.

The SDKs keep sending only `input_audio_format: "pcm16"` by default, because
older Prism releases refuse `output_audio_format`. A mu-law session sends
`audio/PCMU` in both fields. Decoders read `pcm16` and `audio/L16` as `pcm16`,
`audio/PCMU` as `mulaw`, and an absent field as `pcm16`, as older servers
imply. They reject another name: the SDK could not play that audio.
