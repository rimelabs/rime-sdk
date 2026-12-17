import type { PCMFormat } from "../pcm.js";
export type { PCMFormat } from "../pcm.js";
import type { PronunciationEntry } from "../tts/lexicon.js";
import { RimeError, RimeTimeoutError } from "../errors.js";
import { normalizeFault } from "./faults.js";

export type JsonValue =
  null | boolean | number | string | JsonValue[] | JsonObject;
/** Your labels for replies, keys to strings, such as `{ step: "3" }`. Prism
 * takes at most 16, keys up to 64 characters and values up to 512, and
 * refuses keys starting with `prism_`. */
export type Labels = Readonly<Record<string, string>>;
export interface JsonObject {
  [key: string]: JsonValue;
}

/** All durations are positive, finite seconds. */
export interface RealtimeTimeouts {
  readonly connectS?: number;
  readonly readyS?: number;
  readonly requestS?: number;
}
export interface RealtimeOperationOptions {
  readonly signal?: AbortSignal;
}
/** Speech while a tool runs. Text and instructions must be nonblank and at
 * most 500 Unicode scalar values. Invalid UTF-8 is rejected.
 * Omit the setting to use the server default. */
export type PrismFiller =
  | {
      readonly type: "none";
      readonly text?: never;
      readonly instructions?: never;
    }
  | {
      readonly type: "text";
      readonly text: string;
      readonly instructions?: never;
    }
  | {
      readonly type: "auto";
      readonly instructions?: string;
      readonly text?: never;
    };

/** What Prism says for a line it adds to a spoken reply on its own. `auto` is
 * Prism's line in the session's language, the default. `text` is this line,
 * said as given: nonblank and at most 500 Unicode scalar values. `none` adds
 * no line. */
export type AddedLineSetting =
  | { readonly type: "auto"; readonly text?: never }
  | { readonly type: "text"; readonly text: string }
  | { readonly type: "none"; readonly text?: never };

/** An added line as Prism confirmed it: `unknown` is a type this SDK release
 * does not recognize, which cannot be sent. */
export type AddedLineSettingInfo =
  AddedLineSetting | { readonly type: "unknown"; readonly text?: never };

export interface ToolDefinition {
  readonly name: string;
  readonly parameters: JsonObject;
  readonly description?: string;
  readonly prismFiller?: PrismFiller;
}
/** What Prism says when a reply calls `call_expert` before saying anything.
 * `default` says the model's trained line in the session's language, such as
 * "Let me check on that."; `text` says your line, under `PrismFiller`'s text
 * rule; `none` says nothing. */
export type DelegationFiller =
  | { readonly type: "default"; readonly text?: never }
  | { readonly type: "text"; readonly text: string }
  | { readonly type: "none"; readonly text?: never };
/** Client delegation: Prism offers the model `call_expert`, and your code
 * answers. Each call arrives as `delegation.started`; send your expert's advice
 * with `session.answerDelegation` within `timeoutMs`. Omitted fields keep their
 * values: on the first update, Prism's 120000 ms and the `default` filler. */
export interface ClientDelegation {
  /** The kind of delegation. Optional here: omitted means `client`. */
  readonly type?: "client";
  /** How long Prism waits for each answer: an integer from 1000 to 300000 ms. */
  readonly timeoutMs?: number;
  readonly filler?: DelegationFiller;
}
/** History policy when the context fills. The server uses auto when omitted. */
export type Truncation =
  "auto" | "disabled" | { readonly retentionRatio: number };
export type TurnEagerness = "low" | "medium" | "high" | "auto";
/** The model's thinking budget before each reply. A new session starts at
 * none; omitting the effort from an update keeps the current value. A model
 * that does not think ignores it. */
