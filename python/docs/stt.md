# Speech recognition

## Complete recordings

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

```python
from pathlib import Path
from rimelabs_sdk import Rime, TranscriptionMode

async with Rime() as client:
    result = await client.stt.transcribe(
        Path("utterance.wav").read_bytes(),
        language="en",
        mode=TranscriptionMode.WRITTEN,
        context_terms=["Super-G", "USOC"],
        timeout=120,
    )
    print(result.text, result.language, result.request_id)
```

Run this inside an async function. For large files, use
`await asyncio.to_thread(Path("utterance.wav").read_bytes)` to keep file reads off
the event loop. Cancelling the calling task preserves `asyncio.CancelledError`;
closing the client cancels pending requests with `RimeCancelledError`.

## Streaming recognition

`client.stt.stream` transcribes one utterance from an async source of audio bytes.
The SDK handles the gRPC protocol, authentication, audio conversion, transcript
revisions, backpressure, and cancellation. Your application decides when speech
ends by exhausting the source.

```python
import asyncio
from datetime import timedelta
from pathlib import Path
from rimelabs_sdk import PCMFormat, Rime, TranscriptionMode


async def audio_chunks():
    with Path("utterance.pcm").open("rb") as audio:
        while data := await asyncio.to_thread(audio.read, 3200):
            yield data


async def transcribe():
    async with Rime() as client:
        async with client.stt.stream(
            audio_chunks(),
            language="en",
            input_format=PCMFormat(sample_rate=16000, channels=1),
            mode=TranscriptionMode.WRITTEN,
            context_terms=["Super-G", "USOC"],
            timeout=timedelta(minutes=2),
        ) as transcript:
            async for update in transcript:
                if update.kind == "partial":
                    print("Current transcript:", update.text)
                else:
                    print("Final:", update.text, "Language:", update.language)
            print("Request:", transcript.request_id)
```

Run `asyncio.run(transcribe())` from a script. File reads run off the event loop
using `asyncio.to_thread`, as in the runnable
[example](../examples/stt/stream.py).

## Append-fragment streaming

Choose `output_contract=TranscriptionOutputContract.APPEND_FRAGMENTS` on
`client.stt.stream`. The default is `REVISED_HYPOTHESES`; `transcribe()` does not
accept an output contract. Both streaming modes use gRPC only.

```python
from rimelabs_sdk import TranscriptionOutputContract

text = ""
async with client.stt.stream(
    audio_chunks(), language="en",
    output_contract=TranscriptionOutputContract.APPEND_FRAGMENTS,
) as transcript:
    async for update in transcript:
        if update.kind == "delta":
            text += update.text  # preserve every separator exactly
        elif update.kind == "final":
            assert text == update.text
            print(update.text)
```

`TranscriptionDelta` is a permanent fragment, not a replacement partial. The
server recognizes independent five-second audio windows; fragments after the
first include newline separators. Do not strip, add separators, or drop deltas.
The final text must match their concatenation. Empty speech can produce no
updates before an empty final. A final is delivered only after `done` and an OK
gRPC status, so a connection failure never promotes accumulated fragments to a
successful result.

Append mode suits longer recordings and consumers that cannot revise text. Send
recordings as fast as backpressure permits. It does not enable unlimited-length
streams: the service's 16 MiB audio and 120-second total-call limits still apply.
Split larger recordings into separate streams. Live voice agents usually prefer
revised hypotheses for earlier provisional text and corrections across windows.

## Options

