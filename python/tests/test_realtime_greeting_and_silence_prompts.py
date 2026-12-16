"""The greeting and silence prompts, from connect options to the JSON Prism receives."""

import asyncio
import json

import pytest
from test_realtime import _VALIDATORS, Peer
from test_realtime_context_terms_and_lexicon import opened
from test_realtime_prism_settings import configured

from rimelabs_sdk import RimeInputError
from rimelabs_sdk import realtime as r

CHECK_IN = r.SpokenLine(instruction="Ask if the caller is still there.")
GOODBYE = r.SpokenLine(text="I'll end the call now. Goodbye.")


async def test_connect_sends_the_greeting_and_silence_prompts(monkeypatch):
    async with configured(
        monkeypatch,
        greeting=r.Greeting(text="This call is recorded.", interruptible=False),
        silence_prompts=r.SilencePrompts(after_ms=15000, prompts=(CHECK_IN, GOODBYE), then="end"),
    ) as (_, peer):
        assert peer.settings["greeting"] == {
            "text": "This call is recorded.",
            "interruptible": False,
        }
        assert peer.settings["silence_prompts"] == {
            "after_ms": 15000,
            "prompts": [
                {"instruction": "Ask if the caller is still there."},
                {"text": "I'll end the call now. Goodbye."},
            ],
            "then": "end",
        }


@pytest.mark.parametrize(
    ("interruptible", "then", "greeting_fields", "prompt_fields"),
    [
        (None, None, {}, {}),
        (True, "wait", {"interruptible": True}, {"then": "wait"}),
        (False, "end", {"interruptible": False}, {"then": "end"}),
    ],
)
async def test_unset_interruptible_and_then_are_left_to_prism(
    monkeypatch, interruptible, then, greeting_fields, prompt_fields
):
    async with configured(
        monkeypatch,
        greeting=r.Greeting(instruction="Greet the caller.", interruptible=interruptible),
        silence_prompts=r.SilencePrompts(after_ms=5000, prompts=(GOODBYE,), then=then),
    ) as (_, peer):
        assert peer.settings["greeting"] == {"instruction": "Greet the caller.", **greeting_fields}
        assert peer.settings["silence_prompts"] == {
            "after_ms": 5000,
            "prompts": [{"text": GOODBYE.text}],
            **prompt_fields,
        }


async def test_connect_omits_both_unless_set(monkeypatch):
    async with configured(monkeypatch) as (current, peer):
        assert "greeting" not in peer.settings and "silence_prompts" not in peer.settings
        assert current.info.greeting is None and current.info.silence_prompts is None


async def test_update_replaces_then_turns_off_silence_prompts(monkeypatch):
    async with configured(monkeypatch) as (current, peer):
        prompts = r.SilencePrompts(after_ms=5000, prompts=(r.SpokenLine(text="Hello?"),))
        pending = asyncio.create_task(current.update(silence_prompts=prompts))
        request = await peer.next("session.update")
        wire = {"after_ms": 5000, "prompts": [{"text": "Hello?"}]}
        assert request["session"] == {"silence_prompts": wire}
        # Prism confirms the prompts with its default then filled in.
        peer.emit(
            "session.updated",
            prism_request_event_id=request["event_id"],
            session={"id": "session-1", "silence_prompts": {**wire, "then": "wait"}},
        )
        assert (await pending).silence_prompts == r.SilencePrompts(
            after_ms=5000, prompts=prompts.prompts, then="wait"
        )

        pending = asyncio.create_task(current.update(silence_prompts="off"))
        request = await peer.next("session.update")
        assert request["session"] == {"silence_prompts": None}
        peer.emit(
            "session.updated",
            prism_request_event_id=request["event_id"],
            session={"id": "session-1"},
        )
        assert (await pending).silence_prompts is None


async def test_session_info_reports_the_confirmed_greeting(monkeypatch):
    async with configured(monkeypatch, greeting=r.Greeting(instruction="Greet the caller.")) as (
        current,
        peer,
    ):
        assert peer.settings["greeting"] == {"instruction": "Greet the caller."}
        pending = asyncio.create_task(current.update(voice="astra"))
        request = await peer.next("session.update")
        # Prism confirms the greeting with its default interruptible filled in.
        peer.emit(
            "session.updated",
            prism_request_event_id=request["event_id"],
            session={
                "id": "session-1",
                "greeting": {"instruction": "Greet the caller.", "interruptible": True},
            },
        )
        assert (await pending).greeting == r.Greeting(
            instruction="Greet the caller.", interruptible=True
        )


@pytest.mark.parametrize(
    "build",
    [
        lambda: r.SpokenLine(),
        lambda: r.SpokenLine(text="Hi.", instruction="Greet the caller."),
        lambda: r.SpokenLine(text=1),
        lambda: r.Greeting(text="Hi.", interruptible="no"),
        lambda: r.SilencePrompts(after_ms=15000.0, prompts=(GOODBYE,)),
        lambda: r.SilencePrompts(after_ms=True, prompts=(GOODBYE,)),
        lambda: r.SilencePrompts(after_ms=15000, prompts=GOODBYE),
        lambda: r.SilencePrompts(after_ms=15000, prompts=("Hello?",)),
        lambda: r.SilencePrompts(after_ms=15000, prompts=(GOODBYE,), then=1),
    ],
)
def test_invalid_values_raise_before_anything_is_sent(build):
    with pytest.raises(RimeInputError):
        build()