export type ReasoningEffort = "none" | "low" | "medium" | "max";
/** Mutable interruption rules. Omission preserves a value; an empty list clears it. */
export interface TurnDetectionUpdate {
  readonly interruptMinWords?: number;
  readonly interruptPhrases?: readonly string[];
  readonly acknowledgmentPhrases?: readonly string[];
}
/** Omitted fields use the server's turn timing defaults. */
export interface TurnDetection extends TurnDetectionUpdate {
  /** How readily Prism decides that the user has finished speaking. */
  readonly eagerness?: TurnEagerness;
  /** Maximum silence before ending a turn: an integer from 1000 to 10000 ms. */
  readonly endOfTurnTimeoutMs?: number;
  /** Minimum silence, 0 through 5000 ms. Fixed after connection setup. */
  readonly endOfTurnMinSilenceMs?: number;
}
/** Effective server settings. Null means the server did not publish the field. */
export interface TurnDetectionInfo {
  readonly eagerness: TurnEagerness | "unknown" | null;
  readonly endOfTurnTimeoutMs: number | null;
  readonly endOfTurnMinSilenceMs?: number;
  readonly interruptMinWords?: number;
  readonly interruptPhrases?: readonly string[];
  readonly acknowledgmentPhrases?: readonly string[];
}
/** A chunk awaiting review. IDs can name a reply that has not started yet. */
export interface ReviewRequest {
  readonly reviewId: string;
  readonly responseId: string;
  readonly itemId: string;
  readonly index: number;
  readonly text: string;
}
export type ReviewDecision =
  | { readonly action: "allow"; readonly text?: never }
  | { readonly action: "replace"; readonly text: string }
  | { readonly action: "stop"; readonly text?: never };
export type ReviewTimeout =
  | { readonly action: "stop" | "speak"; readonly text?: never }
  | { readonly action: "say"; readonly text: string };
/** Server-confirmed review policy. Absence means the server did not publish it. */
export interface ReviewSettings {
  readonly timeoutMs: number;
  readonly onTimeout: ReviewTimeout;
}
/** Async review policy. Callbacks must observe signal and must not block the runtime.
 * Prism enforces the timeout. Replace and Stop discard later chunks, but cannot
 * undo tool calls already emitted. */
export interface Review {
  readonly callback: (
    request: ReviewRequest,
    signal: AbortSignal,
  ) => Promise<ReviewDecision>;
  /** 100 through 5000 milliseconds; defaults to 1000. */
  readonly timeoutMs?: number;
  /** Defaults to stop. */
  readonly onTimeout?: ReviewTimeout;
}
/** A line Prism speaks: `text` as written, or an `instruction` the model
 * follows to write the line. Set exactly one. */
export type SpokenLine =
  | { readonly text: string; readonly instruction?: never }
  | { readonly instruction: string; readonly text?: never };
/** What Prism says first. Fixed at connection. With `interruptible: false`,
 * Prism answers what the caller says over it once it ends. */
export type Greeting = SpokenLine & {
  /** Unset, Prism's default applies: the caller can cut the greeting off. */
  readonly interruptible?: boolean;
};
/** Lines Prism speaks when the caller stays silent, one per silence. Prism
 * owns the limits below and refuses values outside them with
 * `invalid_client_event`. */
export interface SilencePrompts {
  /** Silence before each prompt: an integer from 5000 to 60000 ms. */
  readonly afterMs: number;
  /** From 1 to 5 lines, spoken in order. */
  readonly prompts: readonly SpokenLine[];
  /** After the last prompt, wait for the caller or end the call. Unset,
   * Prism's default applies: it waits. Session info reports a value that this
   * SDK release does not recognize as `"unknown"`. */
  readonly then?: "wait" | "end" | "unknown";
}
/** The audio a Prism session takes and sends, fixed when it connects.
 * `pcm16`, the default, takes PCM16 in any supported format, which the SDK
 * converts, and sends 24 kHz mono PCM16. `mulaw` takes and sends 8 kHz mono
 * G.711 mu-law, as is. */
