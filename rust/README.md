# Rime SDK for Rust

Generate speech with Coda or Mist v3, transcribe audio with STT, and run Prism conversations
through the async `Client`. Your application handles audio capture and playback.

## Installation

Requires **Rust 1.88 or later** and a Tokio runtime with I/O and time enabled.
Install the alpha crate from crates.io. For a new project:

```sh
cargo new rime-quickstart
cd rime-quickstart
export RIME_API_KEY="your-api-key"
```

Add these dependencies to `Cargo.toml`. Tokio's `fs` and `io-util` features,
`bytes`, and `futures-util` support the examples below.

```toml
[dependencies]
rimelabs-sdk = "0.1.0-alpha.23"
bytes = "1"
futures-util = "0.3"
serde_json = "1"
tokio = { version = "1", features = ["macros", "rt-multi-thread", "net", "time", "fs", "io-util"] }
tokio-util = { version = "0.7", features = ["rt"] }
```

Prism requires `0.1.0-alpha.9` or later. Its greeting, silence prompts, `say`,
barge-in opener, and empty reply settings require `0.1.0-alpha.22`. Its session
language, mu-law audio, client delegation, and `with_audio_transcript` require
`0.1.0-alpha.23`.
Append-fragment STT requires `0.1.0-alpha.8` or later. The dependencies above
cover all of these.

Add `tokio-util` when you use the conversation runner. Its cancellation token
controls the run and the audio adapters.

