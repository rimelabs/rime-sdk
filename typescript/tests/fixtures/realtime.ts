import {
  Rime,
  RimeRealtimeError,
  type RealtimeFault,
  type TranscriptFailed,
  type FaultEvent,
  type InputEvent,
  type ConversationOptions,
  type RealtimeConnectOptions,
  type RealtimeSession,
  type ResponseRef,
  type ToolDefinition,
  type PrismFiller,
  type AddedLineSetting,
  type AddedLineSettingInfo,
  type RealtimeAudioFormat,
  type PCMFormat,
  type AudioChunk,
  type PlaybackReport,
  type SessionEvent,
  type ItemTruncated,
  type ResponseTruncation,
  type ResponseEnded,
  type TurnDetection,
  type TurnDetectionInfo,
  type ClientDelegation,
  type DelegationFiller,
  type DelegationRef,
  type DelegationEvent,
} from "../../dist/index.js";

const previousFault: RealtimeFault = {
  code: "unavailable",
  message: "Service unavailable",
  scope: "response",
  requestId: "request-1",
  responseId: "response-1",
  itemId: null,
  callIds: [],
  correlationId: null,
  parameter: null,
};
const constructedError = new RimeRealtimeError(previousFault);
const retryable: boolean = constructedError.fault.retryable;
void retryable;
// @ts-expect-error Retry classification is read-only.
constructedError.fault.retryable = false;
new RimeRealtimeError({ ...previousFault, retryable: false });

const previousTranscript: TranscriptFailed = {
  kind: "transcript.failed",
  itemId: "item-1",
  error: previousFault,
};
const previousError: FaultEvent = { kind: "error", error: previousFault };
const previousInput: InputEvent = previousTranscript;
const previousEvents: SessionEvent[] = [previousTranscript, previousError].map(
  (payload) => ({
    sessionId: "session-1",
    eventId: "event-1",
    requestId: null,
    payload,
  }),
);
void [previousInput, previousEvents];

const onEvent: NonNullable<ConversationOptions["onEvent"]> = (event) => {
  const payload = event.payload;
  if (payload.kind === "response.ended" && payload.truncation) {
    const summary: ResponseTruncation = payload.truncation;
    const first: string | null = summary.firstKeptItemId;
    void first;
    // @ts-expect-error Response truncation is read-only.
    summary.itemsLeftOut = 1;
  }
  if (payload.kind === "item.truncated") {
    const cut: ItemTruncated = payload;
    const text: string | null = cut.keptText;
    void text;
    // @ts-expect-error Retained text is read-only.
    cut.keptText = "changed";
  }
  if (payload.kind === "error" || payload.kind === "transcript.failed") {
    const retryable: boolean = payload.error.retryable;
    void retryable;
  }
};
// Existing callbacks can continue to accept the general event type.
const previousCallback: typeof onEvent = (event: SessionEvent) => {
  void event;
};
void [onEvent, previousCallback];

// Existing caller-created response events can omit the optional summary.
const previousEnded: ResponseEnded = {
  kind: "response.ended",
  response: { sessionId: "session-1", responseId: "reply-1" },
  status: "completed",
  reason: null,
};
void previousEnded;