export type RealtimeAudioFormat = "pcm16" | "mulaw";
export interface RealtimeConnectOptions extends RealtimeOperationOptions {
  /** Speech rate, 0.85 through 1.3. Omission preserves the server default. */
  readonly speed?: number;
  /** Omission preserves the server default, none. */
  readonly reasoningEffort?: ReasoningEffort;
  /** Omission waits for the caller to speak first. */
  readonly greeting?: Greeting;
  readonly silencePrompts?: SilencePrompts;
  readonly review?: Review;
  readonly truncation?: Truncation;
  /** Defaults to wss://prism.api.rime.ai/v1/realtime. */
  readonly endpoint?: string;
  readonly model?: "prism";
  readonly voice?: string | null;
  /** The language Prism speaks and expects to hear, as a BCP 47 tag such as
   * `"es"`. Omitted or `null` uses Prism's default, English. It cannot change
   * later in the session. Older Prism releases refuse it. */
  readonly language?: string | null;
  readonly instructions?: string | null;
  readonly tools?: readonly ToolDefinition[];
  /** Words and phrases speech-to-text favors in the caller's turns, such as
   * `["Skyvale"]`. Omitted sends none, since older Prism releases refuse it. */
  readonly contextTerms?: readonly string[];
  /** How replies say words, as Coda's custom lexicon takes it. Omitted sends
   * none, since older Prism releases refuse it. */
  readonly customLexicon?: readonly PronunciationEntry[];
  /** What a spoken reply opens with after the caller cut the previous one
   * off. Prism's `auto` line is short, such as "Hmm.". Omitted sends none,
   * since older Prism releases refuse it. */
  readonly bargeInOpener?: AddedLineSetting;
  /** What a spoken reply says when the model wrote nothing and called no
   * tool. Prism's `auto` line is one such as "Sorry, could you say that
   * again?". With `none` the reply completes with empty text and no audio;
   * after a barge-in it says only the opener. Omitted sends none, since older
   * Prism releases refuse it. */
  readonly emptyReply?: AddedLineSetting;
  /** `pcm16` when omitted. `mulaw` needs a Prism release with mu-law; older
   * ones refuse it. `sendAudio` then takes only 8 kHz mono mu-law chunks, and
   * `audio.delta` chunks are 8 kHz mono mu-law. */
  readonly audioFormat?: RealtimeAudioFormat;
  readonly interruptOnSpeech?: boolean;
  readonly turnDetection?: TurnDetection;
  /** Prism detects no turns: the session starts and ends each one with
   * `startTurn` and `endTurn`, and asks for replies with `replyToTurns`.
   * `turnDetection` and `interruptOnSpeech: false` do not apply then.
   * This cannot change later in the session. */
  readonly clientEndsTurns?: boolean;
  readonly timeouts?: RealtimeTimeouts;
  /** Sent as the upgrade's `x-request-id`. It must be nonblank printable ASCII, or
   * `connect` throws `RimeInputError`. Prism replaces IDs longer than 128 characters.
   * A gateway can replace shorter IDs too. `info.requestId` reports the ID Prism
   * actually used.
   * Omitted or `null` sends none. */
  readonly requestId?: string | null;
  /** Labels every reply's `response.started` carries in `metadata`, such as
   * `{ step: "3" }`; change them with `session.setResponseMetadata`. Prism
   * refuses keys starting with `prism_`. Omitted or `null` sets none. */
  readonly responseMetadata?: Labels | null;
  /** Turn on client delegation; only this first update can. Omitted sends
   * none, since older Prism releases refuse it. */
  readonly delegation?: ClientDelegation;
}
/** Omitted fields keep their values. Empty instructions, tools, context terms
 * or custom lexicon clear them; a supplied list replaces the whole list. */
