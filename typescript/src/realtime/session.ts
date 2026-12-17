// SPDX-License-Identifier: Apache-2.0
// Protocol rules adapted from rimelabs/sglang-omni clients/prism_realtime at
// bc8a500249536f369d20bc094baa9169e5986758, as in the Python SDK.
import { createHash, randomUUID } from "node:crypto";
import { setMaxListeners } from "node:events";
import { abortable } from "../cancellation.js";
import {
  RimeAudioFormatError,
  RimeError,
  RimeInputError,
  RimeResourceLimitError,
  RimeStreamError,
  RimeTimeoutError,
} from "../errors.js";
import { Deferred, Flag, Mutex, cancellation, scope } from "./async.js";
import { formatOf, type SessionAudio } from "./audio.js";
import { InputConverter } from "../pcm.js";
import { RealtimeConnection } from "./transport.js";
import * as t from "./types.js";
import * as p from "./protocol.js";
import { historyId, itemSettings } from "./history.js";
import {
  InterruptionPolicies,
  addedLineSetting,
  contextTermsSetting,
  customLexiconSetting,
  delegationSettings,
  toolSettings,
  turnSettings,
  reasoningSettings,
  speechSpeed,
  silencePromptSettings,
} from "./settings.js";
import { Reviews } from "./review.js";
import { Delegations } from "./delegation.js";

const NOT_READY = new Set([
  "typed_turn_busy",
  "instructions_busy",
  "proactive_unavailable",
  "conversation_already_has_active_response",
]);
const LIMIT = 128;
const closeErrors = new WeakSet<object>();
/**
 * @internal What the caller's speech does to a reply's local playback.
 * "cut" and "play-on" follow the session's `interruptOnSpeech`. "protected" is
 * a greeting or reply that is not interruptible, which Prism plays to its end.
 */
export type OnSpeech = "cut" | "play-on" | "protected";
const responseOnSpeech = new WeakMap<t.ResponseRef, OnSpeech>();

function sessionOnSpeech(interruptOnSpeech: boolean): OnSpeech {
  return interruptOnSpeech ? "cut" : "play-on";
}

/** @internal Read the rule captured before queuing the response event. */
export function responseOnSpeechRule(
  session: RealtimeSession,
  response: t.ResponseRef,
): OnSpeech {
  return (
    responseOnSpeech.get(response) ??
    sessionOnSpeech(session.info.interruptOnSpeech)
  );
}

/** @internal Recognize only failures created by intentional session closure. */
export function isSessionCloseError(error: unknown): boolean {
  return error instanceof Error && closeErrors.has(error);
}
interface Pending {
  toolOutputDigest?: string;
  expectedItemId?: string;
  requiresItemId?: boolean;
  request: p.Request<p.Acknowledgment>;
  result: Deferred<p.Acknowledgment>;
  target?: string;
  itemId?: string;
  interruptOnSpeech?: boolean;
  /** A reply request's `interruptible`: false, Prism plays the reply to its
   * end, so local playback keeps it too. */
  interruptible?: boolean;
}
class ResponseState {
  readonly done = new Flag();
  readonly changed = new Flag();
  readonly calls = new Map<string, string | null>();
  readonly outputs = new Set<string>();
  readonly cancelLock = new Mutex();
  token: string | null = null;
  continued = false;
  abandoned = false;
  holds = 0;
  constructor(readonly ref: t.ResponseRef) {}
}
function outputKey(output: t.OutputRef) {
  return JSON.stringify([
    output.itemId,
    output.outputIndex,
    output.contentIndex,
  ]);
}
function text(value: string) {
  if (
    typeof value !== "string" ||
    !value.trim() ||
    /[\uD800-\uDFFF]/u.test(value)
  )
    throw new RimeInputError("Text must be nonblank valid UTF-8");
}

/** A local metadata hold. Call release() in finally; no wire messages are sent. */
export interface ResponseHold {
  release(): void;
}

/** One conversation. Retains 128 ordinary and 128 protected responses, without
 * audio. Active generation, unresolved tools and explicit holds protect metadata.
 * Consume events concurrently with session operations. */
export class RealtimeSession {
  private readonly created = new Deferred<p.SessionView>();
  private sessionId: string | null = null;
  private createdVersion?: string;
  private sessionInfo: t.SessionInfo | null = null;
  private readonly lifetime = new AbortController();
  private failure: RimeError | null = null;
  private closed = false;
  private closing: Promise<void> | null = null;
  private consuming = false;
  private readonly queue: t.SessionEvent<t.NormalizedRealtimeFault>[] = [];
  private readonly queued = new Flag();
  private readonly ready = new Flag();
  private readyEpoch = 0;
  private readonly admission = new Mutex();
  private readonly writeLock = new Mutex();
  private readonly audioLock = new Mutex();
  private readonly truncateLock = new Mutex();
  private readonly toolLock = new Mutex();
  private readonly delegations = new Delegations();
  private readonly pending = new Map<string, Pending>();
  private readonly responses = new Map<string, ResponseState>();
  private readonly responseHolds = new Set<ResponseHold>();
  private readonly evictedResponses = new Set<string>();
  private readonly interruptionPolicies = new InterruptionPolicies();
  private latest: string | null = null;
  private readonly tasks = new Set<Promise<unknown>>();
  private converter: InputConverter | null = null;
  private readonly reviews?: Reviews;
  // The first update fixes the greeting. Keep what the client sent, so a
  // server echo without `interruptible` cannot make the runner cut it. Only
  // false keeps it playing: unset, Prism lets the caller cut it off.
  private greetingInterruptible = true;

  /** @internal Use client.realtime.connect(). */
  constructor(
    private readonly socket: RealtimeConnection,
    private readonly timeouts: Required<t.RealtimeTimeouts>,
    private readonly forget: () => void,
    private readonly audio: SessionAudio,
    review?: t.Review,
  ) {
    if (review !== undefined)
      this.reviews = new Reviews(
        review,
        this.lifetime.signal,
        (result, signal) => this.send(result, signal),
        (error) => this.fail(error),
      );
    setMaxListeners(0, this.lifetime.signal);
    socket.onFailure = (error) => this.fail(error);
    socket.onMessage = (raw) => {
      if (this.closed) return;
      try {
        const event = p.decode(raw, this.sessionId, this.audio);
        if (event) this.dispatch(event);
      } catch (error) {
        this.fail(
          error instanceof RimeError
            ? error
            : new RimeStreamError("Invalid realtime event"),
        );
      }
    };
  }

