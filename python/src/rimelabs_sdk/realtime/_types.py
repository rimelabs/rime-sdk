"""Values exchanged by a realtime session. Audio is signed little-endian PCM16 or mu-law."""

from __future__ import annotations

import math
from collections.abc import Awaitable, Callable
from dataclasses import dataclass, field
from typing import Literal, TypeAlias, get_args

from .._errors import RimeAudioFormatError, RimeError, RimeInputError, RimeTimeoutError
from .._pcm import PCMFormat, frame_bytes
from ..tts._lexicon import PronunciationEntry


class RealtimeAdmissionTimeout(RimeTimeoutError):
    """Readiness expired with no request outstanding. The session remains usable."""


IdleTimeoutReason: TypeAlias = Literal["idle_timeout", "silence_prompts"]


class RealtimeIdleTimeout(RimeTimeoutError):
    """Prism closed an idle conversation.

    With reason "silence_prompts", the caller stayed silent through every silence prompt,
    and idle_timeout_s is the session's silence_prompts.after_ms in seconds.
    """

    def __init__(self, idle_timeout_s: float, reason: IdleTimeoutReason = "idle_timeout"):
        self.idle_timeout_s = idle_timeout_s
        self.reason = reason
        super().__init__(
            "Realtime caller stayed silent through every silence prompt"
            if reason == "silence_prompts"
            else f"Realtime session idle for {idle_timeout_s:g} seconds"
        )


# The audio a session takes and returns, fixed when it connects. pcm16: PCM16 chunks of any
# PCMFormat in, converted to 16 kHz mono, and 24 kHz mono PCM16 out. mulaw: 8 kHz mono G.711
# mu-law both ways, passed through unchanged.
RealtimeAudioFormat: TypeAlias = Literal["pcm16", "mulaw"]
JsonValue: TypeAlias = None | bool | int | float | str | list["JsonValue"] | dict[str, "JsonValue"]
JsonObject: TypeAlias = dict[str, JsonValue]
# Your labels for replies, keys to strings, such as {"step": "3"}. Prism takes at most 16,
# keys up to 64 characters and values up to 512, and refuses keys starting with prism_.
Labels: TypeAlias = dict[str, str]
TurnEagerness: TypeAlias = Literal["low", "medium", "high", "auto"]
# The model's thinking budget before each reply. A new session starts at "none"; leaving
# it out of an update keeps the current value. A model that does not think ignores it.
ReasoningEffort: TypeAlias = Literal["none", "low", "medium", "max"]
REASONING_EFFORTS: tuple[ReasoningEffort, ...] = get_args(ReasoningEffort)
# What ended the user's turn:
# - semantic: Prism judged from the user's speech that they had finished;
#   eagerness sets how readily it does.
# - timeout: the user was silent for end_of_turn_timeout_ms, and the timeout ended the
#   turn before Prism judged that they had finished.
# - silence: Prism's backup turn detection ended the turn at a short pause; it does not
#   apply eagerness or end_of_turn_timeout_ms.
# - max_duration: the user spoke for the longest turn Prism takes; what they say next
#   starts a new turn.
# - detector_changed: Prism switched between its main and backup turn detection while
#   the user spoke; nothing the user did ended the turn.
# - client_commit: the client's end_turn ended the turn.
SpeechEndReason: TypeAlias = Literal[
    "semantic", "timeout", "silence", "max_duration", "detector_changed", "client_commit"
]

# Unicode White_Space, as used by Rust str::trim in the engine. Python's
# default strip also removes U+001C–U+001F, which the engine accepts as text.
_FILLER_WHITESPACE = (
    "\u0009\u000a\u000b\u000c\u000d\u0020\u0085\u00a0\u1680"
    "\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a"
    "\u2028\u2029\u202f\u205f\u3000"
)


