"""The reasoning effort is sent only when supplied, and the server's echo is kept."""

import asyncio
import copy
import json

import pytest
from jsonschema import Draft7Validator
from test_realtime import _CONTRACT, _VALIDATORS, Peer, session

from rimelabs_sdk import Rime, RimeInputError, RimeStreamError
from rimelabs_sdk import realtime as r
from rimelabs_sdk.realtime import _client

EFFORTS = ["none", "low", "medium", "max"]


def older_server_settings():
    """A validator for session settings as a Prism server without the field reads them."""
    components = copy.deepcopy(_CONTRACT["components"])
    del components["schemas"]["clientSessionSettings"]["properties"]["reasoning"]
    return Draft7Validator(
        {"$ref": "#/components/schemas/clientSessionSettings", "components": components}
    )


@pytest.mark.parametrize("effort", [None, *EFFORTS])
async def test_connect_omits_or_sends_the_effort(monkeypatch, effort):
    peer = Peer()

    async def connect(*args, **kwargs):
        return peer

    monkeypatch.setattr(_client, "connect", connect)
    async with (
        Rime(api_key="test") as client,
        client.realtime.connect(reasoning_effort=effort) as current,
    ):
        if effort is None:
            assert "reasoning" not in peer.settings
        else:
            assert peer.settings["reasoning"] == {"effort": effort}
        # The test server's session.updated publishes no effort.
        assert current.info.reasoning_effort is None


class _PublishingPeer(Peer):
    """Publishes the effort in force, `none`, as Prism does."""

    async def send(self, raw):
        event = json.loads(raw)
        if event["type"] != "session.update" or self.settings is not None:
            return await super().send(raw)
        _VALIDATORS[event["type"]].validate(event)
        self.settings = event["session"]
        session = {"id": "session-1", "voice": "test", "reasoning": {"effort": "none"}}
        self.emit("session.updated", prism_request_event_id=event["event_id"], session=session)


class _OlderServer(Peer):
    """Refuses the settings a Prism server without the field does not read."""

    async def send(self, raw):
        event = json.loads(raw)
        if event["type"] == "session.update" and not older_server_settings().is_valid(
            event["session"]
        ):
            owner = {"event_id": event["event_id"]}
            self.emit(
                "error", error={"code": "invalid_client_event", "scope": "event", "owner": owner}
            )
            return
        await super().send(raw)


async def test_connect_reports_the_effort_the_server_publishes(monkeypatch):
    peer = _PublishingPeer()

    async def connect(*args, **kwargs):
        return peer

    monkeypatch.setattr(_client, "connect", connect)
    async with Rime(api_key="test") as client, client.realtime.connect() as current:
        assert current.info.reasoning_effort == "none"


async def test_only_an_omitted_effort_connects_to_an_older_server(monkeypatch):
    async def connect(*args, **kwargs):
        return _OlderServer()

    monkeypatch.setattr(_client, "connect", connect)
    async with Rime(api_key="test") as client:
        async with client.realtime.connect() as current:
            assert current.info.reasoning_effort is None
        # An older server refuses any effort, `none` included.
        with pytest.raises(r.RimeRealtimeError) as refusal:
            async with client.realtime.connect(reasoning_effort="none"):
                pytest.fail("an older server took an effort")
        assert refusal.value.fault.code == "invalid_client_event"


@pytest.mark.parametrize("effort", ["high", "minimal", "unknown", "", 1, True])
async def test_an_unknown_effort_never_opens_the_transport(monkeypatch, effort):
    opened = False

    async def connect(*args, **kwargs):
        nonlocal opened
        opened = True
        raise AssertionError("an invalid effort opened the transport")

    monkeypatch.setattr(_client, "connect", connect)
    async with Rime(api_key="test") as client:
        with pytest.raises(RimeInputError, match="reasoning_effort"):
            async with client.realtime.connect(reasoning_effort=effort):
                pytest.fail("an invalid effort connected")
    assert not opened


@pytest.mark.parametrize(
    "requested,sent,echoed,reported",
    [
        # The server's value wins, whatever was asked.
        ({"reasoning_effort": "max"}, {"reasoning": {"effort": "max"}}, {"effort": "low"}, "low"),
        (
            {"reasoning_effort": "low"},
            {"reasoning": {"effort": "low"}},
            {"effort": "medium"},
            "medium",
        ),
        ({"reasoning_effort": "none"}, {"reasoning": {"effort": "none"}}, {"effort": "max"}, "max"),
        # An update of another setting sends no effort and reports the one in force.
        ({"instructions": "Be brief."}, {"instructions": "Be brief."}, {"effort": "none"}, "none"),
        # A value this SDK does not know.
        (
            {"reasoning_effort": "max"},
            {"reasoning": {"effort": "max"}},
            {"effort": "turbo"},
            "unknown",
        ),
    ],
)
async def test_the_session_reports_the_echoed_effort(
    monkeypatch, requested, sent, echoed, reported
):
    async with session(monkeypatch) as (current, peer, _):
        pending = asyncio.create_task(current.update(**requested))
        request = await peer.next("session.update")
        assert request["session"] == sent
        peer.emit(
            "session.updated",
            prism_request_event_id=request["event_id"],
            session={"id": "session-1", "reasoning": echoed},
        )
        assert (await pending).reasoning_effort == reported
        assert current.info.reasoning_effort == reported


async def test_an_invalid_update_sends_nothing(monkeypatch):
    async with session(monkeypatch) as (current, peer, _):
        with pytest.raises(RimeInputError, match="reasoning_effort"):
            await current.update(reasoning_effort="high")
        assert peer.sent.empty()


@pytest.mark.parametrize("reasoning", [None, [], {}, {"effort": 1}, {"effort": None}])
async def test_a_malformed_echo_fails_the_session(monkeypatch, reasoning):
    async with session(monkeypatch) as (current, peer, _):
        pending = asyncio.create_task(current.update(reasoning_effort="low"))
        request = await peer.next("session.update")
        peer.emit(
            "session.updated",
            prism_request_event_id=request["event_id"],
            session={"id": "session-1", "reasoning": reasoning},
        )
        with pytest.raises(RimeStreamError, match="session.reasoning"):
            await pending