  /** @internal */
  async initialize(
    settings: p.SessionSettings,
    signal: AbortSignal,
  ): Promise<void> {
    const deadline = scope(
      [signal, this.lifetime.signal],
      this.timeouts.connectS,
      new RimeTimeoutError("Realtime connection or session.created timed out"),
    );
    try {
      await abortable(this.socket.ready, deadline.signal);
      await abortable(this.created.promise, deadline.signal);
    } finally {
      deadline.dispose();
    }
    this.greetingInterruptible = settings.greeting?.interruptible !== false;
    const event = await this.request(
      p.requests.update,
      { session: settings },
      signal,
    );
    this.sessionInfo = event.info!;
  }

  get info(): t.SessionInfo {
    if (!this.sessionInfo)
      throw new RimeInputError("The session has not initialized");
    return this.sessionInfo;
  }
  get events(): AsyncIterableIterator<
    t.SessionEvent<t.NormalizedRealtimeFault>
  > {
    return this.readEvents();
  }
  private async *readEvents(): AsyncIterableIterator<
    t.SessionEvent<t.NormalizedRealtimeFault>
  > {
    if (this.consuming)
      throw new RimeInputError("Only one consumer may read session events");
    this.consuming = true;
    try {
      for (;;) {
        if (this.failure) throw this.failure;
        const event = this.queue.shift();
        if (event) {
          yield event;
          continue;
        }
        if (this.closed) return;
        this.queued.clear();
        // Close wakes this flag; use no cancellation so explicit close ends normally.
        await this.queued.wait(new AbortController().signal);
      }
    } finally {
      this.consuming = false;
    }
  }
  private id(): string {
    if (!this.sessionId)
      throw new RimeStreamError("Event arrived before session.created");
    return this.sessionId;
  }
  private check() {
    if (this.failure) throw this.failure;
    if (this.closed) {
      // Reports can start after intentional close, before runner cleanup.
      // Failed sessions retain failure and take the branch above.
      const error = new RimeInputError("The realtime session is closed");
      closeErrors.add(error);
      throw error;
    }
  }
  private response(ref: t.ResponseRef | t.ToolCallRef): ResponseState {
    this.check();
    if (!ref || typeof ref !== "object" || typeof ref.responseId !== "string")
      throw new RimeInputError("Invalid response reference");
    if (ref.sessionId !== this.info.sessionId)
      throw new RimeInputError("Reference belongs to another session");
    const state = this.responses.get(ref.responseId);
    if (!state)
      throw new RimeInputError("Unknown or expired response reference");
    if ("callId" in ref && !state.calls.has(ref.callId))
      throw new RimeInputError("Unknown tool call reference");
    return state;
  }
  private protected(state: ResponseState): boolean {
    return (
      !state.done.isSet ||
      state.holds > 0 ||
      [...state.calls.values()].some((result) => result === null)
    );
  }
  private protectedCount(): number {
    return [...this.responses.values()].filter((state) => this.protected(state))
      .length;
  }
  private admitProtection(state?: ResponseState): void {
    if ((!state || !this.protected(state)) && this.protectedCount() >= LIMIT)
      throw new RimeResourceLimitError("Too many protected realtime responses");
  }
  private pruneResponses(): void {
    let ordinary = this.responses.size - this.protectedCount();
    for (const [id, state] of this.responses) {
      if (ordinary <= LIMIT) break;
      if (!this.protected(state)) {
        this.responses.delete(id);
        this.evictedResponses.add(id);
        if (this.evictedResponses.size > LIMIT)
          this.evictedResponses.delete(
            this.evictedResponses.values().next().value!,
          );
        responseOnSpeech.delete(state.ref);
        ordinary--;
      }
    }
  }
  /** Retain metadata until release or session close. Use try/finally for release.
   * Nested holds share a protected slot. Local refusal leaves the session usable. */
  holdResponse(ref: t.ResponseRef | t.ToolCallRef): ResponseHold {
    let state: ResponseState | undefined = this.response(ref);
    this.admitProtection(state);
    state.holds++;
    let owner: RealtimeSession | undefined = this;
    const hold: ResponseHold = {
      release() {
        const session = owner,
          response = state;
        owner = undefined;
        state = undefined;
        if (session && response) {
          session.responseHolds.delete(hold);
          response.holds--;
          session.pruneResponses();
        }
      },
    };
    this.responseHolds.add(hold);
    return hold;
  }
  private track<T>(task: Promise<T>): Promise<T> {
    this.tasks.add(task);
    task.then(
      () => this.tasks.delete(task),
      () => this.tasks.delete(task),
    );
    return task;
  }
  private capacity() {
    this.check();
    if (this.tasks.size >= LIMIT)
      throw new RimeResourceLimitError("Too many pending realtime operations");
  }
  private async operation<T>(
    options: t.RealtimeOperationOptions,
    work: (signal: AbortSignal) => Promise<T>,
  ): Promise<T> {
    this.check();
    const caller = cancellation(options.signal);
    const lifetime = scope([caller.signal, this.lifetime.signal]);
    try {
      lifetime.signal.throwIfAborted();
      return await work(lifetime.signal);
    } finally {
      lifetime.dispose();
      caller.dispose();
    }
  }
  private async locked<T>(
    mutex: Mutex,
    signal: AbortSignal,
    work: () => Promise<T>,
  ): Promise<T> {
    const release = await mutex.acquire(signal);
    try {
      signal.throwIfAborted();
      this.check();
      return await work();
    } finally {
      release();
    }
  }
  private async send(
    event: Record<string, unknown>,
    signal: AbortSignal,
    markSubmitted: () => void = () => {},
  ): Promise<void> {
    const deadline = scope(
      [signal, this.lifetime.signal],
      this.timeouts.requestS,
      new RimeTimeoutError("Realtime write timed out; outcome unknown"),
    );
    try {
      await this.locked(this.writeLock, deadline.signal, async () => {
        const encoded = JSON.stringify(event);
        markSubmitted();
        await abortable(this.socket.send(encoded), deadline.signal);
      });
    } catch (error) {
      if (error instanceof RimeTimeoutError || error instanceof RimeStreamError)
        this.fail(error);
      throw error;
    } finally {
      deadline.dispose();
    }
  }
  private async request<T extends p.Acknowledgment>(
    request: p.Request<T>,
    body: Record<string, unknown>,
    signal: AbortSignal,
    target?: string,
    continuation?: ResponseState,
  ): Promise<T> {
    const kind = request.kind;
    signal.throwIfAborted();
    this.capacity();
    if (kind === "response.create") {
      if (continuation) continuation.continued = true;
      else this.ready.clear();
    }
    let accepted: t.ResponseRef | undefined;
    const task = this.track(
      this.runRequest(
        request,
        body,
        signal,
        this.readyEpoch,
        target,
        continuation,
      ).then((result) => {
        if (result.kind === "response.started") {
          accepted = result.response;
          if (signal.aborted) this.abandon(result.response);
        }
        return result;
      }),
    );
    try {
      const result = await abortable(task, signal);
      signal.throwIfAborted();
      return request.result(result);
    } catch (error) {
      if (signal.aborted) {
        if (kind !== "response.create") await task.catch(() => {});
        else if (accepted) this.abandon(accepted);
      }
      throw error;
    }
  }
  private async runRequest(
    request: p.Request<p.Acknowledgment>,
    body: Record<string, unknown>,
    caller: AbortSignal,
    epoch: number,
    target?: string,
    continuation?: ResponseState,
  ): Promise<p.Acknowledgment> {
    const kind = request.kind;
    const eventId = `evt_${randomUUID().replaceAll("-", "")}`;
    const result = new Deferred<p.Acknowledgment>();
    this.pending.set(eventId, {
      request,
      result,
      target,
      requiresItemId:
        request === p.requests.historyItem ||
        request === p.requests.historyResult,
      expectedItemId: (body.item as { id?: string })?.id,
      toolOutputDigest:
        request.kind === "conversation.item.create" &&
        (body.item as { type?: string })?.type === "function_call_output"
          ? createHash("sha256")
              .update((body.item as { output: string }).output)
              .digest("hex")
          : undefined,
      interruptOnSpeech:
        request.kind === "session.update"
          ? (body.session as p.SessionPatch).turn_detection?.interrupt_response
          : undefined,
      interruptible:
        request.kind === "response.create"
          ? (body.response as { interruptible?: boolean })?.interruptible
          : undefined,
    });
    const deadline = scope(
      [this.lifetime.signal],
      this.timeouts.requestS,
      new RimeTimeoutError(
        `${kind}: no acknowledgment; outcome unknown`,
        eventId,
      ),
    );
    let submitted = false;
    // Cancellation can prevent a write. After submission, keep matching its outcome.
    const beforeSend = scope([caller, deadline.signal]);
    try {
      const release = await this.writeLock.acquire(beforeSend.signal);
      try {
        beforeSend.signal.throwIfAborted();
        this.check();
        const encoded = JSON.stringify({
          type: kind,
          event_id: eventId,
          ...body,
        });
        submitted = true;
        await abortable(this.socket.send(encoded), deadline.signal);
        if (kind === "response.cancel" && target !== undefined)
          this.reviews?.cancel(target);
      } finally {
        release();
        beforeSend.dispose();
      }
      return await abortable(result.promise, deadline.signal);
    } catch (error) {
      if (
        kind === "response.create" &&
        !continuation &&
        error instanceof t.RimeRealtimeError &&
        error.fault.scope === "event" &&
        ["invalid_typed_input", "invalid_instruction"].includes(
          error.fault.code,
        ) &&
        epoch === this.readyEpoch
      )
        // A correlated validation refusal consumes no turn or server ready state.
        this.ready.set();
      if (
        continuation &&
        error instanceof t.RimeRealtimeError &&
        error.fault.scope === "event" &&
        error.fault.code === "tool_continuation_not_ready"
      )
        continuation.continued = false;
      if (error instanceof RimeTimeoutError || error instanceof RimeStreamError)
        this.fail(error);
      throw error;
    } finally {
      if (kind === "response.create" && !submitted) {
        if (continuation) continuation.continued = false;
        else if (epoch === this.readyEpoch) this.ready.set();
      }
      this.pending.delete(eventId);
      beforeSend.dispose();
      deadline.dispose();
    }
  }
  private abandon(ref: t.ResponseRef) {
    const state = this.responses.get(ref.responseId);
    if (!state || state.abandoned || this.closed) return;
    state.abandoned = true;
    this.publish({ kind: "response.abandoned", response: ref });
    this.track(this.cancel(ref));
  }
  private async create(
    body: Record<string, unknown>,
    signal: AbortSignal,
    request: p.Request<t.ResponseStarted> = p.requests.create,
  ): Promise<t.ResponseRef> {
    const deadline = performance.now() + this.timeouts.readyS * 1000;
    const admission = scope(
      [signal],
      this.timeouts.readyS,
      new t.RealtimeAdmissionTimeout("Prism admission exceeded readyS"),
    );
    let release: (() => void) | undefined;
    try {
      release = await this.admission.acquire(admission.signal);
    } finally {
      admission.dispose();
    }
    try {
      for (;;) {
        this.check();
        const ready = scope(
          [signal],
          (deadline - performance.now()) / 1000,
          new t.RealtimeAdmissionTimeout(
            "Prism did not admit the turn before readyS expired",
          ),
        );
        try {
          await this.ready.wait(ready.signal);
          ready.signal.throwIfAborted();
        } finally {
          ready.dispose();
        }
        try {
          return (await this.request(request, { response: body }, signal))
            .response;
        } catch (error) {
          if (
            !(error instanceof t.RimeRealtimeError) ||
            error.fault.scope !== "event" ||
            !NOT_READY.has(error.fault.code)
          )
            throw error;
        }
      }
    } finally {
      release();
    }
  }
  /** Apply supplied settings and wait for acknowledgment. Tools, context terms
   * and the custom lexicon each replace the complete list. Replies already
   * started keep their original settings. Cancellation after submission does
   * not undo an accepted update. A delegation changes the timeout and filler
   * of later calls; Prism refuses one when the session was opened without
   * delegation. */
  async update(options: t.RealtimeUpdateOptions = {}): Promise<t.SessionInfo> {
    if (
      this.info.clientEndsTurns &&
      (options.turnDetection !== undefined ||
        options.interruptOnSpeech !== undefined)
    )
      throw new RimeInputError(
        "Turn settings do not apply with clientEndsTurns",
      );
    const settings: p.SessionPatch = {};
    if (options.speed !== undefined)
      settings.speed = speechSpeed(options.speed);
    if (options.reasoningEffort !== undefined)
      settings.reasoning = reasoningSettings(options.reasoningEffort);
    if (options.turnDetection !== undefined)
      settings.turn_detection = turnSettings(options.turnDetection);
    if (options.truncation !== undefined)
      settings.truncation = p.truncationSettings(options.truncation);
    if (options.silencePrompts !== undefined)
      settings.silence_prompts =
        options.silencePrompts === "off"
          ? null
          : silencePromptSettings(options.silencePrompts);
    for (const name of ["instructions", "voice"] as const) {
      const value = options[name];
      if (value !== undefined) {
        if (typeof value !== "string")
          throw new RimeInputError(`${name} must be a string`);
        settings[name] = value;
      }
    }
    if (options.tools !== undefined)
      settings.tools = toolSettings(options.tools);
    if (options.contextTerms !== undefined)
      settings.context_terms = contextTermsSetting(options.contextTerms);
    if (options.customLexicon !== undefined)
      settings.custom_lexicon = customLexiconSetting(options.customLexicon);
    if (options.bargeInOpener !== undefined)
      settings.barge_in_opener = addedLineSetting(
        options.bargeInOpener,
        "bargeInOpener",
      );
    if (options.emptyReply !== undefined)
      settings.empty_reply = addedLineSetting(options.emptyReply, "emptyReply");
    if (options.delegation !== undefined)
      settings.delegation = delegationSettings(options.delegation);
    if (options.interruptOnSpeech !== undefined) {
      if (typeof options.interruptOnSpeech !== "boolean")
        throw new RimeInputError("interruptOnSpeech must be a boolean");
      settings.turn_detection = {
        ...settings.turn_detection,
        interrupt_response: options.interruptOnSpeech,
      };
    }
    return this.operation(options, async (signal) => {
      const event = await this.request(
        p.requests.update,
        { session: settings },
        signal,
      );
      return event.info!;
    });
  }
  async sendText(
    value: string,
    options: t.ReplyRequestOptions = {},
  ): Promise<t.ResponseRef> {
    text(value);
    const metadata = p.requestMetadata(options.metadata, {
      prism_cause: "user_text",
    });
    return this.operation(options, (signal) =>
      this.create(
        {
          prism_input_text: value,
          metadata,
        },
        signal,
        p.requests.text,
      ),
    );
  }
  async requestReply(options: t.ReplyOptions = {}): Promise<t.ResponseRef> {
    const body: Record<string, unknown> = {
      metadata: p.requestMetadata(options.metadata, {
        prism_cause: "proactive",
      }),
    };
    if (options.instruction != null) {
      text(options.instruction);
      body.prism_instruction = options.instruction;
    }
    if (options.say != null) {
      if (options.instruction != null)
        throw new RimeInputError("Set either say or instruction, not both");
      if (options.toolCall != null)
        throw new RimeInputError(
          "say cannot report a tool call: the model writes the report",
        );
      text(options.say);
      body.say = options.say;
    }
    if (options.interruptible != null) {
      if (typeof options.interruptible !== "boolean")
        throw new RimeInputError("interruptible must be a boolean");
      body.interruptible = options.interruptible;
    }
    if (options.toolCall != null) {
      const state = this.response(options.toolCall);
      if (state.calls.get(options.toolCall.callId) === null)
        throw new RimeInputError(
          "Record the tool result before requesting its report",
        );
      body.prism_call_id = options.toolCall.callId;
    }
    return this.operation(options, (signal) => this.create(body, signal));
  }
  /** Read the items the next reply would see, in server order. */
  async getHistory(
    options: t.RealtimeOperationOptions = {},
  ): Promise<readonly t.HistoryItem[]> {
    return this.operation(
      options,
      async (signal) =>
        (await this.request(p.requests.history, {}, signal)).items,
    );
  }
  /** Hide an item from future replies. A call and its result are hidden together. */
  async deleteItem(
    itemId: string,
    options: t.RealtimeOperationOptions = {},
  ): Promise<void> {
    if (typeof itemId !== "string" || !itemId)
      throw new RimeInputError("itemId must be nonempty");
    historyId(itemId);
    return this.operation(options, async (signal) => {
      await this.request(
        p.requests.delete,
        { item_id: itemId },
        signal,
        itemId,
      );
    });
  }
  /** Add history without a reply. The server owns placement and identity checks. */
  async createItem(
    item: t.HistoryItem,
    options: t.HistoryCreateOptions = {},
  ): Promise<t.ItemRef> {
    const value = itemSettings(item);
    const body: Record<string, unknown> = { item: value };
    if (options.previousItemId !== undefined) {
      if (
        typeof options.previousItemId !== "string" ||
        !options.previousItemId ||
        item.type === "function_call_output"
      )
        throw new RimeInputError("invalid previousItemId for history item");
      body.previous_item_id = historyId(options.previousItemId);
    }
    return this.operation(options, async (signal) => {
      const event =
        value.type === "function_call_output"
          ? await this.request(
              p.requests.historyResult,
              body,
              signal,
              value.call_id,
            )
          : await this.request(p.requests.historyItem, body, signal);
      if (
        !event.itemId ||
        (value.id !== undefined && event.itemId !== value.id)
      ) {
        const error = new RimeStreamError(
          "history acknowledgment names an invalid item",
        );
        this.fail(error);
        throw error;
      }
      return Object.freeze({
        sessionId: this.info.sessionId,
        itemId: event.itemId,
      });
    });
  }
  async addMessage(
    role: "user" | "assistant",
    value: string,
    options: t.RealtimeOperationOptions = {},
  ): Promise<t.ItemRef> {
    if (role !== "user" && role !== "assistant")
      throw new RimeInputError("History role must be user or assistant");
    text(value);
    return this.createItem(
      { type: "message", role, text: value },
      { signal: options.signal },
    );
  }
  async submitToolResult(
    call: t.ToolCallRef,
    output: string,
    options: t.RealtimeOperationOptions = {},
  ): Promise<void> {
    const ref = { ...call };
    this.response(ref);
    return this.submitCallOutput(output, options, async () => {
      const state = this.response(ref);
      const digest = await this.sendCallOutput(
        ref.callId,
        output,
        state.calls.get(ref.callId) ?? null,
      );
      if (digest !== null) {
        state.calls.set(ref.callId, digest);
        state.changed.set();
      }
    });
  }
  /** Send your expert's advice for a delegation; resolves when Prism takes it.
   * `output` is the advice as text, `{"answer": "..."}`, or
   * `{"status": "failed"}` when the expert has none. It goes as the call's
   * tool result. The same answer again sends nothing; a different one rejects
   * with `RimeInputError`. Prism refuses advice after the delegation timed out
   * with `conflict`. */
  async answerDelegation(
    delegation: t.DelegationRef,
    output: string,
    options: t.RealtimeOperationOptions = {},
  ): Promise<void> {
    const ref = { ...delegation };
    this.knownDelegation(ref);
    return this.submitCallOutput(output, options, async () => {
      this.knownDelegation(ref);
      // The acknowledgment records the answer: see dispatch.
      await this.sendCallOutput(
        ref.delegationId,
        output,
        this.delegations.answerDigest(ref.delegationId),
      );
    });
  }
  private knownDelegation(ref: t.DelegationRef): void {
    this.check();
    if (typeof ref.delegationId !== "string")
      throw new RimeInputError("Invalid delegation reference");
    if (ref.sessionId !== this.info.sessionId)
      throw new RimeInputError("Reference belongs to another session");
    if (!this.delegations.knows(ref.delegationId))
      throw new RimeInputError("Unknown or expired delegation reference");
  }
  /** Tool results and delegation answers share one path: one at a time under
   * the tool lock, tracked so that a result already sent still gets its
   * acknowledgment matched after the caller stops waiting. */
  private async submitCallOutput(
    output: string,
    options: t.RealtimeOperationOptions,
    work: () => Promise<void>,
  ): Promise<void> {
    if (typeof output !== "string")
      throw new RimeInputError("Tool output must be a string");
    return this.operation(options, async (signal) => {
      this.capacity();
      const task = this.track(
        this.locked(this.toolLock, this.lifetime.signal, work),
      );
      await abortable(task, signal);
    });
  }
  /** Send a call's result once. Resolves to the result's digest, or null when
   * Prism already took this result; a different result cannot replace it. */
  private async sendCallOutput(
    callId: string,
    output: string,
    recorded: string | null,
  ): Promise<string | null> {
    const digest = createHash("sha256").update(output).digest("hex");
    if (recorded !== null) {
      if (recorded !== digest)
        throw new RimeInputError("A recorded tool result cannot change");
      return null;
    }
    await this.request(
      p.requests.toolResult,
      { item: { type: "function_call_output", call_id: callId, output } },
      this.lifetime.signal,
      callId,
    );
    return digest;
  }
  async continueReply(
    parent: t.ResponseRef,
    options: t.ReplyRequestOptions = {},
  ): Promise<t.ResponseRef> {
    const ref = { ...parent };
    const metadata = p.requestMetadata(options.metadata, {
      prism_cause: "tool_continuation",
      prism_parent_response_id: ref.responseId,
    });
    const state = this.response(ref);
    return this.operation(options, async (signal) => {
      const ready = scope(
        [signal],
        this.timeouts.readyS,
        new t.RealtimeAdmissionTimeout(
          "Tool results or parent completion did not arrive before readyS expired",
        ),
      );
      try {
        for (;;) {
          this.check();
          ready.signal.throwIfAborted();
          if (ref.responseId !== this.latest || state.continued)
            throw new RimeInputError(
              "The tool round is superseded or already continued",
            );
          if (
            state.done.isSet &&
            state.calls.size &&
            [...state.calls.values()].every((value) => value !== null)
          )
            break;
          if (state.done.isSet && !state.calls.size)
            throw new RimeInputError("The response has no tool calls");
          state.changed.clear();
          await state.changed.wait(ready.signal);
        }
      } finally {
        ready.dispose();
      }
      return (
        await this.request(
          p.requests.create,
          {
            response: {
              metadata,
            },
          },
          signal,
          undefined,
          state,
        )
      ).response;
    });
  }
  async cancel(
    response: t.ResponseRef,
    options: t.RealtimeOperationOptions = {},
  ): Promise<void> {
    const state = this.response(response);
    return this.operation(options, (signal) =>
      this.locked(state.cancelLock, signal, async () => {
        if (!state.done.isSet)
          await this.request(
            p.requests.cancel,
            { response_id: state.ref.responseId },
            signal,
            state.ref.responseId,
          );
      }),
    );
  }
  /** Replaces the labels later replies carry; a reply already started keeps
   * its own. Resolves once Prism confirms the change. */
  async setResponseMetadata(
    metadata: t.Labels,
    options: t.RealtimeOperationOptions = {},
  ): Promise<void> {
    const labels = p.responseMetadata(metadata);
    return this.operation(options, async (signal) => {
      await this.request(
        p.requests.update,
        { session: { prism_response_metadata: labels } },
        signal,
      );
    });
  }
  async clearAudio(options: t.RealtimeOperationOptions = {}): Promise<void> {
    return this.operation(options, (signal) =>
      this.locked(this.audioLock, signal, async () => {
        await this.request(p.requests.clear, {}, signal);
      }),
    );
  }
  /** Start the user's turn here, for example as a push-to-talk button goes
   * down. Only with `clientEndsTurns`. Audio sent before this is not part of
   * the turn. Prism announces the turn with `speech.started` and cuts off any
   * reply. Prism sends no acknowledgment; a refusal arrives as an `error`
   * event. */
  async startTurn(options: t.RealtimeOperationOptions = {}): Promise<void> {
    this.requireClientTurns();
    return this.sendUnacknowledged("prism.input_audio_buffer.start", options);
  }
  /** End the user's turn at the audio sent so far, for example as a button
   * goes up. With `clientEndsTurns`, this resolves once Prism commits the turn,
   * and rejects with `RimeRealtimeError` if Prism refuses it, as it refuses a
   * press under 100 ms; Prism then waits for `replyToTurns`. Otherwise Prism
   * replies as when it ends the turn itself; it sends no acknowledgment, and a
   * refusal arrives as an `error` event. */
  async endTurn(options: t.RealtimeOperationOptions = {}): Promise<void> {
    if (!this.info.clientEndsTurns)
      // A commit just after Prism ended the turn itself gets no answer.
      return this.sendUnacknowledged("input_audio_buffer.commit", options);
    return this.operation(options, (signal) =>
      this.locked(this.audioLock, signal, async () => {
        await this.request(p.requests.commit, {}, signal);
      }),
    );
  }
  /** Ask for the reply to the conversation as it is, after `endTurn`. Only
   * with `clientEndsTurns`. The reply answers every turn ended since the last
   * reply. This first waits until the last reply has ended and finished
   * playing, for at most `readyS`, then rejects with
   * `RealtimeAdmissionTimeout`. Each call asks for a reply, so two calls get
   * two replies. */
  async replyToTurns(
    options: t.ReplyRequestOptions = {},
  ): Promise<t.ResponseRef> {
    this.requireClientTurns();
    const body: Record<string, unknown> =
      options.metadata == null
        ? {}
        : { metadata: p.requestMetadata(options.metadata, {}) };
    return this.operation(options, (signal) => this.create(body, signal));
  }
  private requireClientTurns(): void {
    this.check();
    if (!this.info.clientEndsTurns)
      throw new RimeInputError(
        "This needs a session opened with clientEndsTurns",
      );
  }
  /** Prism answers these only with a correlated error, which reaches the
   * event stream. Audio order holds: the event follows audio already sent. */
  private async sendUnacknowledged(
    type: string,
    options: t.RealtimeOperationOptions,
  ): Promise<void> {
    return this.operation(options, (signal) =>
      this.locked(this.audioLock, signal, () =>
        this.send(
          { type, event_id: `evt_${randomUUID().replaceAll("-", "")}` },
          signal,
        ),
      ),
    );
  }
  async sendAudio(
    chunk: t.AudioChunk,
    options: t.RealtimeOperationOptions = {},
  ): Promise<void> {
    const format = formatOf(chunk);
    if (format.encoding !== this.audio.inputEncoding)
      throw new RimeAudioFormatError(
        `A ${this.audio.name} session takes ${this.audio.inputEncoding} audio`,
      );
    // Snapshot one bounded chunk before the first await.
    const data = Buffer.from(chunk.data);
    const append = this.audio.appendBytes;
    return this.operation(options, (signal) =>
      this.locked(this.audioLock, signal, async () => {
        const previous = this.converter;
        // Mu-law is already the 8 kHz mono Prism takes, so it goes as is.
        let wire: Buffer = data;
        if (format.encoding === "pcm_s16le") {
          const same =
            previous &&
            previous.format.sampleRate === format.sampleRate &&
            previous.format.channels === format.channels;
          this.converter = same ? previous.clone() : new InputConverter(format);
          wire = this.converter.process(data);
        }
        let submitted = false;
        try {
          for (let offset = 0; offset < wire.length; offset += append)
            await this.send(
              {
                type: "input_audio_buffer.append",
                audio: wire
                  .subarray(offset, offset + append)
                  .toString("base64"),
              },
              signal,
              () => {
                submitted = true;
              },
            );
        } catch (error) {
          if (signal.aborted) {
            if (submitted)
              this.fail(
                new RimeStreamError(
                  "Realtime audio submission cancelled; outcome unknown",
                ),
              );
            else this.converter = previous;
          }
          throw error;
        }
      }),
    );
  }
  async reportPlayback(
    report: t.PlaybackReport,
    options: t.RealtimeOperationOptions = {},
  ): Promise<void> {
    if (report.kind === "interrupted") {
      const state = this.response(report.output.response);
      if (!state.outputs.has(outputKey(report.output)))
        throw new RimeInputError("Unknown output reference");
      if (
        !Number.isInteger(report.audioEndMs) ||
        report.audioEndMs < 0 ||
        report.audioEndMs > 4294967295
      )
        throw new RimeInputError(
          "audioEndMs must be an unsigned 32-bit integer",
        );
      if (
        report.audioTranscript !== undefined &&
        typeof report.audioTranscript !== "string"
      )
        throw new RimeInputError("audioTranscript must be a string");
      const body = {
        item_id: report.output.itemId,
        content_index: report.output.contentIndex,
        audio_end_ms: report.audioEndMs,
        ...(report.audioTranscript === undefined
          ? {}
          : { audio_transcript: report.audioTranscript }),
      };
      return this.operation(options, (signal) =>
        this.locked(this.truncateLock, signal, async () => {
          await this.request(p.requests.truncate, body, signal, body.item_id);
        }),
      );
    }
    if (report.kind !== "finished")
      throw new RimeInputError("Unknown playback report kind");
    const state = this.response(report.response);
    const played = report.playedMs ?? null,
      tail = report.audibleTailMs ?? null;
    for (const value of [played, tail])
      if (
        value !== null &&
        (typeof value !== "number" || !Number.isFinite(value) || value < 0)
      )
        throw new RimeInputError(
          "Playback times must be finite and nonnegative",
        );
    return this.operation(options, async (signal) => {
      const ready = scope(
        [signal],
        this.timeouts.readyS,
        new RimeTimeoutError(
          "Response did not finish before playback report deadline",
        ),
      );
      try {
        await state.done.wait(ready.signal);
      } finally {
        ready.dispose();
      }
      this.check();
      if (state.token)
        await this.send(
          {
            type: "prism.playback.drained",
            response_id: state.ref.responseId,
            drain_token: state.token,
            played_ms: played,
            audible_tail_ms: tail,
          },
          signal,
        );
    });
  }
  private settle(key: string | undefined | null, result: p.Acknowledgment) {
    const pending = this.pending.get(key ?? "");
    if (pending) {
      pending.request.check(result);
      pending.result.resolve(result);
    }
  }
  /** The audio lock keeps at most one commit waiting. With client-ended turns,
   * only a commit commits a turn, so Prism's next answer about one is its own. */
  private pendingCommit(): string | undefined {
    for (const [key, pending] of this.pending)
      if (pending.request === p.requests.commit) return key;
    return undefined;
  }
  private reject(key: string | null | undefined, error: RimeError) {
    this.pending.get(key ?? "")?.result.reject(error);
  }
  private fail(error: RimeError) {
    if (this.closed) return;
    this.failure = error;
    this.closed = true;
    this.lifetime.abort(error);
    this.created.reject(error);
    for (const pending of this.pending.values()) pending.result.reject(error);
    this.queued.set();
    void this.socket.close().then(async () => {
      await this.reviews?.close();
      this.forget();
    });
  }
  private dispatch(event: p.ServerEvent) {
    const { payload, requestId: echo } = event;
    // Check echoed acknowledgments before changing response or item state.
    if (
      payload.kind === "session.updated" ||
      payload.kind === "history.listed" ||
      payload.kind === "item.deleted" ||
      payload.kind === "item.created" ||
      payload.kind === "tool.result.created" ||
      payload.kind === "response.started"
    ) {
      const pending = this.pending.get(echo ?? "");
      if (
        pending &&
        !(payload.kind === "item.created" && pending.request.allowsItemCreated)
      )
        pending.request.check(payload);
      if (
        pending?.requiresItemId &&
        ((payload.kind !== "item.created" &&
          payload.kind !== "tool.result.created") ||
          !payload.itemId ||
          (pending.expectedItemId !== undefined &&
            pending.expectedItemId !== payload.itemId))
      )
        throw new RimeStreamError(
          "history acknowledgment names an invalid item",
        );
      if (
        pending &&
        payload.kind === "tool.result.created" &&
        pending.target !== payload.callId
      )
        throw new RimeStreamError(
          "Tool result acknowledgment names another call",
        );
    }
    switch (payload.kind) {
      case "review.requested":
        if (!this.reviews)
          throw new RimeStreamError(
            "Review requested without a configured callback",
          );
        this.reviews.request(payload);
        return;
      case "session.idle_timeout":
        this.fail(
          new t.RealtimeIdleTimeout(payload.idleTimeoutS, payload.reason),
        );
        return;
      case "session.created":
        if (this.sessionId === null) {
          this.sessionId = payload.session.id;
          this.createdVersion = payload.session.version;
          this.created.resolve(payload.session);
        }
        return;
      case "session.updated": {
        const view = payload.session;
        const pending = this.pending.get(echo ?? "");
        if (!pending) return;
        const version =
          view.version ?? this.sessionInfo?.version ?? this.createdVersion;
        this.sessionInfo = Object.freeze({
          sessionId: this.id(),
          ...(view.speed === undefined ? {} : { speed: view.speed }),
          ...(view.reasoningEffort === undefined
            ? {}
            : { reasoningEffort: view.reasoningEffort }),
          ...(version === undefined ? {} : { version }),
          ...(view.review === undefined ? {} : { review: view.review }),
          ...(view.greeting === null ? {} : { greeting: view.greeting }),
          ...(view.silencePrompts === null
            ? {}
            : { silencePrompts: view.silencePrompts }),
          model: "prism",
          voice: view.voice,
          language: view.language,
          interruptOnSpeech:
            view.interruptOnSpeech ??
            pending?.interruptOnSpeech ??
            this.sessionInfo?.interruptOnSpeech ??
            true,
          toolResultTimeoutS: view.toolResultTimeoutS,
          toolContinuationTimeoutS: view.toolContinuationTimeoutS,
          turnDetection: view.turnDetection,
          // Only the first update decides this, so a later view cannot undo it.
          clientEndsTurns:
            view.clientEndsTurns || this.sessionInfo?.clientEndsTurns === true,
          settingsRevision: view.settingsRevision,
          truncation: view.truncation,
          requestId: view.requestId,
          responseMetadata: view.responseMetadata,
          bargeInOpener: view.bargeInOpener,
          emptyReply: view.emptyReply,
          inputAudioFormat: view.inputAudioFormat,
          outputAudioFormat: view.outputAudioFormat,
          contextTerms: view.contextTerms,
          customLexicon: view.customLexicon,
          delegation: view.delegation,
        });
        this.interruptionPolicies.record(
          view.settingsRevision,
          this.sessionInfo.interruptOnSpeech,
        );
        this.settle(echo, { ...payload, info: this.sessionInfo });
        return;
      }
      case "history.listed":
        this.settle(echo, payload);
        return;
      case "item.deleted": {
        const pending = this.pending.get(echo ?? "");
        if (pending && pending.target !== payload.itemId)
          throw new RimeStreamError(
            "deletion acknowledgment names another item",
          );
        this.settle(echo, payload);
        return;
      }
      case "tool.result.created": {
        const pending = this.pending.get(echo ?? "");
        if (pending?.toolOutputDigest !== undefined) {
          this.delegations.answered(payload.callId, pending.toolOutputDigest);
          for (const response of this.responses.values()) {
            if (response.calls.get(payload.callId) === null) {
              response.calls.set(payload.callId, pending.toolOutputDigest);
              response.changed.set();
            }
          }
        }
        this.pruneResponses();
        this.settle(echo, payload);
        return;
      }
      case "item.created": {
        const pending = this.pending.get(echo ?? "");
        if (pending?.request.allowsItemCreated) pending.itemId = payload.itemId;
        else this.settle(echo, payload);
        return;
      }
      case "audio.cleared":
        for (const [key, pending] of this.pending)
          if (pending.request.kind === "input_audio_buffer.clear") {
            this.converter = null;
            this.settle(key, payload);
            break;
          }
        return;
      case "item.truncated":
        for (const [key, pending] of this.pending)
          if (
            pending.request.kind === "conversation.item.truncate" &&
            pending.target === payload.itemId &&
            payload.contentIndex === 0
          )
            this.settle(key, payload);
        break;
      case "input.ready":
        this.readyEpoch++;
        this.ready.set();
        break;
      case "input.committed":
        this.settle(this.pendingCommit(), payload);
        break;
      case "speech.started":
        this.readyEpoch++;
        this.ready.clear();
        this.latest = null;
        for (const state of this.responses.values()) state.changed.set();
        break;
      case "response.started": {
        const ref = payload.response;
        if (
          this.responses.has(ref.responseId) ||
          this.evictedResponses.has(ref.responseId)
        )
          throw new RimeStreamError("Duplicate response.created");
        this.admitProtection();
        // Prism keeps playing a greeting or a reply that cannot be
        // interrupted, so local playback must keep it too. The request
        // decides before any settings revision does.
        const holds =
          (payload.cause === "greeting" && !this.greetingInterruptible) ||
          this.pending.get(echo ?? "")?.interruptible === false;
        responseOnSpeech.set(
          ref,
          holds
            ? "protected"
            : sessionOnSpeech(
                this.interruptionPolicies.resolve(payload.settingsRevision),
              ),
        );
        this.responses.set(ref.responseId, new ResponseState(ref));
        for (const state of this.responses.values()) state.changed.set();
        this.latest = ref.responseId;
        this.readyEpoch++;
        this.ready.clear();
        this.pruneResponses();
        this.settle(echo, payload);
        break;
      }
      case "response.ended": {
        this.reviews?.end(payload.response.responseId);
        const state = this.responses.get(payload.response.responseId);
        if (!state) {
          if (this.evictedResponses.has(payload.response.responseId)) return;
          throw new RimeStreamError("Event refers to an unknown response");
        }
        if (state.done.isSet) return;
        state.token = payload.drainToken;
        state.done.set();
        state.changed.set();
        this.pruneResponses();
        for (const [key, pending] of this.pending)
          if (
            pending.request.kind === "response.cancel" &&
            pending.target === state.ref.responseId
          )
            this.settle(key, payload);
        const { drainToken, ...ended } = payload;
        this.publish(ended, event.eventId, echo, event.serverTimeMs);
        return;
      }
      case "tool.call": {
        const state = this.wireResponse(payload.call.responseId),
          callId = payload.call.callId;
        if (state.calls.has(callId)) return;
        for (const other of this.responses.values())
          if (other.calls.has(callId))
            throw new RimeStreamError(
              "Tool call ID reused by another response",
            );
        if (state.calls.size >= LIMIT)
          throw new RimeResourceLimitError(
            "Too many tool calls in one response",
          );
        this.admitProtection(state);
        state.calls.set(callId, null);
        this.pruneResponses();
        break;
      }
      case "delegation.started":
        this.delegations.start(payload.delegation.delegationId);
        break;
      case "delegation.ended":
        this.delegations.end(payload.delegation.delegationId);
        break;
      case "message.started": {
        const state = this.wireResponse(payload.output.response.responseId);
        if (state.outputs.size >= LIMIT)
          throw new RimeResourceLimitError("Too many messages in one response");
        state.outputs.add(outputKey(payload.output));
        break;
      }
      case "text.delta":
      case "text.done":
      case "audio.delta":
      case "audio.done":
        this.wireResponse(payload.output.response.responseId);
        break;
      case "error": {
        const fault = payload.error,
          error = new t.RimeRealtimeError(fault);
        if (NOT_READY.has(fault.code)) this.ready.clear();
        this.reject(fault.requestId, error);
        if (fault.code === "pending_speech_overflow" && fault.requestId == null)
          // Prism refuses a commit over its pending audio budget without naming it.
          this.reject(this.pendingCommit(), error);
        if (fault.code === "typed_turn_superseded" && fault.itemId)
          for (const [key, pending] of this.pending)
            if (pending.itemId === fault.itemId) this.reject(key, error);
        if (fault.scope === "session") {
          this.fail(error);
          return;
        }
        break;
      }
    }
    this.publish(payload, event.eventId, echo, event.serverTimeMs);
  }
  private wireResponse(id: string): ResponseState {
    const state = this.responses.get(id);
    if (!state)
      throw new RimeStreamError("Event refers to an unknown response");
    return state;
  }
  private publish(
    payload: t.SessionEvent<t.NormalizedRealtimeFault>["payload"],
    eventId = "",
    requestId: string | null = null,
    serverTimeMs?: number,
  ) {
    if (this.queue.length >= 256) {
      const error = new RimeResourceLimitError(
        "Realtime event consumer is too slow",
      );
      this.fail(error);
      throw error;
    }
    this.queue.push(
      Object.freeze({
        sessionId: this.id(),
        ...(serverTimeMs === undefined ? {} : { serverTimeMs }),
        eventId,
        requestId,
        payload: Object.freeze(payload),
      }),
    );
    this.queued.set();
  }
  async close(): Promise<void> {
    if (!this.closing) {
      this.closing = (async () => {
        if (!this.closed) {
          const error = new RimeStreamError("Realtime session closed");
          closeErrors.add(error);
          this.fail(error);
          this.failure = null;
        }
        try {
          await this.socket.close();
          await Promise.allSettled([...this.tasks]);
          await this.reviews?.close();
        } finally {
          for (const state of this.responses.values())
            responseOnSpeech.delete(state.ref);
          this.responses.clear();
          this.evictedResponses.clear();
          for (const hold of this.responseHolds) hold.release();
        }
      })();
    }
    await this.closing;
  }
  async [Symbol.asyncDispose](): Promise<void> {
    await this.close();
  }
}
