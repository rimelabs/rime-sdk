"""Connection setup for Prism. No TTS routing or credential exchange is used."""

from __future__ import annotations

import asyncio
import json
import math
import re
import time
from collections.abc import AsyncIterator, Sequence
from contextlib import asynccontextmanager
from datetime import UTC, datetime
from email.utils import parsedate_to_datetime
from typing import TYPE_CHECKING, Literal
from urllib.parse import urlsplit

from websockets.asyncio.client import connect
from websockets.exceptions import InvalidHandshake, InvalidStatus, InvalidURI

from .._errors import (
    RimeAuthenticationError,
    RimeBillingError,
    RimeError,
    RimeInputError,
    RimePermissionError,
    RimeResourceLimitError,
    RimeTimeoutError,
    RimeUnavailableError,
)
from ..tts._lexicon import PronunciationEntry
from ._protocol import AUDIO_WIRE, SessionSettings, truncation_settings
from ._protocol import response_metadata as _response_metadata
from ._session import RealtimeSession
from ._settings import (
    added_line_setting,
    audio_format_setting,
    context_terms_setting,
    custom_lexicon_setting,
    delegation_settings,
    greeting_setting,
    nonblank_setting,
    reasoning_settings,
    review_settings,
    silence_prompts_setting,
    speed_setting,
    tool_settings,
    turn_settings,
)
from ._types import (
    AddedLineSetting,
    ClientDelegation,
    Greeting,
    JsonValue,
    Labels,
    RealtimeAudioFormat,
    RealtimeTimeouts,
    ReasoningEffort,
    Review,
    SilencePrompts,
    ToolDefinition,
    Truncation,
    TurnDetection,
)

if TYPE_CHECKING:
    from .._client import Rime


_DEFAULT_TIMEOUTS = RealtimeTimeouts()
_DEFAULT_ENDPOINT = "wss://prism.api.rime.ai/v1/realtime"
_HTTP_DATE_PATTERNS = (
    re.compile(
        r"(?:Mon|Tue|Wed|Thu|Fri|Sat|Sun), [0-9]{2} [A-Z][a-z]{2} [0-9]{4} "
        r"[0-9]{2}:[0-9]{2}:[0-9]{2} GMT"
    ),
    re.compile(
        r"(?:Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday), "
        r"[0-9]{2}-[A-Z][a-z]{2}-[0-9]{2} [0-9]{2}:[0-9]{2}:[0-9]{2} GMT"
    ),
    re.compile(
        r"(?:Mon|Tue|Wed|Thu|Fri|Sat|Sun) [A-Z][a-z]{2} (?:[0-9]{2}| [0-9]) "
        r"[0-9]{2}:[0-9]{2}:[0-9]{2} [0-9]{4}"
    ),
)


def _retry_after(values: list[str]) -> float | None:
    if len(values) != 1 or len(values[0]) > 256:
        return None
    value = values[0].strip()
    try:
        if value.isascii() and value.isdecimal():
            seconds = float(value)
        else:
            # Email date parsing alone accepts non-HTTP forms and timezone offsets.
            form = next(
                (i for i, pattern in enumerate(_HTTP_DATE_PATTERNS) if pattern.fullmatch(value)),
                None,
            )
            if form is None:
                return None
            date = parsedate_to_datetime(value).replace(tzinfo=UTC)
            now = time.time()
            if form == 1:
                # RFC 850 years more than 50 years ahead denote the previous century.
                current = datetime.fromtimestamp(now, UTC)
                cutoff = (current.year + 50, *current.timetuple()[1:6])
                year = cutoff[0] // 100 * 100 + int(value.split(" ")[1][-2:])
                if (year, *date.timetuple()[1:6]) > cutoff:
                    year -= 100
                date = date.replace(year=year)
            else:
                # The email parser also applies its year pivot to four-digit years.
                date = date.replace(year=int(value[12:16] if form == 0 else value[-4:]))
            seconds = max(0.0, date.timestamp() - now)
        return seconds if math.isfinite(seconds) else None
    except (ValueError, TypeError, OverflowError):
        return None


def _handshake_error(error: InvalidStatus) -> RimeError:
    response = error.response
    status = response.status_code
    error_type: type[RimeError] = RimeUnavailableError
    reason = "Realtime endpoint rejected the connection"
    if status == 401:
        error_type = RimeAuthenticationError
        reason = "Realtime endpoint rejected credentials"
    elif status == 402:
        error_type = RimeBillingError
        reason = "Realtime access requires available credits"
    elif status == 403:
        error_type = RimePermissionError
        reason = "Realtime access is not permitted"
    elif status == 429:
        error_type = RimeResourceLimitError
        reason = "Realtime connection or rate limit reached"
    elif status == 503:
        reason = "Realtime endpoint is unavailable"
    message = f"{reason} (HTTP {status})"
    # websockets bounds the HTTP body read; open_timeout bounds its duration.
    kind_headers = response.headers.get_all("x-rime-error-kind")
    server_kind = kind_headers[0] if len(kind_headers) == 1 and kind_headers[0] else None
    body = response.body
    if body and len(body) < 1024:
        try:
            detail = body.decode("utf-8").strip()
            if detail.startswith(("{", "[")):
                payload = json.loads(detail)
                error_details = payload.get("error", {})
                kind = error_details.get("kind")
                if isinstance(kind, str) and kind:
                    server_kind = kind
                detail = error_details.get("message")
            if (
                isinstance(detail, str)
                and not detail.lstrip().startswith("<")
                and all(ord(c) >= 32 or c in "\r\n\t" for c in detail)
            ):
                detail = " ".join(detail.split())
                if detail:
                    message += f": {detail}"
        except (UnicodeError, ValueError, AttributeError, RecursionError):
            pass
    request_ids = response.headers.get_all("x-request-id")
    request_id = request_ids[0] if len(request_ids) == 1 and request_ids[0] else None
    return error_type(
        message,
        request_id=request_id,
        status_code=status,
        server_kind=server_kind,
        retry_after_s=_retry_after(response.headers.get_all("retry-after")),
    )


