# Realtime / Prism for Node.js

The endpoint must use Rime's `prism.` events and `prism_` fields. Endpoints
that use the former `prsm` names are not supported.

Keep one event consumer running while your application sends input, runs tools,
and plays audio. The SDK manages the protocol state. Your application owns
microphone capture, tool execution, and playback.

Start with the [recorded-speech quick start](../README.md#prism-send-recorded-speech)
to save a spoken reply without audio hardware.

For live conversations, keep the session open after a response is cancelled.
Report playback from the output clock. Saving a file is not playback.
Typed turns also support mixed text and voice applications.

## Optional conversation runner

Use `runConversation` to connect your audio adapters once. It sends input,
queues output, handles interruption, reports measured playback, and stops its
operations when the conversation ends. The direct session methods remain available.

```ts
import { Rime, runConversation } from "@rimelabs/sdk";

const client = new Rime();
const controller = new AbortController();
try {
  const session = await client.realtime.connect();
  // microphone and speaker are adapters owned by your application.
  await runConversation(session, {
    source: microphone,
    playback: speaker,
    onEvent(event) {
      if (event.payload.kind === "transcript.final")
        console.log(event.payload.text);
    },
    signal: controller.signal,
  });
} finally {
  await client.close();
}
```

The input adapter implements `ConversationSource`.
`read(signal: AbortSignal): Promise<AudioChunk | null>` returns one chunk,
with an optional format, or `null` at EOF. An omitted format uses 16 kHz mono
PCM16. Abort must reject and release a pending
read. The runner awaits each `session.sendAudio` call before reading again. It
uses the session's PCM16 conversion, which a mu-law session skips, and its
transport backpressure. Input continues during output playback.

The playback adapter implements `ConversationPlayback`:

| Method | Contract |
| --- | --- |
| `open(output: OutputRef): ConversationOutput` | Queue this output after previously opened outputs. It can be opened before the first audio chunk. |
| `interrupt(outputs: readonly OutputRef[]): void` | Stop the selected outputs as one batch, discard their unplayed audio, then resume remaining output in queue order. |
| `stop(signal: AbortSignal): Promise<void>` | Confirm all playback has stopped and queued audio is discarded. Keep caller-owned resources open. |

Each `ConversationOutput` implements:

| Method | Contract |
| --- | --- |
| `write(chunk: AudioChunk): void` | Queue audio in `chunk.format` without blocking: 24 kHz mono PCM16, or 8 kHz mono mu-law in a [mu-law session](#mu-law-audio). Bound the queue and throw on overflow. |
| `end(): void` | Accept no more audio. Let queued and device audio drain. |
| `completion(signal: AbortSignal): Promise<number>` | Return actual played milliseconds after drain or interruption. Reject if measurement fails or the signal aborts. |

All synchronous adapter methods must return promptly. Completion can be awaited
before `end()`. Keep receipts separate for each `OutputRef`, even when a new
response starts before an old receipt completes. Play outputs in the order they
were opened, using one FIFO audio queue. Do not mix outputs, interleave their
audio, or play later outputs before earlier outputs finish or are interrupted.
Prism assumes that interrupting a partially played reply leaves later replies
in the same turn unheard. Independent concurrent playback violates that assumption.
The runner passes all affected output references in one `interrupt` call. Stop
them and discard their queued audio before starting any remaining output. Then
resume valid output in queue order, without waiting for another chunk or event.
Interruption must work after `end()` and tolerate repeated calls. A remote
adapter must preserve the batch, for example with one message containing all
selected output IDs. Shutdown stops all output and must not resume playback.
Receipt delivery can be delayed or arrive out of order; audible playback cannot.
A receipt includes the device buffer where device timing is available. Bytes
received or queued do not measure playback. Zero is valid for an output that
played no audio.

Abort must release each pending adapter operation and remove its listeners.
Cancellation of a completion wait must not cancel the device receipt. The runner
stops input, event processing, and report submission on exit. It then awaits
`stop(signal)` before aborting remaining receipt waits. The stop signal is
independent of caller cancellation and has a five-second deadline. `stop` must
resolve only after local or remote playback has stopped, including device
buffers. Sending a stop command is not confirmation. It must reject and release
its wait when the stop signal aborts. The runner awaits this cancellation cleanup
before it returns, so cleanup can extend beyond the deadline. A missing confirmation raises
`RimeTimeoutError`; disconnects and other shutdown failures must reject too.
The caller opens and closes the adapter resources. The runner does not open
audio devices or host a browser.

`onEvent` is optional. It receives every event read from `session.events`, in
order, after the runner applies audio coordination. It must be synchronous and
nonblocking. Returning a promise is rejected. Callback exceptions reach the
caller. The callback can schedule application work. Continue to use
`submitToolResult` and `continueReply`; the runner neither registers nor executes
tools. The application must cancel and await its own tool tasks. Response
failures and nonterminal faults are forwarded for application handling. Session
failures reject the runner promise.

The runner is the only event reader. Do not consume `session.events` at the same
time, call `reportPlayback` independently, or send a second audio source. Other
session methods remain available for manual tools and application actions.

On confirmed `speech.started`, the runner uses the interruption setting of the
latest reply that is still generating or has unmeasured physical playback. It
resolves that setting from the reply's revision when the session receives the
reply. Updates and late event consumption cannot change it. If interruption is
enabled, the runner stops affected output, waits for the interrupted receipt,
and reports the measured position. It ignores late audio for that response.
A `speech.hint` alone does not stop playback. A server
`truncate_not_current` refusal is forwarded as an event; it does not stop a newer
response. Finished reports wait for generation completion and every output
receipt, including outstanding playback from earlier responses. Prism treats
the latest drain token as confirmation that all earlier playback has stopped.
An abandoned response also stops its dependent tool continuations, identified
by response parent references. Unrelated later turns remain eligible to play.
Late audio from an interrupted response or its continuations is discarded.
The runner retains at most 128 response parent references.
A report retains the measured duration of its own response. Waiting for earlier
playback does not block events or input, and does not wait for later responses.

Once called, the runner owns the session's active lifetime. Input EOF, explicit
session closure, abort, or failure stops all runner operations and closes the
session. EOF stops remaining playback and waits for shutdown confirmation.
Abort, including an abort received during cleanup, waits for playback shutdown
confirmation or its five-second deadline, then awaits adapter cancellation cleanup
before rejecting with `signal.reason`.
Explicit session closure ends normally even with playback reports pending;
remote connection failures reject with the session error.
Expected cancellation errors during cleanup are ignored. Other cleanup errors
reach the caller if there is no original failure. They do not replace an
existing failure or caller abort. The signal is optional. Use
an application deadline if an adapter can wait indefinitely.

The runner adds no input or callback queue. It retains at most 64 responses,
128 output streams, and 256 pending operations. Exceeding a limit throws
`RimeResourceLimitError`. The adapters must also bound their audio queues.

The [live voice example](https://github.com/rimelabs/rime-sdk/blob/main/typescript/examples/realtime/conversation.ts) supplies the
[browser audio adapter](https://github.com/rimelabs/rime-sdk/blob/main/typescript/examples/common/browser-audio.ts). Browser hosting
stays in the example. Its player uses `AudioContext.getOutputTimestamp()` for
receipts and shutdown confirmation. A disconnect cannot confirm a remote stop.
The [manual tool example](https://github.com/rimelabs/rime-sdk/blob/main/typescript/examples/realtime/manual-tools.ts) keeps
tool execution outside the runner.

## Connect

Use `await client.realtime.connect()` with `RIME_API_KEY` set. It opens a WebSocket,
initializes one conversation, and returns a `RealtimeSession`. Use
`session.update` to change instructions, tools, voice, or interruption.
Use `session.setResponseMetadata` to replace reply labels.

| Option | Required? | Default and behavior |
| --- | --- | --- |
| `endpoint` | No | Defaults to `wss://prism.api.rime.ai/v1/realtime`. Overrides must be full URLs; plain `ws://` is allowed only for localhost. |
| `voice` | If the server has no default voice | Omitted or `null` uses the server default. Supplied strings must be nonblank. |
| `language` | No | Omitted or `null` speaks English. The language Prism speaks and hears, fixed for the session; see [Choose a language](#choose-a-language). Supplied strings must be nonblank. |
| `instructions` | No | Omitted or `null` uses server defaults. Supplied strings must be nonblank. |
| `tools` | No | `[]`. Each tool requires `name` and a JSON Schema `parameters` object. `description` defaults to `""`. |
| `contextTerms` | No | Omitted sends none. Words speech-to-text favors; see [Context terms and custom lexicon](#context-terms-and-custom-lexicon). |
| `customLexicon` | No | Omitted sends none. How replies say words; see [Context terms and custom lexicon](#context-terms-and-custom-lexicon). |
| `bargeInOpener` | No | Omitted sends none, and Prism uses its own line. What a reply opens with after the caller cut the last one off; see [Barge-in opener and empty reply](#barge-in-opener-and-empty-reply). |
| `emptyReply` | No | Omitted sends none, and Prism uses its own line. What a reply says when the model wrote nothing; see [Barge-in opener and empty reply](#barge-in-opener-and-empty-reply). |
| `interruptOnSpeech` | No | `true`. Requests interruption when the server confirms user speech. |
| `turnDetection` | No | Omitted settings use the server's turn timing defaults. |
| `clientEndsTurns` | No | `false`. `true` makes your application start and end each user turn; see [Client-ended turns](#client-ended-turns). |
| `delegation` | No | Omitted sends none. Lets the model ask your expert; see [Client delegation](#client-delegation). |
| `audioFormat` | No | `"pcm16"`. `"mulaw"` sends and receives 8 kHz mono G.711 mu-law; see [Mu-law audio](#mu-law-audio). Fixed for the session. |
| `timeouts` | No | `{ connectS: 10, readyS: 30, requestS: 10 }`. Each field is optional. Units are seconds. |
| `model` | No | `"prism"`, the only accepted value. |
| `requestId` | No | Sent as `x-request-id`. It must be nonblank printable ASCII, or the SDK throws `RimeInputError`. Prism replaces IDs longer than 128 characters. A gateway can replace shorter IDs too. Read `session.info.requestId` for the ID Prism actually used. |
| `greeting` | No | Omitted: Prism waits for the caller to speak first. See [Greeting and silence prompts](#greeting-and-silence-prompts). |
| `silencePrompts` | No | Omitted: a silent caller hears nothing until the idle timeout. See [Greeting and silence prompts](#greeting-and-silence-prompts). |
| `responseMetadata` | No | Labels every reply carries in `response.started.metadata`, such as `{ step: "3" }`: up to 16 strings, keys up to 64 characters and values up to 512, no key starting with `prism_`. Prism refuses labels that break these limits, or keys starting with `prism_`, with `RimeRealtimeError` code `invalid_session`. |
| `signal` | No | An `AbortSignal` that cancels connection setup. It does not cancel an established session. |

Credentials come from `new Rime({ apiKey: "..." })` or `RIME_API_KEY`. Prism uses
`Authorization: Bearer <key>`, without a TTS token exchange. TTS endpoint, model,
voice, and timeout settings do not apply to Realtime.

After connection, `session.info` contains `sessionId`, `requestId`, `model`,
`voice`, `language`, `interruptOnSpeech`, `turnDetection`, `responseMetadata`,
`inputAudioFormat`, `outputAudioFormat`, `toolResultTimeoutS`, and
`toolContinuationTimeoutS`. `requestId` is the id
Prism's logs use; include it when you report a problem. It is `null` on servers
that do not send it. An event's or error's `requestId` names the SDK request
that caused it instead.
Check the effective interruption setting there. Tool wait durations are total
server deadlines, not remaining time. A `null` duration can mean an omitted
field; it does not prove that no deadline exists.

Close the session in `finally` with `await session.close()`. Closing the parent
client closes all its TTS and Realtime operations. Both objects also support
`Symbol.asyncDispose`. Repeated close calls are safe.

## Choose a language

`language` sets the language Prism speaks and expects to hear. Prism speaks
three:

| `language` | Language | Default voice |
| --- | --- | --- |
| `"en"` (default) | English | `aurora` |
| `"es"` | Spanish | `rosalie` |
| `"de"` | German | `lina` |

```ts
const session = await client.realtime.connect({ language: "es" });
console.log(session.info.language); // "es"
```

Prism takes other forms of these tags, such as `"es-MX"`, and
`session.info.language` reports the language it chose. Without `voice`, the
session uses that language's default voice. The language is fixed once the
session starts, so `update` has no `language` option; open a new session to
change it. Prism refuses a language it does not speak with `RimeRealtimeError`
code `invalid_language`. Older Prism releases refuse `language` with
`invalid_client_event`, and leave `session.info.language` as `null`.

## Optional turn timing

Pass a `TurnDetection` object to override how readily Prism ends a spoken turn.
Each field is optional; omitted fields use server defaults.

| Field | Values | Current server default |
| --- | --- | --- |
| `eagerness` | `"low"`, `"medium"`, `"high"`, `"auto"` | `"auto"`, equivalent to `"medium"` |
| `endOfTurnTimeoutMs` | Integer from 1,000 through 10,000 | 5,000 ms |

`"low"` waits for more certainty that the user has finished. `"high"` answers
sooner, with more risk of cutting in. The timeout is a maximum silence limit,
not a fixed delay before each reply. If the server falls back to its local
voice activity detector, it ends turns after 500 ms of silence instead.

```typescript
const session = await client.realtime.connect({
  turnDetection: { eagerness: "low", endOfTurnTimeoutMs: 5000 },
});
try {
  console.log(session.info.turnDetection);
  // Send input and consume session.events here.
} finally {
  await session.close();
}
```

`session.info.turnDetection` is a `TurnDetectionInfo` with the settings the
server reported in its initialization acknowledgment. A missing field is
`null`; the SDK does not substitute a requested value or assume a server
default. An unrecognized server eagerness becomes `"unknown"`.
`interruptOnSpeech` remains a separate connection option.

## Client-ended turns

With `clientEndsTurns: true`, Prism detects no turns. Your application starts
and ends each user turn, for example with a push-to-talk button, and asks for
each reply itself.

```typescript
const session = await client.realtime.connect({ clientEndsTurns: true });
await session.startTurn(); // The button goes down.
// Send the caller's audio with session.sendAudio, as usual.
await session.endTurn(); // The button goes up.
const reply = await session.replyToTurns();
```

- `startTurn()` starts the turn. Audio sent before it is not part of the turn.
  Prism announces the turn with `speech.started` and cuts off any reply, so
  stop playback and report what the caller heard, as for any interruption.
  `runConversation` does this for you.
- `endTurn()` ends the turn at the audio sent so far and resolves once Prism
  commits it. Prism does not reply on its own. A turn longer than 55 s keeps
  its last 55 s.
- `replyToTurns({ metadata })` asks for the reply. It answers every turn ended
  since the last reply. It first waits until the last reply has ended and
  finished playing, for at most `readyS`, then rejects with
  `RealtimeAdmissionTimeout`. Each call asks for a reply, so two calls get two
  replies.
- Without `startTurn()`, the turn is the audio since the last `endTurn()` or
  `clearAudio()`. Prism does not announce it, send transcript deltas for it, or
  stop a reply. Stop a reply yourself with `cancel` and `reportPlayback`.

If Prism refuses the turn, `endTurn` rejects with `RimeRealtimeError`. A
press under 100 ms is refused with `input_audio_buffer_commit_empty`: nothing
is committed, so don't ask for a reply. `startTurn` gets no acknowledgment.

The setting is fixed for the session. With it, `connect` throws
`RimeInputError` for `turnDetection` or `interruptOnSpeech: false`, and
`update` throws it for any `turnDetection` or `interruptOnSpeech`.
`session.info.clientEndsTurns` is
`true` once Prism confirms it, and `session.info.interruptOnSpeech` is
`false`, because speech alone interrupts nothing. `endTurn()` also works
without this setting: it ends the turn under way and resolves once sent, and
Prism replies as usual.

## Update session settings

This method is available in the repository source and requires an SDK release
that includes session updates.

```ts
const info = await session.update({
  instructions: "Handle billing. Use only the supplied tools.",
  tools: [refundTool], // An existing ToolDefinition.
});
console.log(info.settingsRevision);

// For a transfer triggered by a tool call:
await session.submitToolResult(call, "Transferred to billing.");
await session.continueReply(parent);
```

`RealtimeUpdateOptions` has optional `instructions`, `tools`, `contextTerms`,
`customLexicon`, `bargeInOpener`, `emptyReply`, `voice`, `interruptOnSpeech`,
`silencePrompts`, `delegation`, and `signal` fields. Omitted fields and
`undefined` keep their values. `null` is not accepted; pass
`silencePrompts: "off"` to turn the silence prompts off.

Omitted fields keep their values. A supplied tool list replaces the complete
list. Empty instructions clear the prompt; an empty tool list removes all tools.
An empty voice selects the deployment default. Instructions and tools supplied
together change in one request.

The method waits for the matching `session.updated` acknowledgment and returns
session information. The stored session information changes only after that
acknowledgment. A rejected update leaves it unchanged and keeps the connection
open. Cancellation after submission does not undo an accepted update.

Updates do not wait for turn readiness or tool results. Each reply keeps the
settings it began with. A reply prepared on an early turn-end guess can be
announced after an update but still use the previous settings revision.
Modalities, eagerness, and the end-of-turn timeout cannot change mid-session.

`SessionInfo`, `ResponseStarted`, and `ResponseEnded` expose `settingsRevision`.
It is `null` when the server does not publish it. The field is optional on
caller-created values. Users do not need to manage it. Use each reply's revision
to identify its settings, rather than the latest session revision.

## Context terms and custom lexicon

Needs a Prism release that takes these fields. Older releases refuse them, so
the SDK sends each only when you set it.

```ts
const session = await client.realtime.connect({
  contextTerms: ["Skyvale", "Doctor Chen"],
  customLexicon: [
    { spelling: "kubectl", pronunciation: '" k u b . k @ n . % t r\\ oU l' },
  ],
});
const info = await session.update({ contextTerms: ["Velkora"] });
console.log(info.contextTerms); // ["Velkora"]
```

`contextTerms` are words and phrases speech-to-text favors in the caller's
turns, under the rules of [STT's `contextTerms`](https://github.com/rimelabs/rime-sdk/blob/main/typescript/docs/stt.md):
joined with `", "`, they take at most 1024 bytes. `customLexicon` says how
replies pronounce a word or phrase, as Coda's custom lexicon takes it: at most
500 entries with X-SAMPA pronunciations. Prism checks these rules. A refusal
rejects with `RimeRealtimeError` code `invalid_client_event` for a limit, or
`invalid_session` for an ill-formed pronunciation or one the deployment cannot
say, and the update changes nothing.

A supplied list replaces the whole list; `[]` clears it. `session.info.contextTerms`
and `session.info.customLexicon` are the lists Prism confirmed, or `null` on a
server that does not publish them.

## Barge-in opener and empty reply

Needs a Prism release that takes these fields. Older releases refuse them, so
the SDK sends each only when you set it.

Prism adds two lines of its own to a spoken reply. `bargeInOpener` is what a
reply opens with after the caller cut the previous one off, such as "Hmm.".
`emptyReply` is what a reply says when the model wrote nothing and called no
tool, such as "Sorry, could you say that again?". Each takes an
`AddedLineSetting`:

- `{ type: "auto" }`: Prism's line, in the session's language. The default.
- `{ type: "text", text: "Sorry, go ahead." }`: this line, said as given.
  It must be nonblank and at most 500 Unicode scalar values.
- `{ type: "none" }`: no line. With `emptyReply` `none`, an empty reply
  completes with empty text and no audio; after a barge-in it says only the
  opener.

```ts
const session = await client.realtime.connect({
  bargeInOpener: { type: "text", text: "Sorry, go ahead." },
  emptyReply: { type: "none" },
});
const info = await session.update({ emptyReply: { type: "auto" } });
console.log(info.emptyReply); // { type: "auto" }
```

An added line arrives in `text.delta` events like the model's words, and the
model sees it in later turns. A reply keeps the settings in force when it
starts. The SDK throws `RimeInputError` before sending another type, or blank
or overlong text. Prism has the final say: it refuses a setting outside its
contract with `RimeRealtimeError` code `invalid_client_event`, and the update
changes nothing.

`session.info.bargeInOpener` and `session.info.emptyReply` are the settings
Prism confirmed, each an `AddedLineSettingInfo`. A server that does not publish
them reads as `auto`, and a type this SDK release does not know reads as
`unknown`, which cannot be sent.

## Choose an operation

Every method returns a promise. Arguments without `?` are required.

| Method | Result and behavior |
| --- | --- |
| `update(options?)` | Changes supplied settings without reconnecting; returns `SessionInfo` after acknowledgment. |
| `sendText(text, options?)` | Starts a typed user turn after readiness; returns `ResponseRef` at response creation. |
| `sendAudio(chunk, options?)` | Sends microphone audio with transport backpressure. |
| `requestReply(options?)` | Requests a reply without new user input; returns `ResponseRef`. Options can include `instruction`, `say`, `interruptible`, and `toolCall`. See [Say a line in a reply](#say-a-line-in-a-reply). |
| `addMessage(role, text, options?)` | Adds user or assistant history without a reply; returns `ItemRef` after acknowledgment. |
| `getHistory(options?)` | Returns the ordered `readonly HistoryItem[]` that the next reply would see. |
| `createItem(item, options?)` | Adds a message, past tool call, or tool result without a reply; returns `ItemRef` after acknowledgment. Options can include `previousItemId`. |
| `deleteItem(itemId, options?)` | Hides an item from later replies and waits for acknowledgment. |
| `submitToolResult(call, output, options?)` | Records a string result and waits for acknowledgment. |
| `answerDelegation(delegation, output, options?)` | Sends your expert's advice for a delegated call and waits for acknowledgment. |
| `continueReply(parent, options?)` | Waits for parent completion and all tool result acknowledgments, then returns a new `ResponseRef`. |
| `cancel(response, options?)` | Requests generation cancellation and waits for a terminal response or refusal. |
| `clearAudio(options?)` | Clears buffered input and resets audio conversion after acknowledgment. |
| `startTurn(options?)` | Starts the user's turn, with `clientEndsTurns`. Resolves once sent. |
| `endTurn(options?)` | Ends the user's turn at the audio sent so far. With `clientEndsTurns`, resolves once Prism commits it; otherwise once sent. |
| `replyToTurns(options?)` | Asks for the reply to the turns you ended, with `clientEndsTurns`; returns `ResponseRef` at response creation. Options can include `metadata`. |
| `setResponseMetadata(metadata, options?)` | Replaces the labels for later replies once Prism confirms. |
| `reportPlayback(report, options?)` | Reports interrupted or finished playback. |
| `close()` | Closes the session and releases its resources. |

Operation options accept `signal?: AbortSignal`. `requestReply` accepts its
instruction, `say`, `interruptible`, tool call, and signal in one object.
`update` returns `Promise<SessionInfo>`. `sendText`, `requestReply`,
`continueReply`, and `replyToTurns` return `Promise<ResponseRef>`. `addMessage`
and `createItem` return `Promise<ItemRef>`.
`getHistory` returns `Promise<readonly HistoryItem[]>`. The other methods return
`Promise<void>`.

Pass `metadata: { step: "3" }` in the options for `sendText`, `requestReply`, or
`continueReply` to label only that reply. Request labels replace matching
session labels in Prism's response. The SDK adds the required `prism_` fields;
caller keys cannot use that prefix. Omitting `metadata` keeps the existing
request shape. Replies to speech use the session labels.

`sendText` and `addMessage` require nonblank text. Prism checks the text against
its model context window and returns a structured error when it is too long. `addMessage` accepts `"user"` and `"assistant"` roles. `createItem`
also accepts `"system"` messages and allows blank message text, with the same
server limit. A reply instruction applies to one response; it does not replace
session instructions.

A returned `ResponseRef` means generation started. Read `response.ended` for the
terminal status. Generation can finish before cancellation takes effect, so a
successful `cancel()` does not guarantee a `"cancelled"` status.

## Send audio

Pass a plain object with `data: Uint8Array`. Node.js `Buffer` is also accepted.
The optional `format` object defaults to 16 kHz mono signed little-endian PCM16.

```typescript
await session.sendAudio({
  data: pcmBytes,
  format: { sampleRate: 48000, channels: 2 },
});
```

Supported `sampleRate` values are `8000`, `16000`, `24000`, and `48000`.
Channels can be `1` or `2`; `encoding` is `"pcm_s16le"`, or `"mulaw"` in a
[mu-law session](#mu-law-audio). Each field in `format` is optional. Chunks
must contain complete sample frames and at most 192,000 bytes. The SDK
downmixes and resamples PCM16 to 16 kHz mono, retaining state across calls. A
format change or acknowledged `clearAudio()` resets that state.

Await each send and bound your capture queue. Keep audio flowing, including
silence and while the assistant speaks or tools run. Prism detects and commits
speech; there is no manual commit method. Echo cancellation belongs to your app.

Received `audio.delta` events carry 24 kHz mono PCM16, or 8 kHz mono mu-law in
a mu-law session; `chunk.format` says which. The outgoing chunk limit does not
apply to received audio.

## Mu-law audio

Available in the next SDK release. Prism `20261216` is the first release that
takes mu-law; older releases refuse it, so the SDK asks for it only when you
set `audioFormat: "mulaw"`.

A mu-law session takes and sends 8 kHz mono G.711 mu-law, the usual telephone
audio. The SDK sends your bytes and returns Prism's as is, with no conversion.
Each chunk you send needs the format below; any other chunk throws
`RimeAudioFormatError` before anything is sent, as a mu-law chunk does in a
PCM16 session. Each `audio.delta` chunk has the same format and can hold an
odd number of bytes.

```ts
const session = await client.realtime.connect({ audioFormat: "mulaw" });
await session.sendAudio({
  data: mulawBytes,
  format: { sampleRate: 8000, channels: 1, encoding: "mulaw" },
});
console.log(session.info.outputAudioFormat); // "mulaw"
```

`session.info.inputAudioFormat` and `session.info.outputAudioFormat` are the
formats Prism confirmed, `"pcm16"` or `"mulaw"`. A server that does not publish
them reads as `"pcm16"`.

## Handle tools

Declare tools with plain `ToolDefinition` objects. Names must be nonblank and
unique; schemas must contain finite JSON values. The SDK copies schemas before
connection setup, so later caller changes cannot alter initialization.

Set `prismFiller` to control what Prism says while the tool runs:

```ts
import type { ToolDefinition } from "@rimelabs/sdk";

const pressDigits: ToolDefinition = {
  name: "press_digits",
  parameters: { type: "object", properties: { digits: { type: "string" } } },
  prismFiller: { type: "none" },
};
```

| Setting | Behavior |
| --- | --- |
| Omitted | Use the server default, currently `auto`. |
| `{ type: "none" }` | Suppress filler for this tool. |
| `{ type: "text", text: "One moment." }` | Speak the supplied text. |
| `{ type: "auto" }` | Let Prism write a line from the tool description. |
| `{ type: "auto", instructions: "Say you are checking the order." }` | Guide the generated line. |

Text and instructions must be valid UTF-8, contain at most 500 Unicode scalar
values, and contain a character outside the Unicode `White_Space` set. This
matches the engine's validation. The SDK preserves the supplied text and copies
filler settings before connection setup. Invalid settings raise `RimeInputError` before opening a
connection, including for JavaScript callers. The exported `PrismFiller` union
also checks TypeScript callers.

Filler applies when the reply has said nothing before calling a tool. If a reply
calls several tools, the first call's tool controls the filler. `none` suppresses
filler only; it does not silence other speech. Use `session.update({ tools })` to replace tools and their filler settings.

Execute a tool once for each `tool.call` event. Validate its parsed `arguments`,
then submit a string result with `submitToolResult(payload.call, output)`.
Use `JSON.stringify(...)` for a structured result. Call
`continueReply(payload.call)` when the assistant should answer; a tool call
reference also carries its parent response identity.

Keep the event consumer running while submitting tool results and requesting
continuation. Run slow tools asynchronously or in a worker so they do not block
the event loop.

A new user turn or proactive reply supersedes the old tool round. Late results
can still be recorded. Use `requestReply({ toolCall: call })` to ask the assistant
to report a recorded result. Repeating the same result is safe within the live
session; changing it is rejected. Do not rerun a tool because delivery failed.

## Client delegation

Available in the next SDK release. Prism `20261216` is the first release that
takes it; older releases refuse the setting, so the SDK sends it only when you
set it.

With client delegation, Prism offers the model a tool of its own,
`call_expert`, for requests that need more than it knows. Your code asks your
expert, such as a stronger model or your own agent, and sends back its advice.
Prism keeps the call and its result itself: you send no continuation, and
Prism tells the caller the advice in a reply of its own.

```ts
import type { DelegationRef } from "@rimelabs/sdk";

const session = await client.realtime.connect({
  delegation: { type: "client", timeoutMs: 60_000 },
});

async function answer(delegation: DelegationRef) {
  const advice = await askMyExpert(await session.getHistory()); // your expert
  await session.answerDelegation(delegation, JSON.stringify({ answer: advice }));
}

for await (const { payload } of session.events) {
  if (payload.kind === "delegation.started")
    answer(payload.delegation).catch(console.error); // not awaited
  else if (payload.kind === "delegation.ended")
    console.log(payload.status, payload.answer);
}
```

1. Turn it on with `delegation: { type: "client" }` when you connect; `type`
   is optional and defaults to `"client"`. Only the first update can turn it
   on; `session.update({ delegation })` later changes the timeout and filler
   for later calls.
2. Each call arrives as `delegation.started`. The call carries no question:
   give your expert the conversation, from `getHistory()` or your own
   transcript. `expert` names the expert the model chose, or is `null`. Don't
   await the expert in the event loop, so the event consumer keeps reading.
3. Answer with `answerDelegation(delegation, output)`. `output` is the advice
   as text, `{"answer": "..."}`, or `{"status": "failed"}` when the expert has
   none. The same answer again sends nothing; a different one rejects with
   `RimeInputError`.
4. `delegation.ended` says how it ended: `completed` with the `answer`,
   `failed`, or `cancelled` when you deleted the call while it waited. A
   status this SDK does not know reads as `unknown`.

Prism waits `timeoutMs` for each answer, 120,000 ms by default, from 1,000 to
300,000. After it the delegation ends `failed`, no reply reports it, and Prism
refuses later advice with `RimeRealtimeError` code `conflict`.
`filler` sets what the caller hears when a reply calls `call_expert` before
saying anything: `{ type: "default" }`, the model's trained line such as "Let
me check on that."; `{ type: "text", text }` with your line, under the tool
filler's text rule; or `{ type: "none" }`. `session.info.delegation` shows the
settings Prism confirmed, with `type` always set so you can switch on it, or
`null` when the session does not delegate.

## Read events and references

Use `for await (const event of session.events)`. Each `SessionEvent` has
`sessionId`, `eventId`, nullable `requestId`, and a `payload`. Switch on
`payload.kind` to narrow the TypeScript union. All public types and error classes
are exported from `@rimelabs/sdk`.

| Kind | Payload fields |
| --- | --- |
| `input.ready` | No data fields. Turn methods handle the readiness wait. |
| `speech.hint` | `audioStartMs`; the user may have started speaking over a playing reply. It can be a false alarm: lower playback, do not stop it. |
| `speech.started` | `itemId`, `audioStartMs` |
| `speech.stopped` | `itemId`, `audioEndMs`, `endReason`: what ended the turn (`semantic`, `timeout`, `silence`, `max_duration`, `detector_changed` or `client_commit`), `unknown` for a newer value, or null from a server that does not send it; optional `endOfTurnMinSilenceMs`: the minimum silence in force when the turn ended, absent from an older server |
| `input.committed` | `itemId` |
| `transcript.delta`, `transcript.final` | `itemId` and `delta` or `text` |
| `transcript.failed` | `itemId`, `error` |
| `response.started` | `response`, `cause`, nullable `parent`, `inputItemId`, and `instructionItemId`, `inputItemIds` (the user items it answers), `metadata` (your own keys) |
| `message.started` | `output` |
| `text.delta`, `text.done` | `output` and `delta` or `text` |
| `audio.delta`, `audio.done` | `output`; a delta also has `audio.data` and a complete `audio.format` |
| `tool.call` | `call`, `itemId`, `name`, parsed `arguments` |
| `delegation.started` | `delegation`, `response`, nullable `expert` |
| `delegation.ended` | `delegation`, `status`, nullable `answer` |
| `response.ended` | `response`, `status`, nullable `reason` and `usage` |
| `response.abandoned` | `response`; the SDK requests cancellation after the requesting caller aborted. |
| `error` | `error`, a `RealtimeFault` |

`response.ended` carries Prism's `reason` as sent. Two reasons mean a completed
reply is shorter than the model's text: `max_output_tokens` (the text stops
where the output limit cut it, for example mid-sentence) and `audio_cut` (speech
stopped before the text ended; the text, transcript, and history keep only the
words spoken). `review_stopped` and `review_timeout` end a reviewed reply as
`cancelled`.

Prism adds new values over time. Response end reasons and error codes arrive as
sent, so handle values you do not recognize. A status or speech end reason the
SDK does not know arrives as `unknown`. Avoid a `switch` that treats a
documented union as complete.

References come from the SDK. Pass them back to identify the object you mean.

| Reference | Fields |
| --- | --- |
| `ResponseRef` | `sessionId`, `responseId` |
| `ItemRef` | `sessionId`, `itemId` |
| `ToolCallRef` | `sessionId`, `responseId`, `callId` |
| `DelegationRef` | `sessionId`, `delegationId` |
| `OutputRef` | `response`, `itemId`, `outputIndex`, `contentIndex` |

Every reference belongs to one session. The session retains up to 128 ordinary
responses and 128 protected responses. Active generation, unresolved tool results,
and explicit holds protect response metadata. The session evicts the oldest
ordinary response when the ordinary limit is exceeded. It can evict a later
ordinary response while an older response is protected. Current output uses
`contentIndex: 0`.

The session also remembers the last 128 evicted completed response IDs, without
response metadata or audio. Duplicate completion events for retained responses
or those remembered IDs are ignored and do not extend the history. A completion
for any other ID fails the session with `RimeStreamError`, including a duplicate
whose ID has expired from this history. Remembered IDs do not make expired
references usable. Reusing a retained or remembered ID in `response.created`
also fails the session. Closing the session clears this history.

Use `session.holdResponse(responseOrToolCall)` when work must use a reference after
its automatic protection ends. The returned `ResponseHold` has `release()`.
Multiple holds share one protected slot. Release is idempotent and safe after
session closure. Holds retain metadata, not audio, and send no protocol messages.
Always release in `finally`; garbage collection does not release a hold.
Closing the session detaches outstanding holds. Keeping a released hold or a hold
after close does not retain the session or its response metadata.

```typescript
const hold = session.holdResponse(call);
try {
  await session.submitToolResult(call, "done");
  await session.requestReply({ toolCall: call });
} finally {
  hold.release();
}
```

Hold refusal at the protected limit throws `RimeResourceLimitError` and leaves the
session usable. Incoming work that exceeds that limit fails the session with the
same error. It does not evict a protected owner. Invalid, expired, and cross-session
references throw `RimeInputError`. A hold does not make a superseded tool
continuation valid. The conversation runner holds each response until its playback
reports finish or the runner stops. Its queue limits and playback order still apply.

Unknown event kinds and extra fields are ignored. Unknown response causes,
terminal statuses, and error scopes become `"unknown"`. An absent response cause
means speech. The local `response.abandoned` event has an empty `eventId` and
`requestId: null`; it can follow `response.ended` when completion races cancellation.

## Report playback

Generation completion and playback completion are separate. Report the player's
actual state, including output latency and queued audio.

| Report object | Required fields | Optional fields |
| --- | --- | --- |
| Interrupted | `kind: "interrupted"`, `output`, `audioEndMs` | `audioTranscript` |
| Finished | `kind: "finished"`, `response` | `playedMs`, `audibleTailMs`; both default to `null` |

Pass the object to `await session.reportPlayback(report)`. Interruption records
the point where caller speech stopped an assistant message. `audioEndMs` must
be an integer from 0 through 4,294,967,295. `audioTranscript` holds the words
the caller heard, if your player knows them; send only words that have played.
Prism keeps them, trimmed, as the reply's text, and ignores them when blank or
when `audioEndMs` is 0. Older Prism releases refuse a report that carries the
field. Finished playback means all queued
audio has played or has permanently stopped. Optional durations must be finite,
nonnegative milliseconds. The SDK waits for generation completion and supplies
the server's drain token.

Saving audio does not establish playback. Reports are optional. If you cannot
measure playback, omit them and let the server use its estimate. The recorded and typed examples have no player and omit these reports.
The voice examples report actual playback.

## Timeouts and failures

`RimeError` exposes `statusCode` for a refused HTTP upgrade, `closeCode` for a
received WebSocket close code, and `retryAfterSeconds` for the server's requested
delay. For example, a busy endpoint can return `statusCode=503` and
`retryAfterSeconds=2`. Missing values are `null`; zero is a valid delay. The
existing `requestId` retains the server's request ID on an HTTP refusal.
Invalid or duplicate `Retry-After` headers are ignored. HTTP dates become a delay
relative to the client clock, with past dates becoming zero.

HTTP 401 throws `RimeAuthenticationError`, 402 throws `RimeBillingError`, and
403 throws `RimePermissionError`. `serverKind` retains the structured service
reason, such as `insufficient_credits` or `billing_inactive`, when supplied.
HTTP 429 throws `RimeResourceLimitError`; 503 throws `RimeUnavailableError`.
A WebSocket closure uses `RimeStreamError`;
no received close code means `closeCode=null`, including a lost connection or
an empty close frame. These fields require a release with structured connection
diagnostics. The SDK does not retry startup automatically. These fields do not
make replay of an accepted request safe.

Configure positive, finite seconds through `timeouts`. `connectS` bounds the
WebSocket handshake and initial session event. `readyS` bounds turn admission,
tool readiness, and waiting for generation to end before a playback report.
Once a request is submitted, `requestS` bounds its write and acknowledgment.

These limits do not bound the entire conversation or generation after creation.
Set an application deadline and close the session when it expires. The recorded and typed examples use a 60-second deadline. Voice conversations
run until stopped or the connection fails.

`RealtimeAdmissionTimeout` means readiness expired with no request outstanding;
the session remains usable. An unknown request outcome closes the connection and
is never replayed. The SDK retries typed-turn admission only after named refusals
that confirm the request made no change.

`RealtimeIdleTimeout` means Prism closed an idle session. Its `idleTimeoutS`
is the limit reported by Prism. Its `reason` is `"idle_timeout"`, or
`"silence_prompts"` when the caller stayed silent through every silence prompt
with `then: "end"`; `idleTimeoutS` is then the silence before each prompt.
Pending methods and the event iterator reject with this error. Reconnect to
start a new conversation.

Protocol faults appear as `error` events and can also reject an affected method
with `RimeRealtimeError`. Its `.fault` has `code`, `message`, `scope`, nullable
`requestId`, `responseId`, `itemId`, `correlationId`, `parameter`, and a `callIds`
array. A response fault does not itself end generation. Session faults and lost
connections end the session.

`NormalizedRealtimeFault.retryable` reports whether the same request, unchanged,
may succeed on another attempt. Read `event.payload.error.retryable` on an `error`
event or `error.fault.retryable` on `RimeRealtimeError`. The SDK derives this
value from the code; Prism does not send a retry flag.

`RealtimeFault` accepts the previous fault shape, with an optional `retryable`
field, for caller-created faults. `RimeRealtimeError` accepts this shape and
ignores any supplied retry flag. Its `.fault` and SDK-emitted event faults are
`NormalizedRealtimeFault` values with a required boolean `retryable` field.
The SDK freezes these faults and their `callIds` arrays. Later changes to a
constructor input do not change the error's fault.

`TranscriptFailed`, `FaultEvent`, `InputEvent`, and `SessionEvent` default to
`RealtimeFault`, so existing event literals can omit `retryable`. These types
also accept a fault type parameter. `session.events` and the `runConversation`
event callback use `SessionEvent<NormalizedRealtimeFault>`, which gives their
faults a required boolean `retryable` field. An explicit `SessionEvent`
annotation uses the default type and makes `retryable` optional.

| Error code | `retryable` |
| --- | --- |
| `capacity_exceeded` | `true` |
| `unavailable` | `true` |
| `response_timeout` | `true` |
| `context_length_exceeded` | `false` |
| All other codes, including unknown codes | `false` |

The application chooses the delay, attempt limit, and recovery operation. This
value does not start a retry. It does not describe a local `RimeTimeoutError` or
prove that no output or side effect occurred. The SDK's existing readiness
retries have separate rules: an explicit refusal such as `typed_turn_busy`
permits another attempt after a new readiness event, although its `retryable`
value is `false` under this contract.

For example, Prism can accept a user's question and then report
`capacity_exceeded`. `sendText()` has already returned a `ResponseRef`; the
failure arrives through an `error` event. Wait for `response.ended`, then apply
the application's retry policy. If the question is already in history, use
`requestReply()` to ask for another reply when appropriate. Repeating
`sendText()` can add the question twice. A `response_timeout` can follow partial
text or audio, which the application must handle before another attempt.

For `context_length_exceeded`, the server message contains token counts.
Unchanged attempts will fail until the conversation is shorter. Start a new
session with shorter context. Use the history deletion method to remove items before retrying.

Malformed fields in known events and mismatched request acknowledgments close
the session with `RimeStreamError`. Unknown event kinds and extra fields remain
accepted and ignored. The SDK does not replay a request after a protocol failure.

Aborting an operation rejects it with `RimeCancelledError`. For reply requests,
the SDK prevents an unsent request or cancels a late accepted response. Control
operations can wait for acknowledgment before rejecting, to keep acknowledgment
matching correct. A submitted tool result keeps matching its acknowledgment even
if its caller aborts. Aborting audio after submission starts closes the session;
before submission, it restores conversion state. Do not resend a chunk with an
unknown outcome.

Keep up with the event stream. The queue holds 256 events; incoming messages
are limited to 1 MiB. A slow consumer ends the session. There is no automatic
reconnect or history replay.

Local peer tests cover the SDK protocol handling. Validate the gateway handshake
and endpoint behavior for the deployment you use.

The SDK retains the latest 128 interruption policy changes. Instructions or tools
updates that keep the same interruption policy do not consume this history.
If an unannounced reply refers to an older evicted policy, the session fails
with a resource limit error instead of guessing its policy. A reply already
received keeps its captured policy even after later settings updates.

If an interruption setting changes without a published revision, later reply
revisions can be ambiguous. The SDK preserves earlier known settings and raises
a resource limit error for an ambiguous reply instead of guessing. A later
acknowledgment with a revision establishes a new known setting. Replies without
a revision use the current acknowledged setting.

## Conversation history operations

The Prism server must support history operations. Read history to obtain the
items the next reply would see, in server order. Create messages with user,
assistant, or system roles, past function calls, and function results. Creating
an item does not start a reply or execute a tool. Prism checks message text
against its model context window. Optional client item IDs have 1 to 32
characters. Tool arguments and results preserve the supplied strings.

Omit the insertion anchor to append, use `root` to insert first, or give an item
ID to insert after its whole turn. Results go after their calls and cannot take
an anchor. Add a past call before adding its result.

Deletion hides items from subsequent replies and keeps the conversation record.
Deleting a call or its result hides both. An active reply keeps its original
context. A deleted active call still needs a result and continuation through the
existing tool APIs. Deleting an already deleted item succeeds; an unknown ID fails.
While a reply runs, history lists the user's words it answers, in the reply's
place, from the reply's start. From the reply's first tool call, history also
lists its words so far and each call sent. The words can change until it ends.
Requests work without typed-turn readiness. A canceled submitted request can still
take effect; the SDK tracks its acknowledgment and does not replay it.

```text
const item = await session.createItem({ type: "message", role: "system", text: "Transferred to billing." }, { previousItemId: "root" });
const items = await session.getHistory();
await session.deleteItem(item.itemId);
```

## History truncation

Set `truncation` at connection setup or during an existing session. Omit it to
preserve compatibility with older Prism servers. The server must support
truncation before you send this setting.

`auto` drops the oldest turns and retains 0.8 of the available history capacity.
`disabled` keeps all history and reports `context_length_exceeded` when it no
longer fits. A retention ratio above zero and at most one selects how much history
capacity to retain. Instructions and tools remain. This setting does not delete
items from the conversation record. Session information reports the acknowledged
policy in `session.info.truncation`, or `null` when an older server does not
publish it.

```text
await session.update({ truncation: { retentionRatio: 0.9 } });
```

## Retained text after interruption

A `conversation.item.truncated` acknowledgment also appears in `session.events`
as `ItemTruncated`, with kind `item.truncated`. The conversation runner forwards
it to `onEvent`. Playback reporting does not wait for event consumption.

Use `itemId`, `contentIndex`, and `audioEndMs` to identify the reported audio.
`keptText` is the text retained in server history. An empty string means no words
remain. `null` means unavailable, including older servers and replies still being
generated. The event does not promise a later text update. Without
`audioTranscript`, replies with tool calls retain all words, so this field can
differ from the words heard during playback.

```typescript
function onEvent(event: SessionEvent) {
  if (event.payload.kind === "item.truncated") {
    const cut = event.payload;
    if (cut.keptText !== null) {
      console.log("Retained text", cut.itemId, JSON.stringify(cut.keptText));
    }
  }
}
```

This event can arrive after `response.ended`. It has no response reference and does
not require the SDK to retain that response. `text.done` still reports generated
text. Add `item.truncated` to exhaustive switches on `SessionEvent.payload.kind`.

## Response usage and saved nudge instructions

`ResponseEnded.usage` contains `inputTokens`, `outputTokens`, `totalTokens`,
and `contextWindow` when Prism counted the reply's tokens. It is `null` when
the count is unavailable. For a nudge with an instruction,
`ResponseStarted.instructionItemId` names the saved instruction. Pass that ID
to `deleteItem` to remove it from later history.

## History excluded from a reply

`ResponseEnded.truncation` exposes the server's `response.prism_truncation`
summary. It contains `itemsLeftOut` and nullable `firstKeptItemId`. The count
refers to conversation items excluded from this reply's prompt, not turns or
items deleted from history. Already hidden items do not count. The first ID is
absent when no item from before this turn was retained.

Decoded events have `truncation: null` when the server reports no exclusions or the
information is unavailable, including older servers or a reply that ended before
usage was counted. Caller-created events may omit the property. This does not change
the session's truncation policy. Session events and conversation callbacks expose
the same immutable summary.

```typescript
if (event.payload.kind === "response.ended" && event.payload.truncation) {
  const summary = event.payload.truncation;
  console.log(summary.itemsLeftOut, summary.firstKeptItemId);
}
```

## Speech speed and interruption settings

Pass `speed` at connection or in `session.update`. Its range is 0.85 through
1.3. Omission preserves the server default. The next reply uses an accepted
change; a reply already running keeps its settings. `session.info.speed`
reports the confirmed value when the server supplies it.

```ts
const session = await client.realtime.connect({
  speed: 1.1,
  turnDetection: {
    interruptMinWords: 2,
    interruptPhrases: ["stop", "wait"],
    acknowledgmentPhrases: ["uh-huh"],
    endOfTurnMinSilenceMs: 800,
  },
});
await session.update({
  speed: 1,
  interruptOnSpeech: true,
  turnDetection: { interruptPhrases: [], acknowledgmentPhrases: ["yes"] },
});
```

`reasoningEffort` sets the model's thinking budget before each reply: `"none"`,
`"low"`, `"medium"`, or `"max"`. A new session starts at `"none"`, and an update
without it keeps the current value. Pass it at connection or in
`session.update`; a change applies from the next reply, and a reply under way
keeps its effort. A model without thinking support accepts every valid effort
and ignores it. `session.info.reasoningEffort` reports the confirmed value,
`"unknown"` for a value this SDK does not know.

Prism `20261210` is the first release that accepts the effort. Omit
`reasoningEffort` when connecting to an older Prism server. Sending any effort,
including `"none"`, makes that server reject the update with
`invalid_client_event`. Each `session.updated` replaces the value: one without
`reasoning` leaves `session.info.reasoningEffort` absent, even if Prism
reported an effort earlier.

`interruptMinWords` is an integer from 1 through 10. Each phrase list accepts
at most 100 strings. An omitted list preserves its value; an empty list clears
it. Prism applies the rules. The SDK does not count words or match phrases.
Read confirmed values from `session.info.turnDetection`.

`endOfTurnMinSilenceMs` is an integer from 0 through 5000. Set it at connection
only. It must be less than the server's end-of-turn timeout. Prism rejects an
invalid combination. The SDK does not guess a default timeout for this check.

Leave `endOfTurnMinSilenceMs` unset with `eagerness: "auto"` to let Prism adjust
the minimum silence during the call, from 0 through 900 ms. It waits longer
after the caller keeps talking just after Prism ends their turn, and shorter
after several turns without that. Setting a value, including `0`, fixes it for
the call. `session.info.turnDetection.endOfTurnMinSilenceMs` is absent unless you
set it; each `speech.stopped` event's `endOfTurnMinSilenceMs` reports the value
in force.

The new turn settings need a supporting Prism image. They are omitted unless
supplied, including minimum silence `0`. An older server can reject an explicit
new setting. The SDK returns that error and does not remove the setting or retry.

## Greeting and silence prompts

Needs a Prism release that takes these fields. Older releases refuse them, so
the SDK sends each only when you set it.

`greeting` makes Prism speak first. `silencePrompts` makes Prism check on a
caller who goes quiet, and can end the call after the last prompt.

```ts
const session = await client.realtime.connect({
  greeting: {
    text: "This call is recorded. How can I help?",
    interruptible: false,
  },
  silencePrompts: {
    afterMs: 15000,
    prompts: [
      { instruction: "Ask if the caller is still there." },
      { text: "I'll end the call now. Goodbye." },
    ],
    then: "end",
  },
});
await session.update({
  silencePrompts: { afterMs: 30000, prompts: [{ text: "Still there?" }] },
});
await session.update({ silencePrompts: "off" });
```

Each line sets exactly one of `text` or `instruction`. Prism speaks `text` as
written, after the same text normalization as a reply, so `"$5"` is read as
"five dollars". The model writes the line from an `instruction`.

The greeting is fixed at connection. Its `response.started` has
`cause: "greeting"`, and the first `input.ready` comes after it has played. It
is interruptible by default. With `interruptible: false`, Prism finishes it and
then answers what the caller said over it; use this for content the caller must
hear, such as a recording notice. The conversation runner then keeps playing it
when the caller speaks.

`afterMs` is an integer from 5000 to 60000. `prompts` holds 1 to 5 lines, spoken
in order, each after `afterMs` of silence. Each has `cause: "silence_prompt"`.
The caller's speech, or a reply that is not a prompt or a tool continuation,
starts them over from the first. With `then: "end"`, Prism closes the session
after the last prompt, and the session fails with `RealtimeIdleTimeout` whose `reason` is `"silence_prompts"`. Make the
last prompt a goodbye. The default, `"wait"`, leaves the idle timeout to close it.

An update with different `silencePrompts` replaces them and starts them over.
The same ones change nothing, and `"off"` turns them off. The SDK checks the
shape of each line and throws `RimeInputError` without sending. Prism owns the
limits: it refuses an `afterMs`, a number of prompts, or a `then` outside them
with `RimeRealtimeError` code `invalid_client_event`, and blank or overlong text
with code `invalid_session`. With `clientEndsTurns: true`, Prism refuses silence
prompts and a greeting with `interruptible: false` with code `invalid_session`.
`session.info.greeting` and
`session.info.silencePrompts` are the settings Prism confirmed, with
`interruptible` and `then` filled in. Each is absent when the session has none.
A `then` that this SDK release does not recognize is `"unknown"`.

## Say a line in a reply

Needs a Prism release that takes `response.say` and `response.interruptible`.
Older releases refuse them, so the SDK sends each only when you set it.

`requestReply({ say })` has Prism speak your words without new caller input,
such as a notice before a transfer. `interruptible: false` keeps the caller
from cutting the reply off.

```ts
await session.requestReply({
  say: "I'm transferring you to billing now.",
  interruptible: false,
});
```

Prism says `say` as written, without the model, after the same text
normalization as a reply. Set `say` or `instruction`, not both, and don't pair
`say` with `toolCall`, because the model writes a tool's report. The SDK throws
`RimeInputError` for these and sends nothing. `interruptible` works with
`instruction` too, or with neither. With `interruptible: false`, the reply
plays to its end, Prism answers what the caller said once it has played, and
the conversation runner keeps playing it when the caller speaks. With
`clientEndsTurns: true`, Prism refuses `interruptible: false` with code
`invalid_instruction`, because starting a turn cuts any reply off.

## Server metadata and transcript corrections

`session.info.version` is an optional server release or commit string. It is
opaque and does not provide a capability check. `SessionEvent.serverTimeMs`
is the server send time in Unix milliseconds when available. Local synthetic
events and old-server events omit it. A receive-time difference also includes
clock offset, so it is not a pure network latency measurement.

A `transcript.delta` event retains `delta` and can include `transcript`, the
complete current text. For captions, replace the text when `transcript !==
undefined`; otherwise append `delta`. An empty `transcript` is a correction to
empty text. Keep caption state separate for each `itemId` and clear it after
a final transcript or failure.

## Review spoken replies

Configure one async callback at connection. The SDK handles review requests
without requiring a consumer of `session.events`.

```ts
const session = await client.realtime.connect({
  review: {
    timeoutMs: 1000,
    onTimeout: { action: "stop" },
    callback: async (request, signal) => {
      signal.throwIfAborted();
      const decision = await reviewText(request.text, { signal });
      return decision.allowed
        ? { action: "allow" }
        : { action: "replace", text: "I cannot share that information." };
    },
  },
});
```

The callback returns `{ action: "allow" }`, `{ action: "replace", text }`, or
`{ action: "stop" }`. Replacement text must be nonblank. Prism checks its context
limit. Replace and Stop discard later chunks of the same reply. They cannot
undo tool calls already emitted.

`timeoutMs` accepts 100 through 5000 and defaults to 1000. The timeout policy
is `{ action: "stop" }`, `{ action: "speak" }`, or `{ action: "say", text }`.
Say text is nonblank and at most 500 Unicode characters. Stop is the default.
Prism enforces this policy. A local deadline cannot measure the server's exact
remaining time. Expired callback decisions are discarded.

A timeout's fault has scope `"review"`, `reviewId`, and `responseId`.
It does not itself mean the response failed: `speak` and `say` can still
complete it. Read `response.ended` for the outcome.

A request contains `reviewId`, `responseId`, `itemId`, `index`, and `text`.
These are immutable values. A speculative request can arrive before the reply
starts, and its reply may never start. The request does not mean its text was
spoken. Use the reply's returned text and history to see the accepted output.

The session permits up to 32 concurrent callbacks. Callbacks must observe the
supplied `AbortSignal`, finish promptly after cancellation, and avoid blocking
the runtime. The session aborts work on expiry, on reply completion, and on
close. Close waits for callback cleanup. If a callback throws or returns an
invalid decision, the SDK attempts Stop and fails the session with
`RimeStreamError`. Exceeding the work limit fails with `RimeResourceLimitError`.
Review results have no success acknowledgment and are never automatically retried.

Review is omitted unless configured and needs a supporting Prism image. An
older server's refusal is returned without continuing unreviewed. Confirmed
policy is available as `session.info.review` when the server supplies it.