| Option | Meaning |
| --- | --- |
| `language` | Required spoken BCP-47 tag. Passed unchanged to the service; no SDK language allowlist, and the SDK does not yet support automatic language detection. The deployed catalog supports 13 languages (`ar`, `cmn`, `de`, `en`, `es`, `fr`, `hi`, `id`, `it`, `ja`, `ko`, `nl`, `pt`); see the [language table](https://docs.rime.ai/docs/stt/recognition#language). |
| `mode` | `TranscriptionMode.WRITTEN` (default) or `.VERBATIM` (not supported for Indonesian `id`). Formatting intent, not a guarantee of exact tokens. |
| `context_terms` | Sequence of recognition hints, copied unchanged and in order. The service validates terms and prompt budgets. |
| `output_contract` | `TranscriptionOutputContract.REVISED_HYPOTHESES` (default) or `.APPEND_FRAGMENTS`. Streaming only. |
| `input_format` | `PCMFormat`: signed little-endian PCM16 at 8, 16, 24 or 48 kHz, mono or interleaved stereo. Defaults to 16 kHz mono. A mu-law format raises `RimeAudioFormatError`. |
| `timeout` | Optional positive overall timeout as numeric seconds or `datetime.timedelta`. Includes connection time, source pauses and consumer pauses. `None` disables this SDK deadline, but not internal or server deadlines. |

Input contains raw samples, with no WAV header or compressed codec. Chunks may
split sample frames; the SDK carries incomplete bytes into the next chunk. A
truncated final frame raises `RimeAudioFormatError`, without committing the
utterance. Each gRPC audio payload is at most 64 KiB of 16 kHz mono PCM16.

Recognition connects to `stt.api.rime.ai:443` using TLS and the same API key as
the other features. No endpoint configuration is needed.
The existing `model`, `endpoint` and client `timeout` settings remain TTS settings.
There is no STT voice/model selector; the service selects its recognizer.

## Results and completion

`TranscriptionPartial`, `TranscriptionDelta`, and `TranscriptionFinal` are frozen
values, also available from `rimelabs_sdk.stt`. In the default revised-hypotheses
mode, every update contains the complete current `text`.
**Replace the previous transcript. Do not concatenate partials.** Later partials
can change earlier words. `TranscriptionFinal.language` is the canonical language
selected by the service.

The source is not consumed until the server accepts the configuration. Audio
upload and transcript reading run concurrently. Decoding runs every one second
of buffered audio, so a partial is not promised for each audio packet.
Silence can finish successfully with empty final text and no partials.

Exhausting the source half-closes gRPC input. The SDK continues reading and emits
one final result only after a matching `done` and successful gRPC completion.
EOF, an error status, or cancellation cannot turn a partial into a final result.
No audio is automatically replayed after a connection failure.

## Lifetime and limits

Construction is lazy: entering the async context or starting iteration begins
work. Consume each stream with one reader. Context exit cancels unfinished work;
when iterating without a context, explicitly call `await transcript.cancel()` on
early exit. Cancelling a task waiting for an update also cancels its stream.
Client close cancels all its STT, TTS and realtime operations. Cancelling one
stream leaves its siblings running.

The SDK bounds the transcript queue to 16 updates. In revised-hypotheses mode,
each replacement update is limited to 1 MiB of UTF-8 text; sizes are not summed
across revisions. In append-fragments mode, the concatenated text across all
deltas is limited to 1 MiB. The final transcript is also limited to 1 MiB in both
modes. gRPC responses are bounded to 1 MiB plus 64 KiB for the protobuf envelope.
Slow consumers apply backpressure.
Internal connection and acceptance waits are 10 seconds; completion after source
exhaustion is bounded to 120 seconds. The completion timer stops after successful
gRPC completion. The optional overall timeout remains active until the final
result is consumed. Source iterators should honor task cancellation; source
cleanup is attempted for at most two seconds.

Server input-idle, utterance-size, request-duration and model-context limits still
apply. The current wire limit is 16 MiB per utterance; model context can impose a
smaller limit depending on audio and recognition terms. There is no SDK VAD,
server endpointing, word timing, diarization, or file-format detection.

Failures use the shared SDK error hierarchy: caller/input errors, cancellation,
authentication, permission, resource limits, timeouts, transient availability and
protocol failures stay distinct. `request_id` is retained on streams and failures
when the server supplies it. Keep it when reporting a problem.
