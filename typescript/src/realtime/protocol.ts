// SPDX-License-Identifier: Apache-2.0
/** Decode only the protocol fields the SDK uses. Unknown events and fields stay open. */
import { RimeInputError, RimeStreamError } from "../errors.js";
import { normalizeFault } from "./faults.js";
import * as t from "./types.js";
import { listedItem } from "./history.js";
import { delegationFiller, isReasoningEffort } from "./settings.js";
import type { PronunciationEntry } from "../tts/lexicon.js";
import { SAMPLE_BYTES } from "../pcm.js";
import { namedAudioFormat, sessionAudio, type SessionAudio } from "./audio.js";

export interface TurnSettings {
  interrupt_response: boolean;
  eagerness?: t.TurnEagerness;
  prism_end_of_turn_timeout_ms?: number;
  end_of_turn_min_silence_ms?: number;
  interrupt_min_words?: number;
  interrupt_phrases?: string[];
  acknowledgment_phrases?: string[];
}
/** A spoken line on the wire: exactly one of the two fields. */
export type WireSpokenLine = { text: string } | { instruction: string };
export interface WireSilencePrompts {
  after_ms: number;
  prompts: WireSpokenLine[];
  then?: string;
}
export interface SessionSettings {
  speed?: number;
  reasoning?: { effort: t.ReasoningEffort };
  greeting?: WireSpokenLine & { interruptible?: boolean };
  silence_prompts?: WireSilencePrompts;
  prism_review?: {
    timeout_ms: number;
    on_timeout: "stop" | "speak" | "say";
    timeout_line?: string;
  };
  truncation?:
    "auto" | "disabled" | { type: "retention_ratio"; retention_ratio: number };
  modalities: ("text" | "audio")[];
  input_audio_format: SessionAudio["wireName"];
  output_audio_format?: SessionAudio["wireName"];
  /** Null when the client ends every turn. */
  turn_detection: TurnSettings | null;
  tools: {
    type: "function";
    function: { name: string; description: string; parameters: t.JsonObject };
    prism_filler?: t.PrismFiller;
  }[];
  context_terms?: string[];
  custom_lexicon?: { spelling: string; pronunciation: string }[];
  barge_in_opener?: { type: "auto" | "none" } | { type: "text"; text: string };
  empty_reply?: SessionSettings["barge_in_opener"];
  voice?: string;
  language?: string;
  instructions?: string;
  prism_response_metadata?: t.Labels;
  delegation?: {
    type: "client";
    client?: { timeout_ms: number };
    filler?: t.DelegationFiller;
  };
}
/** A copy of the client's labels for every reply: keys to strings. */
export function responseMetadata(value: unknown): t.Labels {
  if (
    !value ||
    typeof value !== "object" ||
    ![Object.prototype, null].includes(Object.getPrototypeOf(value)) ||
    Object.values(value).some((label) => typeof label !== "string")
  )
    throw new RimeInputError("responseMetadata must map keys to strings");
  return Object.freeze({ ...(value as t.Labels) });
}
/** Copy caller labels before combining them with the SDK's protocol fields. */
export function requestMetadata(
  value: t.Labels | null | undefined,
  reserved: Record<string, string>,
): Record<string, string> {
  const labels = value == null ? {} : responseMetadata(value);
  if (Object.keys(labels).some((key) => key.startsWith("prism_")))
    throw new RimeInputError("request metadata keys cannot start with prism_");
  return { ...labels, ...reserved };
}
export interface SessionPatch {
  speed?: number;
  reasoning?: SessionSettings["reasoning"];
  /** Null turns the silence prompts off. */
  silence_prompts?: WireSilencePrompts | null;
  truncation?: SessionSettings["truncation"];
  voice?: string;
  instructions?: string;
  tools?: SessionSettings["tools"];
  context_terms?: SessionSettings["context_terms"];
  custom_lexicon?: SessionSettings["custom_lexicon"];
  barge_in_opener?: SessionSettings["barge_in_opener"];
  empty_reply?: SessionSettings["empty_reply"];
  turn_detection?: Partial<TurnSettings>;
  delegation?: SessionSettings["delegation"];
}
export interface SessionView {
  speed?: number;
  reasoningEffort?: t.ReasoningEffort | "unknown";
  version?: string;
  review?: t.ReviewSettings;
  truncation: t.Truncation | null;
  settingsRevision: number | null;
  id: string;
  requestId: string | null;
  responseMetadata: t.Labels | null;
  bargeInOpener: t.AddedLineSettingInfo;
  emptyReply: t.AddedLineSettingInfo;
  inputAudioFormat: t.RealtimeAudioFormat;
  outputAudioFormat: t.RealtimeAudioFormat;
  contextTerms: readonly string[] | null;
  customLexicon: readonly PronunciationEntry[] | null;
  greeting: t.Greeting | null;
  silencePrompts: t.SilencePrompts | null;
  delegation: NonNullable<t.SessionInfo["delegation"]> | null;
  voice: string;
  language: string | null;
  interruptOnSpeech: boolean | null;
  toolResultTimeoutS: number | null;
  toolContinuationTimeoutS: number | null;
  turnDetection: t.TurnDetectionInfo;
  clientEndsTurns: boolean;
}
export interface SessionCreated {
  kind: "session.created";
  session: SessionView;
}
export interface SessionUpdated {
  info?: t.SessionInfo;
  kind: "session.updated";
  session: SessionView;
}
export interface ItemCreated {
  kind: "item.created";
  itemId: string;
}
export interface ToolResultCreated {
  itemId: string | null;
  kind: "tool.result.created";
  callId: string;
}
export interface HistoryListed {
  kind: "history.listed";
  items: readonly t.HistoryItem[];
}
export interface ItemDeleted {
  kind: "item.deleted";
  itemId: string;
}
export interface AudioCleared {
  kind: "audio.cleared";
}
export interface SessionIdleTimeout {
  kind: "session.idle_timeout";
  idleTimeoutS: number;
  reason: "idle_timeout" | "silence_prompts";
}
export interface ResponseEnded extends t.ResponseEnded {
  drainToken: string | null;
}
export interface ReviewRequested extends t.ReviewRequest {
  kind: "review.requested";
}
export type Acknowledgment =
  | SessionUpdated
  | HistoryListed
  | ItemDeleted
  | ItemCreated
  | ToolResultCreated
  | AudioCleared
  | t.InputCommitted
  | t.ItemTruncated
  | t.ResponseStarted
  | ResponseEnded;
