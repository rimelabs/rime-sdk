# Realtime / Prism for Python

The endpoint must use Rime's `prism.` events and `prism_` fields. Endpoints
that use the former `prsm` names are not supported.

A conversation keeps producing events while your application sends input, runs
tools, and plays audio. Keep one event consumer running for the session.
The SDK handles protocol state; your application handles those external actions.

Start with the [recorded-speech quick start](../README.md#prism-send-recorded-speech)
to save a spoken reply without audio hardware.

For live conversations, keep the session open after a response is cancelled.
Report playback from the output clock. Saving a file is not playback.
Typed turns also support mixed text and voice applications.

## Optional conversation runner

Use `run_conversation` to connect your audio adapters once. It sends input,
queues output, handles interruption, reports measured playback, and stops its
operations when the conversation ends. The direct session methods remain available.

```python
from rimelabs_sdk import Rime
from rimelabs_sdk.realtime import TranscriptFinal, run_conversation

def show_transcript(event):
    if isinstance(event.payload, TranscriptFinal):
        print(event.payload.text)

# microphone and speaker are adapters owned by your application.
async with Rime() as client:
    async with client.realtime.connect() as session:
        await run_conversation(
            session,
            source=microphone,
            playback=speaker,
            on_event=show_transcript,
        )
```

The input adapter implements `ConversationSource`. Its async `read()` returns
one `AudioChunk`, with an optional format, or `None` at EOF. An omitted format
uses 16 kHz mono PCM16; a [mu-law session](#mu-law-audio) needs 8 kHz mono
mu-law instead. The runner awaits each
`session.send_audio` call before reading again. It uses the session's PCM16
conversion, which a mu-law session skips, and its transport backpressure. Input
continues during output playback.

The playback adapter implements `ConversationPlayback`:

| Method | Contract |
| --- | --- |
| `open(output: OutputRef) -> ConversationOutput` | Queue this output after previously opened outputs. It can be opened before the first audio chunk. |
| `interrupt(outputs: Sequence[OutputRef]) -> None` | Stop the selected outputs as one batch, discard their unplayed audio, then resume remaining output in queue order. |
| `await stop() -> None` | Confirm all playback has stopped and queued audio is discarded. Keep caller-owned resource contexts open. |

Each `ConversationOutput` implements:

| Method | Contract |
| --- | --- |
| `write(chunk: AudioChunk) -> None` | Queue the reply's audio without blocking: 24 kHz mono PCM16, or 8 kHz mono mu-law in a [mu-law session](#mu-law-audio). Bound the queue and raise on overflow. |
| `end() -> None` | Accept no more audio. Let queued and device audio drain. |
| `await completion() -> float` | Return actual played milliseconds after drain or interruption. Raise if the device cannot measure playback. |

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

Pending `read()` and `completion()` calls must release their waits on normal
Python task cancellation. Cancellation of a completion wait must not cancel the
device receipt. For an adapter backed by a shared future, use
`await asyncio.shield(receipt)`. If an adapter cancels a receipt independently,
the runner raises `RimeStreamError` and shuts down; this is not caller cancellation.
The runner stops input, event processing, and
report submission on exit. It then awaits `stop()` for up to five seconds before
cancelling remaining receipt waits. `stop()` must return only after local or
remote playback has stopped, including device buffers. Sending a stop command
is not confirmation. It must release its wait on cancellation. The runner awaits
this cancellation cleanup before it returns, so cleanup can extend beyond the deadline. A missing
confirmation raises `RimeTimeoutError`; disconnects and other shutdown failures
must raise an error. The runner does not enter or close adapter resource contexts.

`on_event` is optional. It receives every event read from `session.events`, in
order, after the runner applies audio coordination. It must be synchronous and
nonblocking. An async callback is rejected. Callback exceptions reach the caller.
The callback can schedule tool work in an application-owned task group. Continue
to use `submit_tool_result` and `continue_reply`; the runner neither registers
nor executes tools. The application must cancel and await its own tool tasks.
Response failures and nonterminal faults are forwarded for application handling.
Session failures raise from the runner.

The runner is the only event reader. Do not consume `session.events` at the same
time, call `report_playback` independently, or send a second audio source. Other
session methods remain available for manual tools and application actions.

On confirmed `SpeechStarted`, the runner uses the interruption setting of the
latest reply that is still generating or has unmeasured physical playback. It
resolves that setting from the reply's revision when the session receives the
reply. Updates and late event consumption cannot change it. If interruption is
enabled, the runner stops affected output, waits for the interrupted receipt,
and reports the measured position. It ignores late audio for that response.
A `SpeechHint` alone does not stop playback. A server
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
session closure, cancellation, or failure stops all runner operations and closes
the session. EOF stops remaining playback and waits for shutdown confirmation.
Cancellation, including repeated cancellation during cleanup, waits for playback
shutdown confirmation or its five-second deadline before raising
`asyncio.CancelledError`. Explicit session closure ends normally even with playback
reports pending; remote connection failures raise the session error.
Cleanup errors reach the caller if there is no original failure. They
do not replace an existing failure or cancellation. Use
`asyncio.timeout(...)` to limit the run; playback cleanup can add five seconds
plus the time needed for adapter cancellation cleanup.

The runner adds no input or callback queue. It retains at most 64 responses,
128 output streams, and 256 pending operations. Exceeding a limit raises
`RimeResourceLimitError`. The adapters must also bound their audio queues.

The [live voice example](https://github.com/rimelabs/rime-sdk/blob/main/python/examples/realtime/voice.py) supplies the
[PortAudio adapters](https://github.com/rimelabs/rime-sdk/blob/main/python/examples/audio_devices.py). They keep microphone capture
active during playback and use the DAC clock for receipts. Device libraries stay
in the examples. The [manual tool example](https://github.com/rimelabs/rime-sdk/blob/main/python/examples/realtime/manual_tools.py)
keeps tool execution outside the runner.

## Connect

Use `async with client.realtime.connect() as session` with `RIME_API_KEY` set.
The context opens the WebSocket, initializes the session, and closes it on exit.
Use `session.update` to change instructions, tools, voice, or interruption.
Use `session.set_response_metadata` to replace reply labels.

| Argument | Required? | Default and behavior |
| --- | --- | --- |
| `endpoint: str \| None` | No | Omitted or `None` uses `wss://prism.api.rime.ai/v1/realtime`. Overrides must be full URLs; plain `ws://` is allowed only for localhost. |
| `voice: str \| None` | If the server has no default voice | `None` uses the server default. A supplied string must be nonblank. |
| `language: str \| None` | No | `None` speaks English. The language Prism speaks and hears, fixed for the session; see [Choose a language](#choose-a-language). A supplied string must be nonblank. |
| `instructions: str \| None` | No | `None` uses server defaults. A supplied string must be nonblank. |
| `tools: Sequence[ToolDefinition]` | No | `()`. Sends an empty tool list when omitted. |
| `context_terms: Sequence[str] \| None` | No | `None` sends none. Words speech-to-text favors; see [Context terms and custom lexicon](#context-terms-and-custom-lexicon). |
| `custom_lexicon: Sequence[PronunciationEntry] \| None` | No | `None` sends none. How replies say words; see [Context terms and custom lexicon](#context-terms-and-custom-lexicon). |
| `barge_in_opener: AddedLineSetting \| None` | No | `None` sends none, and Prism uses its own line. What a spoken reply opens with after the caller cut the last one off; see [Barge-in opener and empty reply](#barge-in-opener-and-empty-reply). |
| `empty_reply: AddedLineSetting \| None` | No | `None` sends none, and Prism uses its own line. What a spoken reply says when the model wrote nothing and called no tool; see [Barge-in opener and empty reply](#barge-in-opener-and-empty-reply). |
| `interrupt_on_speech: bool` | No | `True`. Requests interruption when the server confirms user speech. |
| `turn_detection: TurnDetection \| None` | No | Omitted settings use the server's turn timing defaults. |
| `client_ends_turns: bool` | No | `False`. `True` makes your application start and end each user turn; see [Client-ended turns](#client-ended-turns). |
| `audio_format: RealtimeAudioFormat` | No | `"pcm16"`. `"mulaw"` sends and returns 8 kHz mono mu-law for the whole session; see [Mu-law audio](#mu-law-audio). |
| `timeouts: RealtimeTimeouts` | No | Connection 10 s, readiness 30 s, request 10 s. |
| `model` | No | `"prism"`, the only accepted value. |
| `request_id: str \| None` | No | Sent as `x-request-id`. It must be nonblank printable ASCII, or the SDK raises `RimeInputError`. Prism replaces IDs longer than 128 characters. A gateway can replace shorter IDs too. Read `session.info.request_id` for the ID Prism actually used. |
| `greeting: Greeting \| None` | No | `None` waits for the caller to speak first. See [Greeting and silence prompts](#greeting-and-silence-prompts). |
| `silence_prompts: SilencePrompts \| None` | No | `None` sends none, and the idle timeout ends a silent call. See [Greeting and silence prompts](#greeting-and-silence-prompts). |
| `delegation: ClientDelegation \| None` | No | `None` sends none. Lets the model ask your expert; see [Client delegation](#client-delegation). |
| `response_metadata: Labels \| None` | No | Labels every reply carries in `ResponseStarted.metadata`, such as `{"step": "3"}`: up to 16 strings, keys up to 64 characters and values up to 512, no key starting with `prism_`. Prism refuses labels that break these limits, or keys starting with `prism_`, with `RimeRealtimeError` code `invalid_session`. |

All arguments are keyword-only. Credentials come from `Rime(api_key=...)` or
`RIME_API_KEY`, sent as `Authorization: Bearer <key>`. The endpoint must accept
that handshake. TTS model, endpoint, voice, and timeout settings do not apply.

Once connected, `session.info` gives the session ID, voice, language, model, effective
interruption setting, turn timing, reply labels (`response_metadata`), and any
published tool wait durations.
`session.info.request_id` is the id Prism's logs use; include it when you report
a problem. It is `None` on servers that do not send it. An event's or error's
`request_id` names the SDK request that caused it instead. Check
`session.info.interrupt_on_speech` for the setting the server actually applied.
Prism sessions always request both text and audio output.

## Choose a language

`language` sets the language Prism speaks and expects to hear. Prism speaks
three:

| `language` | Language | Default voice |
| --- | --- | --- |
| `"en"` (default) | English | `aurora` |
| `"es"` | Spanish | `rosalie` |
| `"de"` | German | `lina` |

```python
async with client.realtime.connect(language="es") as session:
    print(session.info.language)  # "es"
```

Prism takes other forms of these tags, such as `"es-MX"`, and
`session.info.language` reports the language it chose. Without `voice`, the
session uses that language's default voice. The language is fixed once the
session starts, so `update` has no `language` argument; open a new session to
change it. Prism refuses a language it does not speak with `RimeRealtimeError`
code `invalid_language`. Older Prism releases refuse `language` with
`invalid_client_event`, and leave `session.info.language` as `None`.

## Optional turn timing

Use `TurnDetection` to override how readily Prism ends a spoken turn.
Each field is optional; `None` leaves that field to the server.

| Field | Values | Current server default |
| --- | --- | --- |
| `eagerness` | `"low"`, `"medium"`, `"high"`, `"auto"` | `"auto"`, equivalent to `"medium"` |
| `end_of_turn_timeout_ms` | Integer from 1,000 through 10,000 | 5,000 ms |

`"low"` waits for more certainty that the user has finished. `"high"` answers
sooner, with more risk of cutting in. The timeout is a maximum silence limit,
not a fixed delay before each reply. If the server falls back to its local
voice activity detector, it ends turns after 500 ms of silence instead.

```python
from rimelabs_sdk import Rime
from rimelabs_sdk.realtime import TurnDetection

async with Rime() as client:
    async with client.realtime.connect(
        turn_detection=TurnDetection(eagerness="low", end_of_turn_timeout_ms=5000),
    ) as session:
        print(session.info.turn_detection)
        # Send input and consume session.events here.
```

`session.info.turn_detection` is a `TurnDetectionInfo` with the settings the
server reported in its initialization acknowledgment. A missing field is
`None`; the SDK does not substitute a requested value or assume a server
default. An unrecognized server eagerness becomes `"unknown"`.
`interrupt_on_speech` remains a separate connection option.

## Client-ended turns

With `client_ends_turns=True`, Prism detects no turns. Your application starts
and ends each user turn, for example with a push-to-talk button, and asks for
each reply itself.

```python
async with client.realtime.connect(client_ends_turns=True) as session:
    await session.start_turn()  # The button goes down.
    # Send the caller's audio with session.send_audio, as usual.
    await session.end_turn()  # The button goes up.
    reply = await session.reply_to_turns()
```

- `start_turn()` starts the turn. Audio sent before it is not part of the turn.
  Prism announces the turn with `SpeechStarted` and cuts off any reply, so stop
  playback and report what the caller heard, as for any interruption.
  `run_conversation` does this for you.
- `end_turn()` ends the turn at the audio sent so far and returns once Prism
  commits it. Prism does not reply on its own. A turn longer than 55 s keeps
  its last 55 s.
- `reply_to_turns(*, metadata=None)` asks for the reply. It answers every turn
  ended since the last reply. It first waits until the last reply has ended and
  finished playing, for at most `ready_s`, then raises
  `RealtimeAdmissionTimeout`. Each call asks for a reply, so two calls get two
  replies.
- Without `start_turn()`, the turn is the audio since the last `end_turn()` or
  `clear_audio()`. Prism does not announce it, send transcript deltas for it, or
  stop a reply. Stop a reply yourself with `cancel` and `report_playback`.

If Prism refuses the turn, `end_turn` raises `RimeRealtimeError`. A press
under 100 ms is refused with `input_audio_buffer_commit_empty`: nothing is
committed, so don't ask for a reply. `start_turn` gets no acknowledgment.

The setting is fixed for the session. With it, `connect` raises
`RimeInputError` for `turn_detection` or `interrupt_on_speech=False`, and
`update` raises it for any `turn_detection` or `interrupt_on_speech`.
`session.info.client_ends_turns` is
`True` once Prism confirms it, and `session.info.interrupt_on_speech` is
`False`, because speech alone interrupts nothing. `end_turn()` also works
without this setting: it ends the turn under way and returns once sent, and
Prism replies as usual.

## Update session settings

This method is available in the repository source and requires an SDK release
that includes session updates.

```python
info = await session.update(
    instructions="Handle billing. Use only the supplied tools.",
    tools=[refund_tool],  # An existing ToolDefinition.
)
print(info.settings_revision)

# For a transfer triggered by a tool call:
await session.submit_tool_result(call, "Transferred to billing.")
await session.continue_reply(parent)
```

`update` accepts optional keyword arguments `instructions`, `tools`, `voice`,
`interrupt_on_speech`, `silence_prompts`, and `delegation`. Omitted arguments
and `None` keep their values.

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

`SessionInfo`, `ResponseStarted`, and `ResponseEnded` expose `settings_revision`.
It is `None` when the server does not publish it. Users do not need to manage it.
Use each reply's revision to identify its settings, rather than the latest
session revision.

## Choose an operation

Each method is async. Arguments without a default are required.

| Method | Use it to | Result |
| --- | --- | --- |
| `update(*, instructions=None, tools=None, context_terms=None, custom_lexicon=None, voice=None, interrupt_on_speech=None, silence_prompts=None, delegation=None)` | Change supplied settings without reconnecting. | `SessionInfo` after acknowledgment |
| `send_text(text, *, metadata=None)` | Start a new user turn after readiness. | `ResponseRef` at response creation |
| `send_audio(chunk)` | Send microphone audio. | `None` |
| `request_reply(*, instruction=None, say=None, interruptible=None, tool_call=None, metadata=None)` | Ask for a reply without new user input, optionally with words to say or about a recorded tool result. See [Say a line in a reply](#say-a-line-in-a-reply). | `ResponseRef` at response creation |
| `add_message(role, text)` | Add user or assistant history without requesting a reply. | `ItemRef` after acknowledgment |
| `submit_tool_result(call, output)` | Record a tool result without requesting a reply. | `None` after acknowledgment |
| `answer_delegation(delegation, output)` | Send your expert's advice for a [delegated call](#client-delegation). | `None` after acknowledgment |
| `continue_reply(parent, *, metadata=None)` | Continue a tool round after parent completion and all result acknowledgments. | New `ResponseRef` |
| `cancel(response)` | Request that generation stop. | `None` when the response is terminal |
| `clear_audio()` | Clear buffered input and reset audio conversion. | `None` after acknowledgment |
| `start_turn()` | Start the user's turn, with `client_ends_turns`. | `None` once sent |
| `end_turn()` | End the user's turn at the audio sent so far. | `None` once committed, with `client_ends_turns`; else once sent |
| `reply_to_turns(*, metadata=None)` | Ask for the reply to the turns you ended, with `client_ends_turns`. | `ResponseRef` at response creation |
| `set_response_metadata(metadata)` | Replace the labels for later replies. | `None` once Prism confirms |
| `report_playback(report)` | Report interrupted or finished playback. | `None` |
| `close()` | Close the session and release its resources. | `None`; safe to repeat |

Pass `metadata={"step": "3"}` to one of the three reply requests to label only
that reply. Request labels replace matching session labels in Prism's response.
The SDK adds the required `prism_` fields; caller keys cannot use that prefix.
Omitting `metadata` keeps the existing request shape. Replies to speech use
the session labels because they have no client request.

Text passed to `send_text`, `add_message`, or `request_reply(instruction=...)`
must be nonblank. Prism bounds each text by its model's context window in Unicode
code points; the SDK returns the server's refusal. History roles are `"user"` and
`"assistant"`. A one-reply instruction does not replace session instructions.

Returning a `ResponseRef` means generation started. Wait for `ResponseEnded` to
know how it ended. Cancellation can race with completion, so inspect that event's
status instead of assuming `"cancelled"`.

## Send audio

Microphone capture and echo cancellation belong to your application. Feed audio
continuously, including silence and while the assistant speaks or tools run.
The server detects and commits speech; there is no manual commit method.

```python
from rimelabs_sdk.realtime import AudioChunk, PCMFormat

# Inside your capture loop; pcm_bytes contains complete PCM16 frames.
await session.send_audio(
    AudioChunk(data=pcm_bytes, format=PCMFormat(sample_rate=48000, channels=2))
)
```

Only `AudioChunk.data` is required. Its default format is 16 kHz mono signed
little-endian PCM16. `PCMFormat` accepts 8, 16, 24, or 48 kHz and one or two
channels with `encoding="pcm_s16le"`, the default. `encoding="mulaw"` is for
[mu-law sessions](#mu-law-audio) only.

Input chunks can contain at most 192,000 bytes per `send_audio` call. In a
PCM16 session, the SDK downmixes and resamples to 16 kHz mono, retaining
conversion state across calls. A format change or acknowledged `clear_audio()`
resets that state. Await each send and bound your capture queue so a slow
connection cannot grow it forever.

In a PCM16 session, received `AudioDelta.audio` contains 24 kHz mono PCM16. The
outgoing chunk limit does not apply to received audio.

## Mu-law audio

Available in the next SDK release. Prism `20261216` is the first release that
takes mu-law; older releases refuse it.

```python
from rimelabs_sdk import realtime as r

MULAW = r.PCMFormat(sample_rate=8000, encoding="mulaw")

async with client.realtime.connect(audio_format="mulaw") as session:
    await session.send_audio(r.AudioChunk(data=mulaw_bytes, format=MULAW))
```

`audio_format="mulaw"` makes the session take and return 8 kHz mono G.711
mu-law, the audio of a phone call. The SDK sends and returns the bytes as they
are, without conversion. `send_audio` takes only chunks in the `MULAW` format
above and sends them in 40 ms appends. Each `AudioDelta.audio` has that format
too, and can hold any number of bytes. The format is fixed for the session. A
chunk in the other format raises `RimeAudioFormatError` before anything is
sent, in either kind of session.

`session.info.input_audio_format` and `session.info.output_audio_format` are
the formats Prism confirmed. A server that does not publish them reads as
`"pcm16"`. The default, `"pcm16"`, sends the same request as earlier SDK
releases.

## Handle tools

Define each tool with `ToolDefinition(name=..., parameters=..., description=...)`.
The name and JSON Schema object are required. Description defaults to `""`.
Names must be nonblank and unique within the session; schemas must contain finite
JSON values.

Set `prism_filler` to control what Prism says while the tool runs:

```python
from rimelabs_sdk.realtime import PrismFiller, ToolDefinition

press_digits = ToolDefinition(
    name="press_digits",
    parameters={"type": "object", "properties": {"digits": {"type": "string"}}},
    prism_filler=PrismFiller(type="none"),
)
```

| Setting | Behavior |
| --- | --- |
| Omitted or `None` | Use the server default, currently `auto`. |
| `PrismFiller(type="none")` | Suppress filler for this tool. |
| `PrismFiller(type="text", text="One moment.")` | Speak the supplied text. |
| `PrismFiller(type="auto")` | Let Prism write a line from the tool description. |
| `PrismFiller(type="auto", instructions="Say you are checking the order.")` | Guide the generated line. |

Text and instructions must be valid UTF-8, contain at most 500 Unicode scalar
values, and contain a character outside the Unicode `White_Space` set. This
matches the engine's validation. The SDK preserves the supplied text.
Invalid settings raise `RimeInputError` before opening a connection.

Filler applies when the reply has said nothing before calling a tool. If a reply
calls several tools, the first call's tool controls the filler. `none` suppresses
filler only; it does not silence other speech. Use `session.update(tools=...)` to replace tools and their filler settings.

Execution follows this order:

1. Receive `ToolCall`. Its `arguments` are a parsed JSON object.
2. Validate the arguments and execute the named tool once.
3. Submit a string result with `submit_tool_result(call, output)`. Use
   `json.dumps(...)` for a structured result.
4. Call `continue_reply(parent)` if the assistant should answer. The SDK waits
   for the parent to end and for every tool result acknowledgment.

Keep the event consumer running while submitting tool results and requesting
continuation. Run slow tools asynchronously or in a worker so they do not block
the event loop.

A new user turn or proactive reply supersedes the old tool round. Late results
can still be recorded; `request_reply(tool_call=call)` asks the assistant to report
one. Repeating the same recorded result is safe within the live session. Changing
it is rejected. Never rerun a tool just because delivery failed.

Server tool deadlines appear in `session.info.tool_result_timeout_s` and
`tool_continuation_timeout_s`. These are total durations, not remaining time.
The SDK exposes both a missing field and a server `null` as `None`, so `None`
does not prove that the server has no deadline.

## Client delegation

Available in the next SDK release. Prism `20261216` is the first release that
takes it; older releases refuse the setting, so the SDK sends it only when you
set it.

With client delegation, Prism offers the model a tool of its own,
`call_expert`, for requests that need more than it knows. Your code asks your
expert, such as a stronger model or your own agent, and sends back its advice.
Prism keeps the call and its result itself: you send no continuation, and
Prism tells the caller the advice in a reply of its own.

```python
import asyncio
import json

from rimelabs_sdk.realtime import ClientDelegation, DelegationEnded, DelegationStarted


async def answer(session, delegation):
    advice = await ask_my_expert(await session.get_history())  # your expert
    await session.answer_delegation(delegation, json.dumps({"answer": advice}))


async with client.realtime.connect(delegation=ClientDelegation(timeout_ms=60_000)) as session:
    async with asyncio.TaskGroup() as tasks:
        async for event in session.events:
            match event.payload:
                case DelegationStarted(delegation=delegation):
                    tasks.create_task(answer(session, delegation))
                case DelegationEnded(status=status, answer=advice):
                    print(status, advice)
                case _:
                    pass
```

1. Turn it on with `delegation=ClientDelegation()` when you connect. Only the
   first update can turn it on; `session.update(delegation=...)` later changes
   the timeout and filler for later calls.
2. Each call arrives as `DelegationStarted`. The call carries no question: give
   your expert the conversation, from `get_history()` or your own transcript.
   `expert` names the expert the model chose, if any. Run the expert in a task,
   so the event consumer keeps reading.
3. Answer with `answer_delegation(delegation, output)`. `output` is the advice
   as text, `{"answer": "..."}`, or `{"status": "failed"}` when the expert has
   none. The same answer again sends nothing; a different one raises
   `RimeInputError`.
4. `DelegationEnded` says how it ended: `completed` with the `answer`,
   `failed`, or `cancelled` when you deleted the call while it waited. A
   status this SDK does not know reads as `unknown`.

Prism waits `timeout_ms` for each answer, 120,000 ms by default, from 1,000 to
300,000. After it the delegation ends `failed`, no reply reports it, and Prism
refuses later advice with `RimeRealtimeError` code `conflict`.
`DelegationFiller` sets what the caller hears when a reply calls `call_expert`
before saying anything: `default`, the model's trained line such as "Let me
check on that."; `text` with your line; or `none`. `session.info.delegation`
shows the settings Prism confirmed, or `None` when the session does not
delegate.

## Read events and references

Use `async for event in session.events`. Each event has `session_id`, `event_id`,
nullable `request_id`, and a typed `payload` with a fixed `kind` string.

| Payload | Fields to use |
| --- | --- |
| `InputReady` | No data fields; `send_text` and `request_reply` handle this wait for you. |
| `SpeechHint` | `audio_start_ms`; the user may have started speaking over a playing reply. It can be a false alarm: lower playback, do not stop it. |
| `SpeechStarted` | `item_id`, `audio_start_ms` |
| `SpeechStopped` | `item_id`, `audio_end_ms`, `end_reason`: what ended the turn (`semantic`, `timeout`, `silence`, `max_duration`, `detector_changed` or `client_commit`), `unknown` for a newer value, or None from a server that does not send it; `end_of_turn_min_silence_ms`: the minimum silence in force when the turn ended, or None from an older server |
| `InputCommitted` | `item_id` |
| `TranscriptDelta`, `TranscriptFinal` | `item_id` and `delta` or `text` |
| `TranscriptFailed` | `item_id`, `error` |
| `ResponseStarted` | `response`, `cause`; optional `parent`, `input_item_id`, and `instruction_item_id`; `input_item_ids` (the user items it answers); `metadata` (your own keys) |
| `MessageStarted` | `output` |
| `TextDelta`, `TextDone` | `output` and `delta` or `text` |
| `AudioDelta`, `AudioDone` | `output`; `AudioDelta` also has `audio` |
| `ToolCall` | `call`, `item_id`, `name`, `arguments` |
| `DelegationStarted` | `delegation`, `response`; optional `expert` |
| `DelegationEnded` | `delegation`, `status` (`completed`, `failed`, `cancelled`, or `unknown`); `answer` when `completed` |
| `ResponseEnded` | `response`, `status`; optional `reason` and `usage` |
| `ResponseAbandoned` | `response`; the SDK is cancelling a response accepted after its caller was cancelled. |
| `FaultEvent` | `error`, a `RealtimeFault` |

`ResponseEnded.reason` is Prism's value as sent. Two reasons mean a completed
reply is shorter than the model's text: `max_output_tokens` (the text stops
where the output limit cut it, for example mid-sentence) and `audio_cut` (speech
stopped before the text ended; the text, transcript, and history keep only the
words spoken). `review_stopped` and `review_timeout` end a reviewed reply as
`cancelled`.

Prism adds new values over time. Response end reasons and error codes arrive as
sent, so handle values you do not recognize. A status or speech end reason the
SDK does not know arrives as `unknown`.

References come from the SDK. Pass them back to identify the object you mean:

| Reference | Required fields |
| --- | --- |
| `ResponseRef` | `session_id`, `response_id` |
| `ItemRef` | `session_id`, `item_id` |
| `ToolCallRef` | `session_id`, `response_id`, `call_id` |
| `DelegationRef` | `session_id`, `delegation_id` |
| `OutputRef` | `response`, `item_id`, `output_index`, `content_index` |

Every reference belongs to one session. The SDK retains up to 128 ordinary
responses and 128 protected responses. Active generation, unresolved tool results,
and explicit holds protect response metadata. Eviction removes the oldest
ordinary response and expires its reference. Current output uses `content_index=0`.

Use `with session.hold_response(ref):` for work that needs the reference after
automatic protection ends, or call `release()` on the returned hold in `finally`.
Holds retain no audio and send no protocol messages.

The session also remembers the last 128 evicted completed response IDs, without
their metadata or audio. Duplicate terminal events for retained completed
responses or these remembered IDs are ignored without refreshing the history.
Any other terminal response ID fails the session with `RimeStreamError`, including
an older completed ID that has left this history. A new response cannot reuse a
retained or remembered ID. Remembering an ID does not restore its expired reference.

Unknown response causes, terminal statuses, and error scopes become `"unknown"`.
An absent response cause means speech. Unknown event kinds and additional fields
are ignored. The local `ResponseAbandoned` notice has an empty `event_id` and
`request_id=None`; it can arrive after `ResponseEnded` when completion races cancellation.

## Report playback

Generation completion and playback completion are separate. Report the player's
actual state, including output latency and queued audio.

| Report | Required fields | Optional fields |
| --- | --- | --- |
| `PlaybackInterrupted` | `output`, `audio_end_ms` | `audio_transcript=None` |
| `PlaybackFinished` | `response` | `played_ms=None`, `audible_tail_ms=None` |

Pass either value to `await session.report_playback(report)`. An interruption
reports the point where caller speech stopped an assistant message.
`audio_end_ms` must be an integer from 0 through 4,294,967,295.
`audio_transcript` holds the words the caller heard, if your player knows them;
send only words that have played. Prism keeps them, trimmed, as the reply's text,
and ignores them when blank or when `audio_end_ms` is 0. Older Prism releases
refuse a report that carries the field.

Finished playback means all queued audio has played or has permanently stopped.
Optional durations must be finite and nonnegative. The SDK waits for generation
completion and supplies the server's drain token. A response with no player can
report `played_ms=0` once its audio has been discarded.

Saving audio does not establish playback. Reports are optional; when you cannot
measure playback, omit them and let the server use its estimate. The recorded and typed examples omit these receipts because they do not play audio.
The voice examples report actual playback.

## Timeouts and failures

Connection errors expose optional structured diagnostics on `RimeError`:
`status_code` is the refused HTTP upgrade status, `close_code` is a received
WebSocket close code, and `retry_after_s` is the server's requested delay in
seconds. For example, a busy endpoint can return `status_code=503` and
`retry_after_s=2.0`. `request_id` retains the server's request ID on an HTTP
refusal. Missing values are `None`; zero seconds is a valid delay. Invalid or
duplicate `Retry-After` headers are ignored. HTTP-date values become a delay
relative to the client clock, with past dates becoming zero.

HTTP 401 raises `RimeAuthenticationError`, 402 raises `RimeBillingError`, and
403 raises `RimePermissionError`. `server_kind` retains the structured service
reason, such as `insufficient_credits` or `billing_inactive`, when supplied.
HTTP 429 raises `RimeResourceLimitError`; 503 raises `RimeUnavailableError`.
A WebSocket closure raises
`RimeStreamError`; a connection that never upgraded has no close code. An absent
close frame or a frame without a status also has no close code. Do not parse the
message to decide whether to retry. These fields require an SDK release that
includes structured connection diagnostics. The SDK does not retry connection
startup automatically, and these fields do not make an accepted request safe to replay.

Configure connection deadlines with `RealtimeTimeouts`. All fields are
optional and must be finite positive seconds.

| Field | Default | Applies to |
| --- | --- | --- |
| `connect_s` | 10 | Opening the connection and waiting for the initial session event |
| `ready_s` | 30 | Admission, tool readiness, and waiting for generation to end before a playback report |
| `request_s` | 10 | Request submission and acknowledgment |

These deadlines do not bound the whole conversation or generation after its
creation acknowledgment. The recorded and typed examples use `asyncio.timeout(60)` around the whole
run. Voice conversations run until stopped or the connection fails. Set an application deadline that fits your use case.

`RealtimeAdmissionTimeout` means readiness expired with no request outstanding;
the session remains usable. An unknown request outcome closes the connection and
is never replayed. Named refusals that made no change can allow a retry; the SDK
handles typed-turn readiness retries within `ready_s`.

`RealtimeIdleTimeout` means Prism closed an idle session. Its `idle_timeout_s`
is the limit reported by Prism. Its `reason` is `"silence_prompts"` when the
caller stayed silent through every [silence prompt](#greeting-and-silence-prompts),
else `"idle_timeout"`. Pending operations and the event iterator raise this
error; reconnect to start a new conversation.

Protocol faults appear as `FaultEvent` and can also raise `RimeRealtimeError` on
the affected request. Its `.fault` contains `code`, `message`, `scope`, and any
request, response, item, or tool-call identifiers. A fault does not by itself
end a response. Session-scoped faults and transport failures end the session.

`RealtimeFault.retryable` reports whether the same request, unchanged, may
succeed on another attempt. Read `event.payload.error.retryable` on a
`FaultEvent` or `error.fault.retryable` on `RimeRealtimeError`. The SDK derives
this value from the code; Prism does not send a retry flag.

| Error code | `retryable` |
| --- | --- |
| `capacity_exceeded` | `True` |
| `unavailable` | `True` |
| `response_timeout` | `True` |
| `context_length_exceeded` | `False` |
| All other codes, including unknown codes | `False` |

The application chooses the delay, attempt limit, and recovery operation. This
value does not start a retry. It does not describe a local `RimeTimeoutError` or
prove that no output or side effect occurred. The SDK's existing readiness
retries have separate rules: an explicit refusal such as `typed_turn_busy`
permits another attempt after a new readiness event, although its `retryable`
value is `False` under this contract.

For example, Prism can accept a user's question and then report
`capacity_exceeded`. `send_text()` has already returned a `ResponseRef`; the
failure arrives through `FaultEvent`. Wait for `ResponseEnded`, then apply
the application's retry policy. If the question is already in history, use
`request_reply()` to ask for another reply when appropriate. Repeating
`send_text()` can add the question twice. A `response_timeout` can follow partial
text or audio, which the application must handle before another attempt.

For `context_length_exceeded`, the server message contains token counts.
Unchanged attempts will fail until the conversation is shorter. Start a new
session with shorter context. Use the history deletion method to remove items before retrying.

Malformed fields in known events and mismatched request acknowledgments close
the session with `RimeStreamError`. Unknown event kinds and extra fields remain
accepted and ignored. The SDK does not replay a request after a protocol failure.

Cancelling a reply request prevents an unsent request or cancels its late accepted
response. A control operation may wait for acknowledgment during cancellation.
Cancelling `send_audio` after its first socket send starts closes the session
because some audio may already be buffered. Do not retry that chunk.
Before the first socket send, cancellation leaves the session usable and restores
the audio conversion state.

Keep up with the event stream: its queue holds 256 events, and incoming WebSocket
messages are limited to 1 MiB. A slow consumer or lost connection ends the session.
There is no automatic reconnect or history replay.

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
an item does not start a reply or execute a tool. Prism bounds each message's
text by its model's context window in Unicode code points. The SDK returns the
server's refusal. Optional client item IDs have 1 to 32 characters. Tool
arguments and results preserve the supplied strings.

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
item = await session.create_item(HistoryMessage(role="system", text="Transferred to billing."), previous_item_id="root")
items = await session.get_history()
await session.delete_item(item.item_id)
```

Import `HistoryMessage`, `HistoryFunctionCall`, and `HistoryFunctionResult` from `rimelabs_sdk.realtime`.

## History truncation

Set `truncation` at connection setup or during an existing session. Omit it to
preserve compatibility with older Prism servers. The server must support
truncation before you send this setting.

`auto` drops the oldest turns and retains 0.8 of the available history capacity.
`disabled` keeps all history and reports `context_length_exceeded` when it no
longer fits. A retention ratio above zero and at most one selects how much history
capacity to retain. Instructions and tools remain. This setting does not delete
items from the conversation record. Session information reports the acknowledged
policy, or an absent value when an older server does not publish it.

```text
await session.update(truncation=RetentionRatio(0.9))
```

Import `RetentionRatio` from `rimelabs_sdk.realtime`.

## Retained text after interruption

A `conversation.item.truncated` acknowledgment also appears in `session.events`
as `ItemTruncated`. The conversation runner forwards it to `on_event`. Playback
reporting does not wait for event consumption.

Use `item_id`, `content_index`, and `audio_end_ms` to identify the reported audio.
`kept_text` is the text retained in server history. An empty string means no words
remain. `None` means unavailable, including older servers and replies still being
generated. The event does not promise a later text update. Without
`audio_transcript`, replies with tool calls retain all words, so this field can
differ from the words heard during playback.

```python
from rimelabs_sdk.realtime import ItemTruncated


def on_event(event):
    if isinstance(event.payload, ItemTruncated):
        cut = event.payload
        if cut.kept_text is not None:
            print(f"Retained text for {cut.item_id}: {cut.kept_text!r}")
```

This event can arrive after `ResponseEnded`. It has no response reference and does
not require the SDK to retain that response. `TextDone` still reports generated
text. Existing exhaustive event handlers must accept `ItemTruncated`.

## Response usage and saved nudge instructions

`ResponseEnded.usage` contains `input_tokens`, `output_tokens`, `total_tokens`,
and `context_window` when Prism counted the reply's tokens. It is `None` when
the count is unavailable. For a nudge with an instruction,
`ResponseStarted.instruction_item_id` names the saved instruction. Pass that ID
to `delete_item` to remove it from later history.

## History excluded from a reply

`ResponseEnded.truncation` exposes the server's `response.prism_truncation`
summary. It contains `items_left_out` and optional `first_kept_item_id`. The
count refers to conversation items excluded from this reply's prompt, not turns
or items deleted from history. Already hidden items do not count. The first ID
is absent when no item from before this turn was retained.

`truncation` is `None` when the server reports no exclusions or the information is
unavailable, including older servers or a reply that ended before usage was counted.
This does not change the session's truncation policy. Both session events and
conversation callbacks expose the summary.

```python
from rimelabs_sdk.realtime import ResponseEnded

if isinstance(event.payload, ResponseEnded) and event.payload.truncation is not None:
    summary = event.payload.truncation
    print(summary.items_left_out, summary.first_kept_item_id)
```

## Barge-in opener and empty reply

Needs a Prism release that takes these fields. Older releases refuse them, so
the SDK sends each only when you set it.

```python
from rimelabs_sdk import realtime as r

async with client.realtime.connect(
    barge_in_opener=r.AddedLineSetting(type="text", text="Sorry, go ahead."),
) as session:
    info = await session.update(empty_reply=r.AddedLineSetting(type="none"))
    if isinstance(info.empty_reply, r.AddedLineSetting):
        print(info.empty_reply.type)  # none
```

Prism adds two lines of its own to a spoken reply. `barge_in_opener` is what
the reply opens with after the caller cut the previous one off, by default a
short line such as "Hmm.". `empty_reply` is what the reply says when the model
wrote nothing and called no tool, by default a line such as "Sorry, could you
say that again?". Each takes an `AddedLineSetting`:

- `type="auto"`: Prism's line, in the session's language. This is the default.
- `type="text"`: `text`, said as given. Prism refuses blank text or text over
  500 Unicode scalar values; the SDK checks both before sending.
- `type="none"`: no line. With `empty_reply` set to `none`, a reply that says
  nothing completes with empty text and no audio. After a barge-in it still
  says the opener, which plays before the reply is known to be empty.

A reply keeps the settings in force when it starts. `session.info.barge_in_opener`
and `session.info.empty_reply` are the settings Prism confirmed. A server that
does not publish them reads as `auto`, the line it uses. A type this SDK release
does not recognize reads as `"unknown"`, which cannot be sent. Each field is an
`AddedLineSettingInfo`: `AddedLineSetting | Literal["unknown"]`.

## Context terms and custom lexicon

Needs a Prism release that takes these fields. Older releases refuse them, so
the SDK sends each only when you set it.

```python
from rimelabs_sdk import PronunciationEntry

async with client.realtime.connect(
    context_terms=["Skyvale", "Doctor Chen"],
    custom_lexicon=[PronunciationEntry("kubectl", '" k u b . k @ n . % t r\\ oU l')],
) as session:
    info = await session.update(context_terms=["Velkora"])
    print(info.context_terms)  # ('Velkora',)
```

`context_terms` are words and phrases speech-to-text favors in the caller's
turns, under the rules of [STT's `context_terms`](https://github.com/rimelabs/rime-sdk/blob/main/python/docs/stt.md): joined with `", "`,
they take at most 1024 bytes. `custom_lexicon` says how replies pronounce a word
or phrase, as Coda's custom lexicon takes it: at most 500 entries with X-SAMPA
pronunciations. Prism checks these rules. A refusal raises `RimeRealtimeError`
with code `invalid_client_event` for a limit, or `invalid_session` for an
ill-formed pronunciation or one the deployment cannot say, and the update
changes nothing.

A supplied list replaces the whole list; an empty one clears it.
`session.info.context_terms` and `session.info.custom_lexicon` are the lists
Prism confirmed, or `None` on a server that does not publish them.

## Greeting and silence prompts

Needs a Prism release that takes these fields. Older releases refuse them, so
the SDK sends each only when you set it.

```python
from rimelabs_sdk import realtime as r

async with client.realtime.connect(
    greeting=r.Greeting(text="This call is recorded. How can I help?", interruptible=False),
    silence_prompts=r.SilencePrompts(
        after_ms=15000,
        prompts=(
            r.SpokenLine(instruction="Ask if the caller is still there."),
            r.SpokenLine(text="I'll end the call now. Goodbye."),
        ),
        then="end",
    ),
) as session:
    await session.update(silence_prompts="off")  # For example, while the caller is on hold.
```

Prism speaks the greeting first, before the caller says anything. Without one,
it waits for the caller. The greeting is fixed at connection.

A `SpokenLine` sets exactly one of `text` or `instruction`. Prism says `text` as
written, after normalizing it, so `"$5"` is said as "five dollars". The model
writes the words for an `instruction`. `Greeting` takes the same fields.

A greeting is interruptible by default. With `interruptible=False`, Prism
finishes it even if the caller talks, then answers what they said, and
`run_conversation` keeps playing it. Use this for words the caller must hear,
such as a recording notice.

After `after_ms` of silence, from 5000 to 60000, Prism says the next of 1 to 5
prompts. The caller's speech, or a reply that is not a prompt or a tool
continuation, starts them over. With `then="end"`, Prism ends the call once the
last prompt has played, and the session raises `RealtimeIdleTimeout` with `reason="silence_prompts"`. So make the
last prompt a goodbye. The default, `then="wait"`, leaves the call open until
the idle timeout.

`session.update(silence_prompts=...)` with different prompts replaces them and
starts them over. The same prompts change nothing, and `silence_prompts="off"`
turns them off. Prism owns the limits: the SDK sends `after_ms`, the prompts,
and `then` as given, and Prism refuses values outside them with
`invalid_client_event`, and a blank or overlong line with `invalid_session`.
With `client_ends_turns=True`, Prism refuses silence prompts and a greeting with
`interruptible=False` with `invalid_session`.

`ResponseStarted.cause` is `"greeting"` or `"silence_prompt"` for these replies.
`session.info.greeting` and `session.info.silence_prompts` are the settings
Prism confirmed, or `None` when the session has none. A `then` that this SDK
release does not recognize is `"unknown"`.

## Say a line in a reply

Needs a Prism release that takes `response.say` and `response.interruptible`.
Older releases refuse them, so the SDK sends each only when you set it.

`request_reply(say=...)` has Prism speak your words without new caller input,
such as a notice before a transfer. `interruptible=False` keeps the caller from
cutting the reply off.

```python
await session.request_reply(say="I'm transferring you to billing now.", interruptible=False)
```

Prism says `say` as written, without the model, after normalizing it as a reply.
Set `say` or `instruction`, not both, and don't pair `say` with `tool_call`,
because the model writes a tool's report. The SDK raises `RimeInputError` for
these and sends nothing. `interruptible` works with `instruction` too, or with
neither. With `interruptible=False`, the reply plays to its end, Prism answers
what the caller said once it has played, and `run_conversation` keeps playing
it when the caller speaks. With `client_ends_turns=True`, Prism refuses
`interruptible=False` with `invalid_instruction`, because starting a turn cuts
any reply off.

## Optional Prism settings and speech review

`connect(speed=1.1)` and `session.update(speed=0.9)` set speech speed from 0.85
through 1.3. `SessionInfo.speed` is the server-confirmed value.
`SessionInfo.version` is an opaque build string when the server reports one. An
omitted version in a later update retains the last reported build. Older servers
can omit both values.

`connect(reasoning_effort="low")` and `session.update(reasoning_effort="max")`
set the model's thinking budget before each reply: `"none"`, `"low"`,
`"medium"`, or `"max"`. A new session starts at `"none"`, and an update without
the option keeps the current value. A change applies from the next reply, and a
reply already under way keeps its effort. A model without thinking support
accepts every valid effort and ignores it. `SessionInfo.reasoning_effort` is the
server-confirmed value, `"unknown"` for a value this SDK does not know.

Prism `20261210` is the first release that accepts the effort. Omit the option
when connecting to an older Prism server. Sending any effort, including
`"none"`, makes that server reject the update with `invalid_client_event`.
Each `session.updated` replaces the value: one without `reasoning` sets
`SessionInfo.reasoning_effort` to `None`, even if Prism reported an effort earlier.

`TurnDetection` accepts `end_of_turn_min_silence_ms` from 0 through 5000 at
connection setup. It also accepts `interrupt_min_words` from 1 through 10,
`interrupt_phrases`, and `acknowledgment_phrases`. Use `TurnDetectionUpdate` for
those last three fields on an open session. Omitted fields do not change server
settings. An empty phrase list clears that list. Lists are copied on construction.
The silence floor is connect-only. `turn_detection=None` keeps its existing
automatic turn behavior.

Leave `end_of_turn_min_silence_ms` unset with `eagerness="auto"` to let Prism
adjust the minimum silence during the call, from 0 through 900 ms. It waits
longer after the caller keeps talking just after Prism ends their turn, and
shorter after several turns without that. Setting a value, including `0`, fixes
it for the call. `session.info.turn_detection.end_of_turn_min_silence_ms` is None
unless you set it; each `SpeechStopped.end_of_turn_min_silence_ms` reports the
value in force.

```python
from rimelabs_sdk import realtime as r

async def review(request: r.ReviewRequest) -> r.ReviewDecision:
    # Requests can arrive before response.created. Use the raw IDs for logging.
    if "private" in request.text:
        return r.Replace("I cannot share that information.")
    return r.Allow()

async with client.realtime.connect(
    speed=1.1,
    turn_detection=r.TurnDetection(end_of_turn_min_silence_ms=750),
    review=r.Review(callback=review, timeout_ms=1000, on_timeout=r.Stop()),
) as session:
    await session.update(turn_detection=r.TurnDetectionUpdate(interrupt_phrases=("stop",)))
```

Review callbacks run concurrently, without an event consumer. They must support
async cancellation and must not block the event loop. Return `Allow`, `Replace`,
or `Stop`. A callback error or invalid result submits Stop and ends the session
with a typed SDK error without the exception text. The SDK sends each retained review once and
does not wait for an acknowledgment. The server applies `on_timeout` when the
callback expires. Its policies are `Stop`, `Speak`, and `Say(text=...)`.
The timeout's `FaultEvent.error` has scope `"review"`, `review_id`, and
`response_id`. A review timeout does not itself mean the response failed;
`Speak` and `Say` can still complete it. Read `ResponseEnded` for the outcome.
Replacement or Stop cancels only later chunks of that response; response end
and session close cancel all remaining work. At most 128 callbacks run at once.
Uncooperative callbacks can delay shutdown. Speculative requests may have no
public response handle and no later response completion event.

These turn settings and review require the next Prism image. They remain absent
from default requests so old servers keep working. Do not send them to an older
image. Session review policy is reported as `SessionInfo.review`, when present.

`SessionEvent.server_time_ms` carries an optional server timestamp. Locally
created events have no server timestamp. `TranscriptDelta.transcript` carries an
optional full transcript; replace the previous partial text when it is present,
including when it is empty. Otherwise append `delta`.

Typed input, proactive instructions, and history messages no longer have a
4,000-character SDK limit. The server enforces its context limit. Tool and filler
limits remain in effect.