@dataclass(frozen=True)
class RetentionRatio:
    """Fraction of history capacity to keep after truncation, above zero and at most one."""

    retention_ratio: float

    def __post_init__(self):
        value = self.retention_ratio
        if isinstance(value, bool) or not isinstance(value, (int, float)) or not 0 < value <= 1:
            raise RimeInputError("retention_ratio must be above zero and at most one")


Truncation: TypeAlias = Literal["auto", "disabled"] | RetentionRatio


@dataclass(frozen=True)
class Allow:
    """Speak the reviewed chunk."""


@dataclass(frozen=True)
class Stop:
    """Stop speech at this chunk, including all later chunks."""


@dataclass(frozen=True)
class Replace:
    """Speak text instead of this chunk and end the rest of the reply."""

    text: str


@dataclass(frozen=True)
class Speak:
    """Speak the original chunk if its review times out."""


@dataclass(frozen=True)
class Say:
    """Speak text instead of a timed-out chunk and end the reply."""

    text: str


ReviewDecision: TypeAlias = Allow | Replace | Stop


@dataclass(frozen=True, kw_only=True)
class ReviewRequest:
    """Proposed speech, possibly before response creation. It is not spoken text."""

    review_id: str
    response_id: str
    item_id: str
    index: int
    text: str


@dataclass(frozen=True, kw_only=True)
class ReviewSettings:
    """Fixed session review policy. The server owns the timeout deadline."""

    timeout_ms: int = 1000
    on_timeout: Stop | Speak | Say = field(default_factory=Stop)

    def __post_init__(self):
        if type(self.timeout_ms) is not int or not 100 <= self.timeout_ms <= 5000:
            raise RimeInputError("Review timeout must be an integer from 100 to 5000 ms")
        if not isinstance(self.on_timeout, (Stop, Speak, Say)):
            raise RimeInputError("Review timeout action must be Stop, Speak, or Say")
        if isinstance(self.on_timeout, Say):
            check_line_text(self.on_timeout.text, "Review timeout line")


@dataclass(frozen=True, kw_only=True)
class Review(ReviewSettings):
    """Async review callback. Concurrent invocations must cooperate with cancellation.

    Exceptions stop the chunk and fail the session. A callback timeout uses
    the server's timeout policy. Review does not prevent or undo tool execution.
    """

    callback: Callable[[ReviewRequest], Awaitable[ReviewDecision]]

    def __post_init__(self):
        super().__post_init__()
        if not callable(self.callback):
            raise RimeInputError("Review callback must be callable")


@dataclass(frozen=True, kw_only=True)
class TurnDetectionUpdate:
    """Mutable interruption rules. None keeps a setting; an empty tuple clears a list."""

    interrupt_min_words: int | None = None
    interrupt_phrases: tuple[str, ...] | None = None
    acknowledgment_phrases: tuple[str, ...] | None = None

    def __post_init__(self):
        if self.interrupt_min_words is not None and (
            type(self.interrupt_min_words) is not int or not 1 <= self.interrupt_min_words <= 10
        ):
            raise RimeInputError("Interrupt minimum must be an integer from 1 to 10")
        for name in ("interrupt_phrases", "acknowledgment_phrases"):
            value = getattr(self, name)
            if value is not None:
                if (
                    not isinstance(value, (tuple, list))
                    or len(value) > 100
                    or any(not isinstance(phrase, str) for phrase in value)
                ):
                    raise RimeInputError(f"{name} must contain at most 100 strings")
                object.__setattr__(self, name, tuple(value))