export type ServerPayload =
  | ReviewRequested
  | SessionCreated
  | Acknowledgment
  | t.InputEvent<t.NormalizedRealtimeFault>
  | t.MessageStarted
  | t.TextDelta
  | t.TextDone
  | t.AudioDelta
  | t.AudioDone
  | t.ToolCall
  | t.FaultEvent<t.NormalizedRealtimeFault>
  | SessionIdleTimeout
  | t.DelegationEvent;
export interface ServerEvent {
  serverTimeMs?: number;
  eventId: string;
  requestId: string | null;
  payload: ServerPayload;
}
export type RequestKind =
  | "session.update"
  | "conversation.item.create"
  | "prism.conversation.get"
  | "conversation.item.delete"
  | "response.create"
  | "response.cancel"
  | "input_audio_buffer.clear"
  | "input_audio_buffer.commit"
  | "conversation.item.truncate";

/** A request carries its result type and checks it before exposing the result. */
export class Request<T extends Acknowledgment> {
  constructor(
    readonly kind: RequestKind,
    private readonly accepts: (event: Acknowledgment) => event is T,
    readonly allowsItemCreated = false,
  ) {}
  result(event: Acknowledgment): T {
    if (!this.accepts(event))
      throw new RimeStreamError(
        `Unexpected ${event.kind} acknowledgment for ${this.kind}`,
      );
    return event;
  }
  check(event: Acknowledgment): void {
    this.result(event);
  }
}
export const requests = {
  historyItem: new Request(
    "conversation.item.create",
    (e): e is ItemCreated => e.kind === "item.created",
  ),
  historyResult: new Request(
    "conversation.item.create",
    (e): e is ToolResultCreated => e.kind === "tool.result.created",
  ),
  history: new Request(
    "prism.conversation.get",
    (e): e is HistoryListed => e.kind === "history.listed",
  ),
  delete: new Request(
    "conversation.item.delete",
    (e): e is ItemDeleted => e.kind === "item.deleted",
  ),
  update: new Request(
    "session.update",
    (e): e is SessionUpdated => e.kind === "session.updated",
  ),
  item: new Request(
    "conversation.item.create",
    (e): e is ItemCreated => e.kind === "item.created",
  ),
  toolResult: new Request(
    "conversation.item.create",
    (e): e is ToolResultCreated => e.kind === "tool.result.created",
  ),
  create: new Request(
    "response.create",
    (e): e is t.ResponseStarted => e.kind === "response.started",
  ),
  text: new Request(
    "response.create",
    (e): e is t.ResponseStarted => e.kind === "response.started",
    true,
  ),
  cancel: new Request(
    "response.cancel",
    (e): e is ResponseEnded => e.kind === "response.ended",
  ),
  clear: new Request(
    "input_audio_buffer.clear",
    (e): e is AudioCleared => e.kind === "audio.cleared",
  ),
  commit: new Request(
    "input_audio_buffer.commit",
    (e): e is t.InputCommitted => e.kind === "input.committed",
  ),
  truncate: new Request(
    "conversation.item.truncate",
    (e): e is t.ItemTruncated => e.kind === "item.truncated",
  ),
};

