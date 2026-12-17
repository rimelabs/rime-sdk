import { RimeInputError, RimeResourceLimitError } from "../errors.js";
import type {
  ClientDelegation,
  DelegationFiller,
  Greeting,
  JsonValue,
  PrismFiller,
  ReasoningEffort,
  SilencePrompts,
  SpokenLine,
  ToolDefinition,
  TurnDetection,
  TurnDetectionUpdate,
  Review,
  ReviewDecision,
  AddedLineSetting,
} from "./types.js";
import type {
  SessionSettings,
  TurnSettings,
  WireSilencePrompts,
  WireSpokenLine,
} from "./protocol.js";
import { snapshot, type PronunciationEntry } from "../tts/lexicon.js";

/** Copy the terms in order. Prism refuses an update that breaks
 * speech-to-text's limits. */
export function contextTermsSetting(
  terms: readonly string[],
): NonNullable<SessionSettings["context_terms"]> {
  // Array.from also visits holes, which are not strings.
  if (
    !Array.isArray(terms) ||
    Array.from(terms).some((term) => typeof term !== "string")
  )
    throw new RimeInputError("contextTerms must be an array of strings");
  // Unicode mode matches lone surrogates without rejecting valid UTF-16 pairs.
  if (terms.some((term) => /[\uD800-\uDFFF]/u.test(term)))
    throw new RimeInputError("contextTerms must contain valid Unicode");
  return [...terms];
}

/** Copy the entries in order. Prism refuses an update over its limits or with
 * bad X-SAMPA. */
export function customLexiconSetting(
  entries: readonly PronunciationEntry[],
): NonNullable<SessionSettings["custom_lexicon"]> {
  return snapshot(entries).map(({ spelling, pronunciation }) => ({
    spelling,
    pronunciation,
  }));
}

export function speechSpeed(value: number): number {
  if (
    typeof value !== "number" ||
    !Number.isFinite(value) ||
    value < 0.85 ||
    value > 1.3
  )
    throw new RimeInputError("speed must be a finite number from 0.85 to 1.3");
  return value;
}

// The efforts Prism takes. Kept out of the public types so the list is not API;
// a record, so the compiler checks it names every ReasoningEffort and no other.
const REASONING_EFFORTS: Readonly<Record<ReasoningEffort, true>> = {
  none: true,
  low: true,
  medium: true,
  max: true,
};

/** Whether a value is an effort Prism takes. */
export function isReasoningEffort(value: unknown): value is ReasoningEffort {
  return typeof value === "string" && Object.hasOwn(REASONING_EFFORTS, value);
}

export function reasoningSettings(value: ReasoningEffort): {
  effort: ReasoningEffort;
} {
  if (!isReasoningEffort(value))
    throw new RimeInputError(
      "reasoningEffort must be none, low, medium, or max",
    );
  return { effort: value };
}

export function turnSettings(
  value: TurnDetection | TurnDetectionUpdate,
  initial = false,
): Partial<TurnSettings> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new RimeInputError("turnDetection must be an object");
  const result: Partial<TurnSettings> = {};
  for (const [name, wire, min, max] of [
    ["interruptMinWords", "interrupt_min_words", 1, 10],
    ["endOfTurnMinSilenceMs", "end_of_turn_min_silence_ms", 0, 5000],
    ["endOfTurnTimeoutMs", "prism_end_of_turn_timeout_ms", 1000, 10000],
  ] as const) {
    const n = (value as TurnDetection)[name];
    if (n === undefined) continue;
    if (!initial && name !== "interruptMinWords")
      throw new RimeInputError(`${name} is fixed at connection setup`);
    if (!Number.isInteger(n) || n < min || n > max)
      throw new RimeInputError(
        `${name} must be an integer from ${min} to ${max}`,
      );
    result[wire] = n;
  }
  const eagerness = (value as TurnDetection).eagerness;
  if (eagerness !== undefined) {
    if (!initial)
      throw new RimeInputError("eagerness is fixed at connection setup");
    if (!["low", "medium", "high", "auto"].includes(eagerness))
      throw new RimeInputError(
        "Turn eagerness must be low, medium, high, or auto",
      );
    result.eagerness = eagerness;
  }
  for (const [name, wire] of [
    ["interruptPhrases", "interrupt_phrases"],
    ["acknowledgmentPhrases", "acknowledgment_phrases"],
  ] as const) {
    const phrases = value[name];
    if (phrases === undefined) continue;
    if (
      !Array.isArray(phrases) ||
      phrases.length > 100 ||
      Array.from(phrases).some((item) => typeof item !== "string")
    )
      throw new RimeInputError(`${name} must contain at most 100 strings`);
    result[wire] = phrases.map(toolString);
  }
  return result;
}

