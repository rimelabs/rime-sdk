"""Run: uv run --project python python/examples/realtime/greeting.py

Prism greets first, checks on the silent caller twice, then hangs up. No microphone needed.
"""

import asyncio
import os
from pathlib import Path

from rimelabs_sdk import Rime
from rimelabs_sdk.realtime import (
    AudioDelta,
    FaultEvent,
    Greeting,
    RealtimeIdleTimeout,
    ResponseStarted,
    RimeRealtimeError,
    SilencePrompts,
    SpokenLine,
    TextDone,
)


async def main() -> None:
    # Two 15 s silences, the prompts, and the greeting fit well within a minute.
    async with (
        asyncio.timeout(60),
        Rime() as client,
        client.realtime.connect(
            endpoint=os.getenv("PRISM_URL"),
            voice=os.getenv("PRISM_VOICE"),
            instructions="You answer calls for Skyvale Dental. Keep replies short.",
            greeting=Greeting(text="Thanks for calling Skyvale Dental. How can I help?"),
            silence_prompts=SilencePrompts(
                after_ms=15000,
                prompts=(
                    SpokenLine(instruction="Ask if the caller is still there."),
                    SpokenLine(text="I'll end the call now. Goodbye."),
                ),
                then="end",
            ),
        ) as session,
    ):
        # Use a small local file to keep the example free of extra dependencies.
        with Path("greeting.pcm").open("wb") as output:  # noqa: ASYNC230
            try:
                async for event in session.events:
                    payload = event.payload
                    if isinstance(payload, ResponseStarted):
                        print(f"[{payload.cause}]", end=" ", flush=True)
                    elif isinstance(payload, TextDone):
                        print(payload.text, flush=True)
                    elif isinstance(payload, AudioDelta):
                        output.write(payload.audio.data)
                    elif isinstance(payload, FaultEvent):
                        raise RimeRealtimeError(payload.error)
            except RealtimeIdleTimeout as ended:
                if ended.reason != "silence_prompts":
                    raise
        print("Prism ended the call. Saved greeting.pcm: mono 24 kHz signed little-endian PCM16.")


if __name__ == "__main__":
    asyncio.run(main())
