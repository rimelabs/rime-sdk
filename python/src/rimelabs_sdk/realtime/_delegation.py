# SPDX-License-Identifier: Apache-2.0
"""The delegations Prism handed to this client, each with one lifecycle.

A delegation starts when Prism sends ``session.delegation.created``. Prism takes
one answer for it, a ``function_call_output`` naming its ID, and ends it with
``session.delegation.done``::

    WAITING --answer acknowledged--> ANSWERED --done--> ENDED
       \\---------------------------done------------------/

A delegation can end without an answer: the expert had none, or the timeout
passed. Ended delegations stay known for a while, so the same answer sent again
is recognized and a different one is refused locally.
"""

from __future__ import annotations

import enum
from collections import OrderedDict
from dataclasses import dataclass

from .._errors import RimeResourceLimitError

_LIMIT = 128


class DelegationPhase(enum.Enum):
    WAITING = "waiting"
    """Prism waits for the answer."""
    ANSWERED = "answered"
    """Prism took an answer; ``session.delegation.done`` follows."""
    ENDED = "ended"
    """``session.delegation.done`` arrived."""


@dataclass
class _Delegation:
    phase: DelegationPhase = DelegationPhase.WAITING
    # The SHA-256 of the answer Prism acknowledged, which can arrive after the end.
    answer_digest: str | None = None


class Delegations:
    """Each delegation of one session, by ID, oldest first."""

    def __init__(self) -> None:
        self._delegations: OrderedDict[str, _Delegation] = OrderedDict()

    def start(self, delegation_id: str) -> None:
        if delegation_id in self._delegations:
            return
        open_count = sum(d.phase is not DelegationPhase.ENDED for d in self._delegations.values())
        if open_count >= _LIMIT:
            raise RimeResourceLimitError("Too many open delegations")
        self._delegations[delegation_id] = _Delegation()
        self._forget_ended()

    def knows(self, delegation_id: str) -> bool:
        return delegation_id in self._delegations

    def answer_digest(self, delegation_id: str) -> str | None:
        return self._delegations[delegation_id].answer_digest

    def answered(self, delegation_id: str, digest: str) -> None:
        """Prism acknowledged an answer."""
        delegation = self._delegations[delegation_id]
        delegation.answer_digest = digest
        if delegation.phase is DelegationPhase.WAITING:
            delegation.phase = DelegationPhase.ANSWERED

    def end(self, delegation_id: str) -> None:
        delegation = self._delegations.get(delegation_id)
        if delegation is not None:
            delegation.phase = DelegationPhase.ENDED
            self._forget_ended()

    def _forget_ended(self) -> None:
        ended = [key for key, d in self._delegations.items() if d.phase is DelegationPhase.ENDED]
        for key in ended[: max(0, len(ended) - _LIMIT)]:
            del self._delegations[key]
