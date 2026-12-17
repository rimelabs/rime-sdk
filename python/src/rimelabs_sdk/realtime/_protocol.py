# SPDX-License-Identifier: Apache-2.0
"""Validated protocol values. Unknown event kinds and extra fields remain open."""

from __future__ import annotations

import base64
import json
import math
import re
from dataclasses import dataclass, field
from typing import Generic, Literal, NoReturn, NotRequired, TypeAlias, TypedDict, TypeVar, cast

from .._errors import RimeInputError, RimeStreamError
from .._pcm import frame_bytes
from . import _types as t
from ._history import listed_item


class _Function(TypedDict):
    name: str
    description: str
    parameters: t.JsonObject


class _Tool(TypedDict):
    type: Literal["function"]
    function: _Function
    prism_filler: NotRequired[t.JsonObject]


class _LexiconEntry(TypedDict):
    spelling: str
    pronunciation: str


# Prism's names for its audio formats (rimelabs/rime#3562). audio/L16 is another name for pcm16.
AudioFormatName: TypeAlias = Literal["pcm16", "audio/L16", "audio/PCMU"]


@dataclass(frozen=True, kw_only=True)
class AudioWire:
    """What one session audio format means on the wire. Prism uses one encoding both ways."""

    name: AudioFormatName
    # Every name Prism may confirm for this format in a session view.
    confirmed_names: tuple[AudioFormatName, ...]
    # Whether session.update sends output_audio_format too. PCM16 leaves it out, as the
    # SDK always has, because Prism releases before rimelabs/rime#3562 refuse the field.
    sends_output_format: bool
    # The encoding of the chunks send_audio takes.
    encoding: Literal["pcm_s16le", "mulaw"]
    # Whether send_audio converts chunks to 16 kHz mono before sending. Mu-law needs no
    # conversion: PCMFormat allows it only at 8 kHz mono, which is what Prism takes.
    converts_input: bool
    # Bytes in one 40 ms input_audio_buffer.append.
    append_bytes: int
    # The format of response.audio.delta chunks.
    output: t.PCMFormat


AUDIO_WIRE: dict[t.RealtimeAudioFormat, AudioWire] = {
    "pcm16": AudioWire(
        name="pcm16",
        confirmed_names=("pcm16", "audio/L16"),
        sends_output_format=False,
        encoding="pcm_s16le",
        converts_input=True,
        append_bytes=1280,
        output=t.PCMFormat(sample_rate=24000),
    ),
    "mulaw": AudioWire(
        name="audio/PCMU",
        confirmed_names=("audio/PCMU",),
        sends_output_format=True,
        encoding="mulaw",
        converts_input=False,
        append_bytes=320,
        output=t.PCMFormat(sample_rate=8000, encoding="mulaw"),
    ),
}


class SessionSettings(TypedDict):
    modalities: list[Literal["text", "audio"]]
    input_audio_format: AudioFormatName
    output_audio_format: NotRequired[AudioFormatName]
    turn_detection: dict[str, t.JsonValue] | None
    tools: list[_Tool]
    context_terms: NotRequired[list[str]]
    custom_lexicon: NotRequired[list[_LexiconEntry]]
    barge_in_opener: NotRequired[t.JsonObject]
    empty_reply: NotRequired[t.JsonObject]
    voice: NotRequired[str]
    language: NotRequired[str]
    instructions: NotRequired[str]
    prism_response_metadata: NotRequired[t.Labels]
    truncation: NotRequired[t.JsonValue]
    speed: NotRequired[float]
    reasoning: NotRequired[dict[str, t.JsonValue]]
    prism_review: NotRequired[t.JsonObject]
    greeting: NotRequired[t.JsonObject]
    silence_prompts: NotRequired[t.JsonObject]
    delegation: NotRequired[t.JsonObject]


def response_metadata(value: object) -> t.Labels:
    """A copy of the client's labels for every reply: keys to strings."""
    if not isinstance(value, dict) or not all(
        isinstance(key, str) and isinstance(label, str) for key, label in value.items()
    ):
        raise RimeInputError("response_metadata must map keys to strings")
    return dict(value)


def request_metadata(value: t.Labels | None, reserved: dict[str, str]) -> dict[str, str]:
    """Copy one reply's labels and add protocol fields owned by the SDK."""
    labels = {} if value is None else response_metadata(value)
    if any(key.startswith("prism_") for key in labels):
        raise RimeInputError("request metadata keys cannot start with prism_")
    return {**labels, **reserved}


class SessionPatch(TypedDict, total=False):
    truncation: t.JsonValue
    voice: str
    instructions: str
    tools: list[_Tool]
    context_terms: list[str]
    custom_lexicon: list[_LexiconEntry]
    barge_in_opener: t.JsonObject
    empty_reply: t.JsonObject
    turn_detection: dict[str, t.JsonValue]
    speed: float
    reasoning: dict[str, t.JsonValue]
    # None turns the silence prompts off.
    silence_prompts: t.JsonObject | None
    delegation: t.JsonObject


