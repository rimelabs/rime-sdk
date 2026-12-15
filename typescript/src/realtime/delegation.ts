// SPDX-License-Identifier: Apache-2.0
/** The delegations Prism handed to this client, each with one lifecycle.
 *
 * A delegation starts when Prism sends `session.delegation.created`. Prism
 * takes one answer for it, a `function_call_output` naming its ID, and ends it
 * with `session.delegation.done`:
 *
 * ```text
 * waiting --answer acknowledged--> answered --done--> ended
 *    \---------------------------done----------------/
 * ```
 *
 * A delegation can end without an answer: the expert had none, or the timeout
 * passed. Ended delegations stay known for a while, so the same answer sent
 * again is recognized and a different one is refused locally. */
import { RimeResourceLimitError } from "../errors.js";

const LIMIT = 128;

type DelegationPhase =
  // Prism waits for the answer.
  | "waiting"
  // Prism took an answer; `session.delegation.done` follows.
  | "answered"
  // `session.delegation.done` arrived.
  | "ended";

interface Delegation {
  phase: DelegationPhase;
  /** The SHA-256 of the answer Prism acknowledged, which can arrive after the end. */
  answerDigest: string | null;
}

/** Each delegation of one session, by ID, oldest first. */
export class Delegations {
  private readonly delegations = new Map<string, Delegation>();

  start(delegationId: string): void {
    if (this.delegations.has(delegationId)) return;
    let open = 0;
    for (const delegation of this.delegations.values())
      if (delegation.phase !== "ended") open++;
    if (open >= LIMIT)
      throw new RimeResourceLimitError("Too many open delegations");
    this.delegations.set(delegationId, {
      phase: "waiting",
      answerDigest: null,
    });
  }

  knows(delegationId: string): boolean {
    return this.delegations.has(delegationId);
  }

  answerDigest(delegationId: string): string | null {
    return this.delegations.get(delegationId)?.answerDigest ?? null;
  }

  /** Prism acknowledged an answer. A tool call's ID changes nothing. */
  answered(delegationId: string, digest: string): void {
    const delegation = this.delegations.get(delegationId);
    if (!delegation) return;
    delegation.answerDigest = digest;
    if (delegation.phase === "waiting") delegation.phase = "answered";
  }

  end(delegationId: string): void {
    const delegation = this.delegations.get(delegationId);
    if (!delegation) return;
    delegation.phase = "ended";
    this.forgetEnded();
  }

  /** Keep the newest LIMIT ended delegations. */
  private forgetEnded(): void {
    const ended = [...this.delegations]
      .filter(([, delegation]) => delegation.phase === "ended")
      .map(([delegationId]) => delegationId);
    // All but the newest LIMIT; none when there are fewer.
    for (const delegationId of ended.slice(0, -LIMIT))
      this.delegations.delete(delegationId);
  }
}