export interface RealtimeUpdateOptions extends RealtimeOperationOptions {
  readonly speed?: number;
  /** Applies from the next reply; a reply under way keeps its effort. */
  readonly reasoningEffort?: ReasoningEffort;
  /** Different prompts start over from the first, the same ones change
   * nothing, and "off" turns them off. */
  readonly silencePrompts?: SilencePrompts | "off";
  readonly turnDetection?: TurnDetectionUpdate;
  readonly truncation?: Truncation;
  readonly instructions?: string;
  readonly tools?: readonly ToolDefinition[];
  readonly contextTerms?: readonly string[];
  readonly customLexicon?: readonly PronunciationEntry[];
  /** A reply keeps the added lines in force when it starts. */
  readonly bargeInOpener?: AddedLineSetting;
  readonly emptyReply?: AddedLineSetting;
  readonly voice?: string;
  readonly interruptOnSpeech?: boolean;
  /** Change the timeout and filler of later delegated calls. Prism refuses it
   * with `session_setting_fixed` when the session was opened without
   * delegation. */
  readonly delegation?: ClientDelegation;
}
export interface ReplyRequestOptions extends RealtimeOperationOptions {
  /** Labels for this reply. Request labels override matching session labels. */
  readonly metadata?: Labels | null;
}
export interface ReplyOptions extends ReplyRequestOptions {
  readonly instruction?: string | null;
  /** Words Prism says as written, without the model. Not with
   * `instruction` or `toolCall`. */
  readonly say?: string | null;
  /** Whether the caller's speech cuts this reply off. Defaults to true. With
   * false, the reply plays to its end, and Prism then answers what the
   * caller said over it. */
  readonly interruptible?: boolean | null;
  readonly toolCall?: ToolCallRef | null;
}
export interface AudioChunk {
  readonly data: Uint8Array;
  readonly format?: PCMFormat;
}
/** An item without audio. IDs are optional on input and present in history results. */
export type HistoryItem =
  | {
      readonly type: "message";
      readonly id?: string;
      readonly role: "user" | "assistant" | "system";
      readonly text: string;
    }
  | {
      readonly type: "function_call";
      readonly id?: string;
      readonly callId: string;
      readonly name: string;
      readonly arguments: string;
    }
  | {
      readonly type: "function_call_output";
      readonly id?: string;
      readonly callId: string;
      readonly output: string;
    };