@dataclass(frozen=True, kw_only=True)
class SessionView:
    delegation: t.ClientDelegation | None = None
    speed: float | None = None
    reasoning_effort: t.ReasoningEffort | Literal["unknown"] | None = None
    language: str | None = None
    version: str | None = None
    context_terms: tuple[str, ...] | None = None
    custom_lexicon: tuple[t.PronunciationEntry, ...] | None = None
    greeting: t.Greeting | None = None
    silence_prompts: t.SilencePrompts | None = None
    review: t.ReviewSettings | None = None
    truncation: t.Truncation | None = None
    settings_revision: int | None = None
    id: str
    request_id: str | None
    response_metadata: t.Labels | None
    voice: str
    interrupt_on_speech: bool | None
    tool_result_timeout_s: float | None
    tool_continuation_timeout_s: float | None
    turn_detection: t.TurnDetectionInfo
    client_ends_turns: bool = False
    barge_in_opener: t.AddedLineSettingInfo
    empty_reply: t.AddedLineSettingInfo
    input_audio_format: t.RealtimeAudioFormat = "pcm16"
    output_audio_format: t.RealtimeAudioFormat = "pcm16"


@dataclass(frozen=True, kw_only=True)
class SessionCreated:
    session: SessionView
    kind: Literal["session.created"] = field(default="session.created", init=False)


@dataclass(frozen=True, kw_only=True)
class SessionUpdated:
    session: SessionView
    info: t.SessionInfo | None = None
    kind: Literal["session.updated"] = field(default="session.updated", init=False)


@dataclass(frozen=True, kw_only=True)
class ItemCreated:
    item_id: str
    kind: Literal["item.created"] = field(default="item.created", init=False)


@dataclass(frozen=True, kw_only=True)
class ToolResultCreated:
    item_id: str | None = None
    call_id: str
    kind: Literal["tool.result.created"] = field(default="tool.result.created", init=False)


@dataclass(frozen=True, kw_only=True)
class HistoryListed:
    items: tuple[t.HistoryItem, ...]
    kind: Literal["history.listed"] = field(default="history.listed", init=False)


@dataclass(frozen=True, kw_only=True)
class ItemDeleted:
    item_id: str
    kind: Literal["item.deleted"] = field(default="item.deleted", init=False)


@dataclass(frozen=True, kw_only=True)
class AudioCleared:
    kind: Literal["audio.cleared"] = field(default="audio.cleared", init=False)


@dataclass(frozen=True, kw_only=True)
class SessionIdleTimeout:
    idle_timeout_s: float
    reason: t.IdleTimeoutReason
    kind: Literal["session.idle_timeout"] = field(default="session.idle_timeout", init=False)


@dataclass(frozen=True, kw_only=True)
class ResponseEnded(t.ResponseEnded):
    drain_token: str | None


Acknowledgment: TypeAlias = (
    SessionUpdated
    | HistoryListed
    | ItemDeleted
    | ItemCreated
    | ToolResultCreated
    | AudioCleared
    | t.InputCommitted
    | t.ItemTruncated
    | t.ResponseStarted
    | ResponseEnded
)
ServerPayload: TypeAlias = (
    SessionCreated
    | Acknowledgment
    | t.InputEvent
    | t.MessageStarted
    | t.TextDelta
    | t.TextDone
    | t.AudioDelta
    | t.AudioDone
    | t.ToolCall
    | t.FaultEvent
    | SessionIdleTimeout
    | t.ReviewRequest
    | t.DelegationStarted
    | t.DelegationEnded
)


@dataclass(frozen=True, kw_only=True)
class ServerEvent:
    server_time_ms: int | None = None
    event_id: str
    request_id: str | None
    payload: ServerPayload


RequestKind: TypeAlias = Literal[
    "session.update",
    "conversation.item.create",
    "prism.conversation.get",
    "conversation.item.delete",
    "response.create",
    "response.cancel",
    "input_audio_buffer.clear",
    "input_audio_buffer.commit",
    "conversation.item.truncate",
]
ResultT_co = TypeVar("ResultT_co", bound=Acknowledgment, covariant=True)


@dataclass(frozen=True)
class Request(Generic[ResultT_co]):
    """Each request carries and checks the type of its acknowledgment."""

    kind: RequestKind
    result_type: type[ResultT_co]
    allows_item_created: bool = False

    def result(self, event: Acknowledgment) -> ResultT_co:
        if not isinstance(event, self.result_type):
            raise RimeStreamError(f"Unexpected {event.kind} acknowledgment for {self.kind}")
        return event