@dataclass(frozen=True, kw_only=True)
class TurnDetection(TurnDetectionUpdate):
    """Optional turn timing overrides. None leaves a setting to the server.

    Eagerness controls how readily Prism ends a turn. The silence limit is
    an integer from 1,000 to 10,000 milliseconds, for example 2,000.
    """

    eagerness: TurnEagerness | None = None
    end_of_turn_timeout_ms: int | None = None
    end_of_turn_min_silence_ms: int | None = None

    def __post_init__(self):
        super().__post_init__()
        silence = self.end_of_turn_min_silence_ms
        if silence is not None and (type(silence) is not int or not 0 <= silence <= 5000):
            raise RimeInputError("Minimum silence must be an integer from 0 to 5000 ms")
        if self.eagerness is not None and self.eagerness not in ("low", "medium", "high", "auto"):
            raise RimeInputError("Turn eagerness must be low, medium, high, or auto")
        value = self.end_of_turn_timeout_ms
        if value is not None and (
            isinstance(value, bool) or not isinstance(value, int) or not 1000 <= value <= 10000
        ):
            raise RimeInputError("End-of-turn timeout must be an integer from 1000 to 10000 ms")


@dataclass(frozen=True, kw_only=True)
class TurnDetectionInfo:
    """Server-reported timing. None means the server did not publish the field."""

    eagerness: TurnEagerness | Literal["unknown"] | None = None
    end_of_turn_timeout_ms: int | None = None
    end_of_turn_min_silence_ms: int | None = None
    interrupt_min_words: int | None = None
    interrupt_phrases: tuple[str, ...] | None = None
    acknowledgment_phrases: tuple[str, ...] | None = None


@dataclass(frozen=True, kw_only=True)
class RealtimeTimeouts:
    connect_s: float = 10.0
    ready_s: float = 30.0
    request_s: float = 10.0

    def __post_init__(self):
        for value in (self.connect_s, self.ready_s, self.request_s):
            if not math.isfinite(value) or value <= 0:
                raise RimeInputError("Timeouts must be finite and positive")


@dataclass(frozen=True, kw_only=True)
class AudioChunk:
    data: bytes
    format: PCMFormat = field(default_factory=PCMFormat)

    def __post_init__(self):
        if not isinstance(self.data, bytes) or len(self.data) % frame_bytes(self.format):
            raise RimeAudioFormatError("Audio must contain complete frames as bytes")


@dataclass(frozen=True, kw_only=True)
class PrismFiller:
    """Speech while a tool runs. Omit the setting to use the server default.

    ``none`` suppresses filler, ``text`` uses a fixed line, and ``auto`` lets
    Prism write a line with optional instructions. Text must be nonblank and
    contain at most 500 Unicode scalar values. Invalid UTF-8 is rejected.
    """

    type: Literal["none", "text", "auto"]
    text: str | None = None
    instructions: str | None = None

    def __post_init__(self):
        if self.type not in ("none", "text", "auto"):
            raise RimeInputError("Prism filler type must be none, text, or auto")
        if self.type == "text" and self.text is None:
            raise RimeInputError("Prism text filler requires text")
        if self.type != "text" and self.text is not None:
            raise RimeInputError("Prism filler text is only allowed for type text")
        if self.type != "auto" and self.instructions is not None:
            raise RimeInputError("Prism filler instructions are only allowed for type auto")
        for value in (self.text, self.instructions):
            if value is not None:
                check_line_text(value, "Prism filler text")


def check_line_text(value: object, name: str) -> None:
    """Prism's rule for a line it takes from the client: nonblank, at most 500 Unicode
    scalar values, and valid UTF-8."""
    if not isinstance(value, str) or not value.strip(_FILLER_WHITESPACE) or len(value) > 500:
        raise RimeInputError(f"{name} must be nonblank and at most 500 characters")
    try:
        value.encode("utf-8")
    except UnicodeEncodeError:
        raise RimeInputError(f"{name} must be valid UTF-8") from None


@dataclass(frozen=True, kw_only=True)
class AddedLineSetting:
    """What Prism says for a line it adds to a spoken reply on its own.

    ``auto`` is Prism's line, in the session's language, and the default. ``text`` says
    ``text`` as given; Prism refuses it blank or over 500 Unicode scalar values, and the
    SDK checks both before sending. ``none`` adds no line.
    """

    type: Literal["auto", "text", "none"]
    text: str | None = None

    def __post_init__(self):
        if self.type not in ("auto", "text", "none"):
            raise RimeInputError("An added line's type must be auto, text, or none")
        if (self.type == "text") != isinstance(self.text, str):
            raise RimeInputError("An added line takes text with type text, and only then")