Get an API key from the [Rime dashboard](https://app.rime.ai/). A key is required:
`Client::builder().build()` reads `RIME_API_KEY`, or you can use
`Client::builder().api_key("...").build()` to override it. The SDK does not load
`.env` files. Shell commands below assume macOS or Linux.

## TTS

Use `client.tts().synthesize(text, options)` for a complete string, or
`client.tts().stream(source, options)` for incremental text. Both return
`Result<AudioStream, Error>` immediately; do not await these method calls.
Read audio with `StreamExt::next().await`. For complete audio in memory, await
`client.tts().synthesize_to_buffer(text, options)` for `Result<Vec<u8>, Error>`.
Text is required and must contain non-whitespace characters.

### Client options

These optional `Client::builder()` methods configure TTS. They do not configure STT.

| Builder method | Purpose and values | Required | Default |
| --- | --- | --- | --- |
| `.model(model)` | Select `Model::Coda` or `Model::MistV3`. | No | `Model::Coda` |
| `.endpoint(host)` | Override the TTS TLS hostname and optional port, such as `"coda.api.rime.ai:443"`; no scheme or path. | No | `coda.api.rime.ai:443` for Coda; `mist.api.rime.ai:443` for Mist v3. |
| `.timeout(duration)` | Overall TTS timeout as a positive `Duration`, such as `Duration::from_secs(60)`; zero is invalid. | No | No overall timeout. |
| `.enable_tts_keepalive(enabled)` | Enable HTTP/2 keepalive for hosted Coda/Mist TTS connections. | No | `false` |

### Connection keepalive

The optional `.enable_tts_keepalive(enabled)` builder method is backward-compatible;
valid existing client configurations need no changes.

HTTP/2 keepalive is disabled by default. Opt in with
`Client::builder().enable_tts_keepalive(true)` to configure a 60-second keepalive
interval, a 20-second response timeout, and pings between RPCs. The policy applies
to normalized `coda.api.rime.ai:443` and `mist.api.rime.ai:443` targets, including
explicit endpoint overrides naming them. Other hosts and ports, STT, and Prism
are excluded.

Tonic does not impose Go's 30-minute channel idle retirement. An opted-in idle
Rust connection can remain open until a peer closes it or the client releases
it. Call `client.close().await` to cancel work and release cached gRPC channels;
dropping the final client handle also ends its lifetime.

When a probe fails, Tonic retires the transport; a subsequent call can reconnect
through the same client. Synthesis is not replayed or resumed. A transport closure
can interrupt every RPC sharing it. Keepalive checks the gateway connection,
not model health. Keep overall deadlines and cancel unfinished streams: the
progress timers pause while waiting for caller text or for buffered audio to
be read, so keepalive does not bound an unfinished request's lifetime.

### Synthesis options

All three TTS methods accept `SynthesisOptions::default()` with these optional
builders. Import `AudioFormat`, `Model`, and `PronunciationEntry` from
`rimelabs_sdk` as needed, and `Duration` from `std::time`.

| Builder method | Purpose and values | Required | Default |
| --- | --- | --- | --- |
| `.voice(name)` | Voice name for the selected model, such as `"clementine"` or `"astra"`. | No | `"clementine"` for Coda; `"astra"` for Mist v3. |
| `.language(code)` | Spoken language code, such as `"en"` or `"es"`; the service validates support. | No | `"en"` |
| `.audio_format(format)` | Output encoding: `AudioFormat::Pcm`, `Wav`, `Mp3`, `Pcm24000`, or `Mulaw8000`. | No | Raw PCM16 at 24 kHz. |
| `.sample_rate(rate)` | Requested output rate in Hz: `8000`, `16000`, or `24000`. | No | `24000`; `8000` for `Mulaw8000`. |
| `.time_scale_factor(factor)` | `f32` duration multiplier from `0.4` to `2.5`; below `1` speeds speech up, above `1` slows it down. | No | Omitted; normal duration (`1`). |
| `.timestamps(enabled)` | `true` requests word timings; supported by Coda v2 and Mist v3. | No | `false` |
| `.custom_lexicon(entries)` | `Vec<PronunciationEntry>` for Coda, created with `PronunciationEntry::new(spelling, pronunciation)`; pronunciations use space-separated X-SAMPA. | No | Empty vector. |
| `.timeout(budget)` | `Some(Duration)` overrides the overall timeout; `None` disables it. Zero is invalid. | No | Inherits the client timeout. |

Discover valid values with `client.voices(Some("en")).await` and
`client.languages().await`. Both return `Result<Vec<String>, Error>`. Use
`client.voices(None)` to list all voices for the selected model. Discovery uses
the client timeout with an additional ten-second maximum.

### Example: save an IVR greeting

Replace `src/main.rs` with this example. It writes a complete 16 kHz WAV file,
ready for playback or upload.

```rust,no_run
use rimelabs_sdk::{AudioFormat, Client, SynthesisOptions};
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::builder().timeout(Duration::from_secs(60)).build()?;
    let result = client
        .tts()
        .synthesize_to_buffer(
            "Thank you for calling. Your appointment is confirmed for tomorrow.",
            SynthesisOptions::default()
                .audio_format(AudioFormat::Wav)
                .sample_rate(16000)
                .time_scale_factor(0.9),
        )
        .await;
    client.close().await;
    tokio::fs::write("greeting.wav", result?).await?;
    println!("Saved greeting.wav");
    Ok(())
}
```

Run `cargo run`, then open `greeting.wav` in an audio player.

### Audio and stream behavior

All output is mono. PCM is signed 16-bit little-endian audio without a header;
WAV contains PCM16; MP3 is encoded by the service. PCM/WAV rates are requested
from the server. MP3 headers determine the actual encoded rate. The fixed
`Pcm24000` and `Mulaw8000` presets reject conflicting sample rates; mu-law is
converted locally from 24 kHz PCM. Read `audio.sample_rate()` for the requested rate.

The buffer helper waits for successful completion and finalizes WAV lengths.
Its fixed limit is **64 MiB per call**, including headers; exceeding it returns
`ErrorKind::ResourceLimit` without partial audio. WAV/MP3 stream chunks are
fragments of one file. Use the buffer helper when you need a complete WAV.

For incremental text, supply a `Stream<Item = Result<String, Error>> + Send + 'static`.
Send fragments as they arrive; the service combines them into sentences.
Consume streaming audio through the final `None` to confirm success, since an
error can follow earlier audio. Dropping a stream requests cancellation;
`audio.close().await` also waits for cleanup. `client.close().await` cancels
operations on all client clones. Keep the Tokio runtime alive during cleanup.
Synthesis is not retried automatically, and overall timeouts include pauses by
the caller; connection and progress limits also apply.

For timestamps, enable `.timestamps(true)`, consume audio through the final
`None`, then call the synchronous `audio.timestamps()`. The result has `status`
and `spans` with word text and start/end seconds. Nonzero alignment status does
not fail the audio. The buffer helper returns only bytes, so use an audio stream
to access timings. Custom lexicons apply to the whole request; the options own
their entries, and the service validates pronunciations and model/language support.

Coda v2 returns the original request words, such as `22` or `LiveKit`.
Mist v3 returns normalized spoken words, such as `twenty` and `two`.
Times refer to the delivered audio and include the requested speed factor.
A word the service does not speak can have no span; zero-length spans can occur.
Timestamp support and limits depend on the deployment. Coda v2 currently aligns
German, English, Spanish, French, Italian, and Portuguese, with an audio limit
of 180 seconds. An unsupported language, an exceeded alignment limit, or a
missing aligner returns a nonzero timestamp status while audio remains available.

## STT

### Append-fragment streaming

Both contracts use gRPC. The default returns replacement partials. Append mode
returns permanent deltas from independent five-second audio windows, useful for
long recordings or consumers that cannot replace text. Append each delta exactly,
including its newline separators. The final transcript equals their concatenation
and is emitted only after `done` and successful gRPC completion. Silence can
produce an empty final with no deltas. Cancellation and failures never produce a
successful final. `Transcribe` is unchanged and takes no output contract.

```rust
use rimelabs_sdk::{TranscriptionOptions, TranscriptionOutputContract};
let options = TranscriptionOptions::new("en")
    .output_contract(TranscriptionOutputContract::AppendFragments);
// Pass options to client.stt().stream(source, options).
// Append TranscriptionUpdate::Delta { text, .. } exactly.
```

When upgrading, exhaustive matches on `TranscriptionUpdate` must include the
`Delta` variant, even if the application keeps the default revised contract.

The SDK caps cumulative transcript text at 1 MiB. Send recordings faster than
real time and split them to respect the service's 16 MiB audio and 120-second
call limits. Append mode does not remove those limits. Live voice agents usually
prefer revised hypotheses for provisional text and cross-window corrections.



### Transcribe a complete WAV recording

For a complete recording, use the native unary `Transcribe` RPC through the SDK.
Pass **complete WAV bytes, including the header**, up to **16 MiB (16,777,216
bytes)**. PCM16 mono 16 kHz WAV is the portable format. The SDK sends the file
unchanged; it does not decode, resample, or add a header. The service validates
its encoding and the supplied language and recognition hints.

The result is a `Transcription` containing final text, resolved language, and a
request ID when available. Silence may return empty text. There are no partial
updates or automatic retries. TTS client settings do not apply. An optional
overall timeout includes connection and upload; the SDK also bounds connection
time and the unary request (120 seconds). Timeout, cancellation, and service
errors use the existing SDK error categories. A request ID is included when the
transport has made it available.

```no_run
use rimelabs_sdk::{Client, TranscribeOptions, TranscriptionMode};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
let client = Client::builder().build()?;
let audio = tokio::fs::read("utterance.wav").await?;
let result = client.stt().transcribe(
    audio,
    TranscribeOptions::new("en")
        .mode(TranscriptionMode::Written)
        .context_terms(vec!["Super-G".into(), "USOC".into()])
        .timeout(Some(std::time::Duration::from_secs(120))),
).await?;
println!("{} ({}) {:?}", result.text, result.language, result.request_id);
client.close().await;
Ok(())
}
```

Dropping the future or closing the client cancels the request. The optional
`TranscribeOptions::timeout` is an overall budget; `None` disables it.

### Stream an utterance

Use `client.stt().stream(source, options)` to transcribe one utterance.
The required source is a `Stream<Item = Result<Bytes, Error>> + Send + 'static`
of headerless signed PCM16 little-endian audio. Ending the source ends the
utterance; your application decides when to stop.

STT uses gRPC over TLS to `stt.api.rime.ai:443`, with the client's API
key. There is no STT model, endpoint, or protocol selector. TTS client settings,
including its timeout, do not apply to STT.

### Transcription options

Start with `TranscriptionOptions::new(language)`, then use the optional builders.
Import `PcmFormat`, `TranscriptionMode`, and `TranscriptionOptions` from `rimelabs_sdk`.

| Constructor or builder | Purpose and values | Required | Default |
| --- | --- | --- | --- |
| `TranscriptionOptions::new(language)` | Spoken BCP-47 language tag from the 13-language [STT catalog](https://docs.rime.ai/docs/stt/recognition#language) (such as `"en"` or `"es"`); passed unchanged to the service. | Yes | None; no SDK automatic detection. |
| `.mode(mode)` | `TranscriptionMode::Written` normalizes written text; `Verbatim` prefers spoken wording (not supported for Indonesian `"id"`). | No | `Written` |
| `.context_terms(terms)` | `Vec<String>` recognition hints, such as `vec!["Rime".into()]`; hints do not force a match. | No | Empty vector. |
| `.input_format(format)` | `PcmFormat::new(16000, 1)`: rates `8000`, `16000`, `24000`, `48000`; channels `1` or `2`. `PcmFormat::mulaw()` is refused. | No | `PcmFormat::default()`: 16 kHz mono PCM16. |
| `.timeout(budget)` | `Some(Duration)` overall budget, including source/consumer pauses; `None` disables it. Zero is invalid. | No | `None`; independent of the client timeout. |

### Example: transcribe a recording

Save a short recording as `utterance.pcm`: **16 kHz, mono, signed PCM16
little-endian, with no WAV header**. Replace `src/main.rs` with this example.

```rust,no_run
use bytes::Bytes;
use futures_util::{stream, StreamExt};
use rimelabs_sdk::{Client, Error, TranscriptionOptions, TranscriptionUpdate};
use std::time::Duration;
use tokio::io::AsyncReadExt;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = tokio::fs::File::open("utterance.pcm").await?;
    let source = stream::try_unfold(file, |mut file| async move {
        let mut data = vec![0; 3200];
        let count = file.read(&mut data).await.map_err(Error::input)?;
        if count == 0 {
            return Ok(None);
        }
        data.truncate(count);
        Ok(Some((Bytes::from(data), file)))
    });
    let client = Client::builder().build()?;
    let mut transcript = client.stt().stream(
        source,
        TranscriptionOptions::new("en").timeout(Some(Duration::from_secs(120))),
    )?;
    let result = async {
        while let Some(update) = transcript.next().await {
            match update? {
                TranscriptionUpdate::Delta { text, .. } => println!("delta: {text}"),
                TranscriptionUpdate::Partial { text, .. } => println!("partial: {text}"),
                TranscriptionUpdate::Final { text, language, .. } => {
                    println!("final ({language}): {text}")
                }
                _ => {}
            }
        }
        Ok::<(), Error>(())
    }
    .await;
    client.close().await;
    result?;
    Ok(())
}
```

Run `cargo run`. Each partial update replaces the **complete current
transcript**; do not append snapshots. A final update confirms successful
completion and may be empty for silence. Errors do not turn partials into finals.

The SDK converts supported input formats to 16 kHz mono. Stereo must be
interleaved. WAV headers, MP3, and mu-law input are not accepted. Chunks may split
sample frames, but an incomplete final frame fails the request. The SDK does not
provide microphone capture, automatic end-of-speech detection, word timings, or
diarization. Recognition is not retried automatically.

The first poll starts network work and the overall timeout. Audio sources must
yield without blocking Tokio; use `Error::input(error)` for source failures.
Dropping the transcript or calling `transcript.cancel()` requests cancellation;
`transcript.close().await` also waits for cleanup. Closing the client cancels all
its operations. Connection, acceptance, and completion limits still apply when
the overall timeout is disabled.

## Compatibility

Releases list every breaking change under **⚠ BREAKING CHANGES** in the
changelog, with migration steps: a removed or renamed name, a changed
signature or return type, a changed error, or different behavior. The
additions below are not breaking changes. Write code that accepts them:

- Types marked `#[non_exhaustive]` can gain fields or variants. Build them with
  their constructors or builders, end struct patterns with `..`, and give a
  `match` on an enum a wildcard arm.
- Structs, enums and builders can gain methods.

Traits you implement, `ConversationSource`, `ConversationOutput` and
`ConversationPlayback`, gain only methods with a default implementation.

Adding a field or variant to a public type without `#[non_exhaustive]` is a
breaking change, and the changelog lists it with migration steps.

## Help and licenses

See the [examples](https://github.com/rimelabs/rime-sdk/tree/main/rust/examples)
for streaming text and transcription. Visit [Rime documentation](https://docs.rime.ai/)
for service information, or report SDK issues on
[GitHub](https://github.com/rimelabs/rime-sdk/issues). Use `error.kind()` to check
categories such as `ErrorKind::Timeout`, and `error.request_id()` to identify a
request. Include the SDK version and request ID when reporting a failure; omit API keys.

SDK code uses the [MIT license](https://github.com/rimelabs/rime-sdk/blob/main/rust/LICENSE).
Prism adaptations retain Apache-2.0 attribution in `NOTICE-PRISM` and `LICENSE-PRISM`.

## Prism realtime

`Error::status_code()` returns the refused HTTP upgrade status as `Option<u16>`.
`Error::close_code()` returns a received WebSocket close code as `Option<u16>`.
`Error::retry_after()` returns the server's requested delay as `Option<Duration>`.
Missing values are `None`; `Some(Duration::ZERO)` is a valid delay. An absent
close frame or empty close frame has no close code. Invalid, duplicate, or
unrepresentable `Retry-After` values are ignored. HTTP dates use the client clock,
with past dates becoming zero. These methods require a release with structured
connection diagnostics. The SDK does not retry
startup automatically, and this metadata does not make request replay safe.

`Error::server_kind()` returns the structured service reason, such as
`insufficient_credits` or `billing_inactive`, when supplied. HTTP 401 returns
`ErrorKind::Authentication`, 402 returns `ErrorKind::Billing`, and 403 returns
`ErrorKind::Permission`. A gRPC permission refusal with `insufficient_credits`
also returns `ErrorKind::Billing`.

If Prism refuses the connection with HTTP 429, `realtime().connect()` returns
`ErrorKind::ResourceLimit`. HTTP 503 returns `ErrorKind::Unavailable`.
Handshake errors include the HTTP status, the server request ID when supplied,
and a short server explanation when available. The WebSocket transport retains
only body bytes received with the headers. Incomplete, chunked, or invalid error
bodies use a default message. Bodies of 1024 bytes or more also use the default
message. The SDK does not retry the connection automatically.

Prism is available from `0.1.0-alpha.9`.

When you upgrade from alpha.9, `info()` returns an owned `SessionInfo` snapshot.
Store it before borrowing its fields.

Every public struct with public fields, and every public enum, is
`#[non_exhaustive]`, so later fields and variants do not break your code. This
includes `RealtimeEvent`'s variants with named fields and the structs the SDK
returns (`SessionEvent`, `SessionInfo`, `RealtimeFault`, `RealtimeIdleTimeout`,
`ReviewRequest`, `ResponseUsage`, and `ResponseTruncation`). `InputReady`
and `Fault(..)` are unchanged; `Fault` wraps the non-exhaustive `RealtimeFault`. Match them with `..`, for example
`RealtimeEvent::SpeechStopped { end_reason, .. }`. To build values in tests, use
the constructors and set optional fields afterwards:

```rust
use rimelabs_sdk::{RealtimeEvent, SessionEvent, SessionInfo};

let mut event = SessionEvent::new(
    "session",
    "event",
    RealtimeEvent::speech_stopped("item", 1200)
        .with_end_reason("semantic")
        .with_end_of_turn_min_silence_ms(300),
);
event.server_time_ms = Some(1_763_380_000_000);
let mut info = SessionInfo::new("session");
info.voice = "aurora".into();
```

`RealtimeEvent` has constructors for the speech, transcript, and playback report
events, and each listed struct has a `new` constructor. Events that hold response, output, tool, or delegation references come only from a
session. Migration: replace struct literals of these types with the
constructors, and add `..` to patterns that list every field.

Types you build for requests have constructors too, and optional settings have
`with_` setters:

| Type | Build it with |
| --- | --- |
| `AudioChunk` | `AudioChunk::new(data, PcmFormat::default())` |
| `PcmFormat` | `PcmFormat::new(24_000, 1)`, `PcmFormat::default()`, or `PcmFormat::mulaw()` |
| `PronunciationEntry` | `PronunciationEntry::new(spelling, pronunciation)` |
| `ToolDefinition` | `ToolDefinition::new(name, description, schema)`, then `.with_prism_filler(..)` |
| `TurnDetection`, `TurnDetectionUpdate` | `::default()`, then `.with_interrupt_min_words(2)` and similar |
| `RealtimeTimeouts` | `RealtimeTimeouts::default().with_ready(duration)` and similar |
| `ClientDelegation` | `ClientDelegation::default()`, then `.with_timeout_ms(60_000)` and `.with_filler(..)` |
| `Delegation` | `Delegation::Client(settings)`, or pass a `ClientDelegation` where a `Delegation` goes |
| `HistoryItem` | `HistoryItem::message(role, text)`, `function_call(..)`, `function_result(..)`, then `.with_id(id)` |
| `PlaybackReport` | `PlaybackReport::interrupted(output, ms)`, then `.with_audio_transcript(words)`, or `PlaybackReport::finished(response, played, tail)` |

Results you may want in tests have constructors as well: `TranscriptionUpdate::partial`,
`delta` and `final_result`, `Transcription::new`, `WordTimestamp::new`,
`TimestampStatus::new`, `TimestampResult::new` and `ReviewSettings::new`. Enums
such as `PrismFiller`, `Truncation`, `ReviewDecision`, `HistoryRole` and
`TranscriptionMode` are built as before, but a `match` on them needs a wildcard
arm. Patterns on `TranscriptionUpdate`, `HistoryItem` and `PlaybackReport`
variants need `..`.
Service faults now have
`ErrorKind::Realtime`; reserve `ErrorKind::Stream` handling for connection and
protocol failures. Check a fault's `scope` to see whether the session ended.

```rust,no_run
use futures_util::StreamExt;
use rimelabs_sdk::{Client, realtime::{RealtimeConnectOptions, RealtimeEvent}};

# async fn example() -> Result<(), Box<dyn std::error::Error>> {
let client = Client::builder().build()?;
let session = client.realtime().connect(RealtimeConnectOptions::default()).await?;
let mut events = session.events()?;
let reader = tokio::spawn(async move {
    while let Some(event) = events.next().await {
        match event?.payload {
            RealtimeEvent::TextDelta { delta, .. } => print!("{delta}"),
            RealtimeEvent::ResponseEnded { .. } => break,
            _ => {},
        }
    }
    Ok::<_, rimelabs_sdk::Error>(())
});
let reply = session.send_text("Hello").await;
if reply.is_err() { session.close().await; }
let received = reader.await?;
client.close().await;
reply?;
received?;
# Ok(()) }
```

`RealtimeSession` owns authentication, initialization, request matching, events,
audio conversion, and cleanup. Prism defaults to
`wss://prism.api.rime.ai/v1/realtime`. TTS model, voice, endpoint, and timeout
settings do not apply. Use `RealtimeConnectOptions` builders to select a voice,
language, instructions, tools, interruption, turn detection, and timeouts. Plain `ws://`
is permitted only for localhost. Connection, admission, and request timeouts
default to 10, 30, and 10 seconds.

`TurnDetection` accepts `low`, `medium`, `high`, or `auto` eagerness and a silence
limit of 1000 to 10000 milliseconds. `PrismFiller` selects no speech, fixed text,
or generated speech while a tool runs. Filler text and instructions must be
nonblank and have at most 500 Unicode scalar values. Omit these settings to use
server defaults. `session.info()` returns the effective settings that Prism
published.

### Choose a language

`language` sets the language Prism speaks and expects to hear. Prism speaks
three:

| `language` | Language | Default voice |
| --- | --- | --- |
| `"en"` (default) | English | `aurora` |
| `"es"` | Spanish | `rosalie` |
| `"de"` | German | `lina` |

```rust,no_run
use rimelabs_sdk::{Client, Error, RealtimeConnectOptions};

async fn connect_in_spanish(client: &Client) -> Result<(), Error> {
    let session = client
        .realtime()
        .connect(RealtimeConnectOptions::default().language("es"))
        .await?;
    println!("{:?}", session.info().language); // Some("es")
    Ok(())
}
```

Prism takes other forms of these tags, such as `"es-MX"`, and
`SessionInfo::language` reports the language it chose. Without a voice, the
session uses that language's default voice. The language is fixed once the
session starts, so `RealtimeUpdateOptions` has no `language`; open a new
session to change it. Prism refuses a language it does not speak with an error
whose `realtime_fault()` code is `invalid_language`. Older Prism releases refuse
`language` with `invalid_client_event`, and leave `SessionInfo::language` as
`None`.

### Client-ended turns

With `client_ends_turns(true)`, Prism detects no turns. Your application starts
and ends each user turn, for example with a push-to-talk button, and asks for
each reply itself.

```rust,no_run
use rimelabs_sdk::{Client, realtime::RealtimeConnectOptions};

# async fn example() -> Result<(), Box<dyn std::error::Error>> {
let client = Client::builder().build()?;
let options = RealtimeConnectOptions::default().client_ends_turns(true);
let session = client.realtime().connect(options).await?;
session.start_turn().await?; // The button goes down.
// Send the caller's audio with session.send_audio, as usual.
session.end_turn().await?; // The button goes up.
let reply = session.reply_to_turns().await?;
# let _ = reply;
# Ok(())
# }
```

- `start_turn` starts the turn. Audio sent before it is not part of the turn.
  Prism announces the turn with `SpeechStarted` and cuts off any reply, so stop
  playback and report what the caller heard, as for any interruption.
  `ConversationRunner` does this for you.
- `end_turn` ends the turn at the audio sent so far and returns once Prism
  commits it. Prism does not reply on its own. A turn longer than 55 s keeps
  its last 55 s.
- `reply_to_turns` asks for the reply. It answers every turn ended since the
  last reply. It first waits until the last reply has ended and finished
  playing, for at most the `ready` timeout, then returns `ErrorKind::Timeout`.
  Each call asks for a reply, so two calls get two replies.
  `reply_to_turns_with_options` adds labels for this reply.
- Without `start_turn`, the turn is the audio since the last `end_turn` or
  `clear_audio`. Prism does not announce it, send transcript deltas for it, or
  stop a reply. Stop a reply yourself with `cancel` and `report_playback`.

If Prism refuses the turn, `end_turn` returns an error whose
`realtime_fault()` names the code. A press under 100 ms is refused with
`input_audio_buffer_commit_empty`: nothing is committed, so don't ask for a
reply. `start_turn` gets no acknowledgment.

The setting is fixed for the session. With it, `connect` returns
`ErrorKind::Input` for `turn_detection` or `interrupt_on_speech(false)`, and
`update` returns it for any `turn_detection` or `interrupt_on_speech`.
`session.info().client_ends_turns` is `true` once Prism confirms it, and
`interrupt_on_speech` is `false`, because speech alone interrupts nothing.
`end_turn` also works without this setting: it ends the turn under way and
returns once sent, and Prism replies as usual.

### Update session settings

```rust,no_run
use rimelabs_sdk::{Error, RealtimeSession, RealtimeUpdateOptions, ToolDefinition};

async fn switch_to_billing(
    session: &RealtimeSession,
    refund_tool: ToolDefinition,
) -> Result<(), Error> {
    let info = session.update(
        RealtimeUpdateOptions::default()
            .instructions("Handle billing. Use only the supplied tools.")
            .tools(vec![refund_tool]),
    ).await?;
    println!("{:?}", info.settings_revision);
    Ok(())
}
```

`RealtimeUpdateOptions` has `instructions`, `tools`, `voice`,
`interrupt_on_speech`, `silence_prompts`, and `silence_prompts_off` builders.
Call only the builders for settings to change.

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

`SessionInfo`, `RealtimeEvent::ResponseStarted`, and
`RealtimeEvent::ResponseEnded` expose `settings_revision` as `Option<u64>`.
It is `None` when the server does not publish it. Users do not need to manage it.
Use each reply's revision to identify its settings.

The conversation runner captures each reply's interruption setting when the
reply is announced. It keeps that setting while a physical playback receipt is
pending, even if generation has ended or the session settings change. The
session retains at most 128 interruption policy changes; updates that keep the
same policy do not consume history. A reply that refers to an evicted policy
ends the session with `ErrorKind::ResourceLimit`, rather than guessing its policy.

If an interruption setting changes without a published revision, later reply
revisions can be ambiguous. The SDK preserves earlier known settings and fails
with a resource limit error for an ambiguous reply. A later acknowledgment with
a revision establishes a new known setting. Replies without a revision use the
current acknowledged setting.

`session.info()` returns an owned `SessionInfo` snapshot. All cloned session
handles read the latest acknowledged settings.
`request_id` is sent as the upgrade's `x-request-id`. It must be nonblank
printable ASCII, or `connect` returns an input error. Prism replaces IDs longer
than 128 characters. A gateway can replace shorter IDs too. `info().request_id`
reports the ID Prism actually used.
Include it when you report a problem; an event's or fault's `request_id` names
the SDK request that caused it instead. `response_metadata` labels every reply, such as
`{"step": "3"}`: up to 16 strings, keys up to 64 characters and values up to 512,
no key starting with `prism_`. Prism refuses labels that break these rules with a
realtime fault whose code is `invalid_session`. `set_response_metadata` replaces these labels. `ResponseStarted`'s `metadata`
carries them, and its `input_item_ids` names the user items a reply answers.
`ResponseInstructionSaved.item_id` names a saved nudge instruction. It follows
`ResponseStarted`; pass the ID to `delete_item` after the reply ends to remove
the instruction from later history. This SDK event has an empty `event_id`.
Use `ReplyOptions::metadata(labels)` to label one proactive reply. For a typed
reply or tool continuation, use `send_text_with_options` or
`continue_reply_with_options` with `ReplyRequestOptions::default().metadata(labels)`.
Prism applies request labels over matching session labels. The SDK adds its
`prism_` fields; caller keys cannot use that prefix. Existing methods keep
their request shape, and replies to speech use session labels.

| Session method | Behavior |
| --- | --- |
| `update` | Apply supplied settings and return acknowledged `SessionInfo`. |
| `send_text` | Wait for admission, add a typed turn, and return its response reference. |
| `send_text_with_options` | Send a typed turn with labels for this reply. |
| `add_message` | Add user or assistant history without a reply. |
| `request_reply` | Request a proactive reply, with optional instructions, words to say, or a recorded tool call. See [Say a line in a reply](#say-a-line-in-a-reply). |
| `submit_tool_result` | Record an application result. The same result can be submitted again; a changed result fails. |
| `answer_delegation` | Send your expert's advice for a delegation; see [Client delegation](#client-delegation). |
| `continue_reply` | Wait for the latest tool response and all its results, then request continuation. |
| `continue_reply_with_options` | Continue a tool round with labels for this reply. |
| `hold_response` | Hold response metadata until the guard is dropped. |
| `cancel` | Cancel a retained response. |
| `set_response_metadata` | Replace the labels for later replies once Prism confirms. |
| `send_audio` / `clear_audio` | Send input audio or clear the input buffer. |
| `start_turn` / `end_turn` | Start or end the user's turn; see [Client-ended turns](#client-ended-turns). |
| `reply_to_turns` | Ask for the reply to the turns you ended, with `client_ends_turns`. |
| `reply_to_turns_with_options` | Ask for that reply with labels for this reply. |
| `report_playback` | Report measured device playback completion or interruption. |
| `events` | Take the single owned `Stream<Item = Result<SessionEvent, Error>>`. |
| `close` | Stop the session and wait for cleanup. |

Prism enforces text and history limits against its model context window. The SDK
returns server refusals without its own 4,000-character cap. Audio chunks
contain complete PCM16 frames and at most 192000 bytes. Input supports mono or
stereo at 8, 16, 24, or 48 kHz. The session sends mono 16 kHz PCM and receives
mono 24 kHz PCM. Clear audio to reset the streaming converter. A change of input
format also resets it. A mu-law session sends and receives 8 kHz mu-law
instead; see [Mu-law audio](#mu-law-audio).

Session handles can be cloned. Dropping the last handle requests cleanup.
Explicit `close().await` confirms cleanup. Closing the parent client stops its
sessions. Dropping an operation future prevents submission if possible. After
submission, the worker keeps acknowledgment matching. It cancels a reply that
is accepted after its caller stops waiting. A write or acknowledgment with an
unknown outcome closes the session. The SDK does not reconnect or replay it.
The SDK retries turn admission only after an explicit busy refusal and a new
readiness event.

Voice and session instructions must be nonblank at connection setup. Updates accept empty strings. The SDK imposes
no length cap on these settings, consistent with the shared Prism schema and
the Python and TypeScript SDKs. This does not guarantee that the service accepts
every value.

Dropping an active audio submission closes the session. Dropping queued audio
sends nothing and permits other operations to continue. Terminal failures take
precedence over queued events and remain available from later session operations.
The event stream yields the terminal error once, then ends. Normal closure drains
the remaining queued events and ends without an error.

Use `hold_response(&response).await` when delayed work needs response metadata.
Keep the returned `ResponseHold` guard until work is complete. `Drop` releases it.
Dropping a guard is safe after closure and does not keep the last session handle alive.
Holds send no protocol messages and retain no audio. Multiple holds on one response
share one protected slot. Release does not wait for space in the command queue.

```rust,no_run
use rimelabs_sdk::realtime::{RealtimeSession, ReplyOptions, ToolCallRef};

async fn submit_and_report(
    session: &RealtimeSession,
    call: ToolCallRef,
) -> Result<(), rimelabs_sdk::Error> {
    let hold = session.hold_response(call.response()).await?;
    session.submit_tool_result(&call, "done").await?;
    session.request_reply(ReplyOptions::default().tool_call(call)).await?;
    drop(hold);
    Ok(())
}
```

Active generation, unresolved tool results, holds, and pending SDK operations
protect their response. When the ordinary limit is exceeded, the session evicts
the oldest ordinary response, even if an older response is protected. Ending the
last protection makes the response eligible for eviction. A hold does not make a
superseded tool continuation valid. The conversation runner holds delayed playback
references until reporting ends; its queue limits and playback order still apply.

The session also keeps the last 128 evicted completed response IDs, without
response metadata or audio. Duplicate completions for these IDs or retained
completed responses are ignored. Duplicates do not extend the ID history.
A completion with no retained response or remembered ID fails the session with
`ErrorKind::Stream`, including an ID that has expired from this history.
Remembering an evicted ID does not restore its reference. A new response cannot
reuse an ID still in this history.

A local hold or operation that needs a new protected slot fails with `ErrorKind::ResourceLimit`
when all 128 slots are in use. The session stays usable. Incoming work that exceeds
the protected limit fails the session with `ErrorKind::ResourceLimit`. It never evicts a protected
owner. Cancelled hold acquisition releases an undelivered hold.

There are at most 128 pending requests, 128 ordinary responses, 128 protected
responses, 128 tools or outputs per response, and 256 queued events. Incoming messages are limited to
1 MiB. An expired reference fails with `ErrorKind::Input`. A full event queue
fails with `ErrorKind::ResourceLimit`; consume events during requests. Known
malformed events fail the session. Unknown events and fields are ignored;
unknown server enum values are reported as `unknown`. Service faults use
`ErrorKind::Realtime` and retain code, scope, owners, and correlation details
through `Error::realtime_fault()`. A refusal can leave the session usable;
a fault with session scope ends it. Connection and protocol failures use
`ErrorKind::Stream` and have no realtime fault.

`RealtimeFault::retryable()` reports whether the same request, unchanged, may
succeed on another attempt. Call it on the fault in `RealtimeEvent::Fault` or
the fault returned by `Error::realtime_fault()`. The SDK derives this value from
the code; Prism does not send a retry flag.

| Error code | `retryable()` |
| --- | --- |
| `capacity_exceeded` | `true` |
| `unavailable` | `true` |
| `response_timeout` | `true` |
| `context_length_exceeded` | `false` |
| All other codes, including unknown codes | `false` |

The application chooses the delay, attempt limit, and recovery operation.
`retryable()` does not start a retry or describe a local `ErrorKind::Timeout`.
It does not prove that no output or side effect occurred. The SDK's existing
readiness retries have separate rules: `typed_turn_busy`, for example, returns
`false` here but permits another attempt after a new readiness event.

For example, Prism can accept a user's question and then report
`capacity_exceeded`. `send_text()` has already returned a `ResponseRef`; the
failure arrives through `RealtimeEvent::Fault`. Wait for
`RealtimeEvent::ResponseEnded`, then apply the application's retry policy. If
the question is already in history, use `request_reply()` to ask for another
reply when appropriate. Repeating `send_text()` can add the question twice.
A `response_timeout` can follow partial text or audio, which the application
must handle before another attempt.

For `context_length_exceeded`, the server message contains token counts.
Unchanged attempts will fail until the conversation is shorter. Start a new
session with shorter context. Use the history deletion method to remove items before retrying.

### Client delegation

Prism `20261216` is the first release that takes client delegation; older
releases refuse the setting, so the SDK sends it only when you set it.

With client delegation, Prism offers the model a tool of its own,
`call_expert`, for requests that need more than it knows. Your code asks your
expert, such as a stronger model or your own agent, and sends back its advice.
Prism keeps the call and its result itself: you send no continuation, and
Prism tells the caller the advice in a reply of its own.

```rust,no_run
use futures_util::StreamExt;
use rimelabs_sdk::{
    Client, ClientDelegation, Error, HistoryItem, RealtimeConnectOptions, RealtimeEvent,
};
# async fn ask_my_expert(_history: Vec<HistoryItem>) -> String { String::new() }

async fn delegate(client: &Client) -> Result<(), Error> {
    let options = RealtimeConnectOptions::default()
        .delegation(ClientDelegation::default().with_timeout_ms(60_000));
    let session = client.realtime().connect(options).await?;
    let mut events = session.events()?;
    while let Some(event) = events.next().await {
        match event?.payload {
            RealtimeEvent::DelegationStarted { delegation, .. } => {
                let session = session.clone();
                tokio::spawn(async move {
                    let advice = ask_my_expert(session.get_history().await?).await; // your expert
                    let output = serde_json::json!({"answer": advice}).to_string();
                    session.answer_delegation(&delegation, output).await
                });
            }
            RealtimeEvent::DelegationEnded { status, answer, .. } => {
                println!("{status} {answer:?}")
            }
            _ => {}
        }
    }
    Ok(())
}
```

1. Turn it on with `RealtimeConnectOptions::delegation` when you connect. Only
   connect can turn it on; `RealtimeUpdateOptions::delegation` later changes the
   timeout and filler for later calls.
2. Each call arrives as `RealtimeEvent::DelegationStarted`. The call carries no
   question: give your expert the conversation, from `get_history()` or your
   own transcript. `expert` names the expert the model chose, if any. Answer
   from a spawned task, so the event consumer keeps reading.
3. Answer with `answer_delegation(&delegation, output)`. `output` is the advice
   as text, `{"answer": "..."}`, or `{"status": "failed"}` when the expert has
   none. The same answer again sends nothing; a different one returns
   `ErrorKind::Input`.
4. `RealtimeEvent::DelegationEnded` says how it ended: `completed` with the
   `answer`, `failed`, or `cancelled` when you deleted the call while it
   waited. A status this SDK does not know reads as `unknown`.

Prism waits `timeout_ms` for each answer, 120,000 ms by default, from 1,000 to
300,000. After it the delegation ends `failed`, no reply reports it, and Prism
refuses later advice with an error whose `realtime_fault()` code is `conflict`.
`DelegationFiller` sets what the caller hears when a reply calls `call_expert`
before saying anything: `Default`, the model's trained line such as "Let me
check on that."; `Text` with your line; or `None`.

`SessionInfo::delegation` shows the settings Prism confirmed, or `None` when
the session does not delegate. `Delegation` is non-exhaustive, so match it with
a fallback arm:

```rust
# use rimelabs_sdk::{Delegation, SessionInfo};
fn delegation_timeout_ms(info: &SessionInfo) -> Option<u32> {
    match &info.delegation {
        Some(Delegation::Client(settings)) => settings.timeout_ms,
        _ => None,
    }
}
```

### Context terms and custom lexicon

Needs a Prism release that takes these fields. Older releases refuse them, so
the SDK sends each only when you set it.

```rust,no_run
use rimelabs_sdk::{
    Client, Error, PronunciationEntry, RealtimeConnectOptions, RealtimeUpdateOptions,
};

async fn connect_with_names(client: &Client) -> Result<(), Error> {
    let session = client
        .realtime()
        .connect(
            RealtimeConnectOptions::default()
                .context_terms(vec!["Skyvale".into(), "Doctor Chen".into()])
                .custom_lexicon(vec![PronunciationEntry::new(
                    "kubectl",
                    r#"" k u b . k @ n . % t r\ oU l"#,
                )]),
        )
        .await?;
    let info = session
        .update(RealtimeUpdateOptions::default().context_terms(vec!["Velkora".into()]))
        .await?;
    println!("{:?}", info.context_terms);
    Ok(())
}
```

`context_terms` are words and phrases speech-to-text favors in the caller's
turns, under the rules of STT's `context_terms`: joined with `", "`, they take at
most 1024 bytes. `custom_lexicon` says how replies pronounce a word or phrase,
as Coda's custom lexicon takes it: at most 500 entries with X-SAMPA
pronunciations. Prism checks these rules. A refusal returns an error whose
`realtime_fault()` code is `invalid_client_event` for a limit, or
`invalid_session` for an ill-formed pronunciation or one the deployment cannot
say, and the update changes nothing.

A supplied list replaces the whole list; an empty one clears it.
`SessionInfo::context_terms` and `SessionInfo::custom_lexicon` are the lists
Prism confirmed, or `None` on a server that does not publish them.

### Barge-in opener and empty reply

Needs a Prism release that takes these fields. Older releases refuse them with
`invalid_client_event`, so the SDK sends each only when you set it.

Prism adds two lines of its own to a spoken reply. After the caller cuts a reply
off, the next one opens with a short line such as "Hmm.". When the model writes
nothing and calls no tool, the reply says a line such as "Sorry, could you say
that again?". `barge_in_opener` and `empty_reply` choose each line:

- `AddedLineSetting::Auto`: Prism's line, in the session's language. The default.
- `AddedLineSetting::Text(line)`: this line, said as given. Nonblank, at most
  500 Unicode scalar values.
- `AddedLineSetting::None`: no line. A reply with nothing to say then completes
  with empty text and no audio; after a barge-in it says only the opener.

```rust,no_run
use rimelabs_sdk::{
    AddedLineSetting, Client, Error, RealtimeConnectOptions, RealtimeUpdateOptions,
};

async fn connect_with_lines(client: &Client) -> Result<(), Error> {
    let session = client
        .realtime()
        .connect(
            RealtimeConnectOptions::default()
                .barge_in_opener(AddedLineSetting::Text("Sorry, go ahead.".into()))
                .empty_reply(AddedLineSetting::None),
        )
        .await?;
    let info = session
        .update(RealtimeUpdateOptions::default().empty_reply(AddedLineSetting::Auto))
        .await?;
    println!("{:?} {:?}", info.barge_in_opener, info.empty_reply);
    Ok(())
}
```

Any update can change either line; a reply keeps the settings in force when it
starts. `SessionInfo::barge_in_opener` and `SessionInfo::empty_reply` are the
lines Prism confirmed, `Auto` from a server that does not publish them, and
`Unknown` for a type this SDK release does not know, which cannot be sent.

### Mu-law audio

`audio_format(RealtimeAudioFormat::Mulaw)` opens a session that takes and
returns 8 kHz mono G.711 mu-law. Prism `20261216` is the first release that
takes `audio/PCMU`; older releases refuse it. The SDK
sends and returns mu-law as is: send chunks in `PcmFormat::mulaw()`, and
`AudioDelta` chunks arrive in that format. It does not convert between PCM16 and
mu-law, so `send_audio` refuses a chunk in the other format with
`ErrorKind::AudioFormat`. The format is fixed for the session; the default is
`RealtimeAudioFormat::Pcm16`. `SessionInfo::input_audio_format` and
`output_audio_format` are what Prism confirmed, `Pcm16` from a server that does
not publish them.

```rust,no_run
use rimelabs_sdk::{
    AudioChunk, Client, Error, PcmFormat, RealtimeAudioFormat, RealtimeConnectOptions,
};

async fn answer_call(client: &Client, caller_audio: Vec<u8>) -> Result<(), Error> {
    let options = RealtimeConnectOptions::default().audio_format(RealtimeAudioFormat::Mulaw);
    let session = client.realtime().connect(options).await?;
    session
        .send_audio(AudioChunk::new(caller_audio, PcmFormat::mulaw()))
        .await?;
    Ok(())
}
```

### Conversation runner and examples

`ConversationRunner::new(session, source, playback)` accepts application-owned
`ConversationSource` and `ConversationPlayback` adapters. The runner consumes
events, sends capture audio, preserves playback order, cuts interrupted audio,
rejects late audio, and reports device measurements. It cancels dependent
responses that arrive after interruption. Applications execute tools separately.
The event callback must return without blocking. Do not consume session events
or send playback reports elsewhere while the runner runs.

Each playback output has an independent receipt. Completion must report actual
played milliseconds, including partial playback after interruption. Receiving
or queueing PCM does not confirm playback. `interrupt` discards the selected
outputs as a batch, then resumes the remaining queue in order. `stop` confirms
that all playback has stopped and keeps application resources open. Adapter
futures must finish cancellation cleanup. The runner cancels the stop token
after five seconds and waits for adapter cleanup before returning. This is a
cooperative deadline, not a hard limit on cleanup. An adapter that ignores
cancellation can prevent cleanup from finishing. The runner
stops at source EOF, session closure, failure, or cancellation. Dropping its run
future requests shutdown through its owned task.

The owned task retains the adapter handles while it confirms playback stop and
closes the session. Keep the Tokio runtime alive until cleanup finishes. To wait
for confirmation, keep the `run` future and cancel its token, then await that
future. Dropping the future requests cleanup but does not itself wait for it.
The application retains ownership of device resources through its adapter handles.

The runner starts `completion(&self)` when an output opens. Its shared `Arc`
handle permits `write`, `end`, playback interruption, and stop while that receipt
is pending. Adapters must not hold a lock across the completion wait if those
operations need that lock. The runner serializes `open`, `interrupt`, and `stop`.

```sh
cargo run --example realtime_typed
cargo run --example realtime_greeting
cargo run --example realtime_recorded -- utterance.pcm
cargo run --example realtime_tools
cargo run --example realtime_live -- 127.0.0.1:8766
```

The live example connects to an application-owned audio bridge. It has no device
library dependency. The bridge uses newline-delimited JSON on local TCP, with
at most 1 MiB per line. Send `{"type":"audio","data":"BASE64"}` for complete
16 kHz mono PCM16 capture chunks. The example sends `open`, `audio`, and `end`
messages with an opaque output `id`; output audio is 24 kHz mono PCM16. Play
outputs in `open` order. For `interrupt`, discard the outputs in `ids` as one
batch. Send `{"type":"played","id":"ID","played_ms":12.5}` when each output
finishes or is interrupted, using device measurements. Reply to `stop` with
`{"type":"stopped"}` only after all playback stops. Send `{"type":"eof"}` to
end capture, and keep reading until the stop handshake completes. This bridge
protocol belongs to the example, not the SDK.

## Conversation history operations

The Prism server must support history operations. Read history to obtain the
items the next reply would see, in server order. Create messages with user,
assistant, or system roles, past function calls, and function results. Creating
an item does not start a reply or execute a tool. Prism enforces message text
limits. Optional client item IDs have 1 to 32 characters. Tool arguments and
results preserve the supplied strings.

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
let item = session.create_item(HistoryItem::message(HistoryRole::System, "Transferred to billing."), Some("root")).await?;
let items = session.get_history().await?;
session.delete_item(item.item_id()).await?;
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
policy, or an absent value when an older server does not publish it.

```text
session.update(RealtimeUpdateOptions::default().truncation(Truncation::Disabled)).await?;
```

Migration: existing `SessionInfo` struct literals must add `truncation: None`.

## Retained text after interruption

`RealtimeEvent::ItemTruncated` appears in the session event stream and the
conversation runner's `on_event` callback. Playback reporting does not wait for
event consumption. It carries `item_id`, `content_index`, `audio_end_ms`, and
`kept_text`.

`kept_text` contains the text retained in server history. `Some("")` means no words
remain. `None` means unavailable, including older servers and replies still being
generated. The event does not promise a later text update. Without
`audio_transcript`, replies with tool calls retain all words, so this text can
differ from the words heard during playback. The event can arrive after
`ResponseEnded` and does not require a retained response reference. `TextDone` still
reports generated text.

Add the words the caller heard with
`PlaybackReport::interrupted(output, ms).with_audio_transcript(words)`, if your
player knows them; send only words that have played. Prism keeps them, trimmed, as
the reply's text, and ignores them when blank or when `audio_end_ms` is 0. Older
Prism releases refuse a report that carries the field.

In your event handler:

```rust,ignore
if let RealtimeEvent::ItemTruncated { item_id, kept_text: Some(text), .. } = &event.payload {
    println!("Retained text for {item_id}: {text:?}");
}
```

## Response usage and idle sessions

`RealtimeEvent::ResponseUsageRecorded` precedes `ResponseEnded` when Prism
counted the reply's input, output, and total tokens and context window. No
usage event means no count is available. An idle session ends with
`ErrorKind::Timeout`;
`Error::realtime_idle_timeout()` returns the server's idle limit in seconds.
`ResponseUsageRecorded` is an SDK event with an empty `event_id`.

## Greeting and silence prompts

Needs a Prism release that takes these fields. Older releases refuse them, so
the SDK sends each only when you set it.

`.greeting(...)` on `RealtimeConnectOptions` has the assistant speak first.
Without it, Prism waits for the caller. The greeting is fixed at connection.
`SpokenLine::Text` is said as written, after Prism normalizes it, so "$5" is
read as "five dollars". `SpokenLine::Instruction` tells the model what to say.
Use `.interruptible(false)` for a line the caller must hear, such as a recording
notice. Prism answers what the caller says during it once it ends, and the
conversation runner keeps playing it.

`.silence_prompts(...)` has the assistant say the next prompt each time the
caller stays silent for `after_ms`, from 5000 through 60000 milliseconds. Give one
to five prompts. The caller speaking, or a reply that is not a prompt or a tool
continuation, starts them over. With `SilencePromptsThen::End`, Prism ends the
call after the last prompt, so make it a goodbye. The session then fails with `ErrorKind::Timeout`, and
`Error::realtime_idle_timeout()` has `reason` `"silence_prompts"`.
`RealtimeUpdateOptions::silence_prompts(...)` with different prompts replaces them
and starts them over, the same prompts change nothing, and `.silence_prompts_off()`
turns them off. Prism owns the limits: it refuses an `after_ms`, a number of
prompts, or a `then` outside them with `invalid_client_event`, and blank or
overlong text with `invalid_session`. With `client_ends_turns(true)`, Prism
refuses silence prompts and `.interruptible(false)` on the greeting with
`invalid_session`.

`ResponseStarted` has `cause` `"greeting"` or `"silence_prompt"` for these
replies. `session.info()` reports `greeting` and `silence_prompts` as Prism
confirmed them, with `SilencePromptsThen::Unknown` for a `then` that this SDK
release does not recognize. Build `Greeting` and `SilencePrompts` with their
constructors.

```rust,no_run
use rimelabs_sdk::{
    Greeting, RealtimeConnectOptions, SilencePrompts, SilencePromptsThen, SpokenLine,
};

let options = RealtimeConnectOptions::default()
    .greeting(Greeting::new(SpokenLine::Text("This call is recorded.".into())).interruptible(false))
    .silence_prompts(
        SilencePrompts::new(
            15000,
            vec![
                SpokenLine::Instruction("Ask if the caller is still there.".into()),
                SpokenLine::Text("I'll end the call now. Goodbye.".into()),
            ],
        )
        .then(SilencePromptsThen::End),
    );
```

## Say a line in a reply

Needs a Prism release that takes `response.say` and `response.interruptible`.
Older releases refuse them, so the SDK sends each only when you set it.

`ReplyOptions::say(...)` has Prism speak your words without new caller input,
such as a notice before a transfer. `.interruptible(false)` keeps the caller
from cutting the reply off.

```rust,no_run
use rimelabs_sdk::{RealtimeSession, ReplyOptions};

async fn announce_transfer(session: &RealtimeSession) -> Result<(), rimelabs_sdk::Error> {
    let options = ReplyOptions::default()
        .say("I'm transferring you to billing now.")
        .interruptible(false);
    session.request_reply(options).await?;
    Ok(())
}
```

Prism says the words as written, without the model, after normalizing them as
a reply. Set `say` or `instruction`, not both, and don't pair `say` with
`tool_call`, because the model writes a tool's report. These return
`ErrorKind::Input`, and the SDK sends nothing. `interruptible` works with
`instruction` too, or with neither. Set to false, the reply plays to its end,
Prism answers what the caller said once it has played, and the conversation
runner keeps playing it when the caller speaks. With `client_ends_turns(true)`,
Prism refuses it with `invalid_instruction`, because starting a turn cuts any
reply off.

## History excluded from a reply

`RealtimeEvent::ResponseEnded` includes `truncation:
Option<ResponseTruncation>`, with `items_left_out` and optional
`first_kept_item_id`. It exposes `response.prism_truncation` through session
events and conversation callbacks. The count refers to items excluded from this
reply's prompt, not turns or items deleted from history. Already hidden items do
not count. The first ID is None when no item from before this turn was retained.

A None summary means the server reports no exclusions or the information is
unavailable, including older servers or a reply that ended before usage was counted.
It does not change the session's truncation policy.

```rust,ignore
if let RealtimeEvent::ResponseEnded { truncation: Some(summary), .. } = &event.payload {
    println!("Items excluded from prompt: {}", summary.items_left_out);
}
```

Migration: add `truncation: None` to constructed `ResponseEnded` values without a
summary. Add `truncation` or `..` to patterns that list every variant field.

## Additional Prism settings and speech review

Speed, server version, and removal of the 4,000-character text cap work with
image `20261104`. The review hook, interrupt phrases, minimum silence,
cumulative transcripts, and event timestamps need a supporting Prism image. New
settings are omitted unless supplied. A refusal is returned without removing the
requested setting or reconnecting automatically.

Use `.speed(1.1)` on `RealtimeConnectOptions` or `RealtimeUpdateOptions` to set
the speech speed multiplier for subsequent replies. Prism accepts 0.85 through
1.3. `session.info().speed` reports the confirmed value when supplied by the
server. `session.info().version` is an opaque release or commit string.

Use `.reasoning_effort(ReasoningEffort::Low)` on `RealtimeConnectOptions` or
`RealtimeUpdateOptions` to set the model's thinking budget before each reply:
`ReasoningEffort::None`, `Low`, `Medium`, or `Max`. A new session starts at
`ReasoningEffort::None`, and an update without the option keeps the current
value. A change applies from the next reply, and a reply under way keeps its
effort. A model without thinking support accepts every valid effort and ignores
it. In `session.info().reasoning_effort`, `Some(ReasoningEffort::None)` confirms
that thinking is off, `Some(ReasoningEffort::Unknown)` is a value this SDK does not
know, and `Option::None` means the last `session.updated` omitted the field, even
if Prism reported an effort earlier. Prism `20261210` is the first release that
accepts the effort. Don't set the option when connecting to an older Prism
server: sending any effort, `None` included, makes that server reject the update
with `invalid_client_event`.

`TurnDetection` adds `interrupt_min_words`, `interrupt_phrases`,
`acknowledgment_phrases`, and `end_of_turn_min_silence_ms`. All are optional.
`RealtimeUpdateOptions::turn_detection(TurnDetectionUpdate::default().with_interrupt_min_words(2))`
changes the three interrupt settings. Empty phrase lists clear them. Minimum silence
is fixed at connection and must be less than the maximum silence. The server
applies phrase matching and rejects invalid combinations. Active replies retain
their earlier settings.

Leave `end_of_turn_min_silence_ms` as `None` with eagerness `auto` to let Prism
adjust the minimum silence during the call, from 0 through 900 ms. It waits
longer after the caller keeps talking just after Prism ends their turn, and
shorter after several turns without that. Setting a value, including 0, fixes it
for the call. `session.info().end_of_turn_min_silence_ms` is `None` unless you
set it; each `SpeechStopped` event's `end_of_turn_min_silence_ms` reports the
value in force.

`ResponseEnded`'s `reason` is Prism's value as sent. `max_output_tokens` and
`audio_cut` mean a completed reply is shorter than the model's text: the output
limit cut the text, or speech stopped before the text ended and the text,
transcript, and history keep only the words spoken. `review_stopped` and
`review_timeout` end a reviewed reply as `cancelled`. Prism adds new values over
time. Response end reasons and error codes arrive as sent, so handle values you
do not recognize. A status or speech end reason the SDK does not know arrives as
`unknown`.

`SessionEvent.server_time_ms` is the server send time in Unix milliseconds,
when available. It is `None` for synthetic SDK events and old server messages.
`TranscriptDelta.transcript` contains all words so far, when available. Replace
the displayed caption with this value even if it is empty. When it is `None`,
append `delta` as before. Preserve separate captions for separate item IDs.

```rust,no_run
use rimelabs_sdk::{Client, Error, RealtimeConnectOptions, Review, ReviewDecision, ReviewTimeout};

# async fn example(client: &Client) -> Result<(), Error> {
let review = Review::new(|request| async move {
    if request.text.contains("private number") {
        Ok(ReviewDecision::Replace("I cannot share that number.".into()))
    } else {
        Ok(ReviewDecision::Allow)
    }
}).timeout_ms(1000).on_timeout(ReviewTimeout::Stop);
let session = client.realtime().connect(RealtimeConnectOptions::default().review(review)).await?;
// Consume session events and audio as usual.
session.close().await;
# Ok(()) }
```

Review callbacks run concurrently without waiting for the public event consumer.
Up to 128 tasks run at once. Requests can precede `response.created` and contain
raw identifiers, not a retained `ResponseRef`. Callbacks must yield to the async
runtime and support cancellation. The session cancels and joins them on close.
Recently seen review IDs are retained in a bounded cache to suppress duplicates.

`Allow` speaks the proposed chunk. `Replace(text)` speaks the replacement and
ends later chunks. `Stop` suppresses that chunk and later chunks. Earlier chunks
still need their own decisions. Tool calls already emitted are not undone.
The server applies the configured timeout action, which can be `Stop`, `Speak`,
or `Say(text)`. The SDK drops expired callback results and does not retry results
or wait for an acknowledgment. A callback error, panic, or blank replacement
attempts Stop, then fails the session with `ErrorKind::Stream`.

A timeout's `RealtimeFault` has scope `"review"`, `review_id`, and `response_id`.
It does not itself mean the response failed: `Speak` and `Say` can still
complete it. Read `RealtimeEvent::ResponseEnded` for the outcome.

Add `..TurnDetection::default()` to input literals. Build `SessionEvent`,
`SessionInfo`, `RealtimeFault`, and transcript events with their constructors,
as described under the upgrade notes above; struct literals of these types do
not compile because they are non-exhaustive. Consumers that only read these
values need `..` in patterns that do not list every field.
