# SPDX-License-Identifier: Apache-2.0
"""Prism session state and request matching, independent of any audio player.

Protocol rules are adapted from rimelabs/sglang-omni clients/prism_realtime at
bc8a500249536f369d20bc094baa9169e5986758 (Apache-2.0).
"""

from __future__ import annotations

import asyncio
import base64
import enum
import hashlib
import json
import os
import uuid
from collections import OrderedDict
from collections.abc import AsyncIterator, Sequence
from contextlib import AbstractContextManager
from dataclasses import dataclass, field, replace
from typing import Any, Literal, Self, TypeVar, cast
from weakref import WeakKeyDictionary, WeakSet

from websockets.exceptions import ConnectionClosed

from .._errors import (
    RimeAudioFormatError,
    RimeError,
    RimeInputError,
    RimeResourceLimitError,
    RimeStreamError,
    RimeTimeoutError,
)
from .._pcm import InputConverter
from . import _protocol as p
from . import _types as t
from ._delegation import Delegations
from ._history import history_id, item_settings
from ._review import Reviews
from ._settings import (
    InterruptionPolicies,
    added_line_setting,
    context_terms_setting,
    custom_lexicon_setting,
    delegation_settings,
    reasoning_settings,
    silence_prompts_setting,
    speed_setting,
    tool_settings,
    turn_settings,
)

_ResultT = TypeVar("_ResultT", bound=p.Acknowledgment)

_NOT_READY = {
    "typed_turn_busy",
    "instructions_busy",
    "proactive_unavailable",
    "conversation_already_has_active_response",
}
_LIMIT = 128
_close_errors: WeakSet[RimeError] = WeakSet()


def _received_close_code(code: int | None) -> int | None:
    return None if code in (1005, 1006) else code


class _OnSpeech(enum.Enum):
    """What the caller's speech does to a reply's local playback."""

    CUT = "cut"
    # The session's setting keeps replies playing through speech.
    PLAY_ON = "play_on"
    # Prism plays a greeting or reply that is not interruptible to its end.
    PROTECTED = "protected"


def _session_on_speech(session: RealtimeSession) -> _OnSpeech:
    return _OnSpeech.CUT if session.info.interrupt_on_speech else _OnSpeech.PLAY_ON


def _response_on_speech(session: RealtimeSession, response: t.ResponseRef) -> _OnSpeech:
    """Read the rule captured before the response entered the event queue."""
    if isinstance(session, RealtimeSession):
        return session._response_on_speech.get(response) or _session_on_speech(session)
    return _session_on_speech(session)


def _is_session_close_error(error: BaseException) -> bool:
    """Recognize the exact errors created by intentional session closure."""
    try:
        return error in _close_errors
    except TypeError:
        # Adapter and callback exceptions need not be hashable.
        return False


@dataclass
class _Response:
    ref: t.ResponseRef
    done: asyncio.Event = field(default_factory=asyncio.Event)
    changed: asyncio.Event = field(default_factory=asyncio.Event)
    calls: dict[str, str | None] = field(default_factory=dict)
    outputs: set[t.OutputRef] = field(default_factory=set)
    token: str | None = None
    continued: bool = False
    abandoned: bool = False
    holds: int = 0
    cancel_lock: asyncio.Lock = field(default_factory=asyncio.Lock)


@dataclass
class _Pending:
    request: p.Request[p.Acknowledgment]
    future: asyncio.Future[p.Acknowledgment]
    target: str | None = None
    item_id: str | None = None
    interrupt_on_speech: bool | None = None
    tool_output_digest: str | None = None
    requires_item_id: bool = False
    expected_item_id: str | None = None
    # A reply request's interruptible: False, Prism plays the reply to its end, so local
    # playback keeps it too.
    interruptible: bool | None = None


class ResponseHold(AbstractContextManager["ResponseHold"]):
    """A local response lease. Release is idempotent and sends no messages."""

    def __init__(self, session: RealtimeSession, state: _Response):
        self._session: RealtimeSession | None = session
        self._state = state

    def __enter__(self) -> Self:
        return self

    def __exit__(self, *args: object) -> None:
        self.release()

    def release(self) -> None:
        session, self._session = self._session, None
        if session is not None and self._state.holds:
            self._state.holds -= 1
            session._prune_responses()