type ObjectValue = Record<string, unknown>;
function invalid(field: string): never {
  throw new RimeStreamError(`Invalid realtime field: ${field}`);
}
function object(value: unknown, field: string): ObjectValue {
  if (!value || typeof value !== "object" || Array.isArray(value))
    return invalid(field);
  return value as ObjectValue;
}
function string(value: unknown, field: string): string {
  if (typeof value !== "string") return invalid(field);
  return value;
}
function id(value: unknown, field: string): string {
  const result = string(value, field);
  if (!result) return invalid(field);
  return result;
}
function optionalString(value: unknown, field: string): string | null {
  return value == null ? null : string(value, field);
}
function optionalId(value: unknown, field: string): string | null {
  return value == null ? null : id(value, field);
}
function integer(value: unknown, field: string): number {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 0)
    return invalid(field);
  return value;
}
function revision(value: ObjectValue): number | null {
  return value.prism_settings_revision === undefined
    ? null
    : integer(value.prism_settings_revision, "prism_settings_revision");
}
function responseTruncation(
  response: ObjectValue,
): t.ResponseTruncation | null {
  if (response.prism_truncation === undefined) return null;
  const value = object(response.prism_truncation, "response.prism_truncation");
  const count = integer(
    value.items_left_out,
    "prism_truncation.items_left_out",
  );
  if (count === 0) return invalid("prism_truncation.items_left_out");
  return Object.freeze({
    itemsLeftOut: count,
    firstKeptItemId:
      value.first_kept_item_id === undefined
        ? null
        : string(
            value.first_kept_item_id,
            "prism_truncation.first_kept_item_id",
          ),
  });
}
function responseUsage(response: ObjectValue): t.ResponseUsage | null {
  if (response.usage == null) return null;
  const usage = object(response.usage, "response.usage");
  return Object.freeze({
    inputTokens: integer(usage.input_tokens, "response.usage.input_tokens"),
    outputTokens: integer(usage.output_tokens, "response.usage.output_tokens"),
    totalTokens: integer(usage.total_tokens, "response.usage.total_tokens"),
    contextWindow: integer(
      usage.context_window,
      "response.usage.context_window",
    ),
  });
}
function duration(value: unknown, field: string): number | null {
  if (value == null) return null;
  if (typeof value !== "number" || !Number.isFinite(value) || value <= 0)
    return invalid(field);
  return value;
}
export function truncationSettings(
  value: t.Truncation,
): NonNullable<SessionSettings["truncation"]> {
  if (value === "auto" || value === "disabled") return value;
  if (
    value &&
    typeof value === "object" &&
    !Array.isArray(value) &&
    Object.keys(value).every((key) => key === "retentionRatio") &&
    typeof value.retentionRatio === "number" &&
    value.retentionRatio > 0 &&
    value.retentionRatio <= 1
  )
    return { type: "retention_ratio", retention_ratio: value.retentionRatio };
  throw new RimeInputError(
    "truncation must be auto, disabled, or a retentionRatio above zero and at most one",
  );
}
function truncation(value: unknown): t.Truncation {
  if (value === "auto" || value === "disabled") return value;
  const o = object(value, "session.truncation");
  if (
    o.type !== "retention_ratio" ||
    typeof o.retention_ratio !== "number" ||
    !(o.retention_ratio > 0 && o.retention_ratio <= 1)
  )
    return invalid("session.truncation");
  return Object.freeze({ retentionRatio: o.retention_ratio });
}
function receivedReasoningEffort(
  value: unknown,
): t.ReasoningEffort | "unknown" {
  const effort = object(value, "session.reasoning").effort;
  if (typeof effort !== "string") return invalid("session.reasoning.effort");
  return isReasoningEffort(effort) ? effort : "unknown";
}
function receivedNumber(
  value: unknown,
  name: string,
  min: number,
  max: number,
  whole = true,
): number {
  if (
    typeof value !== "number" ||
    !Number.isFinite(value) ||
    value < min ||
    value > max ||
    (whole && !Number.isInteger(value))
  )
    invalid(name);
  return value as number;
}
function receivedReview(value: unknown): t.ReviewSettings {
  const review = object(value, "session.prism_review");
  const timeoutMs = receivedNumber(
    review.timeout_ms,
    "review.timeout_ms",
    100,
    5000,
  );
  if (review.on_timeout === "say") {
    const text = string(review.timeout_line, "review.timeout_line");
    if (!/\P{White_Space}/u.test(text) || [...text].length > 500)
      invalid("review.timeout_line");
    return Object.freeze({
      timeoutMs,
      onTimeout: Object.freeze({ action: "say", text }),
    });
  }
  if (review.on_timeout !== "stop" && review.on_timeout !== "speak")
    invalid("review.on_timeout");
  if (review.timeout_line !== undefined) invalid("review.timeout_line");
  return Object.freeze({
    timeoutMs,
    onTimeout: Object.freeze({ action: review.on_timeout as "stop" | "speak" }),
  });
}
const AUTO_LINE: t.AddedLineSettingInfo = Object.freeze({ type: "auto" });
/** Prism echoes both added lines; one an older server leaves out reads as
 * `auto`, the line that server says. A type this SDK does not know reads as
 * `unknown`. Text is kept as sent: Prism, not the SDK, owns its limits. */