# An added line as session info reports it: the setting Prism confirmed, or "unknown" for a
# type this SDK release does not recognize. Kept apart from AddedLineSetting, as
# reasoning_effort is from ReasoningEffort, so the type checker refuses sending it back.
AddedLineSettingInfo: TypeAlias = AddedLineSetting | Literal["unknown"]


@dataclass(frozen=True, kw_only=True)
class SpokenLine:
    """One thing Prism says: text spoken as written, or an instruction the model follows.

    Set exactly one. Prism normalizes text before speaking it, so "$5" is said as
    "five dollars". Prism refuses blank or overlong lines with invalid_session.
    """

    text: str | None = None
    instruction: str | None = None

    def __post_init__(self):
        if (self.text is None) == (self.instruction is None):
            raise RimeInputError("Set exactly one of text and instruction")
        line = self.text if self.text is not None else self.instruction
        if not isinstance(line, str):
            raise RimeInputError("A spoken line must be a string")
        try:
            line.encode("utf-8")
        except UnicodeEncodeError:
            raise RimeInputError("A spoken line must be valid UTF-8") from None


@dataclass(frozen=True, kw_only=True)
class Greeting(SpokenLine):
    """What Prism says first, before the caller speaks. Fixed at connection.

    With interruptible False, Prism finishes the greeting even if the caller talks, then
    answers what they said. Use it for words the caller must hear, such as a recording notice.
    None leaves it out of the request, so Prism's default applies: the caller can cut in.
    """

    interruptible: bool | None = None

    def __post_init__(self):
        super().__post_init__()
        if self.interruptible is not None and not isinstance(self.interruptible, bool):
            raise RimeInputError("interruptible must be a boolean")


@dataclass(frozen=True, kw_only=True)
class SilencePrompts:
    """What Prism says when the caller goes quiet.

    After after_ms of silence (5000 to 60000) Prism says the next prompt, from 1 to 5 in
    order. Speech, or a reply that is not a prompt or a tool continuation, starts them
    over. With then "end", the session closes once the last prompt has played, so make
    the last one a goodbye. None leaves then out of the request, so Prism's default
    applies: the call waits for the caller.

    Prism owns these limits and refuses values outside them with invalid_client_event.
    Session info reports a then that this SDK release does not recognize as "unknown".
    """

    after_ms: int
    prompts: tuple[SpokenLine, ...]
    then: Literal["wait", "end", "unknown"] | None = None

    def __post_init__(self):
        if type(self.after_ms) is not int:
            raise RimeInputError("after_ms must be an integer")
        if not isinstance(self.prompts, (tuple, list)) or any(
            not isinstance(line, SpokenLine) for line in self.prompts
        ):
            raise RimeInputError("prompts must be a sequence of SpokenLine values")
        object.__setattr__(self, "prompts", tuple(self.prompts))
        if self.then is not None and not isinstance(self.then, str):
            raise RimeInputError("then must be a string")


@dataclass(frozen=True, kw_only=True)
class DelegationFiller:
    """What Prism says when a reply calls ``call_expert`` before saying anything.

    ``default`` says the model's trained line in the session's language, such as "Let
    me check on that.", ``text`` says a fixed line, and ``none`` says nothing. Text
    follows PrismFiller's rule: nonblank, at most 500 characters, valid UTF-8.
    """

    type: Literal["default", "text", "none"]
    text: str | None = None

    def __post_init__(self):
        if self.type not in ("default", "text", "none"):
            raise RimeInputError("Delegation filler type must be default, text, or none")
        if self.type == "text":
            if self.text is None:
                raise RimeInputError("Delegation text filler requires text")
            check_line_text(self.text, "Delegation filler text")
        elif self.text is not None:
            raise RimeInputError("Delegation filler text is only allowed for type text")