/** Copy one line. Prism checks that it is nonblank and fits its context. */
function spokenLine(
  value: SpokenLine,
  name: string,
  extra: readonly string[] = [],
): WireSpokenLine {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new RimeInputError(`${name} must be an object`);
  const field = value.text === undefined ? "instruction" : "text";
  const text = value[field];
  if (
    (value.text === undefined) === (value.instruction === undefined) ||
    typeof text !== "string"
  )
    throw new RimeInputError(
      `${name} must set either text or instruction, as a string`,
    );
  if (
    Object.entries(value).some(
      ([key, item]) =>
        item !== undefined && key !== field && !extra.includes(key),
    )
  )
    throw new RimeInputError(`${name} has fields Prism does not take`);
  // Unicode mode matches lone surrogates but preserves valid UTF-16 pairs.
  if (/[\uD800-\uDFFF]/u.test(text))
    throw new RimeInputError(`${name} must be valid UTF-8`);
  return field === "text" ? { text } : { instruction: text };
}

export function greetingSettings(
  value: Greeting,
): NonNullable<SessionSettings["greeting"]> {
  const line = spokenLine(value, "greeting", ["interruptible"]);
  // An unset interruptible stays out, so Prism's default applies.
  const { interruptible } = value;
  if (interruptible === undefined) return line;
  if (typeof interruptible !== "boolean")
    throw new RimeInputError("greeting.interruptible must be a boolean");
  return { ...line, interruptible };
}

export function silencePromptSettings(
  value: SilencePrompts,
): WireSilencePrompts {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new RimeInputError("silencePrompts must be an object");
  // Prism owns the limits on afterMs, the number of prompts, and then, and
  // refuses values outside them with invalid_client_event.
  const { afterMs, prompts, then } = value;
  if (!Number.isInteger(afterMs))
    throw new RimeInputError("silencePrompts.afterMs must be an integer");
  if (!Array.isArray(prompts))
    throw new RimeInputError("silencePrompts.prompts must be an array");
  if (then !== undefined && typeof then !== "string")
    throw new RimeInputError("silencePrompts.then must be a string");
  return {
    after_ms: afterMs,
    // Array.from visits the holes of a sparse array, which map() skips.
    prompts: Array.from(prompts, (line) =>
      spokenLine(line, "silencePrompts.prompts"),
    ),
    // An unset then stays out, so Prism's default applies.
    ...(then === undefined ? {} : { then }),
  };
}

export function reviewSettings(
  value: Review,
): NonNullable<SessionSettings["prism_review"]> {
  if (
    !value ||
    typeof value !== "object" ||
    typeof value.callback !== "function"
  )
    throw new RimeInputError("review requires an async callback");
  const timeout = value.timeoutMs === undefined ? 1000 : value.timeoutMs;
  if (!Number.isInteger(timeout) || timeout < 100 || timeout > 5000)
    throw new RimeInputError(
      "review.timeoutMs must be an integer from 100 to 5000",
    );
  const policy =
    value.onTimeout === undefined
      ? { action: "stop" as const }
      : value.onTimeout;
  if (
    !policy ||
    typeof policy !== "object" ||
    !["stop", "speak", "say"].includes(policy.action)
  )
    throw new RimeInputError("review.onTimeout must be stop, speak, or say");
  if (policy.action === "say")
    return {
      timeout_ms: timeout,
      on_timeout: "say",
      timeout_line: lineText(policy.text, "review timeout text"),
    };
  if ("text" in policy && policy.text !== undefined)
    throw new RimeInputError("Only say accepts timeout text");
  return { timeout_ms: timeout, on_timeout: policy.action };
}

export function reviewDecision(value: ReviewDecision): ReviewDecision {
  if (
    !value ||
    typeof value !== "object" ||
    !["allow", "replace", "stop"].includes(value.action)
  )
    throw new RimeInputError(
      "Review callback must return allow, replace, or stop",
    );
  if (value.action === "replace") {
    if (typeof value.text !== "string" || !/\P{White_Space}/u.test(value.text))
      throw new RimeInputError("Review replacement must be nonblank text");
    return { action: "replace", text: toolString(value.text) };
  }
  if (value.text !== undefined)
    throw new RimeInputError("Only replace accepts review text");
  return { action: value.action };
}

