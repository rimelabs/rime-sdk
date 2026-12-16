"""Client delegation through the public Prism session."""

import asyncio
import json
from contextlib import asynccontextmanager

import pytest
from test_realtime import _VALIDATORS, Peer

from rimelabs_sdk import Rime, RimeInputError
from rimelabs_sdk import realtime as r
from rimelabs_sdk.realtime import _client

ADVICE = "Ask the caller for the order number, then look it up."
DEFAULT_VIEW = {"type": "client", "client": {"timeout_ms": 120000}, "filler": {"type": "default"}}


class _DelegatingPeer(Peer):
    """Prism with client delegation, as rimelabs/rime#4846 serves it.

    Confirms updates with the delegation in effect, takes one answer per delegation
    and ends it, acknowledges the same answer again, and refuses a different one or
    one after the timeout with ``conflict``. With ``knows_delegation`` false it is an
    older Prism, which refuses a field it does not declare.
    """

    def __init__(self, *, knows_delegation=True):
        super().__init__()
        self.knows_delegation = knows_delegation
        self.updates = []
        self.delegation = None
        self.answers = {}
        self.timed_out = set()
        self.refuse_answers_with = None

    async def send(self, raw):
        event = json.loads(raw)
        _VALIDATORS[event["type"]].validate(event)
        if event["type"] == "session.update":
            return self._update(event)
        item = event.get("item", {})
        if event["type"] == "conversation.item.create" and item.get("type") == (
            "function_call_output"
        ):
            return self._answer(event, item)
        await self.sent.put(event)

    def _refuse(self, event, code, param=None):
        error = {"code": code, "scope": "event", "owner": {"event_id": event["event_id"]}}
        if param is not None:
            error["param"] = param
        self.emit("error", error=error)

    def _update(self, event):
        settings = event["session"]
        self.updates.append(settings)
        if "delegation" in settings:
            if not self.knows_delegation:
                return self._refuse(event, "invalid_client_event", "session.delegation")
            if len(self.updates) > 1 and self.delegation is None:
                return self._refuse(event, "session_setting_fixed", "session.delegation.type")
            current = self.delegation or DEFAULT_VIEW
            given = settings["delegation"]
            self.delegation = {
                "type": "client",
                "client": {**current["client"], **given.get("client", {})},
                "filler": given.get("filler", current["filler"]),
            }
        view = {"id": "session-1", "voice": "test"}
        if self.delegation is not None:
            view["delegation"] = self.delegation
        self.emit("session.updated", prism_request_event_id=event["event_id"], session=view)

    def delegate(self, delegation_id, response_id="reply-1", **fields):
        self.answers[delegation_id] = None
        self.emit(
            "session.delegation.created",
            delegation={"id": delegation_id, "type": "delegation"},
            response_id=response_id,
            **fields,
        )

    def time_out(self, delegation_id):
        self.timed_out.add(delegation_id)
        self.emit("session.delegation.done", delegation_id=delegation_id, status="failed")

    def _answer(self, event, item):
        call_id, output = item["call_id"], item["output"]
        self.sent.put_nowait(event)
        if self.refuse_answers_with is not None:
            return self._refuse(event, self.refuse_answers_with)
        if call_id not in self.answers:
            return self._refuse(event, "tool_call_not_found")
        taken = self.answers[call_id]
        if taken is None and call_id in self.timed_out or taken not in (None, output):
            return self._refuse(event, "conflict")
        self.emit(
            "conversation.item.created",
            prism_request_event_id=event["event_id"],
            item={"type": "function_call_output", "id": f"item-{call_id}", "call_id": call_id},
        )
        if taken is None:
            self.answers[call_id] = output
            self.emit(
                "session.delegation.done",
                delegation_id=call_id,
                status="completed",
                answer=output,
            )


@asynccontextmanager
async def opened(monkeypatch, peer, **options):
    async def connect(endpoint, **kwargs):
        return peer

    monkeypatch.setattr(_client, "connect", connect)
    async with Rime(api_key="test") as client, client.realtime.connect(**options) as session:
        yield session


async def next_payload(events, kind):
    async with asyncio.timeout(1):
        async for event in events:
            if event.payload.kind == kind:
                return event.payload
    raise AssertionError(f"no {kind}")


