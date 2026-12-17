# SPDX-License-Identifier: Apache-2.0
"""Audio format values and stateful conversion to signed PCM16 little-endian mono 16 kHz."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any, Literal

from ._errors import RimeAudioFormatError


@dataclass(frozen=True, kw_only=True)
class PCMFormat:
    """Headerless audio: signed PCM16 little-endian, interleaved when stereo, or mu-law."""

    sample_rate: Literal[8000, 16000, 24000, 48000] = 16000
    """Input frames per second; conversion produces 16 kHz mono."""
    channels: Literal[1, 2] = 1
    """One sample per frame for mono, two interleaved samples for stereo."""
    encoding: Literal["pcm_s16le", "mulaw"] = "pcm_s16le"
    """``pcm_s16le``: signed 16-bit little-endian samples without a file header.
    ``mulaw``: G.711 mu-law, one byte per sample, 8 kHz mono only. Only a realtime
    session opened with ``audio_format="mulaw"`` takes and returns it."""

    def __post_init__(self):
        if (
            type(self.sample_rate) is not int
            or self.sample_rate not in (8000, 16000, 24000, 48000)
            or type(self.channels) is not int
            or self.channels not in (1, 2)
            or self.encoding not in ("pcm_s16le", "mulaw")
        ):
            raise RimeAudioFormatError(
                "Use PCM16 at 8, 16, 24 or 48 kHz, with one or two channels, or 8 kHz mono mu-law"
            )
        if self.encoding == "mulaw" and (self.sample_rate, self.channels) != (8000, 1):
            raise RimeAudioFormatError("Mu-law audio must be 8 kHz mono")


def frame_bytes(format: PCMFormat) -> int:
    """Bytes in one frame: a sample per channel, two bytes each in PCM16 and one in mu-law."""
    return (1 if format.encoding == "mulaw" else 2) * format.channels


class InputConverter:
    """Convert complete PCM16 frames; each operation owns independent resampling state."""

    def __init__(self, format: PCMFormat):
        self.format = format
        self._state: Any = None

    def clone(self) -> InputConverter:
        """Snapshot immutable resampling state before an interruptible send."""
        copy = InputConverter(self.format)
        copy._state = self._state
        return copy

    def process(self, data: bytes) -> bytes:
        import audioop

        if self.format.channels == 2:
            data = audioop.tomono(data, 2, 0.5, 0.5)
        if self.format.sample_rate != 16000:
            data, self._state = audioop.ratecv(
                data, 2, 1, self.format.sample_rate, 16000, self._state
            )
        return data
