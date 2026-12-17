"""The session audio format, PCM16 or mu-law, through the public Prism session."""

import asyncio
import base64
import json
from contextlib import asynccontextmanager
from dataclasses import replace

import grpc
import pytest
from stt_service import RecognitionService
from test_realtime import _VALIDATORS, Peer, accepted_turn

from rimelabs_sdk import PCMFormat, Rime, RimeAudioFormatError, RimeInputError, RimeStreamError
from rimelabs_sdk import realtime as r
from rimelabs_sdk.realtime import _client
from rimelabs_sdk.stt import _policy


def mulaw():
    # Built per test: a library without mu-law refuses it, which should fail only that test.
    return PCMFormat(sample_rate=8000, encoding="mulaw")


class _EchoingPeer(Peer):
    """Confirms the audio formats it was asked for, as Prism does, under the names in
    ``echo``. A name set to None stays out of the view, as with older servers."""

    def __init__(self, **echo):
        self.echo = echo
        super().__init__()

    async def send(self, raw):
        event = json.loads(raw)
        if event["type"] != "session.update" or self.settings is not None:
            return await super().send(raw)
        _VALIDATORS[event["type"]].validate(event)
        self.settings = event["session"]
        view = {"id": "session-1", "voice": "test"}
        for name in ("input_audio_format", "output_audio_format"):
            echoed = self.echo.get(name, self.settings.get(name))
            if echoed is not None:
                view[name] = echoed
        self.emit("session.updated", prism_request_event_id=event["event_id"], session=view)


@asynccontextmanager
async def opened(monkeypatch, peer, **options):
    async def connect(endpoint, **kwargs):
        return peer

    monkeypatch.setattr(_client, "connect", connect)
    async with Rime(api_key="test") as client, client.realtime.connect(**options) as session:
        yield session


async def appended(peer):
    """The decoded audio of every append sent so far, in order."""
    appends = []
    while not peer.sent.empty():
        appends.append(base64.b64decode((await peer.next("input_audio_buffer.append"))["audio"]))
    return appends


async def test_a_mulaw_session_names_audio_pcmu_both_ways(monkeypatch):
    peer = _EchoingPeer()
    async with opened(monkeypatch, peer, audio_format="mulaw") as session:
        assert peer.settings["input_audio_format"] == "audio/PCMU"
        assert peer.settings["output_audio_format"] == "audio/PCMU"
        assert session.info.input_audio_format == "mulaw"
        assert session.info.output_audio_format == "mulaw"


@pytest.mark.parametrize("options", [{}, {"audio_format": "pcm16"}], ids=["omitted", "pcm16"])
async def test_a_pcm16_session_sends_the_request_it_always_sent(monkeypatch, options):
    peer = _EchoingPeer()
    async with opened(monkeypatch, peer, **options) as session:
        assert peer.settings["input_audio_format"] == "pcm16"
        # Prism releases before mu-law refuse output_audio_format.
        assert "output_audio_format" not in peer.settings
        assert session.info.input_audio_format == "pcm16"
        assert session.info.output_audio_format == "pcm16"


@pytest.mark.parametrize(
    "echo",
    [
        pytest.param({"input_audio_format": "pcm16", "output_audio_format": None}, id="no output"),
        pytest.param({"input_audio_format": None, "output_audio_format": None}, id="neither"),
        pytest.param(
            {"input_audio_format": "audio/L16", "output_audio_format": "audio/L16"}, id="audio/L16"
        ),
    ],
)
async def test_older_servers_and_other_pcm16_names_read_as_pcm16(monkeypatch, echo):
    async with opened(monkeypatch, _EchoingPeer(**echo)) as session:
        assert session.info.input_audio_format == "pcm16"
        assert session.info.output_audio_format == "pcm16"


@pytest.mark.parametrize(
    ("size", "appends"),
    [(800, [320, 320, 160]), (640, [320, 320]), (1, [1])],
)
async def test_mulaw_goes_out_unchanged_in_40_ms_appends(monkeypatch, size, appends):
    data = bytes(i % 251 for i in range(size))
    peer = _EchoingPeer()
    async with opened(monkeypatch, peer, audio_format="mulaw") as session:
        await session.send_audio(r.AudioChunk(data=data, format=mulaw()))
        sent = await appended(peer)
    assert [len(chunk) for chunk in sent] == appends
    assert b"".join(sent) == data


def pcm16_chunk():
    return r.AudioChunk(data=b"\x01\x00" * 160)


def mulaw_chunk():
    return r.AudioChunk(data=b"\xff" * 160, format=mulaw())