UPDATE = Request("session.update", SessionUpdated)
GET_HISTORY = Request("prism.conversation.get", HistoryListed)
DELETE_ITEM = Request("conversation.item.delete", ItemDeleted)
ITEM = Request("conversation.item.create", ItemCreated)
TOOL_RESULT = Request("conversation.item.create", ToolResultCreated)
HISTORY_ITEM = Request("conversation.item.create", ItemCreated)
HISTORY_RESULT = Request("conversation.item.create", ToolResultCreated)
CREATE = Request("response.create", t.ResponseStarted)
TEXT = Request("response.create", t.ResponseStarted, allows_item_created=True)
CANCEL = Request("response.cancel", ResponseEnded)
CLEAR = Request("input_audio_buffer.clear", AudioCleared)
COMMIT = Request("input_audio_buffer.commit", t.InputCommitted)
TRUNCATE = Request("conversation.item.truncate", t.ItemTruncated)


def _invalid(name: str) -> NoReturn:
    raise RimeStreamError(f"Invalid realtime field: {name}")


def _object(value: object, name: str) -> dict[str, object]:
    if not isinstance(value, dict):
        _invalid(name)
    return cast(dict[str, object], value)


def _string(value: object, name: str) -> str:
    if not isinstance(value, str):
        _invalid(name)
    return value


def _id(value: object, name: str) -> str:
    result = _string(value, name)
    if not result:
        _invalid(name)
    return result


def _optional_string(value: object, name: str) -> str | None:
    return None if value is None else _string(value, name)


def _optional_id(value: object, name: str) -> str | None:
    return None if value is None else _id(value, name)


def _integer(value: object, name: str) -> int:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        _invalid(name)
    if not 0 <= value <= 9007199254740991 or int(value) != value:
        _invalid(name)
    return int(value)


def _revision(value: dict, name: str) -> int | None:
    return (
        _integer(value["prism_settings_revision"], name)
        if "prism_settings_revision" in value
        else None
    )


def _response_truncation(response: dict) -> t.ResponseTruncation | None:
    if "prism_truncation" not in response:
        return None
    value = _object(response["prism_truncation"], "response.prism_truncation")
    count = _integer(value.get("items_left_out"), "prism_truncation.items_left_out")
    if count == 0:
        _invalid("prism_truncation.items_left_out")
    return t.ResponseTruncation(
        items_left_out=count,
        first_kept_item_id=(
            _string(value["first_kept_item_id"], "prism_truncation.first_kept_item_id")
            if "first_kept_item_id" in value
            else None
        ),
    )


def _response_usage(response: dict[str, object]) -> t.ResponseUsage | None:
    value = response.get("usage")
    if value is None:
        return None
    usage = _object(value, "response.usage")
    return t.ResponseUsage(
        input_tokens=_integer(usage.get("input_tokens"), "response.usage.input_tokens"),
        output_tokens=_integer(usage.get("output_tokens"), "response.usage.output_tokens"),
        total_tokens=_integer(usage.get("total_tokens"), "response.usage.total_tokens"),
        context_window=_integer(usage.get("context_window"), "response.usage.context_window"),
    )


def _duration(value: object, name: str) -> float | None:
    if value is None:
        return None
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        _invalid(name)
    if not math.isfinite(value) or value <= 0:
        _invalid(name)
    return float(value)


def truncation_settings(value: t.Truncation) -> t.JsonValue:
    """Serialize an explicit setting; callers omit None for older servers."""
    if isinstance(value, str) and value in ("auto", "disabled"):
        return value
    if isinstance(value, t.RetentionRatio):
        return {"type": "retention_ratio", "retention_ratio": value.retention_ratio}
    raise RimeInputError("truncation must be auto, disabled, or RetentionRatio")


def _truncation(value: object) -> t.Truncation:
    if isinstance(value, str) and value in ("auto", "disabled"):
        return cast(t.Truncation, value)
    if isinstance(value, dict) and value.get("type") == "retention_ratio":
        try:
            return t.RetentionRatio(cast(float, value.get("retention_ratio")))
        except RimeInputError:
            pass
    _invalid("session.truncation")


def _optional_integer(view: dict[str, object], name: str, minimum: int, maximum: int) -> int | None:
    if name not in view:
        return None
    value = _integer(view[name], name)
    if not minimum <= value <= maximum:
        _invalid(name)
    return value


def _phrases(view: dict[str, object], name: str) -> tuple[str, ...] | None:
    if name not in view:
        return None
    value = view[name]
    if not isinstance(value, list) or len(value) > 100:
        _invalid(name)
    return tuple(_string(item, name) for item in value)


def _context_terms(value: object) -> tuple[str, ...]:
    if not isinstance(value, list):
        _invalid("session.context_terms")
    return tuple(_string(term, "session.context_terms") for term in value)