@dataclass(frozen=True, kw_only=True)
class ClientDelegation:
    """Client delegation: Prism offers the model ``call_expert``, and your code answers.

    Each call arrives as ``DelegationStarted``. Ask your expert, then send its advice
    with ``RealtimeSession.answer_delegation`` within ``timeout_ms``. None keeps a
    setting: at connect, Prism's default of 120,000 ms and the ``default`` filler.
    Only connect can turn delegation on; a later update changes its timeout and filler.
    """

    timeout_ms: int | None = None
    filler: DelegationFiller | None = None

    def __post_init__(self):
        value = self.timeout_ms
        if value is not None and (type(value) is not int or not 1000 <= value <= 300000):
            raise RimeInputError("Delegation timeout must be an integer from 1000 to 300000 ms")
        if self.filler is not None and not isinstance(self.filler, DelegationFiller):
            raise RimeInputError("Delegation filler must be a DelegationFiller value")


@dataclass(frozen=True, kw_only=True)
class ToolDefinition:
    name: str
    parameters: JsonObject
    description: str = ""
    prism_filler: PrismFiller | None = None


@dataclass(frozen=True, kw_only=True)
class HistoryMessage:
    """A user, assistant, or system message, without starting a reply."""

    role: Literal["user", "assistant", "system"]
    text: str
    id: str | None = None


@dataclass(frozen=True, kw_only=True)
class HistoryFunctionCall:
    """A past tool call. Add its result separately; this never runs a tool."""

    call_id: str
    name: str
    arguments: str = ""
    id: str | None = None


@dataclass(frozen=True, kw_only=True)
class HistoryFunctionResult:
    """The result of a call in the conversation, identified by call_id."""

    call_id: str
    output: str
    id: str | None = None


HistoryItem: TypeAlias = HistoryMessage | HistoryFunctionCall | HistoryFunctionResult


@dataclass(frozen=True, kw_only=True)
class ResponseRef:
    session_id: str
    response_id: str


@dataclass(frozen=True, kw_only=True)
class ItemRef:
    session_id: str
    item_id: str


@dataclass(frozen=True, kw_only=True)
class ToolCallRef:
    session_id: str
    response_id: str
    call_id: str


@dataclass(frozen=True, kw_only=True)
class DelegationRef:
    """A call to ``call_expert`` that Prism handed to your code."""

    session_id: str
    delegation_id: str


@dataclass(frozen=True, kw_only=True)
class OutputRef:
    response: ResponseRef
    item_id: str
    output_index: int
    content_index: int


@dataclass(frozen=True, kw_only=True)
class SessionInfo:
    """Current acknowledged settings. The revision is None when not published."""

    settings_revision: int | None = None
    truncation: Truncation | None = None
    speed: float | None = None
    version: str | None = None
    review: ReviewSettings | None = None
    session_id: str
    model: Literal["prism"]
    voice: str
    interrupt_on_speech: bool
    tool_result_timeout_s: float | None = None
    tool_continuation_timeout_s: float | None = None
    turn_detection: TurnDetectionInfo = field(default_factory=TurnDetectionInfo)
    # True when the client starts and ends each user turn; Prism then detects none.
    client_ends_turns: bool = False
    # The x-request-id Prism's logs name this session by; None when the server does not
    # publish it.
    request_id: str | None = None
    # The labels replies carry, as Prism last confirmed them; None when the server does not
    # publish them.
    response_metadata: Labels | None = None
    # The words speech-to-text favors in the caller's turns, as Prism last confirmed them;
    # None when the server does not publish them.
    context_terms: tuple[str, ...] | None = None
    # How replies say words, as Prism last confirmed it; None when the server does not
    # publish it.
    custom_lexicon: tuple[PronunciationEntry, ...] | None = None
    # The reasoning effort for the next reply; "unknown" for a value this SDK does not
    # know, and None when the server does not publish it.
    reasoning_effort: ReasoningEffort | Literal["unknown"] | None = None
    # The session's greeting and silence prompts, as Prism last confirmed them; None when the
    # session has none or the server does not publish them.
    greeting: Greeting | None = None
    silence_prompts: SilencePrompts | None = None
    # What a spoken reply opens with after the caller cut the previous one off, and what it
    # says when the model wrote nothing and called no tool, as Prism last confirmed them.
    # Prism's default, auto, when the server does not publish them.
    barge_in_opener: AddedLineSettingInfo = AddedLineSetting(type="auto")
    empty_reply: AddedLineSettingInfo = AddedLineSetting(type="auto")
    # The language replies are spoken in, as Prism resolved the session's tag ("es-MX" is
    # "es"); None when the server does not publish it. It does not change during the session.
    language: str | None = None
    # How the session delegates, with Prism's defaults filled in; None when it does not.
    delegation: ClientDelegation | None = None
    # The audio formats Prism confirmed for the caller's audio and for replies. A server
    # that does not publish one only speaks PCM16.
    input_audio_format: RealtimeAudioFormat = "pcm16"
    output_audio_format: RealtimeAudioFormat = "pcm16"


