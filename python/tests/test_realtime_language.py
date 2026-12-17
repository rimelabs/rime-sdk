"""The session's language is sent only by connect, and the server's resolved tag is kept."""

import asyncio
import copy
import json

import pytest
from jsonschema import Draft7Validator
from test_realtime import _CONTRACT, _VALIDATORS, Peer

from rimelabs_sdk import Rime, RimeInputError
from rimelabs_sdk import realtime as r
from rimelabs_sdk.realtime import _client


def older_server_settings():
    """A validator for session settings as a Prism server without the field reads them."""
    components = copy.deepcopy(_CONTRACT["components"])
    del components["schemas"]["clientSessionSettings"]["properties"]["language"]
    return Draft7Validator(
        {"$ref": "#/components/schemas/clientSessionSettings", "components": components}
    )


class _ResolvingPeer(Peer):
    """Publishes the language each update leaves in force, as Prism does: "es-MX" is "es"."""

    def __init__(self):
        super().__init__()
        self.language = "en"

    async def send(self, raw):
        event = json.loads(raw)
        if event["type"] != "session.update":
            return await super().send(raw)
        _VALIDATORS[event["type"]].validate(event)
        if self.settings is None:
            self.settings = event["session"]
            if "language" in event["session"]:
                self.language = event["session"]["language"].split("-")[0]
        else:
            await self.sent.put(event)
        session = {"id": "session-1", "voice": "test", "language": self.language}
        self.emit("session.updated", prism_request_event_id=event["event_id"], session=session)


class _RefusingPeer(Peer):
    """Refuses the first update the way the given server would."""

    def __init__(self, refuse):
        super().__init__()
        self.refuse = refuse

    async def send(self, raw):
        event = json.loads(raw)
        error = self.refuse(event) if event["type"] == "session.update" else None
        if error is None:
            return await super().send(raw)
        owner = {"event_id": event["event_id"]}
        self.emit("error", error={**error, "scope": "event", "owner": owner})


def _serve(monkeypatch, new_peer):
    """Answer each connection with a fresh peer from new_peer()."""

    async def connect(*args, **kwargs):
        return new_peer()

    monkeypatch.setattr(_client, "connect", connect)


@pytest.mark.parametrize("language", [None, "es", "de-DE"])
async def test_connect_sends_the_language_only_when_given(monkeypatch, language):
    peer = Peer()
    _serve(monkeypatch, lambda: peer)
    async with (
        Rime(api_key="test") as client,
        client.realtime.connect(language=language) as current,
    ):
        if language is None:
            assert "language" not in peer.settings
        else:
            assert peer.settings["language"] == language
        # The test server's session.updated names no language, as servers before the field do.
        assert current.info.language is None


async def test_info_reports_the_language_the_server_resolved(monkeypatch):
    peer = _ResolvingPeer()
    _serve(monkeypatch, lambda: peer)
    async with (
        Rime(api_key="test") as client,
        client.realtime.connect(language="es-MX") as current,
    ):
        assert peer.settings["language"] == "es-MX"
        assert current.info.language == "es"
        # The first update fixes the language, so a later update leaves it out.
        info = await asyncio.wait_for(current.update(instructions="Billing"), 1)
        update = await peer.next("session.update")
        assert "language" not in update["session"]
        assert info.language == "es"
        assert current.info.language == "es"


async def test_a_session_without_a_language_reports_the_deployment_default(monkeypatch):
    peer = _ResolvingPeer()
    _serve(monkeypatch, lambda: peer)
    async with Rime(api_key="test") as client, client.realtime.connect() as current:
        assert "language" not in peer.settings
        assert current.info.language == "en"


async def test_a_language_the_deployment_does_not_speak_is_refused(monkeypatch):
    def refuse(event):
        if event["session"].get("language") != "xx":
            return None
        return {
            "type": "invalid_request_error",
            "code": "invalid_language",
            "message": '"xx" is not a language this deployment speaks: en, es, de',
            "param": "session.language",
        }

    _serve(monkeypatch, lambda: _RefusingPeer(refuse))
    async with Rime(api_key="test") as client:
        with pytest.raises(r.RimeRealtimeError) as refusal:
            async with client.realtime.connect(language="xx"):
                pytest.fail("a session opened in a language Prism refused")
    assert refusal.value.fault.code == "invalid_language"
    assert refusal.value.fault.parameter == "session.language"


async def test_only_an_omitted_language_connects_to_an_older_server(monkeypatch):
    def refuse(event):
        if older_server_settings().is_valid(event["session"]):
            return None
        return {"type": "invalid_request_error", "code": "invalid_client_event", "message": ""}

    _serve(monkeypatch, lambda: _RefusingPeer(refuse))
    async with Rime(api_key="test") as client:
        async with client.realtime.connect() as current:
            assert current.info.language is None
        with pytest.raises(r.RimeRealtimeError) as refusal:
            async with client.realtime.connect(language="en"):
                pytest.fail("an older server took a language")
    assert refusal.value.fault.code == "invalid_client_event"


@pytest.mark.parametrize("language", ["", "   ", "\t", 1, True, ["es"]])
async def test_a_blank_or_nonstring_language_never_opens_the_transport(monkeypatch, language):
    async def connect(*args, **kwargs):
        raise AssertionError("an invalid language opened the transport")

    monkeypatch.setattr(_client, "connect", connect)
    async with Rime(api_key="test") as client:
        with pytest.raises(RimeInputError, match="language must be nonblank"):
            async with client.realtime.connect(language=language):
                pytest.fail("an invalid language connected")