function toolString(value: string): string {
  // Unicode mode matches lone surrogates without rejecting valid UTF-16 pairs.
  if (/[\uD800-\uDFFF]/u.test(value))
    throw new RimeInputError("Tool strings must be valid UTF-8");
  return value;
}

/** Reject values that JSON.stringify would silently drop or change. */
function copyJson(value: unknown): JsonValue {
  if (typeof value === "string") return toolString(value);
  if (value === null || typeof value === "boolean") return value;
  if (typeof value === "number" && Number.isFinite(value)) return value;
  if (Array.isArray(value)) return Array.from(value, copyJson);
  if (
    value &&
    typeof value === "object" &&
    [Object.prototype, null].includes(Object.getPrototypeOf(value))
  )
    return Object.fromEntries(
      Object.entries(value).map(([key, item]) => [
        toolString(key),
        copyJson(item),
      ]),
    );
  throw new RimeInputError("Tool schemas must contain finite JSON values");
}

function fillerSettings(value: PrismFiller): PrismFiller {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new RimeInputError("prismFiller must be a filler object");
  const kind = value.type;
  if (!["none", "text", "auto"].includes(kind))
    throw new RimeInputError("Prism filler type must be none, text, or auto");
  const field =
    kind === "text" ? "text" : kind === "auto" ? "instructions" : null;
  if (
    Object.entries(value).some(
      ([key, item]) => item !== undefined && key !== "type" && key !== field,
    )
  )
    throw new RimeInputError(
      "Prism filler has fields not allowed for its type",
    );
  const given = field === null ? undefined : value[field];
  const text =
    kind === "text" || given !== undefined
      ? lineText(given, "Prism filler text")
      : undefined;
  if (kind === "text") return { type: "text", text: text as string };
  if (kind === "auto")
    return text === undefined
      ? { type: "auto" }
      : { type: "auto", instructions: text };
  return { type: "none" };
}

/** Encode an added line with the same local checks as a filler's; Prism
 * owns the contract and refuses anything else outside it. */
export function addedLineSetting(
  value: AddedLineSetting,
  name: string,
): NonNullable<SessionSettings["barge_in_opener"]> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new RimeInputError(`${name} must be an added line object`);
  const kind = value.type;
  // unknown only describes what Prism reported; it is not a setting.
  if (kind !== "auto" && kind !== "text" && kind !== "none")
    throw new RimeInputError(`${name} type must be auto, text, or none`);
  if (
    Object.entries(value).some(
      ([key, item]) =>
        item !== undefined &&
        key !== "type" &&
        (key !== "text" || kind !== "text"),
    )
  )
    throw new RimeInputError(`${name} has fields not allowed for its type`);
  return kind === "text"
    ? { type: kind, text: lineText(value.text, `${name} text`) }
    : { type: kind };
}

/** Text Prism says as given, under its one rule for filler, review and added
 * lines: nonblank, at most 500 Unicode scalar values, and valid UTF-8. */
function lineText(value: unknown, name: string): string {
  // Rust str::trim uses Unicode White_Space, which differs from JS trim.
  if (
    typeof value !== "string" ||
    !/\P{White_Space}/u.test(value) ||
    [...value].length > 500
  )
    throw new RimeInputError(
      `${name} must be nonblank and at most 500 characters`,
    );
  // Unicode mode matches lone surrogates but preserves valid UTF-16 pairs.
  if (/[\uD800-\uDFFF]/u.test(value))
    throw new RimeInputError(`${name} must be valid UTF-8`);
  return value;
}

/** The first field of a caller's object that is set but not allowed, such as
 * a misspelled `timeout_ms`; JavaScript callers get no compile-time check, and
 * a dropped field would silently leave Prism's default in place. */
function unexpectedField(
  value: object,
  allowed: readonly string[],
): string | undefined {
  return Object.entries(value).find(
    ([key, item]) => item !== undefined && !allowed.includes(key),
  )?.[0];
}

/** A checked copy of a delegation filler. */
export function delegationFiller(value: DelegationFiller): DelegationFiller {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new RimeInputError("Delegation filler must be a filler object");
  const kind = value.type;
  if (kind !== "default" && kind !== "text" && kind !== "none")
    throw new RimeInputError(
      "Delegation filler type must be default, text, or none",
    );
  const extra = unexpectedField(
    value,
    kind === "text" ? ["type", "text"] : ["type"],
  );
  if (extra !== undefined)
    throw new RimeInputError(
      `Delegation filler of type ${kind} does not take ${extra}`,
    );
  return kind === "text"
    ? { type: "text", text: lineText(value.text, "Delegation filler text") }
    : { type: kind };
}