@dataclass(frozen=True, kw_only=True)
class RealtimeFault:
    code: str
    message: str
    scope: Literal[
        "event", "utterance", "response", "tool_roundtrip", "review", "session", "unknown"
    ]
    request_id: str | None = None
    response_id: str | None = None
    # The reviewed chunk's ID; absent for faults without review ownership.
    review_id: str | None = None
    item_id: str | None = None
    call_ids: tuple[str, ...] = ()
    correlation_id: str | None = None
    parameter: str | None = None

    @property
    def retryable(self) -> bool:
        """Whether the same request, unchanged, may succeed on another attempt.

        Only capacity_exceeded, unavailable, and response_timeout return True.
        Unknown codes return False. The application owns retry timing, limits,
        and recovery after partial output; this property does not replay a request.
        """
        return self.code in {"capacity_exceeded", "unavailable", "response_timeout"}


class RimeRealtimeError(RimeError):
    def __init__(self, fault: RealtimeFault):
        self.fault = fault
        super().__init__(f"{fault.code}: {fault.message}", request_id=fault.request_id)


@dataclass(frozen=True, kw_only=True)
class InputReady:
    kind: Literal["input.ready"] = field(default="input.ready", init=False)


@dataclass(frozen=True, kw_only=True)
class SpeechHint:
    """The user may have started speaking over a playing reply.

    Prism sends it before ``SpeechStarted`` when it may interrupt the reply. It
    can be a false alarm, so lower playback on it rather than stopping.
    """

    audio_start_ms: int
    kind: Literal["speech.hint"] = field(default="speech.hint", init=False)


@dataclass(frozen=True, kw_only=True)
class SpeechStarted:
    item_id: str
    audio_start_ms: int
    kind: Literal["speech.started"] = field(default="speech.started", init=False)


@dataclass(frozen=True, kw_only=True)
class SpeechStopped:
    """None in end_reason or end_of_turn_min_silence_ms means the server did not publish it.

    ``end_of_turn_min_silence_ms`` is the minimum silence in force when the turn
    ended. With ``eagerness="auto"`` and no configured minimum, Prism adjusts it
    during the call.
    """

    item_id: str
    audio_end_ms: int
    end_reason: SpeechEndReason | Literal["unknown"] | None = None
    end_of_turn_min_silence_ms: int | None = None
    kind: Literal["speech.stopped"] = field(default="speech.stopped", init=False)


@dataclass(frozen=True, kw_only=True)
class InputCommitted:
    item_id: str
    kind: Literal["input.committed"] = field(default="input.committed", init=False)


@dataclass(frozen=True, kw_only=True)
class TranscriptDelta:
    item_id: str
    delta: str
    transcript: str | None = None
    kind: Literal["transcript.delta"] = field(default="transcript.delta", init=False)