async def test_connect_sends_delegation_and_reads_back_prisms_defaults(monkeypatch):
    peer = _DelegatingPeer()
    async with opened(monkeypatch, peer, delegation=r.ClientDelegation()) as session:
        assert peer.updates[0]["delegation"] == {"type": "client"}
        assert session.info.delegation == r.ClientDelegation(
            timeout_ms=120000, filler=r.DelegationFiller(type="default")
        )


async def test_update_sends_only_the_settings_it_names(monkeypatch):
    peer = _DelegatingPeer()
    filler = r.DelegationFiller(type="text", text="One moment while I check.")
    async with opened(
        monkeypatch, peer, delegation=r.ClientDelegation(timeout_ms=60000, filler=filler)
    ) as session:
        assert peer.updates[0]["delegation"] == {
            "type": "client",
            "client": {"timeout_ms": 60000},
            "filler": {"type": "text", "text": "One moment while I check."},
        }
        await session.update(instructions="Be brief.")
        assert "delegation" not in peer.updates[1]
        info = await session.update(
            delegation=r.ClientDelegation(filler=r.DelegationFiller(type="none"))
        )
        assert peer.updates[2]["delegation"] == {"type": "client", "filler": {"type": "none"}}
        assert info.delegation == r.ClientDelegation(
            timeout_ms=60000, filler=r.DelegationFiller(type="none")
        )


async def test_a_session_without_delegation_sends_none(monkeypatch):
    peer = _DelegatingPeer(knows_delegation=False)
    async with opened(monkeypatch, peer) as session:
        assert "delegation" not in peer.updates[0]
        assert session.info.delegation is None


async def test_a_server_too_old_for_delegation_refuses_it_by_name(monkeypatch):
    peer = _DelegatingPeer(knows_delegation=False)
    with pytest.raises(r.RimeRealtimeError) as refusal:
        async with opened(monkeypatch, peer, delegation=r.ClientDelegation()):
            pass
    assert refusal.value.fault.code == "invalid_client_event"
    assert refusal.value.fault.parameter == "session.delegation"


async def test_a_later_update_cannot_turn_delegation_on(monkeypatch):
    peer = _DelegatingPeer()
    async with opened(monkeypatch, peer) as session:
        with pytest.raises(r.RimeRealtimeError) as refusal:
            await session.update(delegation=r.ClientDelegation(timeout_ms=60000))
        assert refusal.value.fault.code == "session_setting_fixed"
        assert session.info.delegation is None


async def test_a_delegated_call_reaches_the_caller_and_its_answer_reaches_prism(monkeypatch):
    peer = _DelegatingPeer()
    async with opened(monkeypatch, peer, delegation=r.ClientDelegation()) as session:
        events = session.events
        peer.delegate("call_6aad71312c2946fab1210919", expert="expert-1")
        started = await next_payload(events, "delegation.started")
        assert started.delegation == r.DelegationRef(
            session_id="session-1", delegation_id="call_6aad71312c2946fab1210919"
        )
        assert started.response == r.ResponseRef(session_id="session-1", response_id="reply-1")
        assert started.expert == "expert-1"

        await session.answer_delegation(started.delegation, json.dumps({"answer": ADVICE}))
        answer = await peer.next("conversation.item.create")
        assert answer["item"] == {
            "type": "function_call_output",
            "call_id": "call_6aad71312c2946fab1210919",
            "output": json.dumps({"answer": ADVICE}),
        }
        ended = await next_payload(events, "delegation.ended")
        assert ended == r.DelegationEnded(
            delegation=started.delegation, status="completed", answer=json.dumps({"answer": ADVICE})
        )
        await events.aclose()


async def test_the_same_answer_twice_is_sent_once_and_a_different_one_is_refused(monkeypatch):
    peer = _DelegatingPeer()
    async with opened(monkeypatch, peer, delegation=r.ClientDelegation()) as session:
        events = session.events
        peer.delegate("call-1")
        started = await next_payload(events, "delegation.started")
        await session.answer_delegation(started.delegation, ADVICE)
        await session.answer_delegation(started.delegation, ADVICE)
        await peer.next("conversation.item.create")
        assert peer.sent.empty()
        with pytest.raises(RimeInputError):
            await session.answer_delegation(started.delegation, "Something else.")
        assert peer.sent.empty()
        await events.aclose()


