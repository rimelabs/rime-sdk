"""The barge-in opener and the empty reply through the public Prism session."""

import json
from contextlib import asynccontextmanager

import pytest
from test_realtime import _VALIDATORS, Peer

from rimelabs_sdk import Rime, RimeInputError
from rimelabs_sdk import realtime as r
from rimelabs_sdk.realtime import _client

AUTO = r.AddedLineSetting(type="auto")
NONE = r.AddedLineSetting(type="none")
GO_AHEAD = r.AddedLineSetting(type="text", text="Sorry, go ahead.")
MISSED = r.AddedLineSetting(type="text", text="Sorry, I missed that.")


class _ConfirmingPeer(Peer):
    """Echoes the added lines on every view, as Prism does: auto until an update names one.
    Refuses every update with ``refusal`` when it is set."""

    def __init__(self):
        super().__init__()
        self.updates = []
        self.view = {
            "id": "session-1",
            "voice": "test",
            "barge_in_opener": {"type": "auto"},
            "empty_reply": {"type": "auto"},
        }
        self.refusal = None

    async def send(self, raw):
        event = json.loads(raw)
        if event["type"] != "session.update":
            return await super().send(raw)
        _VALIDATORS[event["type"]].validate(event)
        self.updates.append(event["session"])
        if self.refusal is not None:
            owner = {"event_id": event["event_id"]}
            self.emit("error", error={"code": self.refusal, "scope": "event", "owner": owner})
            return
        for name in ("barge_in_opener", "empty_reply"):
            if name in event["session"]:
                self.view[name] = event["session"][name]
        self.emit("session.updated", prism_request_event_id=event["event_id"], session=self.view)


@asynccontextmanager
async def opened(monkeypatch, peer, **options):
    async def connect(endpoint, **kwargs):
        return peer

    monkeypatch.setattr(_client, "connect", connect)
    async with Rime(api_key="test") as client, client.realtime.connect(**options) as session:
        yield session


async def test_added_lines_set_at_connection_reach_prism_and_info(monkeypatch):
    peer = _ConfirmingPeer()
    async with opened(monkeypatch, peer, barge_in_opener=GO_AHEAD, empty_reply=NONE) as session:
        assert peer.updates[0]["barge_in_opener"] == {"type": "text", "text": "Sorry, go ahead."}
        assert peer.updates[0]["empty_reply"] == {"type": "none"}
        assert session.info.barge_in_opener == GO_AHEAD
        assert session.info.empty_reply == NONE


async def test_an_update_sends_only_the_added_line_it_names(monkeypatch):
    peer = _ConfirmingPeer()
    async with opened(monkeypatch, peer, barge_in_opener=GO_AHEAD) as session:
        info = await session.update(empty_reply=MISSED)
        assert peer.updates[1] == {"empty_reply": {"type": "text", "text": "Sorry, I missed that."}}
        assert info.empty_reply == MISSED
        assert info.barge_in_opener == GO_AHEAD

        info = await session.update(barge_in_opener=AUTO)
        assert peer.updates[2] == {"barge_in_opener": {"type": "auto"}}
        assert info.barge_in_opener == AUTO
        assert info.empty_reply == MISSED
        assert session.info == info


async def test_unset_added_lines_stay_out_and_read_as_auto(monkeypatch):
    peer = Peer()
    async with opened(monkeypatch, peer) as session:
        assert "barge_in_opener" not in peer.settings
        assert "empty_reply" not in peer.settings
        # This peer, like a Prism release without the fields, leaves them out of the view.
        assert session.info.barge_in_opener == AUTO
        assert session.info.empty_reply == AUTO


async def test_a_type_this_release_does_not_know_reads_as_unknown(monkeypatch):
    peer = _ConfirmingPeer()
    peer.view["barge_in_opener"] = {"type": "instructions"}
    async with opened(monkeypatch, peer) as session:
        assert session.info.barge_in_opener == "unknown"
        assert session.info.empty_reply == AUTO


async def test_prism_refusal_reaches_the_caller_and_changes_nothing(monkeypatch):
    peer = _ConfirmingPeer()
    async with opened(monkeypatch, peer, empty_reply=MISSED) as session:
        peer.refusal = "invalid_client_event"
        with pytest.raises(r.RimeRealtimeError) as refusal:
            await session.update(barge_in_opener=NONE, empty_reply=NONE)
        assert refusal.value.fault.code == "invalid_client_event"
        assert refusal.value.fault.scope == "event"
        assert peer.updates[1] == {
            "barge_in_opener": {"type": "none"},
            "empty_reply": {"type": "none"},
        }
        assert session.info.barge_in_opener == AUTO
        assert session.info.empty_reply == MISSED


MALFORMED = [
    pytest.param(lambda: r.AddedLineSetting(type="text", text=""), id="empty text"),
    pytest.param(lambda: r.AddedLineSetting(type="text", text=" 　\u0085"), id="blank text"),
    pytest.param(lambda: r.AddedLineSetting(type="text", text="a" * 501), id="501 characters"),
    pytest.param(lambda: r.AddedLineSetting(type="text", text="\ud800"), id="invalid UTF-8"),
    pytest.param(lambda: GO_AHEAD.text, id="not a setting"),
]


@pytest.mark.parametrize("setting", MALFORMED)
@pytest.mark.parametrize("name", ["barge_in_opener", "empty_reply"])
async def test_malformed_added_lines_fail_before_an_update_is_sent(monkeypatch, name, setting):
    peer = _ConfirmingPeer()
    async with opened(monkeypatch, peer) as session:
        with pytest.raises(RimeInputError, match=name):
            await session.update(**{name: setting()})
        assert len(peer.updates) == 1


@pytest.mark.parametrize("setting", MALFORMED)
@pytest.mark.parametrize("name", ["barge_in_opener", "empty_reply"])
async def test_malformed_added_lines_fail_before_connection(monkeypatch, name, setting):
    peer = _ConfirmingPeer()
    with pytest.raises(RimeInputError, match=name):
        async with opened(monkeypatch, peer, **{name: setting()}):
            pass
    assert peer.updates == []


@pytest.mark.parametrize(
    "build",
    [
        pytest.param(lambda: r.AddedLineSetting(type="future"), id="other type"),
        # Session info's "unknown" is not a setting the caller can build and send.
        pytest.param(lambda: r.AddedLineSetting(type="unknown"), id="unknown type"),
        pytest.param(lambda: r.AddedLineSetting(type="text"), id="text without text"),
        pytest.param(lambda: r.AddedLineSetting(type="auto", text="Hmm."), id="text beside auto"),
        pytest.param(lambda: r.AddedLineSetting(type="none", text="Hmm."), id="text beside none"),
        pytest.param(lambda: r.AddedLineSetting(type="text", text=1), id="nonstring text"),
    ],
)
def test_a_setting_of_the_wrong_shape_cannot_be_built(build):
    with pytest.raises(RimeInputError):
        build()


async def test_500_characters_of_text_are_sent(monkeypatch):
    peer = _ConfirmingPeer()
    line = "é" * 500
    async with opened(monkeypatch, peer, empty_reply=r.AddedLineSetting(type="text", text=line)):
        assert peer.updates[0]["empty_reply"] == {"type": "text", "text": line}