@dataclass(frozen=True, kw_only=True)
class TranscriptFinal:
    item_id: str
    text: str
    kind: Literal["transcript.final"] = field(default="transcript.final", init=False)


@dataclass(frozen=True, kw_only=True)
class TranscriptFailed:
    item_id: str
    error: RealtimeFault
    kind: Literal["transcript.failed"] = field(default="transcript.failed", init=False)


# What started a reply. "greeting" and "silence_prompt" are replies Prism starts itself.
ResponseCause: TypeAlias = Literal[
    "speech", "text", "proactive", "tools", "greeting", "silence_prompt", "unknown"
]


@dataclass(frozen=True, kw_only=True)
class ResponseStarted:
    """A reply started. Its settings revision is None when not published."""

    settings_revision: int | None = None
    response: ResponseRef
    cause: ResponseCause
    parent: ResponseRef | None = None
    input_item_id: str | None = None
    instruction_item_id: str | None = None
    # The session's labels when the reply began. Prism's prism_ keys are left out.
    metadata: Labels = field(default_factory=dict)
    # The user items the reply answers: a spoken reply's committed turns, or a typed
    # turn's item. Empty when the server names none.
    input_item_ids: tuple[str, ...] = ()
    kind: Literal["response.started"] = field(default="response.started", init=False)


@dataclass(frozen=True, kw_only=True)
class MessageStarted:
    output: OutputRef
    kind: Literal["message.started"] = field(default="message.started", init=False)


@dataclass(frozen=True, kw_only=True)
class TextDelta:
    output: OutputRef
    delta: str
    kind: Literal["text.delta"] = field(default="text.delta", init=False)


@dataclass(frozen=True, kw_only=True)
class TextDone:
    output: OutputRef
    text: str
    kind: Literal["text.done"] = field(default="text.done", init=False)


@dataclass(frozen=True, kw_only=True)
class AudioDelta:
    output: OutputRef
    audio: AudioChunk
    kind: Literal["audio.delta"] = field(default="audio.delta", init=False)


@dataclass(frozen=True, kw_only=True)
class AudioDone:
    output: OutputRef
    kind: Literal["audio.done"] = field(default="audio.done", init=False)


@dataclass(frozen=True, kw_only=True)
class ToolCall:
    call: ToolCallRef
    item_id: str
    name: str
    arguments: JsonObject
    kind: Literal["tool.call"] = field(default="tool.call", init=False)


@dataclass(frozen=True, kw_only=True)
class ResponseAbandoned:
    """A cancelled request accepted a response that its caller did not receive.

    The SDK requests cancellation. Event consumers still own playback reporting.
    This local notice can follow ResponseEnded when completion races cancellation.
    """

    response: ResponseRef
    kind: Literal["response.abandoned"] = field(default="response.abandoned", init=False)


@dataclass(frozen=True, kw_only=True)
class ResponseTruncation:
    """History items excluded from this reply's prompt, not deleted from history.

    ``items_left_out`` counts items, not turns, and excludes already hidden items.
    ``first_kept_item_id`` is None when no earlier item was retained.
    """

    items_left_out: int
    first_kept_item_id: str | None = None


@dataclass(frozen=True, kw_only=True)
class ResponseUsage:
    input_tokens: int
    output_tokens: int
    total_tokens: int
    context_window: int


@dataclass(frozen=True, kw_only=True)
class ResponseEnded:
    """A reply ended, with optional settings revision and prompt truncation.

    ``truncation`` is None when no exclusions are reported or the information
    is unavailable, including on older servers.
    """

    settings_revision: int | None = None
    response: ResponseRef
    status: Literal["completed", "cancelled", "failed", "unknown"]
    reason: str | None = None
    truncation: ResponseTruncation | None = None
    usage: ResponseUsage | None = None
    kind: Literal["response.ended"] = field(default="response.ended", init=False)