class Realtime:
    """Create conversations through ``Rime.realtime.connect``."""

    def __init__(self, client: Rime):
        self._client = client
        self._sessions: set[RealtimeSession] = set()
        self._opening: set[asyncio.Task] = set()

    @asynccontextmanager
    async def connect(
        self,
        *,
        endpoint: str | None = None,
        model: Literal["prism"] = "prism",
        voice: str | None = None,
        language: str | None = None,
        instructions: str | None = None,
        tools: Sequence[ToolDefinition] = (),
        context_terms: Sequence[str] | None = None,
        custom_lexicon: Sequence[PronunciationEntry] | None = None,
        barge_in_opener: AddedLineSetting | None = None,
        empty_reply: AddedLineSetting | None = None,
        interrupt_on_speech: bool = True,
        turn_detection: TurnDetection | None = None,
        client_ends_turns: bool = False,
        audio_format: RealtimeAudioFormat = "pcm16",
        speed: float | None = None,
        reasoning_effort: ReasoningEffort | None = None,
        review: Review | None = None,
        timeouts: RealtimeTimeouts = _DEFAULT_TIMEOUTS,
        request_id: str | None = None,
        response_metadata: Labels | None = None,
        truncation: Truncation | None = None,
        greeting: Greeting | None = None,
        silence_prompts: SilencePrompts | None = None,
        delegation: ClientDelegation | None = None,
    ) -> AsyncIterator[RealtimeSession]:
        """Open and initialize a session on the public Prism endpoint.

        Override endpoint with a full /v1/realtime WebSocket URL for another deployment.
        Omitted turn timing settings use the server defaults. Omitted context terms,
        custom lexicon, greeting, silence prompts, and delegation stay out of the request,
        since older Prism releases refuse them.

        With delegation, Prism offers the model call_expert and hands each call to
        your code as DelegationStarted; answer it with answer_delegation. Only this
        first update can turn delegation on.

        With client_ends_turns, Prism detects no turns: the session starts and ends
        each one with start_turn and end_turn, and asks for replies with reply_to_turns.
        Turn settings and interrupt_on_speech=False do not apply then. This cannot change
        later in the session.

        language is the BCP 47 tag of the language Prism speaks and expects to hear, for example
        "es". Omitted, Prism uses its default, English. It cannot change later in the session.
        Prism refuses a language it does not speak with invalid_language; older Prism releases
        refuse the setting with invalid_client_event.

        Credentials use Authorization: Bearer with the Rime API key. The endpoint
        must support this handshake. Use ws:// only for a local development server.
        Use session.update to change instructions, tools, context terms, custom lexicon,
        voice, interruption, or the silence prompts. The greeting is fixed at connection.

        request_id is sent as the upgrade's x-request-id. It must be nonblank printable ASCII, or
        connect raises RimeInputError. Prism replaces IDs longer than 128 characters.
        A gateway can replace shorter IDs too. info.request_id reports the ID Prism actually used.

        barge_in_opener is what a spoken reply opens with after the caller cut the previous one
        off, and empty_reply what a spoken reply says when the model wrote nothing and called no
        tool. Omitted, each stays out of the request, since older Prism releases refuse them, and
        Prism uses its own line. session.update can change either.
        audio_format fixes the session's audio both ways. pcm16 takes PCM16 of any PCMFormat
        and returns 24 kHz PCM16. mulaw takes and returns 8 kHz mono mu-law unchanged; it
        needs a Prism release with mu-law support, since older ones refuse it.
        """
        self._client._check_loop()
        self._client._check_open()
        endpoint = _DEFAULT_ENDPOINT if endpoint is None else endpoint
        url = urlsplit(endpoint)
        if (
            url.scheme not in ("ws", "wss")
            or not url.hostname
            or url.username
            or url.password
            or url.fragment
            or url.path.rstrip("/") != "/v1/realtime"
        ):
            raise RimeInputError(
                "endpoint must be a full ws:// or wss:// URL ending in /v1/realtime"
            )
        if url.scheme == "ws" and url.hostname not in ("localhost", "127.0.0.1", "::1"):
            raise RimeInputError("Use wss:// outside localhost to protect credentials")
        if model != "prism":
            raise RimeInputError("The realtime model must be prism")
        detection: dict[str, JsonValue] = {"interrupt_response": interrupt_on_speech}
        audio_format = audio_format_setting(audio_format)
        audio = AUDIO_WIRE[audio_format]
        settings: SessionSettings = {
            "modalities": ["text", "audio"],
            "input_audio_format": audio.name,
            "turn_detection": detection,
            "tools": tool_settings(tools),
        }
        if audio.sends_output_format:
            settings["output_audio_format"] = audio.name
        if context_terms is not None:
            settings["context_terms"] = context_terms_setting(context_terms)
        if custom_lexicon is not None:
            settings["custom_lexicon"] = custom_lexicon_setting(custom_lexicon)
        if barge_in_opener is not None:
            settings["barge_in_opener"] = added_line_setting(barge_in_opener, "barge_in_opener")
        if empty_reply is not None:
            settings["empty_reply"] = added_line_setting(empty_reply, "empty_reply")
        if truncation is not None:
            settings["truncation"] = truncation_settings(truncation)
        if speed is not None:
            settings["speed"] = speed_setting(speed)
        if reasoning_effort is not None:
            settings["reasoning"] = reasoning_settings(reasoning_effort)
        if delegation is not None:
            settings["delegation"] = delegation_settings(delegation)
        if review is not None:
            if not isinstance(review, Review):
                raise RimeInputError("review must be a Review value")
            settings["prism_review"] = review_settings(review)
        if turn_detection is not None:
            if not isinstance(turn_detection, TurnDetection):
                raise RimeInputError("turn_detection must be a TurnDetection value")
            detection.update(turn_settings(turn_detection))
        if not isinstance(client_ends_turns, bool):
            raise RimeInputError("client_ends_turns must be a boolean")
        if client_ends_turns:
            if turn_detection is not None or interrupt_on_speech is not True:
                raise RimeInputError("Turn settings do not apply with client_ends_turns")
            settings["turn_detection"] = None
        if response_metadata is not None:
            settings["prism_response_metadata"] = _response_metadata(response_metadata)
        if greeting is not None:
            settings["greeting"] = greeting_setting(greeting)
        if silence_prompts is not None:
            settings["silence_prompts"] = silence_prompts_setting(silence_prompts)
        if request_id is not None and (
            not isinstance(request_id, str)
            or not request_id.strip()
            or not all(" " <= character <= "~" for character in request_id)
        ):
            raise RimeInputError("request_id must be nonblank printable ASCII")
        if voice is not None:
            settings["voice"] = nonblank_setting("voice", voice)
        if language is not None:
            settings["language"] = nonblank_setting("language", language)
        if instructions is not None:
            settings["instructions"] = nonblank_setting("instructions", instructions)

        headers = self._client._credentials.realtime_headers()
        if request_id is not None:
            headers = {**headers, "x-request-id": request_id}

        async def open_session() -> RealtimeSession:
            session = None
            try:
                try:
                    socket = await connect(
                        endpoint,
                        additional_headers=headers,
                        open_timeout=timeouts.connect_s,
                        close_timeout=2,
                        max_size=1024 * 1024,
                        max_queue=16,
                        proxy=None,
                    )
                except InvalidStatus as error:
                    raise _handshake_error(error) from None
                except TimeoutError:
                    raise RimeTimeoutError("Realtime connection timed out") from None
                except OSError:
                    raise RimeUnavailableError("Realtime endpoint is unavailable") from None
                except (InvalidHandshake, InvalidURI, ValueError):
                    raise RimeUnavailableError("Realtime handshake failed") from None
                session = RealtimeSession(
                    socket, timeouts, review=review, greeting=greeting, audio_format=audio_format
                )
                self._sessions.add(session)
                await session._initialize(settings)
                self._client._check_open()
            except BaseException:
                if session is not None:
                    await self._close_session(session)
                raise
            return session

        opening = asyncio.create_task(open_session(), name="rime:realtime-connect")
        self._opening.add(opening)
        try:
            try:
                session = await opening
            finally:
                self._opening.discard(opening)
            yield session
        finally:
            # Cancellation can prevent delivery of a successful opening result.
            if opening.done() and not opening.cancelled() and opening.exception() is None:
                session = opening.result()
                await self._close_session(session)

    async def _close_session(self, session: RealtimeSession) -> None:
        try:
            await session.close()
        finally:
            # close() shields shutdown, which can outlive its cancelled caller.
            shutdown = session._close_task
            if shutdown is not None and not shutdown.done():

                def finished(task: asyncio.Task[None]) -> None:
                    self._sessions.discard(session)
                    if not task.cancelled():
                        task.exception()

                shutdown.add_done_callback(finished)
            else:
                self._sessions.discard(session)

    async def _close(self) -> None:
        opening = list(self._opening)
        for task in opening:
            task.cancel()
        await asyncio.gather(*opening, return_exceptions=True)
        await asyncio.gather(*(s.close() for s in list(self._sessions)))