const tool: ToolDefinition = { name: "lookup", parameters: { type: "object" } };
const fillers: PrismFiller[] = [
  { type: "none" },
  { type: "text", text: "One moment." },
  { type: "auto" },
  { type: "auto", instructions: "Say you are checking." },
  { type: "none", text: undefined, instructions: undefined },
  { type: "text", text: "Hi", instructions: undefined },
  { type: "auto", text: undefined, instructions: undefined },
  // @ts-expect-error Fixed filler requires text.
  { type: "text" },
  // @ts-expect-error Silent filler does not accept text.
  { type: "none", text: "Hi" },
  // @ts-expect-error Auto filler does not accept fixed text.
  { type: "auto", text: "Hi" },
  // @ts-expect-error Filler modes form a closed set.
  { type: "future" },
];
const configuredTools: ToolDefinition[] = fillers.map((prismFiller) => ({
  ...tool,
  prismFiller,
}));
void configuredTools;
const addedLines: AddedLineSetting[] = [
  { type: "auto" },
  { type: "text", text: "Sorry, go ahead." },
  { type: "none" },
  // @ts-expect-error A text line requires text.
  { type: "text" },
  // @ts-expect-error Only a text line takes text.
  { type: "none", text: "Hmm." },
  // @ts-expect-error Added lines take no instructions.
  { type: "auto", instructions: "Apologize." },
  // @ts-expect-error Added line types form a closed set.
  { type: "future" },
];
void addedLines;
const confirmedLines: AddedLineSettingInfo[] = [
  ...addedLines,
  { type: "unknown" },
];
void confirmedLines;
const audioFormats: RealtimeAudioFormat[] = [
  "pcm16",
  "mulaw",
  // @ts-expect-error Session audio formats form a closed set.
  "audio/PCMU",
];
void audioFormats;
const mulaw: PCMFormat = { sampleRate: 8000, channels: 1, encoding: "mulaw" };
// @ts-expect-error Encodings form a closed set.
const alaw: PCMFormat = { sampleRate: 8000, encoding: "alaw" };
void alaw;
const options: RealtimeConnectOptions = {
  bargeInOpener: { type: "text", text: "Sorry, go ahead." },
  audioFormat: "mulaw",
  tools: [tool],
  timeouts: { readyS: 10 },
  turnDetection: { eagerness: "low", endOfTurnTimeoutMs: 2000 },
};
async function useSession(session: RealtimeSession) {
  const timing: TurnDetectionInfo = session.info.turnDetection;
  void timing;
  const opener = (await session.update({ emptyReply: { type: "none" } }))
    .bargeInOpener;
  if (opener?.type === "text") {
    const line: string = opener.text;
    void line;
  }
  // A confirmed line goes back once it is known to be one the SDK can send.
  if (opener?.type !== "unknown")
    await session.update({ bargeInOpener: opener });
  // @ts-expect-error Session info's unknown type cannot be sent.
  await session.update({ bargeInOpener: { type: "unknown" } });
  const heard: RealtimeAudioFormat | undefined = session.info.inputAudioFormat;
  const said: RealtimeAudioFormat | undefined = session.info.outputAudioFormat;
  void [heard, said];
  await session.sendAudio({ data: new Uint8Array(320), format: mulaw });
  const ref: ResponseRef = await session.sendText("Hello");
  const input: AudioChunk = { data: new Uint8Array(2) };
  await session.sendAudio(input);
  const report: PlaybackReport = {
    kind: "finished",
    response: ref,
    playedMs: 0,
  };
  await session.reportPlayback(report);
  for await (const event of session.events) {
    const envelope: SessionEvent = event;
    void envelope;
    const payload = event.payload;
    if (payload.kind === "error" || payload.kind === "transcript.failed") {
      const retryable: boolean = payload.error.retryable;
      void retryable;
      // @ts-expect-error Retry classification is read-only.
      payload.error.retryable = true;
    }
    if (payload.kind === "audio.delta") {
      const rate: 8000 | 16000 | 24000 | 48000 =
        payload.audio.format.sampleRate;
      const encoding: "pcm_s16le" | "mulaw" = payload.audio.format.encoding;
      void [rate, encoding];
    }
    if (payload.kind === "tool.call") {
      await session.submitToolResult(
        payload.call,
        JSON.stringify({ ok: true }),
      );
      await session.continueReply(payload.call);
    }
    if (payload.kind === "delegation.started") {
      const delegation: DelegationRef = payload.delegation;
      const expert: string | null = payload.expert;
      void expert;
      await session.answerDelegation(
        delegation,
        JSON.stringify({ answer: "Ask for the order number." }),
      );
      // @ts-expect-error A delegation is not a tool call.
      await session.continueReply(payload.delegation);
    }
    if (payload.kind === "delegation.ended") {
      const ended: DelegationEvent = payload;
      const status: "completed" | "failed" | "cancelled" | "unknown" =
        payload.status;
      const answer: string | null = payload.answer;
      void [ended, status, answer];
    }
    // @ts-expect-error Not every event contains audio.
    void payload.audio;
  }
  // @ts-expect-error No manual commit or raw wire operations are exposed.
  await session.commitAudio();
  await session.sendAudio({
    data: new Uint8Array(),
    // @ts-expect-error Input formats are restricted.
    format: { sampleRate: 44100 },
  });
  // @ts-expect-error Playback interruption needs output identity and duration.
  await session.reportPlayback({ kind: "interrupted", response: ref });
}
const client = new Rime({ apiKey: "test" });
const connected: Promise<RealtimeSession> = client.realtime.connect(options);
void connected;
void useSession;
client.realtime.connect({});
client.realtime.connect();
const invalidTiming: TurnDetection = {
  // @ts-expect-error Eagerness is a closed set of input values.
  eagerness: "future",
};
void invalidTiming;