@dataclass(frozen=True, kw_only=True)
class FaultEvent:
    error: RealtimeFault
    kind: Literal["error"] = field(default="error", init=False)


InputEvent: TypeAlias = (
    InputReady
    | SpeechHint
    | SpeechStarted
    | SpeechStopped
    | InputCommitted
    | TranscriptDelta
    | TranscriptFinal
    | TranscriptFailed
)
ResponseEvent: TypeAlias = (
    ResponseStarted
    | ResponseAbandoned
    | MessageStarted
    | TextDelta
    | TextDone
    | AudioDelta
    | AudioDone
    | ToolCall
    | ResponseEnded
)


@dataclass(frozen=True, kw_only=True)
class ItemTruncated:
    """Playback report recorded. Retained history text can differ from audible text.

    ``kept_text`` is None when unavailable, empty when no words remain. Without
    a reported transcript, replies with tool calls retain all words. Text can be
    unavailable during generation.
    """

    item_id: str
    content_index: int
    audio_end_ms: int
    kept_text: str | None = None
    kind: Literal["item.truncated"] = field(default="item.truncated", init=False)


@dataclass(frozen=True, kw_only=True)
class DelegationStarted:
    """The model called ``call_expert``. Ask your expert and answer the delegation.

    The call is in no reply's output and opens no tool round. ``expert`` is the expert
    the model named, if any. Prism says the advice itself once it arrives.
    """

    delegation: DelegationRef
    response: ResponseRef
    expert: str | None = None
    kind: Literal["delegation.started"] = field(default="delegation.started", init=False)


@dataclass(frozen=True, kw_only=True)
class DelegationEnded:
    """How a delegation ended. ``answer`` is the advice, only when ``completed``.

    ``failed``: the expert had no advice, or none came within the timeout; Prism then
    refuses later advice with ``conflict``. ``cancelled``: you deleted the call while it
    waited; stop asking your expert, as Prism refuses later advice with ``conflict``.
    ``unknown``: a status this SDK does not know.
    """

    delegation: DelegationRef
    status: Literal["completed", "failed", "cancelled", "unknown"]
    answer: str | None = None
    kind: Literal["delegation.ended"] = field(default="delegation.ended", init=False)


DelegationEvent: TypeAlias = DelegationStarted | DelegationEnded


@dataclass(frozen=True, kw_only=True)
class SessionEvent:
    session_id: str
    event_id: str
    request_id: str | None
    payload: InputEvent | ResponseEvent | ItemTruncated | FaultEvent | DelegationEvent
    server_time_ms: int | None = None


@dataclass(frozen=True, kw_only=True)
class PlaybackInterrupted:
    output: OutputRef
    audio_end_ms: int
    # The words the caller heard; send only words that have played. Prism keeps
    # them, trimmed, as the reply's text, and ignores them when blank or when
    # `audio_end_ms` is 0.
    audio_transcript: str | None = None
    kind: Literal["interrupted"] = field(default="interrupted", init=False)

    def __post_init__(self):
        if (
            isinstance(self.audio_end_ms, bool)
            or not isinstance(self.audio_end_ms, int)
            or not 0 <= self.audio_end_ms <= 4294967295
        ):
            raise RimeInputError("audio_end_ms must be an unsigned 32-bit integer")
        if self.audio_transcript is not None and not isinstance(self.audio_transcript, str):
            raise RimeInputError("audio_transcript must be a string or None")


@dataclass(frozen=True, kw_only=True)
class PlaybackFinished:
    response: ResponseRef
    played_ms: float | None = None
    audible_tail_ms: float | None = None
    kind: Literal["finished"] = field(default="finished", init=False)

    def __post_init__(self):
        for value in (self.played_ms, self.audible_tail_ms):
            if value is not None and (not math.isfinite(value) or value < 0):
                raise RimeInputError("Playback times must be finite and nonnegative")


PlaybackReport: TypeAlias = PlaybackInterrupted | PlaybackFinished