export interface HistoryCreateOptions extends RealtimeOperationOptions {
  /** Omit to append, root to insert first, or an item ID to follow its whole turn. */
  readonly previousItemId?: string;
}
export interface ResponseRef {
  readonly sessionId: string;
  readonly responseId: string;
}
export interface ItemRef {
  readonly sessionId: string;
  readonly itemId: string;
}
export interface ToolCallRef extends ResponseRef {
  readonly callId: string;
}
/** A call to `call_expert` that Prism handed to your code. */
export interface DelegationRef {
  readonly sessionId: string;
  readonly delegationId: string;
}
export interface OutputRef {
  readonly response: ResponseRef;
  readonly itemId: string;
  readonly outputIndex: number;
  readonly contentIndex: number;
}
export interface SessionInfo {
  readonly speed?: number;
  /** The effort for the next reply; "unknown" for a value this SDK does not
   * know, and absent when the server does not publish it. */
  readonly reasoningEffort?: ReasoningEffort | "unknown";
  /** Opaque server release or commit string. */
  readonly version?: string;
  readonly review?: ReviewSettings;
  /** Null when an older server does not publish its history policy. */
  readonly truncation?: Truncation | null;
  /** Settings revision published by the server; null when unavailable.
   * Optional on caller-created values for compatibility. */
  readonly settingsRevision?: number | null;
  readonly sessionId: string;
  /** The `x-request-id` Prism's logs name this session by. Null when the
   * server does not publish it. */
  readonly requestId: string | null;
  /** The labels replies carry, as Prism last confirmed them. Null when the
   * server does not publish them. */
  readonly responseMetadata: Labels | null;
  /** The added lines as Prism last confirmed them; `auto` when the server
   * does not publish them, as Prism then says its own lines. Optional on
   * caller-created values for compatibility. */
  readonly bargeInOpener?: AddedLineSettingInfo;
  readonly emptyReply?: AddedLineSettingInfo;
  /** The audio formats Prism confirmed. A server that does not publish one
   * reads as `pcm16`, its only format. Optional on caller-created values for
   * compatibility. */
  readonly inputAudioFormat?: RealtimeAudioFormat;
  readonly outputAudioFormat?: RealtimeAudioFormat;
  /** The words speech-to-text favors, as Prism last confirmed them. Null when
   * the server does not publish them. Optional on caller-created values for
   * compatibility. */
  readonly contextTerms?: readonly string[] | null;
  /** How replies say words, as Prism last confirmed them. Null when the
   * server does not publish them. Optional on caller-created values for
   * compatibility. */
  readonly customLexicon?: readonly PronunciationEntry[] | null;
  /** Absent when the session has none or the server does not publish it. */
  readonly greeting?: Greeting;
  /** Absent when the session has none or the server does not publish them. */
  readonly silencePrompts?: SilencePrompts;
  /** The language replies are spoken in, as Prism resolved the session's tag
   * (`"es-MX"` is `"es"`). Null when the server does not publish it. It does
   * not change during the session. Optional on caller-created values for
   * compatibility. */
  readonly language?: string | null;
  /** How the session delegates, with its `type`, and Prism's timeout and
   * filler, filled in; `filler` is absent when Prism names one this SDK does
   * not know. Null when the session does not delegate. Optional on
   * caller-created values for compatibility. */
  readonly delegation?:
    | (ClientDelegation & {
        readonly type: "client";
        readonly timeoutMs: number;
      })
    | null;
  readonly model: "prism";
  readonly voice: string;
  readonly interruptOnSpeech: boolean;
  readonly toolResultTimeoutS: number | null;
  readonly toolContinuationTimeoutS: number | null;
  readonly turnDetection: TurnDetectionInfo;
  /** True when the client starts and ends each user turn; Prism then detects
   * none. Optional on caller-created values for compatibility. */
  readonly clientEndsTurns?: boolean;
}
export interface RealtimeFault {
  readonly code: string;
  /** Optional for compatibility with caller-created faults. The SDK derives
   * its output classification from the code and ignores supplied values. */
  readonly retryable?: boolean;
  readonly message: string;
  readonly scope:
    | "event"
    | "utterance"
    | "response"
    | "tool_roundtrip"
    | "review"
    | "session"
    | "unknown";
  readonly requestId: string | null;
  readonly responseId: string | null;
  /** The reviewed chunk's ID, or null when absent. Optional on caller-created faults. */
  readonly reviewId?: string | null;
  readonly itemId: string | null;
  readonly callIds: readonly string[];
  readonly correlationId: string | null;
  readonly parameter: string | null;
}
/** An immutable fault produced by the SDK. */
export interface NormalizedRealtimeFault extends RealtimeFault {
  /** Whether the same request, unchanged, may succeed on another attempt.
   * True only for capacity_exceeded, unavailable, and response_timeout.
   * Unknown codes return false. The application owns retry timing, limits,
   * and recovery after partial output; this value does not replay a request. */
  readonly retryable: boolean;
}
export class RealtimeAdmissionTimeout extends RimeTimeoutError {}
/** Prism closed the conversation after this many idle seconds. With reason
 * `silence_prompts`, the caller stayed silent through every silence prompt,
 * and `idleTimeoutS` is the silence before each prompt. */
export class RealtimeIdleTimeout extends RimeTimeoutError {
  constructor(
    readonly idleTimeoutS: number,
    readonly reason: "idle_timeout" | "silence_prompts" = "idle_timeout",
  ) {
    super(
      reason === "silence_prompts"
        ? "Realtime caller stayed silent through every silence prompt"
        : `Realtime session idle for ${idleTimeoutS} seconds`,
    );
  }
}
export class RimeRealtimeError extends RimeError {
  readonly fault: NormalizedRealtimeFault;
  constructor(fault: RealtimeFault) {
    const normalized = normalizeFault(fault);
    super(`${normalized.code}: ${normalized.message}`, normalized.requestId);
    this.fault = normalized;
  }
}
export interface InputReady {
  readonly kind: "input.ready";
}
/** The user may have started speaking over a playing reply. Prism sends it
 * before `speech.started` when it may interrupt the reply; it can be a false
 * alarm, so lower playback on it rather than stopping. */