@pytest.mark.parametrize(
    ("audio_format", "wrong", "right"),
    [
        pytest.param("mulaw", pcm16_chunk, mulaw_chunk, id="PCM16 in a mu-law session"),
        pytest.param("pcm16", mulaw_chunk, pcm16_chunk, id="mu-law in a PCM16 session"),
    ],
)
async def test_audio_in_the_other_format_is_refused_before_sending(
    monkeypatch, audio_format, wrong, right
):
    peer = _EchoingPeer()
    async with opened(monkeypatch, peer, audio_format=audio_format) as session:
        with pytest.raises(RimeAudioFormatError):
            await session.send_audio(wrong())
        assert peer.sent.empty()
        # The refusal leaves the session usable.
        await session.send_audio(right())
        assert await appended(peer) == [right().data]


async def delta_from(monkeypatch, peer, delta, **options):
    """Open a session, answer one typed turn with one audio delta, and return the chunk
    the session's consumer gets for it."""
    async with opened(monkeypatch, peer, **options) as session:
        ref = await accepted_turn(session, peer)
        peer.emit(
            "response.output_item.added",
            response_id=ref.response_id,
            output_index=0,
            item={"id": "msg", "type": "message"},
        )
        peer.emit(
            "response.audio.delta",
            response_id=ref.response_id,
            item_id="msg",
            output_index=0,
            content_index=0,
            delta=base64.b64encode(delta).decode(),
        )
        events = session.events
        try:
            async with asyncio.timeout(1):
                async for event in events:
                    if isinstance(event.payload, r.AudioDelta):
                        return event.payload.audio
        finally:
            await events.aclose()


@pytest.mark.parametrize(
    "delta", [b"\xff", b"\x00\x7f\xff", bytes(range(160))], ids=["1 byte", "3 bytes", "40 ms"]
)
async def test_mulaw_deltas_arrive_as_sent(monkeypatch, delta):
    audio = await delta_from(monkeypatch, _EchoingPeer(), delta, audio_format="mulaw")
    assert audio == r.AudioChunk(data=delta, format=mulaw())


async def test_pcm16_deltas_stay_24_khz_pcm16(monkeypatch):
    delta = b"\x01\x00\xff\x7f"
    audio = await delta_from(monkeypatch, _EchoingPeer(), delta)
    assert audio == r.AudioChunk(data=delta, format=PCMFormat(sample_rate=24000))


async def test_an_odd_pcm16_delta_is_still_a_protocol_error(monkeypatch):
    with pytest.raises(RimeStreamError):
        await delta_from(monkeypatch, _EchoingPeer(), b"\x01\x00\xff")


@pytest.mark.parametrize("audio_format", ["g711_ulaw", "audio/PCMU", "PCM16", None, ["mulaw"]])
async def test_an_unknown_audio_format_fails_before_connection(monkeypatch, audio_format):
    peer = _EchoingPeer()
    with pytest.raises(RimeInputError, match="audio_format"):
        async with opened(monkeypatch, peer, audio_format=audio_format):
            pass
    assert peer.settings is None


def test_mulaw_audio_chunks_hold_any_number_of_bytes():
    assert r.AudioChunk(data=b"\xff", format=mulaw()).data == b"\xff"
    with pytest.raises(RimeAudioFormatError):
        r.AudioChunk(data=b"\xff", format=PCMFormat(sample_rate=8000))


@pytest.mark.parametrize(
    "options",
    [
        pytest.param({"sample_rate": 16000}, id="16 kHz"),
        pytest.param({"sample_rate": 24000}, id="24 kHz"),
        pytest.param({"sample_rate": 8000, "channels": 2}, id="stereo"),
        pytest.param({}, id="default rate"),
    ],
)
def test_mulaw_is_8_khz_mono_only(options):
    with pytest.raises(RimeAudioFormatError):
        PCMFormat(encoding="mulaw", **options)


def test_an_unknown_encoding_is_refused():
    with pytest.raises(RimeAudioFormatError):
        PCMFormat(sample_rate=8000, encoding="alaw")


async def test_speech_to_text_refuses_mulaw_before_sending(monkeypatch):
    read = False

    async def source():
        nonlocal read
        read = True
        yield b"\xff" * 160

    async with RecognitionService() as service:
        monkeypatch.setattr(
            _policy, "POLICY", replace(_policy.POLICY, target=service.target, cleanup_timeout=0.05)
        )
        monkeypatch.setattr(
            grpc.aio,
            "secure_channel",
            lambda target, credentials, **kwargs: grpc.aio.insecure_channel(target, **kwargs),
        )
        async with Rime(api_key="test") as client:
            with pytest.raises(RimeAudioFormatError, match="mu-law"):
                async with client.stt.stream(source(), language="en", input_format=mulaw()):
                    pass
        assert service.calls == []
        assert not read