def _custom_lexicon(value: object) -> tuple[t.PronunciationEntry, ...]:
    if not isinstance(value, list):
        _invalid("session.custom_lexicon")
    entries = [_object(entry, "session.custom_lexicon") for entry in value]
    return tuple(
        t.PronunciationEntry(
            spelling=_string(entry.get("spelling"), "session.custom_lexicon.spelling"),
            pronunciation=_string(
                entry.get("pronunciation"), "session.custom_lexicon.pronunciation"
            ),
        )
        for entry in entries
    )


def _line(view: dict[str, object], name: str) -> dict[str, str]:
    return {
        key: _string(view[key], f"{name}.{key}") for key in ("text", "instruction") if key in view
    }


def _greeting(value: object) -> t.Greeting:
    view = _object(value, "session.greeting")
    # Prism fills in interruptible. The SDK holds no default, so an absent one stays None.
    interruptible: bool | None = None
    if "interruptible" in view:
        value = view["interruptible"]
        if not isinstance(value, bool):
            _invalid("session.greeting.interruptible")
        interruptible = value
    try:
        return t.Greeting(**_line(view, "session.greeting"), interruptible=interruptible)
    except RimeInputError:
        _invalid("session.greeting")


def _silence_prompts(value: object) -> t.SilencePrompts:
    view = _object(value, "session.silence_prompts")
    name = "session.silence_prompts.prompts"
    prompts = view.get("prompts")
    if not isinstance(prompts, list):
        _invalid(name)
    # Prism fills in then. The SDK holds no default, so an absent one stays None.
    then: Literal["wait", "end", "unknown"] | None = None
    if "then" in view:
        value = _string(view["then"], "session.silence_prompts.then")
        then = cast(Literal["wait", "end"], value) if value in ("wait", "end") else "unknown"
    try:
        return t.SilencePrompts(
            after_ms=_integer(view.get("after_ms"), "session.silence_prompts.after_ms"),
            prompts=tuple(t.SpokenLine(**_line(_object(line, name), name)) for line in prompts),
            then=then,
        )
    except RimeInputError:
        _invalid("session.silence_prompts")


def _review(value: object) -> t.ReviewSettings:
    view = _object(value, "prism_review")
    action = view.get("on_timeout")
    policy: t.Stop | t.Speak | t.Say
    if action == "stop":
        policy = t.Stop()
    elif action == "speak":
        policy = t.Speak()
    elif action == "say":
        policy = t.Say(_string(view.get("timeout_line"), "timeout_line"))
    else:
        _invalid("prism_review.on_timeout")
    if action != "say" and "timeout_line" in view:
        _invalid("prism_review.timeout_line")
    try:
        return t.ReviewSettings(
            timeout_ms=_integer(view.get("timeout_ms"), "timeout_ms"), on_timeout=policy
        )
    except RimeInputError:
        _invalid("prism_review")


def _added_line(view: dict[str, object], name: str) -> t.AddedLineSettingInfo:
    """Read an added line as Prism sent it. Absent means Prism's default, auto. A type
    this SDK does not know reads as unknown; fields beside the type are ignored."""
    if name not in view:
        return t.AddedLineSetting(type="auto")
    setting = _object(view[name], f"session.{name}")
    kind = _string(setting.get("type"), f"session.{name}.type")
    if kind == "text":
        return t.AddedLineSetting(
            type="text", text=_string(setting.get("text"), f"session.{name}.text")
        )
    if kind in ("auto", "none"):
        return t.AddedLineSetting(type=cast(Literal["auto", "none"], kind))
    return "unknown"


def _delegation(value: object) -> t.ClientDelegation | None:
    """The session's delegation; None for a type this SDK does not know."""
    view = _object(value, "session.delegation")
    kind = _string(view.get("type"), "session.delegation.type")
    if kind != "client":
        return None
    client = _object(view.get("client"), "session.delegation.client")
    timeout_ms = _optional_integer(client, "timeout_ms", 1000, 300000)
    if timeout_ms is None:
        _invalid("session.delegation.client.timeout_ms")
    filler_view = _object(view.get("filler"), "session.delegation.filler")
    filler_type = _string(filler_view.get("type"), "session.delegation.filler.type")
    filler = None
    if filler_type in ("default", "text", "none"):
        try:
            filler = t.DelegationFiller(
                type=cast(Literal["default", "text", "none"], filler_type),
                text=_optional_string(filler_view.get("text"), "session.delegation.filler.text"),
            )
        except RimeInputError:
            _invalid("session.delegation.filler")
    return t.ClientDelegation(timeout_ms=timeout_ms, filler=filler)


def _confirmed_audio_format(view: dict[str, object], name: str) -> t.RealtimeAudioFormat:
    """Read a confirmed audio format by Prism's exact name. A server that leaves it out
    predates mu-law and speaks only PCM16."""
    if name not in view:
        return "pcm16"
    value = _string(view[name], f"session.{name}")
    for audio_format, wire in AUDIO_WIRE.items():
        if value in wire.confirmed_names:
            return audio_format
    _invalid(f"session.{name}")