export interface SpeechHint {
  readonly kind: "speech.hint";
  readonly audioStartMs: number;
}
export interface SpeechStarted {
  readonly kind: "speech.started";
  readonly itemId: string;
  readonly audioStartMs: number;
}
/** What ended the user's turn:
 * - `semantic`: Prism judged from the user's speech that they had finished;
 *   `eagerness` sets how readily it does.
 * - `timeout`: the user was silent for `endOfTurnTimeoutMs`, and the timeout
 *   ended the turn before Prism judged that they had finished.
 * - `silence`: Prism's backup turn detection ended the turn at a short pause;
 *   it does not apply `eagerness` or `endOfTurnTimeoutMs`.
 * - `max_duration`: the user spoke for the longest turn Prism takes; what
 *   they say next starts a new turn.
 * - `detector_changed`: Prism switched between its main and backup turn
 *   detection while the user spoke; nothing the user did ended the turn.
 * - `client_commit`: the client's `endTurn` ended the turn. */
export type SpeechEndReason =
  | "semantic"
  | "timeout"
  | "silence"
  | "max_duration"
  | "detector_changed"
  | "client_commit";
export interface SpeechStopped {
  readonly kind: "speech.stopped";
  readonly itemId: string;
  readonly audioEndMs: number;
  /** Null means the server did not publish the field. */
  readonly endReason: SpeechEndReason | "unknown" | null;
  /** Minimum silence in force when the turn ended; absent on older servers.
   * With `eagerness: "auto"` and no configured minimum, Prism adjusts it
   * during the call. */
  readonly endOfTurnMinSilenceMs?: number;
}
export interface InputCommitted {
  readonly kind: "input.committed";
  readonly itemId: string;
}
export interface TranscriptDelta {
  /** Complete current text, including corrections; absent on older servers. */
  readonly transcript?: string;
  readonly kind: "transcript.delta";
  readonly itemId: string;
  readonly delta: string;
}
export interface TranscriptFinal {
  readonly kind: "transcript.final";
  readonly itemId: string;
  readonly text: string;
}
export interface TranscriptFailed<Fault extends RealtimeFault = RealtimeFault> {
  readonly kind: "transcript.failed";
  readonly itemId: string;
  readonly error: Fault;
}
export interface ResponseStarted {
  /** Settings revision published by the server; null when unavailable.
   * Optional on caller-created values for compatibility. */
  readonly settingsRevision?: number | null;
  readonly kind: "response.started";
  readonly response: ResponseRef;
  readonly cause:
    | "speech"
    | "text"
    | "proactive"
    | "tools"
    | "greeting"
    | "silence_prompt"
    | "unknown";
  readonly parent: ResponseRef | null;
  readonly inputItemId: string | null;
  /** Saved nudge instruction; pass this ID to deleteItem to remove it. */
  readonly instructionItemId?: string | null;
  /** The session's labels when the reply began. Prism's `prism_` keys are
   * left out. */
  readonly metadata: Labels;
  /** The user items the reply answers: a spoken reply's committed turns, or
   * a typed turn's item. Empty when the server names none. */
  readonly inputItemIds: readonly string[];
}
export interface MessageStarted {
  readonly kind: "message.started";
  readonly output: OutputRef;
}
export interface TextDelta {
  readonly kind: "text.delta";
  readonly output: OutputRef;
  readonly delta: string;
}
export interface TextDone {
  readonly kind: "text.done";
  readonly output: OutputRef;
  readonly text: string;
}
export interface AudioDelta {
  readonly kind: "audio.delta";
  readonly output: OutputRef;
  readonly audio: {
    readonly data: Uint8Array;
    readonly format: Required<PCMFormat>;
  };
}
export interface AudioDone {
  readonly kind: "audio.done";
  readonly output: OutputRef;
}
export interface ToolCall {
  readonly kind: "tool.call";
  readonly call: ToolCallRef;
  readonly itemId: string;
  readonly name: string;
  readonly arguments: JsonObject;
}
export interface ResponseAbandoned {
  readonly kind: "response.abandoned";
  readonly response: ResponseRef;
}
/** History items excluded from this reply's prompt, not deleted from history. */
export interface ResponseTruncation {
  /** Number of excluded items, not turns. Already hidden items are not counted. */
  readonly itemsLeftOut: number;
  /** Oldest retained item; null when no earlier item was retained. */
  readonly firstKeptItemId: string | null;
}
export interface ResponseUsage {
  readonly inputTokens: number;
  readonly outputTokens: number;
  readonly totalTokens: number;
  readonly contextWindow: number;
}
export interface ResponseEnded {
  /** Settings revision published by the server; null when unavailable.
   * Optional on caller-created values for compatibility. */
  readonly settingsRevision?: number | null;
  /** Null when the server reports no exclusions or the information is unavailable.
   * Optional on caller-created values for compatibility. */
  readonly truncation?: ResponseTruncation | null;
  /** Null when Prism did not count tokens. */
  readonly usage?: ResponseUsage | null;
  readonly kind: "response.ended";
  readonly response: ResponseRef;
  readonly status: "completed" | "cancelled" | "failed" | "unknown";
  readonly reason: string | null;
}
export interface FaultEvent<Fault extends RealtimeFault = RealtimeFault> {
  readonly kind: "error";
  readonly error: Fault;
}
export type InputEvent<Fault extends RealtimeFault = RealtimeFault> =
  | InputReady
  | SpeechHint
  | SpeechStarted
  | SpeechStopped
  | InputCommitted
  | TranscriptDelta
  | TranscriptFinal
  | TranscriptFailed<Fault>;