class _SchemaRefusingPeer(Peer):
    """Refuses a later request that breaks Prism's schema with invalid_client_event, as
    Prism does, instead of failing the test."""

    async def send(self, raw):
        event = json.loads(raw)
        if self.settings is None or _VALIDATORS[event["type"]].is_valid(event):
            return await super().send(raw)
        await self.sent.put(event)
        owner = {"event_id": event["event_id"]}
        self.emit("error", error={"code": "invalid_client_event", "scope": "event", "owner": owner})


@pytest.mark.parametrize(
    ("after_ms", "count", "then"),
    [
        (1000, 1, "wait"),
        (90000, 1, "wait"),
        (15000, 0, "wait"),
        (15000, 6, "wait"),
        (15000, 1, "hang_up"),
    ],
)
async def test_prism_owns_the_silence_prompt_limits(monkeypatch, after_ms, count, then):
    peer = _SchemaRefusingPeer()
    prompts = r.SilencePrompts(after_ms=after_ms, prompts=(GOODBYE,) * count, then=then)
    async with opened(monkeypatch, peer) as session:
        with pytest.raises(r.RimeRealtimeError) as refusal:
            await session.update(silence_prompts=prompts)
        request = await peer.next("session.update")
        assert request["session"] == {
            "silence_prompts": {
                "after_ms": after_ms,
                "prompts": [{"text": GOODBYE.text}] * count,
                "then": then,
            }
        }
        assert refusal.value.fault.code == "invalid_client_event"
        assert session.info.silence_prompts is None


async def test_invalid_options_send_nothing(monkeypatch):
    with pytest.raises(RimeInputError):
        async with configured(monkeypatch, greeting=GOODBYE):
            pass
    async with configured(monkeypatch) as (current, peer):
        with pytest.raises(RimeInputError):
            await current.update(silence_prompts="disable")
        assert peer.sent.empty()


async def test_replies_name_the_greeting_and_silence_prompt(monkeypatch):
    async with configured(monkeypatch) as (current, peer):
        events = current.events
        for response, cause in (("reply-1", "greeting"), ("reply-2", "silence_prompt")):
            peer.emit(
                "response.created", response={"id": response, "metadata": {"prism_cause": cause}}
            )
            event = await anext(events)
            assert isinstance(event.payload, r.ResponseStarted)
            assert event.payload.cause == cause


async def test_last_silence_prompt_ends_the_session(monkeypatch):
    async with configured(monkeypatch) as (current, peer):
        peer.emit("session.idle_timeout", reason="silence_prompts", idle_timeout_s=15)
        with pytest.raises(r.RealtimeIdleTimeout) as ended:
            await anext(current.events)
        assert ended.value.reason == "silence_prompts"
        assert ended.value.idle_timeout_s == 15


@pytest.mark.parametrize(
    ("options", "wire"),
    [
        (
            {"say": "I'm transferring you now.", "interruptible": False},
            {"say": "I'm transferring you now.", "interruptible": False},
        ),
        ({"say": "One moment."}, {"say": "One moment."}),
        (
            {"instruction": "Read the disclosure.", "interruptible": False},
            {"prism_instruction": "Read the disclosure.", "interruptible": False},
        ),
        ({"interruptible": False}, {"interruptible": False}),
        (
            {"instruction": "Ask if the caller is still there."},
            {"prism_instruction": "Ask if the caller is still there."},
        ),
    ],
)
async def test_request_reply_sends_say_and_interruptible(monkeypatch, options, wire):
    async with configured(monkeypatch) as (current, peer):
        peer.emit("prism.typed_input.ready")
        pending = asyncio.create_task(current.request_reply(**options))
        request = await peer.next("response.create")
        fields = dict(request["response"])
        assert fields.pop("metadata")["prism_cause"] == "proactive"
        assert fields == wire
        peer.accepted(request)
        assert (await pending).response_id == "reply-1"


async def test_invalid_say_or_interruptible_fails_before_sending(monkeypatch):
    async with configured(monkeypatch) as (current, peer):
        # A tool call with its result recorded, so a report request for it is otherwise valid.
        peer.emit("prism.typed_input.ready")
        pending = asyncio.create_task(current.request_reply())
        peer.accepted(await peer.next("response.create"))
        await pending
        peer.emit(
            "response.function_call_arguments.done",
            response_id="reply-1",
            call_id="call-1",
            item_id="tool-1",
            name="lookup",
            arguments="{}",
        )
        async for event in current.events:
            if isinstance(event.payload, r.ToolCall):
                call = event.payload.call
                break
        result = asyncio.create_task(current.submit_tool_result(call, "shipped"))
        request = await peer.next("conversation.item.create")
        peer.emit(
            "conversation.item.created",
            prism_request_event_id=request["event_id"],
            item={"type": "function_call_output", "call_id": "call-1"},
        )
        await result
        peer.ended()
        peer.emit("prism.typed_input.ready")
        for options in (
            {"say": "Hi.", "instruction": "Greet the caller."},
            {"say": "Your order shipped.", "tool_call": call},
            {"say": " "},
            {"say": 1},
            {"say": "Hi.", "interruptible": "no"},
        ):
            with pytest.raises(RimeInputError):
                await current.request_reply(**options)
        assert peer.sent.empty()
        report = asyncio.create_task(
            current.request_reply(
                instruction="Tell the caller the order shipped.",
                interruptible=False,
                tool_call=call,
            )
        )
        request = await peer.next("response.create")
        assert request["response"]["prism_call_id"] == "call-1"
        assert request["response"]["interruptible"] is False
        peer.accepted(request, "report")
        await report