def _session(value: object) -> SessionView:
    view = _object(value, "session")
    # turn_detection null: the client ends every turn, and there is no detection to report.
    client_ends_turns = "turn_detection" in view and view["turn_detection"] is None
    detection = (
        _object(view["turn_detection"], "session.turn_detection")
        if "turn_detection" in view and not client_ends_turns
        else {}
    )
    eagerness = None
    if "eagerness" in detection:
        value = _string(detection["eagerness"], "session.turn_detection.eagerness")
        eagerness = value if value in ("low", "medium", "high", "auto") else "unknown"
    end_timeout = None
    if "prism_end_of_turn_timeout_ms" in detection:
        end_timeout = _integer(
            detection["prism_end_of_turn_timeout_ms"],
            "session.turn_detection.prism_end_of_turn_timeout_ms",
        )
        if not 1000 <= end_timeout <= 10000:
            _invalid("session.turn_detection.prism_end_of_turn_timeout_ms")
    waits = (
        _object(view["prism_tool_waits"], "session.prism_tool_waits")
        if "prism_tool_waits" in view
        else {}
    )
    if "prism_tool_waits" in view and (
        "result_timeout_s" not in waits or "continuation_timeout_s" not in waits
    ):
        _invalid("session.prism_tool_waits")
    interrupt = view.get("prism_effective_interrupt_response")
    if not isinstance(interrupt, bool):
        if "prism_effective_interrupt_response" in view:
            _invalid("session.prism_effective_interrupt_response")
        interrupt = None
    speed = None
    if "speed" in view:
        value = view["speed"]
        if (
            isinstance(value, bool)
            or not isinstance(value, (float, int))
            or not 0.85 <= value <= 1.3
        ):
            _invalid("session.speed")
        speed = float(value)
    reasoning_effort: t.ReasoningEffort | Literal["unknown"] | None = None
    if "reasoning" in view:
        effort = _object(view["reasoning"], "session.reasoning").get("effort")
        if not isinstance(effort, str):
            _invalid("session.reasoning.effort")
        reasoning_effort = (
            cast(t.ReasoningEffort, effort) if effort in t.REASONING_EFFORTS else "unknown"
        )
    return SessionView(
        delegation=_delegation(view["delegation"]) if "delegation" in view else None,
        speed=speed,
        reasoning_effort=reasoning_effort,
        language=_string(view["language"], "session.language") if "language" in view else None,
        version=_string(view["version"], "session.version") if "version" in view else None,
        context_terms=_context_terms(view["context_terms"]) if "context_terms" in view else None,
        custom_lexicon=_custom_lexicon(view["custom_lexicon"])
        if "custom_lexicon" in view
        else None,
        greeting=_greeting(view["greeting"]) if "greeting" in view else None,
        silence_prompts=_silence_prompts(view["silence_prompts"])
        if view.get("silence_prompts") is not None
        else None,
        review=_review(view["prism_review"]) if "prism_review" in view else None,
        truncation=_truncation(view["truncation"]) if "truncation" in view else None,
        settings_revision=_revision(view, "session.prism_settings_revision"),
        id=_id(view.get("id"), "session.id"),
        request_id=_optional_string(view.get("request_id"), "session.request_id"),
        response_metadata=_client_metadata(
            _object(view["prism_response_metadata"], "session.prism_response_metadata")
        )
        if "prism_response_metadata" in view
        else None,
        voice=_string(view.get("voice", ""), "session.voice"),
        interrupt_on_speech=interrupt,
        turn_detection=t.TurnDetectionInfo(
            eagerness=cast(t.TurnEagerness | Literal["unknown"] | None, eagerness),
            end_of_turn_timeout_ms=end_timeout,
            end_of_turn_min_silence_ms=_optional_integer(
                detection, "end_of_turn_min_silence_ms", 0, 5000
            ),
            interrupt_min_words=_optional_integer(detection, "interrupt_min_words", 1, 10),
            interrupt_phrases=_phrases(detection, "interrupt_phrases"),
            acknowledgment_phrases=_phrases(detection, "acknowledgment_phrases"),
        ),
        client_ends_turns=client_ends_turns,
        tool_result_timeout_s=_duration(waits.get("result_timeout_s"), "result_timeout_s"),
        tool_continuation_timeout_s=_duration(
            waits.get("continuation_timeout_s"), "continuation_timeout_s"
        ),
        barge_in_opener=_added_line(view, "barge_in_opener"),
        empty_reply=_added_line(view, "empty_reply"),
        input_audio_format=_confirmed_audio_format(view, "input_audio_format"),
        output_audio_format=_confirmed_audio_format(view, "output_audio_format"),
    )