async def test_an_answer_after_the_timeout_gets_prisms_conflict(monkeypatch):
    peer = _DelegatingPeer()
    async with opened(monkeypatch, peer, delegation=r.ClientDelegation()) as session:
        events = session.events
        peer.delegate("call-1")
        started = await next_payload(events, "delegation.started")
        peer.time_out("call-1")
        ended = await next_payload(events, "delegation.ended")
        assert ended.status == "failed"
        assert ended.answer is None
        with pytest.raises(r.RimeRealtimeError) as refusal:
            await session.answer_delegation(started.delegation, ADVICE)
        assert refusal.value.fault.code == "conflict"
        await events.aclose()


async def test_a_refused_answer_is_not_recorded_and_can_be_sent_again(monkeypatch):
    peer = _DelegatingPeer()
    async with opened(monkeypatch, peer, delegation=r.ClientDelegation()) as session:
        events = session.events
        peer.delegate("call-1")
        started = await next_payload(events, "delegation.started")
        peer.refuse_answers_with = "tool_call_not_found"
        with pytest.raises(r.RimeRealtimeError) as refusal:
            await session.answer_delegation(started.delegation, ADVICE)
        assert refusal.value.fault.code == "tool_call_not_found"
        peer.refuse_answers_with = None
        await session.answer_delegation(started.delegation, ADVICE)
        assert (await next_payload(events, "delegation.ended")).status == "completed"
        await events.aclose()


async def test_a_failed_answer_reaches_prism_as_written(monkeypatch):
    peer = _DelegatingPeer()
    async with opened(monkeypatch, peer, delegation=r.ClientDelegation()) as session:
        events = session.events
        peer.delegate("call-1")
        started = await next_payload(events, "delegation.started")
        await session.answer_delegation(started.delegation, '{"status": "failed"}')
        assert (await peer.next("conversation.item.create"))["item"]["output"] == (
            '{"status": "failed"}'
        )
        await events.aclose()


async def test_unknown_or_foreign_delegations_are_refused_before_sending(monkeypatch):
    peer = _DelegatingPeer()
    async with opened(monkeypatch, peer, delegation=r.ClientDelegation()) as session:
        with pytest.raises(RimeInputError):
            await session.answer_delegation(
                r.DelegationRef(session_id="session-1", delegation_id="call-never"), ADVICE
            )
        with pytest.raises(RimeInputError):
            await session.answer_delegation(
                r.DelegationRef(session_id="session-2", delegation_id="call-1"), ADVICE
            )
        assert peer.sent.empty()


async def test_a_delegation_whose_call_was_deleted_ends_cancelled(monkeypatch):
    peer = _DelegatingPeer()
    async with opened(monkeypatch, peer, delegation=r.ClientDelegation()) as session:
        events = session.events
        peer.delegate("call-1")
        started = await next_payload(events, "delegation.started")
        peer.emit("session.delegation.done", delegation_id="call-1", status="cancelled")
        ended = await next_payload(events, "delegation.ended")
        assert ended == r.DelegationEnded(delegation=started.delegation, status="cancelled")
        await events.aclose()


async def test_unknown_statuses_and_delegation_events_do_not_fail_the_session(monkeypatch):
    peer = _DelegatingPeer()
    async with opened(monkeypatch, peer, delegation=r.ClientDelegation()) as session:
        events = session.events
        peer.delegate("call-1")
        peer.emit("session.delegation.progress", delegation_id="call-1", note="still looking")
        peer.emit("session.delegation.done", delegation_id="call-1", status="handed_off")
        await next_payload(events, "delegation.started")
        ended = await next_payload(events, "delegation.ended")
        assert ended.status == "unknown"
        assert ended.answer is None
        await session.update(instructions="Still here.")
        await events.aclose()


@pytest.mark.parametrize(
    "build",
    [
        lambda: r.ClientDelegation(timeout_ms=999),
        lambda: r.ClientDelegation(timeout_ms=300001),
        lambda: r.ClientDelegation(timeout_ms=True),
        lambda: r.DelegationFiller(type="auto"),
        lambda: r.DelegationFiller(type="text"),
        lambda: r.DelegationFiller(type="text", text=" "),
        lambda: r.DelegationFiller(type="text", text="a" * 501),
        lambda: r.DelegationFiller(type="none", text="One moment."),
    ],
)
def test_malformed_settings_fail_locally(build):
    with pytest.raises(RimeInputError):
        build()