export type ResponseEvent =
  | ResponseStarted
  | ResponseAbandoned
  | MessageStarted
  | TextDelta
  | TextDone
  | AudioDelta
  | AudioDone
  | ToolCall
  | ResponseEnded;
/** A playback report was recorded. Retained history text can differ from audible
 * text: without a reported transcript, replies with tool calls retain all words. */
export interface ItemTruncated {
  readonly kind: "item.truncated";
  readonly itemId: string;
  readonly contentIndex: number;
  readonly audioEndMs: number;
  /** Null when unavailable, including during generation; empty if no words remain. */
  readonly keptText: string | null;
}
/** The model called `call_expert`. Ask your expert and answer the delegation.
 * The call is in no reply's output and opens no tool round. Prism says the
 * advice itself once it arrives. */
export interface DelegationStarted {
  readonly kind: "delegation.started";
  readonly delegation: DelegationRef;
  /** The reply that made the call. */
  readonly response: ResponseRef;
  /** The expert the model named; null when it named none. */
  readonly expert: string | null;
}
/** How a delegation ended. `failed`: the expert had no advice, or none came
 * within the timeout; Prism then refuses later advice with `conflict`.
 * `cancelled`: you deleted the call while it waited; stop asking your expert,
 * as Prism refuses later advice with `conflict`.
 * `unknown`: a status this SDK does not know. */
export interface DelegationEnded {
  readonly kind: "delegation.ended";
  readonly delegation: DelegationRef;
  readonly status: "completed" | "failed" | "cancelled" | "unknown";
  /** The advice Prism took; null unless `completed`. */
  readonly answer: string | null;
}
export type DelegationEvent = DelegationStarted | DelegationEnded;
export interface SessionEvent<Fault extends RealtimeFault = RealtimeFault> {
  /** Server send time in Unix milliseconds. Absent for old or synthetic events. */
  readonly serverTimeMs?: number;
  readonly sessionId: string;
  readonly eventId: string;
  readonly requestId: string | null;
  readonly payload:
    | InputEvent<Fault>
    | ResponseEvent
    | ItemTruncated
    | FaultEvent<Fault>
    | DelegationEvent;
}
export interface PlaybackInterrupted {
  readonly kind: "interrupted";
  readonly output: OutputRef;
  readonly audioEndMs: number;
  /** The words the caller heard; send only words that have played. Prism
   * keeps them, trimmed, as the reply's text, and ignores them when blank or
   * when `audioEndMs` is 0. */
  readonly audioTranscript?: string;
}
export interface PlaybackFinished {
  readonly kind: "finished";
  readonly response: ResponseRef;
  readonly playedMs?: number | null;
  readonly audibleTailMs?: number | null;
}
export type PlaybackReport = PlaybackInterrupted | PlaybackFinished;