function receivedAddedLine(
  value: unknown,
  field: string,
): t.AddedLineSettingInfo {
  if (value === undefined) return AUTO_LINE;
  const line = object(value, field);
  const type = string(line.type, `${field}.type`);
  if (type === "auto" || type === "none") return Object.freeze({ type });
  if (type === "text")
    return Object.freeze({ type, text: string(line.text, `${field}.text`) });
  return Object.freeze({ type: "unknown" });
}
/** Prism names the formats it confirmed as written; an older server that
 * leaves one out has only PCM16. */
function receivedAudioFormat(
  value: unknown,
  field: string,
): t.RealtimeAudioFormat {
  if (value === undefined) return "pcm16";
  return namedAudioFormat(string(value, field)) ?? invalid(field);
}
function contextTerms(value: unknown): readonly string[] {
  if (!Array.isArray(value)) invalid("session.context_terms");
  return Object.freeze(
    (value as unknown[]).map((term) => string(term, "session.context_terms")),
  );
}
function customLexicon(value: unknown): readonly PronunciationEntry[] {
  if (!Array.isArray(value)) invalid("session.custom_lexicon");
  return Object.freeze(
    (value as unknown[]).map((item) => {
      const entry = object(item, "session.custom_lexicon");
      return Object.freeze({
        spelling: string(entry.spelling, "session.custom_lexicon.spelling"),
        pronunciation: string(
          entry.pronunciation,
          "session.custom_lexicon.pronunciation",
        ),
      });
    }),
  );
}
function receivedLine(value: unknown, field: string): t.SpokenLine {
  const line = object(value, field);
  if ((line.text === undefined) === (line.instruction === undefined))
    invalid(field);
  return Object.freeze(
    line.text === undefined
      ? { instruction: string(line.instruction, `${field}.instruction`) }
      : { text: string(line.text, `${field}.text`) },
  );
}
function receivedGreeting(value: unknown): t.Greeting {
  const greeting = object(value, "session.greeting");
  // Prism fills in interruptible. The SDK holds no default, so an absent one
  // stays absent; null is refused.
  const { interruptible } = greeting;
  if (interruptible !== undefined && typeof interruptible !== "boolean")
    invalid("session.greeting.interruptible");
  return Object.freeze({
    ...receivedLine(greeting, "session.greeting"),
    ...(interruptible === undefined ? {} : { interruptible }),
  });
}
function receivedSilencePrompts(value: unknown): t.SilencePrompts {
  const view = object(value, "session.silence_prompts");
  const prompts = view.prompts;
  if (!Array.isArray(prompts)) invalid("session.silence_prompts.prompts");
  // Prism fills in then. The SDK holds no default, so an absent one stays
  // absent.
  const then =
    view.then === undefined
      ? undefined
      : string(view.then, "session.silence_prompts.then");
  return Object.freeze({
    afterMs: integer(view.after_ms, "session.silence_prompts.after_ms"),
    prompts: Object.freeze(
      (prompts as unknown[]).map((line) =>
        receivedLine(line, "session.silence_prompts.prompts"),
      ),
    ),
    ...(then === undefined
      ? {}
      : { then: then === "wait" || then === "end" ? then : "unknown" }),
  });
}
/** The session's delegation; null for a type this SDK does not know. */
function delegation(value: unknown): SessionView["delegation"] {
  const view = object(value, "session.delegation");
  if (string(view.type, "session.delegation.type") !== "client") return null;
  const client = object(view.client, "session.delegation.client");
  const timeoutMs = receivedNumber(
    client.timeout_ms,
    "session.delegation.client.timeout_ms",
    1000,
    300000,
  );
  const filler = object(view.filler, "session.delegation.filler");
  const fillerType = string(filler.type, "session.delegation.filler.type");
  if (
    fillerType !== "default" &&
    fillerType !== "text" &&
    fillerType !== "none"
  )
    return Object.freeze({ type: "client", timeoutMs });
  let known: t.DelegationFiller;
  try {
    known = delegationFiller({
      type: fillerType,
      text: filler.text ?? undefined,
    } as t.DelegationFiller);
  } catch {
    return invalid("session.delegation.filler");
  }
  return Object.freeze({
    type: "client",
    timeoutMs,
    filler: Object.freeze(known),
  });
}
function session(value: unknown): SessionView {
  const view = object(value, "session");
  // turn_detection null: the client ends every turn, and there is no detection to report.
  const clientEndsTurns = view.turn_detection === null;
  const detection =
    view.turn_detection === undefined || clientEndsTurns
      ? {}
      : object(view.turn_detection, "session.turn_detection");
  let eagerness: t.TurnDetectionInfo["eagerness"] = null;
  if (detection.eagerness !== undefined) {
    const value = string(
      detection.eagerness,
      "session.turn_detection.eagerness",
    );
    eagerness =
      value === "low" ||
      value === "medium" ||
      value === "high" ||
      value === "auto"
        ? value
        : "unknown";
  }
  let endOfTurnTimeoutMs: number | null = null;
  if (detection.prism_end_of_turn_timeout_ms !== undefined) {
    const value = detection.prism_end_of_turn_timeout_ms;
    if (
      typeof value !== "number" ||
      !Number.isInteger(value) ||
      value < 1000 ||
      value > 10000
    )
      invalid("session.turn_detection.prism_end_of_turn_timeout_ms");
    endOfTurnTimeoutMs = value;
  }
  const extended: Partial<t.TurnDetectionInfo> = {};
  const mutable = extended as Record<string, unknown>;
  for (const [wire, name, min, max] of [
    ["end_of_turn_min_silence_ms", "endOfTurnMinSilenceMs", 0, 5000],
    ["interrupt_min_words", "interruptMinWords", 1, 10],
  ] as const) {
    if (detection[wire] !== undefined)
      mutable[name] = receivedNumber(
        detection[wire],
        `turn_detection.${wire}`,
        min,
        max,
      );
  }
  for (const [wire, name] of [
    ["interrupt_phrases", "interruptPhrases"],
    ["acknowledgment_phrases", "acknowledgmentPhrases"],
  ] as const) {
    if (detection[wire] === undefined) continue;
    const values = detection[wire];
    if (!Array.isArray(values) || values.length > 100)
      invalid(`turn_detection.${wire}`);
    mutable[name] = Object.freeze(
      (values as unknown[]).map((item) => string(item, wire)),
    );
  }
  const waits =
    view.prism_tool_waits === undefined
      ? {}
      : object(view.prism_tool_waits, "session.prism_tool_waits");
  if (
    view.prism_tool_waits !== undefined &&
    (!("result_timeout_s" in waits) || !("continuation_timeout_s" in waits))
  )
    invalid("session.prism_tool_waits");
  const interrupt = view.prism_effective_interrupt_response;
  if (interrupt !== undefined && typeof interrupt !== "boolean")
    invalid("session.prism_effective_interrupt_response");
  return {
    ...(view.version === undefined
      ? {}
      : { version: string(view.version, "session.version") }),
    ...(view.speed === undefined
      ? {}
      : {
          speed: receivedNumber(view.speed, "session.speed", 0.85, 1.3, false),
        }),
    ...(view.reasoning === undefined
      ? {}
      : { reasoningEffort: receivedReasoningEffort(view.reasoning) }),
    ...(view.prism_review === undefined
      ? {}
      : { review: receivedReview(view.prism_review) }),
    settingsRevision: revision(view),
    truncation:
      view.truncation === undefined ? null : truncation(view.truncation),
    id: id(view.id, "session.id"),
    requestId: optionalString(view.request_id, "session.request_id"),
    responseMetadata:
      view.prism_response_metadata === undefined
        ? null
        : clientMetadata(
            object(
              view.prism_response_metadata,
              "session.prism_response_metadata",
            ),
          ),
    bargeInOpener: receivedAddedLine(
      view.barge_in_opener,
      "session.barge_in_opener",
    ),
    emptyReply: receivedAddedLine(view.empty_reply, "session.empty_reply"),
    inputAudioFormat: receivedAudioFormat(
      view.input_audio_format,
      "session.input_audio_format",
    ),
    outputAudioFormat: receivedAudioFormat(
      view.output_audio_format,
      "session.output_audio_format",
    ),
    contextTerms:
      view.context_terms === undefined
        ? null
        : contextTerms(view.context_terms),
    customLexicon:
      view.custom_lexicon === undefined
        ? null
        : customLexicon(view.custom_lexicon),
    greeting:
      view.greeting === undefined ? null : receivedGreeting(view.greeting),
    // An off update leaves the prompts absent; null means the same.
    silencePrompts:
      view.silence_prompts === undefined || view.silence_prompts === null
        ? null
        : receivedSilencePrompts(view.silence_prompts),
    delegation:
      view.delegation === undefined ? null : delegation(view.delegation),
    voice: view.voice === undefined ? "" : string(view.voice, "session.voice"),
    language:
      view.language === undefined
        ? null
        : string(view.language, "session.language"),
    interruptOnSpeech: interrupt ?? null,
    turnDetection: Object.freeze({
      eagerness,
      endOfTurnTimeoutMs,
      ...extended,
    }),
    clientEndsTurns,
    toolResultTimeoutS: duration(waits.result_timeout_s, "result_timeout_s"),
    toolContinuationTimeoutS: duration(
      waits.continuation_timeout_s,
      "continuation_timeout_s",
    ),
  };
}
/** The client's labels in `metadata`: its string values under keys that are
 * not Prism's `prism_` ones. */