/** Encode delegation for one update. Omitted fields stay out, so Prism keeps
 * them. */
export function delegationSettings(
  value: ClientDelegation,
): NonNullable<SessionSettings["delegation"]> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new RimeInputError("delegation must be a ClientDelegation object");
  if (value.type !== undefined && value.type !== "client")
    throw new RimeInputError("Delegation type must be client");
  const extra = unexpectedField(value, ["type", "timeoutMs", "filler"]);
  if (extra !== undefined)
    throw new RimeInputError(
      `Delegation does not take ${extra}; it takes type, timeoutMs and filler`,
    );
  const result: NonNullable<SessionSettings["delegation"]> = {
    type: "client",
  };
  const timeout = value.timeoutMs;
  if (timeout !== undefined) {
    if (!Number.isInteger(timeout) || timeout < 1000 || timeout > 300000)
      throw new RimeInputError(
        "Delegation timeoutMs must be an integer from 1000 to 300000",
      );
    result.client = { timeout_ms: timeout };
  }
  if (value.filler !== undefined)
    result.filler = delegationFiller(value.filler);
  return result;
}

export function toolSettings(
  tools: readonly ToolDefinition[],
): SessionSettings["tools"] {
  if (!Array.isArray(tools)) throw new RimeInputError("tools must be an array");
  const names = new Set<string>();
  return tools.map((tool) => {
    if (
      !tool ||
      typeof tool !== "object" ||
      typeof tool.name !== "string" ||
      !/\P{White_Space}/u.test(tool.name) ||
      [...tool.name].length > 4000 ||
      names.has(tool.name)
    )
      throw new RimeInputError(
        "Tool names must be nonblank, unique, and at most 4000 characters",
      );
    toolString(tool.name);
    names.add(tool.name);
    if (
      !tool.parameters ||
      Array.isArray(tool.parameters) ||
      typeof tool.parameters !== "object" ||
      (tool.description !== undefined && typeof tool.description !== "string")
    )
      throw new RimeInputError(
        "Tool parameters must be a JSON object and description must be a string",
      );
    let parameters: JsonValue;
    try {
      parameters = copyJson(tool.parameters);
    } catch (error) {
      if (error instanceof RimeInputError) throw error;
      throw new RimeInputError("Tool schemas must contain finite JSON values");
    }
    if (
      parameters === null ||
      typeof parameters !== "object" ||
      Array.isArray(parameters)
    )
      throw new RimeInputError("Tool parameters must be an object");
    return {
      type: "function",
      ...(tool.prismFiller === undefined
        ? {}
        : { prism_filler: fillerSettings(tool.prismFiller) }),
      function: {
        name: tool.name,
        description: toolString(tool.description ?? ""),
        parameters,
      },
    };
  });
}

/** Bounded policy changes used to resolve each reply's settings revision. */
export class InterruptionPolicies {
  private changes: {
    revision: number;
    interrupt: boolean;
    unknown?: boolean;
  }[] = [];
  private current = true;
  private lastRevision: number | null = null;
  record(revision: number | null, interrupt: boolean): void {
    const previous = this.changes.at(-1);
    if (!previous) {
      this.changes.push({ revision: revision ?? 0, interrupt });
    } else if (revision === null) {
      if (interrupt !== this.current && !previous.unknown) {
        // Earlier published revisions stay known; later ones are ambiguous
        // until an acknowledgment supplies the new policy's revision.
        this.changes.push({
          revision: this.lastRevision === null ? 0 : this.lastRevision + 1,
          interrupt,
          unknown: true,
        });
      }
    } else if (previous.unknown || interrupt !== this.current) {
      this.changes.push({ revision, interrupt });
    }
    if (revision !== null) this.lastRevision = revision;
    if (this.changes.length > 128) this.changes.shift();
    this.current = interrupt;
  }
  resolve(revision: number | null | undefined): boolean {
    if (revision == null || this.changes.length === 0) return this.current;
    for (let i = this.changes.length - 1; i >= 0; i--) {
      if (this.changes[i].revision <= revision) {
        if (this.changes[i].unknown)
          throw new RimeResourceLimitError(
            "Reply settings revision crosses an unreported interruption policy change",
          );
        return this.changes[i].interrupt;
      }
    }
    throw new RimeResourceLimitError(
      "Reply settings revision is no longer retained",
    );
  }
}