// Internal request descriptors must retain their specific result types.
import {
  requests,
  type Acknowledgment,
  type SessionPatch,
  type SessionSettings,
} from "../../dist/realtime/protocol.js";
const truncationSettings: SessionSettings["truncation"][] = [
  "auto",
  "disabled",
  { type: "retention_ratio", retention_ratio: 0.9 },
  // @ts-expect-error Unsupported truncation strings cannot be sent.
  "future",
  // @ts-expect-error Ratio objects must use the known wire discriminator.
  { type: "future", retention_ratio: 0.9 },
];
const invalidTruncationPatch: SessionPatch = {
  // @ts-expect-error Partial updates use the same closed wire type.
  truncation: "future",
};
void [truncationSettings, invalidTruncationPatch];
function checkAcknowledgmentTypes(ack: Acknowledgment) {
  const created: ResponseRef = requests.create.result(ack).response;
  const item: string = requests.item.result(ack).itemId;
  const call: string = requests.toolResult.result(ack).callId;
  const voice: string = requests.update.result(ack).session.voice;
  // @ts-expect-error A response acknowledgment cannot return a session view.
  requests.create.result(ack).session;
  const maybeItemId: string | null = requests.toolResult.result(ack).itemId;
  // @ts-expect-error Older tool result acknowledgments can omit an item ID.
  const requiredItemId: string = requests.toolResult.result(ack).itemId;
  void [maybeItemId, requiredItemId];
  void [created, item, call, voice];
}
void checkAcknowledgmentTypes;

// Additive fields preserve caller-created older views and events.
const prismOptions: RealtimeConnectOptions = {
  speed: 1.1,
  turnDetection: {
    interruptMinWords: 2,
    interruptPhrases: [],
    acknowledgmentPhrases: ["yes"],
    endOfTurnMinSilenceMs: 800,
  },
  review: {
    onTimeout: { action: "say", text: "One moment." },
    callback: async (request, signal) => {
      signal.throwIfAborted();
      const responseId: string = request.responseId;
      void responseId;
      return request.index === 0
        ? { action: "allow" }
        : { action: "replace", text: "Approved text" };
    },
  },
};
void prismOptions;
// Client delegation: every setting is optional, and the confirmed view always
// carries its timeout.
const delegationFillers: DelegationFiller[] = [
  { type: "default" },
  { type: "text", text: "One moment." },
  { type: "none" },
  // @ts-expect-error A text filler requires text.
  { type: "text" },
  // @ts-expect-error Only a text filler takes text.
  { type: "none", text: "Hi" },
  // @ts-expect-error Delegation has no auto filler.
  { type: "auto" },
];
const delegations: ClientDelegation[] = delegationFillers.map((filler) => ({
  timeoutMs: 60000,
  filler,
}));
const delegating: RealtimeConnectOptions = { delegation: delegations[0] };
void [delegating, client.realtime.connect({ delegation: {} })];
client.realtime.connect({ delegation: { type: "client", timeoutMs: 60000 } });
// @ts-expect-error Delegation kinds form a closed set.
client.realtime.connect({ delegation: { type: "other" } });
async function useDelegation(session: RealtimeSession) {
  const info = await session.update({ delegation: { timeoutMs: 30000 } });
  if (info.delegation?.type === "client") {
    const timeoutMs: number = info.delegation.timeoutMs;
    const filler: DelegationFiller | undefined = info.delegation.filler;
    void [timeoutMs, filler];
  }
}
void useDelegation;

const badReview: RealtimeConnectOptions = {
  review: {
    // @ts-expect-error A replacement requires text.
    callback: async () => ({ action: "replace" }),
  },
};
void badReview;