def _fault(value: object) -> t.RealtimeFault:
    error = _object(value, "error")
    owner = _object(error["owner"], "error.owner") if error.get("owner") is not None else {}
    scope = _string(error.get("scope", "unknown"), "error.scope")
    calls = owner.get("call_ids")
    if calls is None:
        calls = []
    if not isinstance(calls, list):
        _invalid("error.owner.call_ids")
    return t.RealtimeFault(
        code=_string(error.get("code", "unknown"), "error.code"),
        message=_string(error.get("message", ""), "error.message"),
        scope=cast(
            Literal[
                "event", "utterance", "response", "tool_roundtrip", "review", "session", "unknown"
            ],
            scope
            if scope in ("event", "utterance", "response", "tool_roundtrip", "review", "session")
            else "unknown",
        ),
        request_id=_optional_string(owner.get("event_id"), "error.owner.event_id"),
        response_id=_optional_string(owner.get("response_id"), "error.owner.response_id"),
        review_id=(
            _id(owner.get("review_id"), "error.owner.review_id")
            if scope == "review"
            else _optional_id(owner.get("review_id"), "error.owner.review_id")
        ),
        item_id=_optional_string(owner.get("item_id"), "error.owner.item_id"),
        call_ids=tuple(_id(value, "error.owner.call_ids") for value in calls),
        correlation_id=_optional_string(error.get("correlation_id"), "error.correlation_id"),
        parameter=_optional_string(error.get("param"), "error.param"),
    )


def _json(value: object) -> t.JsonValue:
    if value is None or isinstance(value, (str, bool, int)):
        return value
    if isinstance(value, float) and math.isfinite(value):
        return value
    if isinstance(value, list):
        return [_json(item) for item in value]
    return {key: _json(item) for key, item in _object(value, "arguments").items()}


def _client_metadata(metadata: dict[str, object]) -> t.Labels:
    """The client's labels in metadata: its string values under keys that are not Prism's."""
    return {
        key: label
        for key, label in metadata.items()
        if not key.startswith("prism_") and isinstance(label, str)
    }


def _arguments(value: object) -> t.JsonObject:
    result = _json(json.loads(_string(value, "arguments"), parse_constant=_invalid))
    if not isinstance(result, dict):
        _invalid("arguments")
    return result


def _audio(value: object, format: t.PCMFormat) -> t.AudioChunk:
    encoded = _string(value, "delta")
    if not re.fullmatch(r"(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?", encoded):
        _invalid("audio.delta")
    data = base64.b64decode(encoded, validate=True)
    if len(data) % frame_bytes(format):
        _invalid("audio.delta")
    return t.AudioChunk(data=data, format=format)


def decode(
    raw: str | bytes, session_id: str | None, audio_format: t.RealtimeAudioFormat = "pcm16"
) -> ServerEvent | None:
    """Decode one server event. audio_format is the one the session connected with: it
    decides how audio deltas read, whatever the server confirmed."""
    try:
        if not isinstance(raw, str):
            raise RimeStreamError("Expected a JSON text event")
        return _decode_value(
            json.loads(raw, parse_constant=_invalid), session_id, AUDIO_WIRE[audio_format].output
        )
    except RimeStreamError:
        raise
    except (ValueError, TypeError, KeyError, RecursionError, OverflowError):
        raise RimeStreamError("Invalid realtime event") from None