function clientMetadata(metadata: Record<string, unknown>): t.Labels {
  return Object.freeze(
    Object.fromEntries(
      Object.entries(metadata).filter(
        (entry): entry is [string, string] =>
          !entry[0].startsWith("prism_") && typeof entry[1] === "string",
      ),
    ),
  );
}
function fault(value: unknown): t.NormalizedRealtimeFault {
  const error = object(value, "error");
  const owner = error.owner == null ? {} : object(error.owner, "error.owner");
  const scope =
    error.scope === undefined ? "unknown" : string(error.scope, "error.scope");
  const calls = owner.call_ids ?? [];
  if (!Array.isArray(calls)) return invalid("error.owner.call_ids");
  const code =
    error.code === undefined ? "unknown" : string(error.code, "error.code");
  return normalizeFault({
    code,
    message:
      error.message === undefined ? "" : string(error.message, "error.message"),
    scope:
      scope === "event" ||
      scope === "utterance" ||
      scope === "response" ||
      scope === "tool_roundtrip" ||
      scope === "review" ||
      scope === "session"
        ? scope
        : "unknown",
    requestId: optionalString(owner.event_id, "error.owner.event_id"),
    responseId: optionalString(owner.response_id, "error.owner.response_id"),
    reviewId:
      scope === "review"
        ? id(owner.review_id, "error.owner.review_id")
        : optionalId(owner.review_id, "error.owner.review_id"),
    itemId: optionalString(owner.item_id, "error.owner.item_id"),
    callIds: calls.map((value) => id(value, "error.owner.call_ids")),
    correlationId: optionalString(error.correlation_id, "error.correlation_id"),
    parameter: optionalString(error.param, "error.param"),
  });
}
function json(value: unknown): t.JsonValue {
  if (value === null || typeof value === "string" || typeof value === "boolean")
    return value;
  if (typeof value === "number" && Number.isFinite(value)) return value;
  if (Array.isArray(value)) return value.map(json);
  const entries = object(value, "arguments");
  return Object.fromEntries(
    Object.entries(entries).map(([key, value]) => [key, json(value)]),
  );
}
function argumentsObject(value: unknown): t.JsonObject {
  const result = json(JSON.parse(string(value, "arguments")));
  if (!result || typeof result !== "object" || Array.isArray(result))
    return invalid("arguments");
  return result;
}
function audioDelta(
  value: unknown,
  format: Required<t.PCMFormat>,
): t.AudioDelta["audio"] {
  const encoded = string(value, "delta");
  if (
    !/^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/.test(
      encoded,
    )
  )
    return invalid("audio.delta");
  const data = Buffer.from(encoded, "base64");
  if (data.length % (SAMPLE_BYTES[format.encoding] * format.channels))
    return invalid("audio.delta");
  return Object.freeze({ data, format });
}