class RealtimeSession:
    """One conversation. Consume ``events`` concurrently with session operations.

    The session retains 128 ordinary responses and up to 128 protected responses,
    without retaining audio. Active generations, unresolved tools, and local holds
    protect their response. Other older references expire. A slow consumer closes the session rather
    than dropping audio or blocking control messages.
    """

    def __init__(
        self,
        socket: Any,
        timeouts: t.RealtimeTimeouts,
        *,
        review: t.Review | None = None,
        greeting: t.Greeting | None = None,
        audio_format: t.RealtimeAudioFormat = "pcm16",
    ):
        self._loop = asyncio.get_running_loop()
        # The first update fixes the greeting, so the option given at connect decides whether
        # playback may cut it, even when the server's session view leaves it out. Only False
        # keeps it playing: unset, Prism lets the caller cut it off, as it does a reply.
        self._greeting_interruptible = greeting is None or greeting.interruptible is not False
        self._pid = os.getpid()
        self._socket = socket
        self._timeouts = timeouts
        self._info: t.SessionInfo | None = None
        self._created: asyncio.Future[p.SessionView] = asyncio.get_running_loop().create_future()
        self._queue: asyncio.Queue[t.SessionEvent | None] = asyncio.Queue(256)
        self._failure: RimeError | None = None
        self._closed = False
        self._consuming = False
        self._ready = asyncio.Event()
        self._ready_epoch = 0
        self._admission = asyncio.Lock()
        self._write_lock = asyncio.Lock()
        self._audio_lock = asyncio.Lock()
        self._clear_lock = asyncio.Lock()
        self._truncate_lock = asyncio.Lock()
        self._tool_lock = asyncio.Lock()
        self._delegations = Delegations()
        self._pending: dict[str, _Pending] = {}
        self._responses: OrderedDict[str, _Response] = OrderedDict()
        self._completed_response_ids: OrderedDict[str, None] = OrderedDict()
        self._interruption_policies = InterruptionPolicies()
        self._response_on_speech: WeakKeyDictionary[t.ResponseRef, _OnSpeech] = WeakKeyDictionary()
        self._latest: str | None = None
        self._tasks: set[asyncio.Task[Any]] = set()
        # Set at connect and never changed: Prism fixes the formats with the first update.
        self._audio_format = audio_format
        self._input_converter: InputConverter | None = None
        self._reviews = (
            Reviews(review, self._send_review, self._fail) if review is not None else None
        )
        self._reader = asyncio.create_task(self._read(), name="rime:realtime-reader")
        self._close_task: asyncio.Task[None] | None = None

    @property
    def info(self) -> t.SessionInfo:
        if self._info is None:
            raise RimeInputError("The session has not initialized")
        return self._info

    @property
    def events(self) -> AsyncIterator[t.SessionEvent]:
        return self._events()

    async def _events(self) -> AsyncIterator[t.SessionEvent]:
        if self._consuming:
            raise RimeInputError("Only one consumer may read session events")
        self._consuming = True
        try:
            while True:
                if self._failure:
                    raise self._failure
                if self._closed and self._queue.empty():
                    return
                event = await self._queue.get()
                if event is None:
                    if self._failure:
                        raise self._failure
                    return
                yield event
        finally:
            self._consuming = False

    async def _initialize(self, settings: p.SessionSettings) -> None:
        try:
            await asyncio.wait_for(asyncio.shield(self._created), self._timeouts.connect_s)
            session = await self._request(p.UPDATE, {"session": settings})
            assert session.info is not None
            self._info = session.info
        except TimeoutError:
            raise RimeTimeoutError("No session.created event arrived") from None

    def _check(self) -> None:
        if os.getpid() != self._pid or asyncio.get_running_loop() is not self._loop:
            raise RimeInputError("A realtime session belongs to one process and event loop")
        if self._failure:
            raise self._failure
        if self._closed:
            error = RimeInputError("The realtime session is closed")
            # Reports can start after intentional close, before runner cleanup.
            # Failed sessions retain _failure and take the branch above.
            _close_errors.add(error)
            raise error

    def _response(self, ref: t.ResponseRef | t.ToolCallRef) -> _Response:
        self._check()
        if ref.session_id != self.info.session_id:
            raise RimeInputError("Reference belongs to another session")
        response = self._responses.get(ref.response_id)
        if response is None:
            raise RimeInputError("Unknown or expired response reference")
        if isinstance(ref, t.ToolCallRef) and ref.call_id not in response.calls:
            raise RimeInputError("Unknown tool call reference")
        return response

    @staticmethod
    def _protected(state: _Response) -> bool:
        return (
            not state.done.is_set()
            or bool(state.holds)
            or any(result is None for result in state.calls.values())
        )

    def _prune_responses(self) -> None:
        protected = sum(self._protected(state) for state in self._responses.values())
        if protected > _LIMIT:
            raise RimeResourceLimitError("Too many protected realtime responses")
        ordinary = len(self._responses) - protected
        for key, state in list(self._responses.items()):
            if ordinary <= _LIMIT:
                break
            if not self._protected(state):
                del self._responses[key]
                self._response_on_speech.pop(state.ref, None)
                self._completed_response_ids[key] = None
                if len(self._completed_response_ids) > _LIMIT:
                    self._completed_response_ids.popitem(last=False)
                ordinary -= 1

    def hold_response(self, ref: t.ResponseRef | t.ToolCallRef) -> ResponseHold:
        """Protect a reference until release, context exit, or session close.

        Multiple holds share a count. Acquiring a hold at the protected limit
        raises without evicting another owner or sending a protocol message.
        """
        state = self._response(ref)
        if (
            not self._protected(state)
            and sum(self._protected(item) for item in self._responses.values()) >= _LIMIT
        ):
            raise RimeResourceLimitError("Too many protected realtime responses")
        state.holds += 1
        return ResponseHold(self, state)

    async def _send(
        self,
        event: dict[str, object],
        abandoned: asyncio.Event | None = None,
        *,
        submitted: asyncio.Event | None = None,
    ) -> None:
        self._check()
        try:
            async with asyncio.timeout(self._timeouts.request_s):
                async with self._write_lock:
                    self._check()
                    if abandoned is not None and abandoned.is_set():
                        raise asyncio.CancelledError
                    encoded = json.dumps(event, allow_nan=False)
                    if submitted is not None:
                        submitted.set()
                    await self._socket.send(encoded)
        except TimeoutError:
            error = RimeTimeoutError("Realtime write timed out; outcome unknown")
            self._fail(error)
            raise error from None
        except (OSError, ConnectionError, ConnectionClosed) as error:
            failure = RimeStreamError(
                "Realtime write failed; outcome unknown",
                close_code=_received_close_code(error.rcvd.code)
                if isinstance(error, ConnectionClosed) and error.rcvd is not None
                else None,
            )
            self._fail(failure)
            raise failure from None

    async def _send_review(self, event: dict[str, object], deadline: float) -> None:
        # A queued result can expire. Once a write starts, let the writer finish;
        # cancelling a callback must not interrupt a WebSocket frame in flight.
        abandoned = asyncio.Event()
        timer = asyncio.get_running_loop().call_at(deadline, abandoned.set)
        task = asyncio.create_task(self._send(event, abandoned))
        self._tasks.add(task)
        task.add_done_callback(self._tasks.discard)
        task.add_done_callback(lambda done: None if done.cancelled() else done.exception())
        try:
            await asyncio.shield(task)
        except asyncio.CancelledError:
            abandoned.set()
            raise
        finally:
            timer.cancel()

    async def _request(
        self,
        request: p.Request[_ResultT],
        body: dict[str, object],
        target: str | None = None,
        *,
        continuation: _Response | None = None,
    ) -> _ResultT:
        kind = request.kind
        self._check()
        if len(self._tasks) >= _LIMIT:
            raise RimeResourceLimitError("Too many pending realtime operations")
        # Reserve the turn only after local admission checks pass, and before
        # yielding so concurrent callers cannot reserve the same turn.
        if kind == "response.create":
            if continuation is not None:
                continuation.continued = True
            else:
                self._ready.clear()
        abandoned = asyncio.Event()
        task = asyncio.create_task(
            self._run_request(request, body, target, abandoned, self._ready_epoch, continuation)
        )
        self._tasks.add(task)
        task.add_done_callback(self._tasks.discard)
        task.add_done_callback(lambda done: None if done.cancelled() else done.exception())
        try:
            return request.result(await asyncio.shield(task))
        except asyncio.CancelledError:
            abandoned.set()
            if kind != "response.create":
                # Keep semantic-ack locks until the request has a known outcome.
                # Clear/truncate acknowledgments do not echo a request ID.
                try:
                    await asyncio.shield(task)
                except (RimeError, asyncio.CancelledError):
                    pass
            # A request may already have been accepted. Its task keeps matching the
            # answer and cancels a late generation, without replaying the request.
            if (
                task.done()
                and not task.cancelled()
                and task.exception() is None
                and kind == "response.create"
            ):
                accepted = task.result()
                if isinstance(accepted, t.ResponseStarted):
                    self._abandon_response(accepted.response)
            raise

    def _abandon_response(self, response: t.ResponseRef) -> None:
        state = self._responses[response.response_id]
        if state.abandoned or self._closed:
            return
        state.abandoned = True
        self._publish(t.ResponseAbandoned(response=response))
        self._background(self.cancel(response))

    def _background(self, coro: Any) -> None:
        task = asyncio.create_task(coro)
        self._tasks.add(task)
        task.add_done_callback(self._tasks.discard)
        task.add_done_callback(lambda done: None if done.cancelled() else done.exception())

    async def _run_request(
        self,
        request: p.Request[p.Acknowledgment],
        body: dict[str, object],
        target: str | None,
        abandoned: asyncio.Event,
        ready_epoch: int,
        continuation: _Response | None,
    ) -> p.Acknowledgment:
        kind = request.kind
        event_id = "evt_" + uuid.uuid4().hex
        future: asyncio.Future[p.Acknowledgment] = asyncio.get_running_loop().create_future()
        pending = _Pending(request, future, target)
        if request.kind == "session.update":
            settings = body.get("session")
            if isinstance(settings, dict):
                pending.interrupt_on_speech = cast(
                    bool | None, (settings.get("turn_detection") or {}).get("interrupt_response")
                )
        item = body.get("item")
        if request is p.HISTORY_ITEM or request is p.HISTORY_RESULT:
            pending.requires_item_id = True
            if isinstance(item, dict):
                pending.expected_item_id = item.get("id")
        if isinstance(item, dict) and item.get("type") == "function_call_output":
            pending.tool_output_digest = hashlib.sha256(str(item["output"]).encode()).hexdigest()
        reply = body.get("response")
        if request.kind == "response.create" and isinstance(reply, dict):
            pending.interruptible = cast(bool | None, reply.get("interruptible"))
        self._pending[event_id] = pending
        submitted = asyncio.Event()
        try:
            async with asyncio.timeout(self._timeouts.request_s):
                await self._send(
                    {"type": kind, "event_id": event_id, **body}, abandoned, submitted=submitted
                )
                if kind == "response.cancel" and target is not None and self._reviews is not None:
                    self._reviews.end(target)
                result = await future
            if abandoned.is_set() and isinstance(result, t.ResponseStarted):
                self._abandon_response(result.response)
            return result
        except t.RimeRealtimeError as refusal:
            if (
                kind == "response.create"
                and continuation is None
                and refusal.fault.scope == "event"
                and refusal.fault.code in {"invalid_typed_input", "invalid_instruction"}
                and ready_epoch == self._ready_epoch
            ):
                # These correlated validation refusals consume no turn. Prism
                # keeps its ready state, so it need not send another ready event.
                self._ready.set()
            if (
                continuation is not None
                and refusal.fault.scope == "event"
                and refusal.fault.code == "tool_continuation_not_ready"
            ):
                # A correlated zero-effect refusal releases even an abandoned request.
                continuation.continued = False
            raise
        except TimeoutError:
            error = RimeTimeoutError(
                f"{kind}: no acknowledgment; outcome unknown", request_id=event_id
            )
            self._fail(error)
            raise error from None
        finally:
            # A send that started can have an unknown outcome. Release only
            # unsent reservations, without overriding newer server readiness.
            if kind == "response.create" and not submitted.is_set():
                if continuation is not None:
                    continuation.continued = False
                elif ready_epoch == self._ready_epoch:
                    self._ready.set()
            self._pending.pop(event_id, None)
            if future.done() and not future.cancelled():
                future.exception()

    @staticmethod
    def _text(value: str) -> None:
        if not isinstance(value, str) or not value.strip():
            raise RimeInputError("Text must be nonblank")

    async def _create(
        self, body: dict[str, object], request: p.Request[t.ResponseStarted] = p.CREATE
    ) -> t.ResponseRef:
        deadline = self._loop.time() + self._timeouts.ready_s
        try:
            async with asyncio.timeout_at(deadline):
                await self._admission.acquire()
        except TimeoutError:
            raise t.RealtimeAdmissionTimeout("Prism admission lock exceeded ready_s") from None
        try:
            while True:
                self._check()
                try:
                    async with asyncio.timeout_at(deadline):
                        await self._ready.wait()
                except TimeoutError:
                    raise t.RealtimeAdmissionTimeout(
                        "Prism did not admit the turn before ready_s expired"
                    ) from None
                self._check()
                try:
                    # Once submitted, request_s governs the acknowledgment. An
                    # admission timeout must never hide an unknown wire outcome.
                    return (await self._request(request, {"response": body})).response
                except t.RimeRealtimeError as error:
                    if error.fault.scope != "event" or error.fault.code not in _NOT_READY:
                        raise
        finally:
            self._admission.release()

    async def update(
        self,
        *,
        instructions: str | None = None,
        tools: Sequence[t.ToolDefinition] | None = None,
        context_terms: Sequence[str] | None = None,
        custom_lexicon: Sequence[t.PronunciationEntry] | None = None,
        barge_in_opener: t.AddedLineSetting | None = None,
        empty_reply: t.AddedLineSetting | None = None,
        voice: str | None = None,
        interrupt_on_speech: bool | None = None,
        speed: float | None = None,
        turn_detection: t.TurnDetectionUpdate | None = None,
        truncation: t.Truncation | None = None,
        reasoning_effort: t.ReasoningEffort | None = None,
        silence_prompts: t.SilencePrompts | Literal["off"] | None = None,
        delegation: t.ClientDelegation | None = None,
    ) -> t.SessionInfo:
        """Apply supplied settings and wait for the server acknowledgment.

        None keeps a setting. Empty instructions, tools, context terms, or custom
        lexicon clear it. A supplied list replaces the whole list. Different silence
        prompts start over from the first, the same ones change nothing, and "off" turns
        them off. A delegation changes the timeout and filler of later calls; Prism
        refuses one when the session was opened without delegation. Replies already
        started keep their settings. Cancellation after submission does not undo an
        accepted update.
        """
        self._check()
        if self.info.client_ends_turns and (
            turn_detection is not None or interrupt_on_speech is not None
        ):
            raise RimeInputError("Turn settings do not apply with client_ends_turns")
        settings: p.SessionPatch = {}
        if truncation is not None:
            settings["truncation"] = p.truncation_settings(truncation)
        for name, value in (("instructions", instructions), ("voice", voice)):
            if value is not None:
                if not isinstance(value, str):
                    raise RimeInputError(f"{name} must be a string")
                if name == "instructions":
                    settings["instructions"] = value
                else:
                    settings["voice"] = value
        if tools is not None:
            settings["tools"] = tool_settings(tools)
        if context_terms is not None:
            settings["context_terms"] = context_terms_setting(context_terms)
        if custom_lexicon is not None:
            settings["custom_lexicon"] = custom_lexicon_setting(custom_lexicon)
        if barge_in_opener is not None:
            settings["barge_in_opener"] = added_line_setting(barge_in_opener, "barge_in_opener")
        if empty_reply is not None:
            settings["empty_reply"] = added_line_setting(empty_reply, "empty_reply")
        if speed is not None:
            settings["speed"] = speed_setting(speed)
        if reasoning_effort is not None:
            settings["reasoning"] = reasoning_settings(reasoning_effort)
        if silence_prompts == "off":
            settings["silence_prompts"] = None
        elif silence_prompts is not None:
            settings["silence_prompts"] = silence_prompts_setting(silence_prompts)
        if delegation is not None:
            settings["delegation"] = delegation_settings(delegation)
        if turn_detection is not None:
            if isinstance(turn_detection, t.TurnDetection):
                raise RimeInputError("Use TurnDetectionUpdate for mutable interruption settings")
            settings["turn_detection"] = turn_settings(turn_detection)
        if interrupt_on_speech is not None:
            if not isinstance(interrupt_on_speech, bool):
                raise RimeInputError("interrupt_on_speech must be a boolean")
            settings.setdefault("turn_detection", {})["interrupt_response"] = interrupt_on_speech
        event = await self._request(p.UPDATE, {"session": settings})
        assert event.info is not None
        return event.info

    async def send_text(self, text: str, *, metadata: t.Labels | None = None) -> t.ResponseRef:
        """Start a typed user turn. Wait for readiness and return at response creation."""
        self._text(text)
        return await self._create(
            {
                "prism_input_text": text,
                "metadata": p.request_metadata(metadata, {"prism_cause": "user_text"}),
            },
            p.TEXT,
        )

    async def request_reply(
        self,
        *,
        instruction: str | None = None,
        say: str | None = None,
        interruptible: bool | None = None,
        tool_call: t.ToolCallRef | None = None,
        metadata: t.Labels | None = None,
    ) -> t.ResponseRef:
        """Ask for a reply without new caller input.

        say is words Prism says as written, without the model; not with instruction or
        tool_call, since the model writes a tool's report. interruptible False keeps the
        caller from cutting the reply off: it plays to its end, then Prism answers what the
        caller said over it.
        """
        body: dict[str, object] = {
            "metadata": p.request_metadata(metadata, {"prism_cause": "proactive"})
        }
        if instruction is not None:
            self._text(instruction)
            body["prism_instruction"] = instruction
        if say is not None:
            if instruction is not None:
                raise RimeInputError("Set either say or instruction, not both")
            if tool_call is not None:
                raise RimeInputError("say cannot report a tool call: the model writes the report")
            self._text(say)
            body["say"] = say
        if interruptible is not None:
            if not isinstance(interruptible, bool):
                raise RimeInputError("interruptible must be a boolean")
            body["interruptible"] = interruptible
        if tool_call is not None:
            response = self._response(tool_call)
            if response.calls[tool_call.call_id] is None:
                raise RimeInputError("Record the tool result before requesting its report")
            body["prism_call_id"] = tool_call.call_id
        return await self._create(body)

    async def get_history(self) -> tuple[t.HistoryItem, ...]:
        """Read the items the next reply would see, in server order."""
        return (await self._request(p.GET_HISTORY, {})).items

    async def delete_item(self, item_id: str) -> None:
        """Hide an item from future replies. A call and its result are hidden together."""
        if not isinstance(item_id, str) or not item_id:
            raise RimeInputError("item_id must be a nonempty string")
        history_id(item_id)
        await self._request(p.DELETE_ITEM, {"item_id": item_id}, item_id)

    async def create_item(
        self, item: t.HistoryItem, *, previous_item_id: str | None = None
    ) -> t.ItemRef:
        """Add history without a reply. Placement is after the anchor's whole turn.

        Omit the anchor to append; use root to insert first. Tool results follow
        their calls and cannot take an anchor. The server validates item identity.
        """
        value = item_settings(item)
        body: dict[str, object] = {"item": value}
        if previous_item_id is not None:
            if not isinstance(previous_item_id, str) or not previous_item_id:
                raise RimeInputError("previous_item_id must be a nonempty string")
            if isinstance(item, t.HistoryFunctionResult):
                raise RimeInputError("tool results cannot take previous_item_id")
            body["previous_item_id"] = history_id(previous_item_id)
        if isinstance(item, t.HistoryFunctionResult):
            result = await self._request(p.HISTORY_RESULT, body, item.call_id)
            created_id = result.item_id
        else:
            created_id = (await self._request(p.HISTORY_ITEM, body)).item_id
        if not created_id or (item.id is not None and item.id != created_id):
            error = RimeStreamError("History acknowledgment names an invalid item")
            self._fail(error)
            raise error
        return t.ItemRef(session_id=self.info.session_id, item_id=created_id)

    async def add_message(self, role: Literal["user", "assistant"], text: str) -> t.ItemRef:
        if role not in ("user", "assistant"):
            raise RimeInputError("History role must be user or assistant")
        self._text(text)
        return await self.create_item(t.HistoryMessage(role=role, text=text))

    async def submit_tool_result(self, call: t.ToolCallRef, output: str) -> None:
        self._response(call)
        await self._shielded(self._submit_tool_result(call, output))

    async def _submit_tool_result(self, call: t.ToolCallRef, output: str) -> None:
        async with self._tool_lock:
            response = self._response(call)
            digest = await self._send_call_output(
                call.call_id, output, response.calls[call.call_id]
            )
            if digest is not None:
                response.calls[call.call_id] = digest
                response.changed.set()

    async def answer_delegation(self, delegation: t.DelegationRef, output: str) -> None:
        """Send your expert's advice for a delegation; return when Prism takes it.

        ``output`` is the advice as text, ``{"answer": "..."}``, or ``{"status": "failed"}``
        when the expert has none. It goes as the call's tool result. The same answer
        again sends nothing; a different one raises RimeInputError. Prism refuses advice
        after the delegation timed out with ``conflict``.
        """
        self._delegation(delegation)
        await self._shielded(self._answer_delegation(delegation, output))

    async def _answer_delegation(self, delegation: t.DelegationRef, output: str) -> None:
        async with self._tool_lock:
            self._delegation(delegation)
            # The acknowledgment records the answer: see _dispatch.
            await self._send_call_output(
                delegation.delegation_id,
                output,
                self._delegations.answer_digest(delegation.delegation_id),
            )

    def _delegation(self, ref: t.DelegationRef) -> None:
        self._check()
        if ref.session_id != self.info.session_id:
            raise RimeInputError("Reference belongs to another session")
        if not self._delegations.knows(ref.delegation_id):
            raise RimeInputError("Unknown or expired delegation reference")

    async def _send_call_output(
        self, call_id: str, output: str, recorded: str | None
    ) -> str | None:
        """Send a call's result once, as tool results and delegation answers both go.

        Returns the result's digest, or None when Prism already took this result.
        """
        if not isinstance(output, str):
            raise RimeInputError("Tool output must be a string")
        digest = hashlib.sha256(output.encode()).hexdigest()
        if recorded is not None:
            if recorded != digest:
                raise RimeInputError("A recorded tool result cannot change")
            return None
        await self._request(
            p.TOOL_RESULT,
            {"item": {"type": "function_call_output", "call_id": call_id, "output": output}},
            call_id,
        )
        return digest

    async def _shielded(self, operation: Any) -> None:
        """Run an operation that must finish its request even if the caller is cancelled."""
        if len(self._tasks) >= _LIMIT:
            operation.close()
            raise RimeResourceLimitError("Too many pending realtime operations")
        task = asyncio.create_task(operation)
        self._tasks.add(task)
        task.add_done_callback(self._tasks.discard)
        task.add_done_callback(lambda done: None if done.cancelled() else done.exception())
        await asyncio.shield(task)

    async def continue_reply(
        self, parent: t.ResponseRef, *, metadata: t.Labels | None = None
    ) -> t.ResponseRef:
        response = self._response(parent)
        request_metadata = p.request_metadata(
            metadata,
            {
                "prism_cause": "tool_continuation",
                "prism_parent_response_id": parent.response_id,
            },
        )
        try:
            async with asyncio.timeout(self._timeouts.ready_s):
                while True:
                    self._check()
                    if parent.response_id != self._latest or response.continued:
                        raise RimeInputError("The tool round is superseded or already continued")
                    if (
                        response.done.is_set()
                        and response.calls
                        and all(v is not None for v in response.calls.values())
                    ):
                        break
                    if response.done.is_set() and not response.calls:
                        raise RimeInputError("The response has no tool calls")
                    response.changed.clear()
                    await response.changed.wait()
        except TimeoutError:
            raise t.RealtimeAdmissionTimeout(
                "Tool results or parent completion did not arrive before ready_s expired"
            ) from None
        return (
            await self._request(
                p.CREATE,
                {"response": {"metadata": request_metadata}},
                continuation=response,
            )
        ).response

    async def cancel(self, response: t.ResponseRef) -> None:
        """Request a stop if needed; return when the response is terminal.

        A response can finish before cancellation takes effect. Read its
        ResponseEnded event for the actual status; returning does not imply a
        cancelled status. A refusal received before the terminal event raises.
        """
        state = self._response(response)
        async with state.cancel_lock:
            if not state.done.is_set():
                await self._request(
                    p.CANCEL, {"response_id": response.response_id}, response.response_id
                )

    async def set_response_metadata(self, metadata: t.Labels) -> None:
        """Replace the labels later replies carry; a reply already started keeps its own.

        Returns once Prism confirms the change.
        """
        labels = p.response_metadata(metadata)
        await self._request(p.UPDATE, {"session": {"prism_response_metadata": labels}})

    async def clear_audio(self) -> None:
        async with self._audio_lock, self._clear_lock:
            await self._request(p.CLEAR, {})

    async def start_turn(self) -> None:
        """Start the user's turn here, for example as a push-to-talk button goes down.

        Only with client_ends_turns. Audio sent before this is not part of the turn.
        Prism announces the turn with SpeechStarted and cuts off any reply.
        Prism sends no acknowledgment; a refusal arrives as a FaultEvent.
        """
        self._require_client_turns()
        async with self._audio_lock:
            await self._send_unacknowledged("prism.input_audio_buffer.start")

    async def end_turn(self) -> None:
        """End the user's turn at the audio sent so far, for example as a button goes up.

        With client_ends_turns, this returns once Prism commits the turn, and raises
        RimeRealtimeError if Prism refuses it, as it refuses a press under 100 ms.
        Prism then waits for reply_to_turns. Otherwise Prism replies as when it ends
        the turn itself; it sends no acknowledgment, and a refusal arrives as a
        FaultEvent.
        """
        async with self._audio_lock:
            if self.info.client_ends_turns:
                await self._request(p.COMMIT, {})
            else:
                # A commit just after Prism ended the turn itself gets no answer.
                await self._send_unacknowledged("input_audio_buffer.commit")

    async def reply_to_turns(self, *, metadata: t.Labels | None = None) -> t.ResponseRef:
        """Ask for the reply to the conversation as it is, after end_turn.

        Only with client_ends_turns. The reply answers every turn ended since the
        last reply. This first waits until the last reply has ended and finished
        playing, for at most ready_s, then raises RealtimeAdmissionTimeout. Each
        call asks for a reply, so two calls get two replies.
        """
        self._require_client_turns()
        body: dict[str, object] = {}
        if metadata is not None:
            body["metadata"] = p.request_metadata(metadata, {})
        return await self._create(body)

    def _require_client_turns(self) -> None:
        self._check()
        if not self.info.client_ends_turns:
            raise RimeInputError("This needs a session opened with client_ends_turns")

    async def _send_unacknowledged(self, kind: str) -> None:
        # Prism answers these only with a correlated error, which reaches the event stream.
        await self._send({"type": kind, "event_id": "evt_" + uuid.uuid4().hex})

    async def send_audio(self, chunk: t.AudioChunk) -> None:
        """Send one bounded chunk with transport backpressure.

        The chunk's encoding must match the session's audio_format. Format changes
        reset the resampler. Cancellation after submission starts closes the session
        because some of the chunk may already be buffered.
        """
        async with self._audio_lock:
            self._check()
            if len(chunk.data) > 192000:
                raise RimeAudioFormatError("Send audio in chunks of at most 192000 bytes")
            audio = p.AUDIO_WIRE[self._audio_format]
            if chunk.format.encoding != audio.encoding:
                raise RimeAudioFormatError(
                    f"This session takes {audio.encoding} audio, set by audio_format at connect"
                )
            previous = self._input_converter
            submitted = asyncio.Event()
            if audio.converts_input:
                self._input_converter = (
                    previous.clone()
                    if previous is not None and previous.format == chunk.format
                    else InputConverter(chunk.format)
                )
                data = self._input_converter.process(chunk.data)
            else:
                data = chunk.data
            # 40 ms per wire append; no unbounded queue of encoded microphone data.
            step = audio.append_bytes
            try:
                for offset in range(0, len(data), step):
                    await self._send(
                        {
                            "type": "input_audio_buffer.append",
                            "audio": base64.b64encode(data[offset : offset + step]).decode("ascii"),
                        },
                        submitted=submitted,
                    )
            except asyncio.CancelledError:
                if submitted.is_set():
                    self._fail(
                        RimeStreamError("Realtime audio submission cancelled; outcome unknown")
                    )
                else:
                    self._input_converter = previous
                raise

    async def report_playback(self, report: t.PlaybackReport) -> None:
        if isinstance(report, t.PlaybackInterrupted):
            state = self._response(report.output.response)
            if report.output not in state.outputs:
                raise RimeInputError("Unknown output reference")
            async with self._truncate_lock:
                body = {
                    "item_id": report.output.item_id,
                    "content_index": report.output.content_index,
                    "audio_end_ms": report.audio_end_ms,
                }
                if report.audio_transcript is not None:
                    body["audio_transcript"] = report.audio_transcript
                await self._request(p.TRUNCATE, body, report.output.item_id)
        else:
            state = self._response(report.response)
            try:
                await asyncio.wait_for(state.done.wait(), self._timeouts.ready_s)
            except TimeoutError:
                raise RimeTimeoutError(
                    "Response did not finish before playback report deadline"
                ) from None
            self._check()
            if state.token:
                await self._send(
                    {
                        "type": "prism.playback.drained",
                        "response_id": report.response.response_id,
                        "drain_token": state.token,
                        "played_ms": report.played_ms,
                        "audible_tail_ms": report.audible_tail_ms,
                    }
                )

    def _settle(self, key: str | None, result: p.Acknowledgment) -> None:
        pending = self._pending.get(key or "")
        if pending is not None:
            pending.request.result(result)
            if not pending.future.done():
                pending.future.set_result(result)

    def _pending_commit(self) -> str | None:
        # The audio lock keeps at most one commit waiting. With client-ended turns,
        # only a commit commits a turn, so Prism's next answer about one is its own.
        return next(
            (key for key, pending in self._pending.items() if pending.request is p.COMMIT),
            None,
        )

    def _reject(self, key: str | None, error: RimeError) -> None:
        pending = self._pending.get(key or "")
        if pending is not None and not pending.future.done():
            pending.future.set_exception(error)

    def _fail(self, error: RimeError) -> None:
        if self._closed:
            return
        self._failure = error
        self._closed = True
        if self._reviews is not None:
            self._reviews.cancel()
        self._ready.set()
        for state in self._responses.values():
            state.done.set()
            state.changed.set()
        for pending in self._pending.values():
            if not pending.future.done():
                pending.future.set_exception(error)
        if not self._created.done():
            self._created.set_exception(error)
        if self._queue.full():
            self._queue.get_nowait()
        self._queue.put_nowait(None)
        self._background(self._socket.close())

    async def _read(self) -> None:
        try:
            async for raw in self._socket:
                event = p.decode(
                    raw,
                    self._created.result().id if self._created.done() else None,
                    self._audio_format,
                )
                if event is not None:
                    self._dispatch(event)
            if not self._closed:
                self._fail(
                    RimeStreamError(
                        "Realtime connection closed; reconnect is not automatic",
                        close_code=_received_close_code(getattr(self._socket, "close_code", None)),
                    )
                )
        except asyncio.CancelledError:
            raise
        except Exception as error:  # noqa: BLE001 -- reader failures terminate the public session
            self._fail(
                error
                if isinstance(error, RimeError)
                else RimeStreamError(
                    "Invalid event or lost realtime connection",
                    close_code=_received_close_code(error.rcvd.code)
                    if isinstance(error, ConnectionClosed) and error.rcvd is not None
                    else None,
                )
            )
        finally:
            await self._socket.close()

    def _dispatch(self, event: p.ServerEvent) -> None:
        payload, echo = event.payload, event.request_id
        if isinstance(payload, t.ReviewRequest):
            if self._reviews is None:
                raise RimeStreamError("Speech review arrived without a configured callback")
            self._reviews.receive(payload)
            return
        if isinstance(payload, p.ResponseEnded) and self._reviews is not None:
            self._reviews.end(payload.response.response_id)
        if isinstance(payload, p.SessionIdleTimeout):
            self._fail(t.RealtimeIdleTimeout(payload.idle_timeout_s, payload.reason))
            return
        # Reject mismatched echoed acknowledgments before changing session state.
        if isinstance(
            payload,
            (
                p.SessionUpdated,
                p.ItemCreated,
                p.ToolResultCreated,
                p.HistoryListed,
                p.ItemDeleted,
                t.ResponseStarted,
            ),
        ):
            pending = self._pending.get(echo or "")
            if pending and not (
                isinstance(payload, p.ItemCreated) and pending.request.allows_item_created
            ):
                pending.request.result(payload)
            if (
                pending
                and pending.requires_item_id
                and (
                    not isinstance(payload, (p.ItemCreated, p.ToolResultCreated))
                    or not payload.item_id
                    or (
                        pending.expected_item_id is not None
                        and pending.expected_item_id != payload.item_id
                    )
                )
            ):
                raise RimeStreamError("History acknowledgment names an invalid item")
            if (
                pending
                and isinstance(payload, p.ToolResultCreated)
                and pending.target != payload.call_id
            ):
                raise RimeStreamError("Tool result acknowledgment names another call")
        if isinstance(payload, p.SessionCreated):
            if not self._created.done():
                self._created.set_result(payload.session)
            return
        if isinstance(payload, p.SessionUpdated):
            view = payload.session
            pending = self._pending.get(echo or "")
            if pending is None:
                return
            fallback = self._info.interrupt_on_speech if self._info else True
            if pending and pending.interrupt_on_speech is not None:
                fallback = pending.interrupt_on_speech
            self._info = t.SessionInfo(
                session_id=self._session_id(),
                model="prism",
                version=view.version
                if view.version is not None
                else self._info.version
                if self._info is not None
                else self._created.result().version,
                speed=view.speed,
                reasoning_effort=view.reasoning_effort,
                review=view.review,
                voice=view.voice,
                language=view.language,
                interrupt_on_speech=view.interrupt_on_speech
                if view.interrupt_on_speech is not None
                else fallback,
                tool_result_timeout_s=view.tool_result_timeout_s,
                tool_continuation_timeout_s=view.tool_continuation_timeout_s,
                turn_detection=view.turn_detection,
                # Only the first update decides this, so a later view cannot undo it.
                client_ends_turns=view.client_ends_turns
                or (self._info is not None and self._info.client_ends_turns),
                settings_revision=view.settings_revision,
                truncation=view.truncation,
                request_id=view.request_id,
                response_metadata=view.response_metadata,
                barge_in_opener=view.barge_in_opener,
                empty_reply=view.empty_reply,
                context_terms=view.context_terms,
                custom_lexicon=view.custom_lexicon,
                greeting=view.greeting,
                silence_prompts=view.silence_prompts,
                delegation=view.delegation,
                input_audio_format=view.input_audio_format,
                output_audio_format=view.output_audio_format,
            )
            self._interruption_policies.record(
                view.settings_revision, self._info.interrupt_on_speech
            )
            self._settle(echo, replace(payload, info=self._info))
            return
        if isinstance(payload, p.ItemDeleted):
            pending = self._pending.get(echo or "")
            if pending and pending.target != payload.item_id:
                raise RimeStreamError("Deletion acknowledgment names another item")
            self._settle(echo, payload)
            return
        if isinstance(payload, p.HistoryListed):
            self._settle(echo, payload)
            return
        if isinstance(payload, p.ToolResultCreated):
            pending = self._pending.get(echo or "")
            if pending and pending.tool_output_digest is not None:
                if self._delegations.knows(payload.call_id):
                    self._delegations.answered(payload.call_id, pending.tool_output_digest)
                for response in self._responses.values():
                    if (
                        payload.call_id in response.calls
                        and response.calls[payload.call_id] is None
                    ):
                        response.calls[payload.call_id] = pending.tool_output_digest
                        response.changed.set()
                self._prune_responses()
            self._settle(echo, payload)
            return
        if isinstance(payload, p.ItemCreated):
            pending = self._pending.get(echo or "")
            if pending and pending.request.allows_item_created:
                pending.item_id = payload.item_id
            else:
                self._settle(echo, payload)
            return
        if isinstance(payload, p.AudioCleared):
            for key, pending in self._pending.items():
                if pending.request.kind == "input_audio_buffer.clear":
                    self._input_converter = None
                    self._settle(key, payload)
                    break
            return
        if isinstance(payload, t.ItemTruncated):
            for key, pending in self._pending.items():
                if (
                    pending.request.kind == "conversation.item.truncate"
                    and pending.target == payload.item_id
                    and payload.content_index == 0
                ):
                    self._settle(key, payload)
            self._publish(
                payload,
                event_id=event.event_id,
                request_id=echo,
                server_time_ms=event.server_time_ms,
            )
            return
        if isinstance(payload, t.InputReady):
            self._ready_epoch += 1
            self._ready.set()
        elif isinstance(payload, t.SpeechStarted):
            self._ready_epoch += 1
            self._ready.clear()
            for state in self._responses.values():
                state.changed.set()
            self._latest = None
        elif isinstance(payload, t.ResponseStarted):
            ref = payload.response
            if (
                ref.response_id in self._responses
                or ref.response_id in self._completed_response_ids
            ):
                raise RimeStreamError("Duplicate response.created")
            if sum(self._protected(state) for state in self._responses.values()) >= _LIMIT:
                raise RimeResourceLimitError("Too many protected realtime responses")
            # Prism finishes a greeting or a reply that cannot be interrupted, so playback must
            # not cut it. The request decides before any settings revision does.
            pending = self._pending.get(echo or "")
            if (payload.cause == "greeting" and not self._greeting_interruptible) or (
                pending is not None and pending.interruptible is False
            ):
                self._response_on_speech[ref] = _OnSpeech.PROTECTED
            elif self._interruption_policies.resolve(payload.settings_revision):
                self._response_on_speech[ref] = _OnSpeech.CUT
            else:
                self._response_on_speech[ref] = _OnSpeech.PLAY_ON
            self._responses[ref.response_id] = _Response(ref)
            for state in self._responses.values():
                state.changed.set()
            self._latest = ref.response_id
            self._ready_epoch += 1
            self._prune_responses()
            self._ready.clear()
            self._settle(echo, payload)
        elif isinstance(payload, p.ResponseEnded):
            ended_state = self._responses.get(payload.response.response_id)
            if ended_state is None:
                if payload.response.response_id in self._completed_response_ids:
                    return
                raise RimeStreamError("Event refers to an unknown response")
            if ended_state.done.is_set():
                return
            state = ended_state
            state.token = payload.drain_token
            state.done.set()
            state.changed.set()
            self._prune_responses()
            for key, pending in self._pending.items():
                if (
                    pending.request.kind == "response.cancel"
                    and pending.target == state.ref.response_id
                ):
                    self._settle(key, payload)
            self._publish(
                t.ResponseEnded(
                    response=state.ref,
                    status=payload.status,
                    reason=payload.reason,
                    settings_revision=payload.settings_revision,
                    truncation=payload.truncation,
                    usage=payload.usage,
                ),
                event_id=event.event_id,
                request_id=echo,
                server_time_ms=event.server_time_ms,
            )
            return
        elif isinstance(payload, t.ToolCall):
            state = self._responses[payload.call.response_id]
            call_id = payload.call.call_id
            if call_id in state.calls:
                return
            if any(call_id in other.calls for other in self._responses.values()):
                raise RimeStreamError("Tool call ID reused by another response")
            if len(state.calls) >= 128:
                raise RimeResourceLimitError("Too many tool calls in one response")
            if (
                not self._protected(state)
                and sum(self._protected(item) for item in self._responses.values()) >= _LIMIT
            ):
                raise RimeResourceLimitError("Too many protected realtime responses")
            state.calls[call_id] = None
            self._prune_responses()
        elif isinstance(payload, t.DelegationStarted):
            self._delegations.start(payload.delegation.delegation_id)
        elif isinstance(payload, t.DelegationEnded):
            self._delegations.end(payload.delegation.delegation_id)
        elif isinstance(payload, t.InputCommitted):
            self._settle(self._pending_commit(), payload)
        elif isinstance(payload, t.MessageStarted):
            state = self._responses[payload.output.response.response_id]
            if len(state.outputs) >= 128:
                raise RimeResourceLimitError("Too many messages in one response")
            state.outputs.add(payload.output)
        elif isinstance(payload, (t.TextDelta, t.TextDone, t.AudioDelta, t.AudioDone)):
            if payload.output.response.response_id not in self._responses:
                raise RimeStreamError("Event refers to an unknown response")
        elif isinstance(payload, t.FaultEvent):
            fault = payload.error
            error = t.RimeRealtimeError(fault)
            if fault.code in _NOT_READY:
                self._ready.clear()
            self._reject(fault.request_id, error)
            if fault.code == "pending_speech_overflow" and fault.request_id is None:
                # Prism refuses a commit over its pending audio budget without naming it.
                self._reject(self._pending_commit(), error)
            if fault.code == "typed_turn_superseded":
                for key, pending in self._pending.items():
                    if pending.item_id == fault.item_id and fault.item_id:
                        self._reject(key, error)
            if fault.scope == "session":
                self._fail(error)
                return
        self._publish(
            payload, event_id=event.event_id, request_id=echo, server_time_ms=event.server_time_ms
        )

    def _publish(
        self,
        payload: t.InputEvent
        | t.ResponseEvent
        | t.ItemTruncated
        | t.FaultEvent
        | t.DelegationEvent,
        *,
        event_id: str = "",
        request_id: str | None = None,
        server_time_ms: int | None = None,
    ) -> None:
        try:
            self._queue.put_nowait(
                t.SessionEvent(
                    session_id=self._session_id(),
                    event_id=event_id,
                    request_id=request_id,
                    payload=payload,
                    server_time_ms=server_time_ms,
                )
            )
        except asyncio.QueueFull:
            error = RimeResourceLimitError("Realtime event consumer is too slow")
            self._fail(error)
            raise error from None

    def _session_id(self) -> str:
        return self._created.result().id

    async def close(self) -> None:
        if self._close_task is None:
            self._close_task = asyncio.create_task(self._shutdown())
        await asyncio.shield(self._close_task)

    async def _shutdown(self) -> None:
        if not self._closed:
            error = RimeStreamError("Realtime session closed")
            _close_errors.add(error)
            self._fail(error)
            self._failure = None  # explicit close ends the iterator normally
        try:
            await self._socket.close()
        finally:
            for state in self._responses.values():
                state.holds = 0
            self._responses.clear()
            self._completed_response_ids.clear()
            self._response_on_speech.clear()
            self._reader.cancel()
            await asyncio.gather(self._reader, return_exceptions=True)
            if self._reviews is not None:
                await self._reviews.close()
            tasks = list(self._tasks)
            for task in tasks:
                task.cancel()
            await asyncio.gather(*tasks, return_exceptions=True)
            if self._created.done() and not self._created.cancelled():
                self._created.exception()