def _decode_value(
    value: object, session_id: str | None, audio_output: t.PCMFormat
) -> ServerEvent | None:
    event = _object(value, "event")
    kind = _string(event.get("type"), "type")

    def ref(value: object) -> t.ResponseRef:
        if session_id is None:
            raise RimeStreamError("Event arrived before session.created")
        return t.ResponseRef(session_id=session_id, response_id=_id(value, "response.id"))

    payload: ServerPayload
    if kind == "prism.review.requested":
        payload = t.ReviewRequest(
            review_id=_id(event.get("review_id"), "review_id"),
            response_id=_id(event.get("response_id"), "response_id"),
            item_id=_id(event.get("item_id"), "item_id"),
            index=_integer(event.get("index"), "index"),
            text=_string(event.get("text"), "text"),
        )
    elif kind == "session.created":
        payload = SessionCreated(session=_session(event.get("session")))
    elif kind == "session.updated":
        payload = SessionUpdated(session=_session(event.get("session")))
    elif kind == "conversation.item.created":
        ack_item = _object(event.get("item"), "item")
        if ack_item.get("type") == "function_call_output":
            payload = ToolResultCreated(
                call_id=_id(ack_item.get("call_id"), "item.call_id"),
                item_id=_optional_string(ack_item.get("id"), "item.id"),
            )
        else:
            if "type" in ack_item and ack_item["type"] not in ("message", "function_call"):
                _invalid("item.type")
            payload = ItemCreated(item_id=_id(ack_item.get("id"), "item.id"))
    elif kind == "prism.conversation":
        items = event.get("items")
        if not isinstance(items, list):
            _invalid("items")
        payload = HistoryListed(items=tuple(listed_item(item) for item in items))
    elif kind == "conversation.item.deleted":
        payload = ItemDeleted(item_id=_id(event.get("item_id"), "item_id"))
    elif kind == "input_audio_buffer.cleared":
        payload = AudioCleared()
    elif kind == "session.idle_timeout":
        reason = event.get("reason")
        if reason not in ("idle_timeout", "silence_prompts"):
            _invalid("reason")
        timeout = event.get("idle_timeout_s")
        if isinstance(timeout, bool) or not isinstance(timeout, (int, float)):
            _invalid("idle_timeout_s")
        try:
            idle_timeout_s = float(timeout)
        except OverflowError:
            _invalid("idle_timeout_s")
        if not math.isfinite(idle_timeout_s) or idle_timeout_s < 1:
            _invalid("idle_timeout_s")
        payload = SessionIdleTimeout(
            idle_timeout_s=idle_timeout_s, reason=cast(t.IdleTimeoutReason, reason)
        )
    elif kind == "conversation.item.truncated":
        payload = t.ItemTruncated(
            item_id=_id(event.get("item_id"), "item_id"),
            content_index=_integer(event.get("content_index"), "content_index"),
            audio_end_ms=_integer(event.get("audio_end_ms"), "audio_end_ms"),
            kept_text=(
                _string(event["prism_kept_text"], "prism_kept_text")
                if "prism_kept_text" in event
                else None
            ),
        )
    elif kind == "prism.typed_input.ready":
        payload = t.InputReady()
    elif kind == "prism.input_audio_buffer.speech_hint":
        payload = t.SpeechHint(
            audio_start_ms=_integer(event.get("audio_start_ms"), "audio_start_ms"),
        )
    elif kind == "input_audio_buffer.speech_started":
        payload = t.SpeechStarted(
            item_id=_id(event.get("item_id"), "item_id"),
            audio_start_ms=_integer(event.get("audio_start_ms"), "audio_start_ms"),
        )
    elif kind == "input_audio_buffer.speech_stopped":
        reason = (
            _string(event["prism_end_reason"], "prism_end_reason")
            if "prism_end_reason" in event
            else None
        )
        payload = t.SpeechStopped(
            item_id=_id(event.get("item_id"), "item_id"),
            audio_end_ms=_integer(event.get("audio_end_ms"), "audio_end_ms"),
            end_reason=cast(
                t.SpeechEndReason | Literal["unknown"] | None,
                reason
                if reason
                in (
                    None,
                    "semantic",
                    "timeout",
                    "silence",
                    "max_duration",
                    "detector_changed",
                    "client_commit",
                )
                else "unknown",
            ),
            end_of_turn_min_silence_ms=_optional_integer(
                event, "end_of_turn_min_silence_ms", 0, 5000
            ),
        )
    elif kind == "input_audio_buffer.committed":
        payload = t.InputCommitted(item_id=_id(event.get("item_id"), "item_id"))
    elif kind == "conversation.item.input_audio_transcription.delta":
        payload = t.TranscriptDelta(
            item_id=_id(event.get("item_id"), "item_id"),
            delta=_string(event.get("delta"), "delta"),
            transcript=_string(event["transcript"], "transcript")
            if "transcript" in event
            else None,
        )
    elif kind == "conversation.item.input_audio_transcription.completed":
        payload = t.TranscriptFinal(
            item_id=_id(event.get("item_id"), "item_id"),
            text=_string(event.get("transcript"), "transcript"),
        )
    elif kind == "conversation.item.input_audio_transcription.failed":
        error = _object(event.get("error"), "error")
        item_id = _id(event.get("item_id"), "item_id")
        payload = t.TranscriptFailed(
            item_id=item_id,
            error=_fault(
                {
                    "code": _string(error.get("code"), "error.code"),
                    "message": _string(error.get("message"), "error.message"),
                    "scope": "utterance",
                    "owner": {"item_id": item_id},
                }
            ),
        )
    elif kind == "response.created":
        response = _object(event.get("response"), "response")
        metadata = (
            _object(response["metadata"], "metadata")
            if response.get("metadata") is not None
            else {}
        )
        cause = (
            _string(metadata["prism_cause"], "prism_cause") if "prism_cause" in metadata else None
        )
        parent = _optional_string(
            metadata.get("prism_parent_response_id"), "prism_parent_response_id"
        )
        input_item_id = _optional_string(metadata.get("prism_input_item_id"), "prism_input_item_id")
        input_item_ids = response.get("prism_input_item_ids")
        if input_item_ids is None:
            input_item_ids = [] if input_item_id is None else [input_item_id]
        if not isinstance(input_item_ids, list):
            _invalid("prism_input_item_ids")
        payload = t.ResponseStarted(
            settings_revision=_revision(response, "response.prism_settings_revision"),
            response=ref(response.get("id")),
            cause=cast(
                t.ResponseCause,
                "speech"
                if cause is None
                else {
                    "user_text": "text",
                    "tool_continuation": "tools",
                    "proactive": "proactive",
                    "greeting": "greeting",
                    "silence_prompt": "silence_prompt",
                }.get(cause, "unknown"),
            ),
            parent=ref(parent) if parent is not None else None,
            input_item_id=input_item_id,
            instruction_item_id=_optional_id(
                metadata.get("prism_instruction_item_id"), "prism_instruction_item_id"
            ),
            metadata=_client_metadata(metadata),
            input_item_ids=tuple(_id(value, "prism_input_item_ids") for value in input_item_ids),
        )
    elif kind == "response.done":
        response = _object(event.get("response"), "response")
        metadata = (
            _object(response["metadata"], "metadata")
            if response.get("metadata") is not None
            else {}
        )
        details = (
            _object(response["status_details"], "status_details")
            if response.get("status_details") is not None
            else {}
        )
        status = _string(response.get("status"), "response.status")
        payload = ResponseEnded(
            settings_revision=_revision(response, "response.prism_settings_revision"),
            truncation=_response_truncation(response),
            usage=_response_usage(response),
            response=ref(response.get("id")),
            status=cast(
                Literal["completed", "cancelled", "failed", "unknown"],
                status if status in ("completed", "cancelled", "failed") else "unknown",
            ),
            reason=_optional_string(details.get("reason"), "reason"),
            drain_token=_optional_string(metadata.get("prism_drain_token"), "prism_drain_token"),
        )
    elif kind == "response.function_call_arguments.done":
        response_ref = ref(event.get("response_id"))
        payload = t.ToolCall(
            call=t.ToolCallRef(
                session_id=response_ref.session_id,
                response_id=response_ref.response_id,
                call_id=_id(event.get("call_id"), "call_id"),
            ),
            item_id=_id(event.get("item_id"), "item_id"),
            name=_string(event.get("name"), "name"),
            arguments=_arguments(event.get("arguments")),
        )
    elif kind in (
        "response.output_item.added",
        "response.text.delta",
        "response.text.done",
        "response.audio.delta",
        "response.audio.done",
    ):
        item = _object(event.get("item"), "item") if kind == "response.output_item.added" else None
        if item is not None and _string(item.get("type"), "item.type") != "message":
            return None
        content_index = _integer(
            event.get("content_index", 0)
            if kind == "response.output_item.added"
            else event.get("content_index"),
            "content_index",
        )
        if content_index != 0:
            raise RimeStreamError("Unsupported Prism contract: content_index must be zero")
        output = t.OutputRef(
            response=ref(event.get("response_id")),
            item_id=_id(item.get("id") if item is not None else event.get("item_id"), "item_id"),
            output_index=_integer(event.get("output_index"), "output_index"),
            content_index=content_index,
        )
        if kind == "response.output_item.added":
            payload = t.MessageStarted(output=output)
        elif kind == "response.text.delta":
            payload = t.TextDelta(output=output, delta=_string(event.get("delta"), "delta"))
        elif kind == "response.text.done":
            payload = t.TextDone(output=output, text=_string(event.get("text"), "text"))
        elif kind == "response.audio.delta":
            payload = t.AudioDelta(output=output, audio=_audio(event.get("delta"), audio_output))
        else:
            payload = t.AudioDone(output=output)
    elif kind == "session.delegation.created":
        delegation = _object(event.get("delegation"), "delegation")
        response_ref = ref(event.get("response_id"))
        payload = t.DelegationStarted(
            delegation=t.DelegationRef(
                session_id=response_ref.session_id,
                delegation_id=_id(delegation.get("id"), "delegation.id"),
            ),
            response=response_ref,
            expert=_optional_string(event.get("expert"), "expert"),
        )
    elif kind == "session.delegation.done":
        if session_id is None:
            raise RimeStreamError("Event arrived before session.created")
        status = _string(event.get("status"), "status")
        payload = t.DelegationEnded(
            delegation=t.DelegationRef(
                session_id=session_id,
                delegation_id=_id(event.get("delegation_id"), "delegation_id"),
            ),
            status=cast(
                Literal["completed", "failed", "cancelled", "unknown"],
                status if status in ("completed", "failed", "cancelled") else "unknown",
            ),
            answer=_optional_string(event.get("answer"), "answer"),
        )
    elif kind == "error":
        payload = t.FaultEvent(error=_fault(event.get("error")))
    else:
        return None
    return ServerEvent(
        server_time_ms=_optional_integer(event, "server_time_ms", 0, 9007199254740991),
        event_id=_string(event.get("event_id", ""), "event_id"),
        request_id=_optional_string(event.get("prism_request_event_id"), "prism_request_event_id"),
        payload=payload,
    )