/** Decode one server event. `audio` is the session's own, from its connect
 * option: it decides how reply audio reads. */
export function decode(
  raw: string,
  sessionId: string | null,
  audio: SessionAudio = sessionAudio(),
): ServerEvent | null {
  try {
    return decodeValue(JSON.parse(raw), sessionId, audio);
  } catch (error) {
    if (error instanceof RimeStreamError) throw error;
    throw new RimeStreamError("Invalid realtime event");
  }
}
function decodeValue(
  value: unknown,
  sessionId: string | null,
  audio: SessionAudio,
): ServerEvent | null {
  const event = object(value, "event"),
    kind = string(event.type, "type");
  const ref = (value: unknown): t.ResponseRef => {
    if (sessionId === null)
      throw new RimeStreamError("Event arrived before session.created");
    return Object.freeze({ sessionId, responseId: id(value, "response.id") });
  };
  let payload: ServerPayload;
  switch (kind) {
    case "session.created":
      payload = { kind: "session.created", session: session(event.session) };
      break;
    case "session.updated":
      payload = { kind: "session.updated", session: session(event.session) };
      break;
    case "conversation.item.created": {
      const item = object(event.item, "item");
      if (item.type === "function_call_output")
        payload = {
          kind: "tool.result.created",
          itemId: optionalString(item.id, "item.id"),
          callId: id(item.call_id, "item.call_id"),
        };
      else {
        if (
          item.type !== undefined &&
          item.type !== "message" &&
          item.type !== "function_call"
        )
          invalid("item.type");
        payload = { kind: "item.created", itemId: id(item.id, "item.id") };
      }
      break;
    }
    case "prism.conversation":
      if (!Array.isArray(event.items)) return invalid("items");
      payload = {
        kind: "history.listed",
        items: Object.freeze(event.items.map(listedItem)),
      };
      break;
    case "conversation.item.deleted":
      payload = { kind: "item.deleted", itemId: id(event.item_id, "item_id") };
      break;
    case "session.idle_timeout": {
      const reason = event.reason;
      if (reason !== "idle_timeout" && reason !== "silence_prompts")
        return invalid("reason");
      const timeout = duration(event.idle_timeout_s, "idle_timeout_s");
      if (timeout === null || timeout < 1) return invalid("idle_timeout_s");
      payload = { kind: "session.idle_timeout", idleTimeoutS: timeout, reason };
      break;
    }
    case "input_audio_buffer.cleared":
      payload = { kind: "audio.cleared" };
      break;
    case "conversation.item.truncated":
      payload = {
        kind: "item.truncated",
        itemId: id(event.item_id, "item_id"),
        contentIndex: integer(event.content_index, "content_index"),
        audioEndMs: integer(event.audio_end_ms, "audio_end_ms"),
        keptText:
          event.prism_kept_text === undefined
            ? null
            : string(event.prism_kept_text, "prism_kept_text"),
      };
      break;
    case "prism.typed_input.ready":
      payload = { kind: "input.ready" };
      break;
    case "prism.input_audio_buffer.speech_hint":
      payload = {
        kind: "speech.hint",
        audioStartMs: integer(event.audio_start_ms, "audio_start_ms"),
      };
      break;
    case "input_audio_buffer.speech_started":
      payload = {
        kind: "speech.started",
        itemId: id(event.item_id, "item_id"),
        audioStartMs: integer(event.audio_start_ms, "audio_start_ms"),
      };
      break;
    case "input_audio_buffer.speech_stopped": {
      const reason =
        event.prism_end_reason === undefined
          ? null
          : string(event.prism_end_reason, "prism_end_reason");
      payload = {
        ...(event.end_of_turn_min_silence_ms === undefined
          ? {}
          : {
              endOfTurnMinSilenceMs: receivedNumber(
                event.end_of_turn_min_silence_ms,
                "end_of_turn_min_silence_ms",
                0,
                5000,
              ),
            }),
        kind: "speech.stopped",
        itemId: id(event.item_id, "item_id"),
        audioEndMs: integer(event.audio_end_ms, "audio_end_ms"),
        endReason:
          reason === null ||
          reason === "semantic" ||
          reason === "timeout" ||
          reason === "silence" ||
          reason === "max_duration" ||
          reason === "detector_changed" ||
          reason === "client_commit"
            ? reason
            : "unknown",
      };
      break;
    }
    case "input_audio_buffer.committed":
      payload = {
        kind: "input.committed",
        itemId: id(event.item_id, "item_id"),
      };
      break;
    case "conversation.item.input_audio_transcription.delta":
      payload = {
        ...(event.transcript === undefined
          ? {}
          : { transcript: string(event.transcript, "transcript") }),
        kind: "transcript.delta",
        itemId: id(event.item_id, "item_id"),
        delta: string(event.delta, "delta"),
      };
      break;
    case "conversation.item.input_audio_transcription.completed":
      payload = {
        kind: "transcript.final",
        itemId: id(event.item_id, "item_id"),
        text: string(event.transcript, "transcript"),
      };
      break;
    case "conversation.item.input_audio_transcription.failed": {
      const error = object(event.error, "error"),
        itemId = id(event.item_id, "item_id");
      payload = {
        kind: "transcript.failed",
        itemId,
        error: fault({
          code: string(error.code, "error.code"),
          message: string(error.message, "error.message"),
          scope: "utterance",
          owner: { item_id: itemId },
        }),
      };
      break;
    }
    case "response.created": {
      const response = object(event.response, "response"),
        metadata =
          response.metadata == null
            ? {}
            : object(response.metadata, "metadata");
      const cause =
        metadata.prism_cause === undefined
          ? undefined
          : string(metadata.prism_cause, "prism_cause");
      const parent = optionalString(
        metadata.prism_parent_response_id,
        "prism_parent_response_id",
      );
      const inputItemId = optionalString(
        metadata.prism_input_item_id,
        "prism_input_item_id",
      );
      const inputItemIds =
        response.prism_input_item_ids ??
        (inputItemId === null ? [] : [inputItemId]);
      if (!Array.isArray(inputItemIds)) return invalid("prism_input_item_ids");
      payload = {
        kind: "response.started",
        settingsRevision: revision(response),
        response: ref(response.id),
        cause:
          cause === undefined
            ? "speech"
            : cause === "user_text"
              ? "text"
              : cause === "tool_continuation"
                ? "tools"
                : cause === "proactive" ||
                    cause === "greeting" ||
                    cause === "silence_prompt"
                  ? cause
                  : "unknown",
        parent: parent === null ? null : ref(parent),
        inputItemId,
        instructionItemId: optionalId(
          metadata.prism_instruction_item_id,
          "prism_instruction_item_id",
        ),
        metadata: clientMetadata(metadata),
        inputItemIds: Object.freeze(
          inputItemIds.map((value) => id(value, "prism_input_item_ids")),
        ),
      };
      break;
    }
    case "response.done": {
      const response = object(event.response, "response"),
        metadata =
          response.metadata == null
            ? {}
            : object(response.metadata, "metadata");
      const details =
        response.status_details == null
          ? {}
          : object(response.status_details, "status_details");
      const status = string(response.status, "response.status");
      payload = {
        kind: "response.ended",
        settingsRevision: revision(response),
        truncation: responseTruncation(response),
        usage: responseUsage(response),
        response: ref(response.id),
        status:
          status === "completed" ||
          status === "cancelled" ||
          status === "failed"
            ? status
            : "unknown",
        reason: optionalString(details.reason, "reason"),
        drainToken: optionalString(
          metadata.prism_drain_token,
          "prism_drain_token",
        ),
      };
      break;
    }
    case "response.function_call_arguments.done":
      payload = {
        kind: "tool.call",
        call: Object.freeze({
          ...ref(event.response_id),
          callId: id(event.call_id, "call_id"),
        }),
        itemId: id(event.item_id, "item_id"),
        name: string(event.name, "name"),
        arguments: argumentsObject(event.arguments),
      };
      break;
    case "response.output_item.added":
    case "response.text.delta":
    case "response.text.done":
    case "response.audio.delta":
    case "response.audio.done": {
      const item =
        kind === "response.output_item.added"
          ? object(event.item, "item")
          : null;
      if (item && string(item.type, "item.type") !== "message") return null;
      const contentIndex =
        kind === "response.output_item.added" &&
        event.content_index === undefined
          ? 0
          : integer(event.content_index, "content_index");
      if (contentIndex !== 0)
        throw new RimeStreamError(
          "Unsupported Prism contract: content_index must be zero",
        );
      const output = Object.freeze({
        response: ref(event.response_id),
        itemId: id(item ? item.id : event.item_id, "item_id"),
        outputIndex: integer(event.output_index, "output_index"),
        contentIndex,
      });
      if (kind === "response.output_item.added")
        payload = { kind: "message.started", output };
      else if (kind === "response.text.delta")
        payload = {
          kind: "text.delta",
          output,
          delta: string(event.delta, "delta"),
        };
      else if (kind === "response.text.done")
        payload = {
          kind: "text.done",
          output,
          text: string(event.text, "text"),
        };
      else if (kind === "response.audio.delta")
        payload = {
          kind: "audio.delta",
          output,
          audio: audioDelta(event.delta, audio.output),
        };
      else payload = { kind: "audio.done", output };
      break;
    }
    case "prism.review.requested":
      payload = {
        kind: "review.requested",
        reviewId: id(event.review_id, "review_id"),
        responseId: id(event.response_id, "response_id"),
        itemId: id(event.item_id, "item_id"),
        index: integer(event.index, "index"),
        text: string(event.text, "text"),
      };
      break;
    case "session.delegation.created": {
      const delegation = object(event.delegation, "delegation");
      const response = ref(event.response_id);
      payload = {
        kind: "delegation.started",
        delegation: Object.freeze({
          sessionId: response.sessionId,
          delegationId: id(delegation.id, "delegation.id"),
        }),
        response,
        expert: optionalString(event.expert, "expert"),
      };
      break;
    }
    case "session.delegation.done": {
      if (sessionId === null)
        throw new RimeStreamError("Event arrived before session.created");
      const status = string(event.status, "status");
      payload = {
        kind: "delegation.ended",
        delegation: Object.freeze({
          sessionId,
          delegationId: id(event.delegation_id, "delegation_id"),
        }),
        status:
          status === "completed" ||
          status === "failed" ||
          status === "cancelled"
            ? status
            : "unknown",
        answer: optionalString(event.answer, "answer"),
      };
      break;
    }
    case "error":
      payload = { kind: "error", error: fault(event.error) };
      break;
    default:
      return null;
  }
  return {
    ...(event.server_time_ms === undefined
      ? {}
      : { serverTimeMs: integer(event.server_time_ms, "server_time_ms") }),
    eventId:
      event.event_id === undefined ? "" : string(event.event_id, "event_id"),
    requestId: optionalString(
      event.prism_request_event_id,
      "prism_request_event_id",
    ),
    payload,
  };
}
