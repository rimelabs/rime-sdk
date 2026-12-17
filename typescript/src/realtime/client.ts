import { Credentials } from "../auth.js";
import { abortable } from "../cancellation.js";
import {
  RimeCancelledError,
  RimeInputError,
  RimeUnavailableError,
} from "../errors.js";
import { cancellation, scope } from "./async.js";
import { RealtimeSession } from "./session.js";
import { RealtimeConnection } from "./transport.js";
import type { RealtimeConnectOptions, RealtimeTimeouts } from "./types.js";
import {
  addedLineSetting,
  contextTermsSetting,
  customLexiconSetting,
  delegationSettings,
  toolSettings,
  turnSettings,
  reasoningSettings,
  speechSpeed,
  reviewSettings,
  greetingSettings,
  silencePromptSettings,
} from "./settings.js";
import { responseMetadata, truncationSettings } from "./protocol.js";
import { audioSettings, sessionAudio } from "./audio.js";
import type { SessionSettings, TurnSettings } from "./protocol.js";

const DEFAULT_ENDPOINT = "wss://prism.api.rime.ai/v1/realtime";

function endpoint(value: string): string {
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    throw new RimeInputError(
      "endpoint must be a full ws:// or wss:// URL ending in /v1/realtime",
    );
  }
  if (
    !["ws:", "wss:"].includes(url.protocol) ||
    !url.hostname ||
    url.username ||
    url.password ||
    url.hash ||
    url.pathname.replace(/\/+$/, "") !== "/v1/realtime"
  )
    throw new RimeInputError(
      "endpoint must be a full ws:// or wss:// URL ending in /v1/realtime",
    );
  if (
    url.protocol === "ws:" &&
    !["localhost", "127.0.0.1", "[::1]"].includes(url.hostname)
  )
    throw new RimeInputError(
      "Use wss:// outside localhost to protect credentials",
    );
  return url.href;
}

function timeouts(options: RealtimeTimeouts = {}): Required<RealtimeTimeouts> {
  const result = {
    connectS: options.connectS ?? 10,
    readyS: options.readyS ?? 30,
    requestS: options.requestS ?? 10,
  };
  if (
    Object.values(result).some(
      (value) =>
        typeof value !== "number" || !Number.isFinite(value) || value <= 0,
    )
  )
    throw new RimeInputError("Timeouts must be finite and positive");
  return result;
}

export class Realtime {
  private readonly sessions = new Set<RealtimeSession>();
  private readonly opening = new Map<
    AbortController,
    Promise<RealtimeSession>
  >();
  constructor(
    private readonly credentials: Credentials,
    private readonly checkOpen: () => void,
  ) {}

  async connect(
    options: RealtimeConnectOptions = {},
  ): Promise<RealtimeSession> {
    this.checkOpen();
    const address = endpoint(
      options.endpoint === undefined ? DEFAULT_ENDPOINT : options.endpoint,
    );
    const limits = timeouts(options.timeouts);
    if ((options.model ?? "prism") !== "prism")
      throw new RimeInputError("The realtime model must be prism");
    if (
      options.interruptOnSpeech !== undefined &&
      typeof options.interruptOnSpeech !== "boolean"
    )
      throw new RimeInputError("interruptOnSpeech must be a boolean");
    const detection: TurnSettings = {
      interrupt_response: options.interruptOnSpeech ?? true,
    };
    const audio = sessionAudio(options.audioFormat);
    const settings: SessionSettings = {
      modalities: ["text", "audio"],
      ...audioSettings(audio),
      turn_detection: detection,
      tools: toolSettings(options.tools ?? []),
    };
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
    if (options.truncation !== undefined)
      settings.truncation = truncationSettings(options.truncation);
    if (options.speed !== undefined)
      settings.speed = speechSpeed(options.speed);
    if (options.reasoningEffort !== undefined)
      settings.reasoning = reasoningSettings(options.reasoningEffort);
    if (options.review !== undefined)
      settings.prism_review = reviewSettings(options.review);
    if (options.greeting !== undefined)
      settings.greeting = greetingSettings(options.greeting);
    if (options.silencePrompts !== undefined)
      settings.silence_prompts = silencePromptSettings(options.silencePrompts);
    if (options.delegation !== undefined)
      settings.delegation = delegationSettings(options.delegation);
    if (options.turnDetection !== undefined)
      Object.assign(detection, turnSettings(options.turnDetection, true));
    if (
      options.clientEndsTurns !== undefined &&
      typeof options.clientEndsTurns !== "boolean"
    )
      throw new RimeInputError("clientEndsTurns must be a boolean");
    if (options.clientEndsTurns) {
      if (
        options.turnDetection !== undefined ||
        options.interruptOnSpeech === false
      )
        throw new RimeInputError(
          "Turn settings do not apply with clientEndsTurns",
        );
      settings.turn_detection = null;
    }
    if (options.responseMetadata != null)
      settings.prism_response_metadata = responseMetadata(
        options.responseMetadata,
      );
    const requestId = options.requestId ?? undefined;
    if (
      requestId !== undefined &&
      (typeof requestId !== "string" ||
        !requestId.trim() ||
        !/^[\x20-\x7e]+$/.test(requestId))
    )
      throw new RimeInputError("requestId must be nonblank printable ASCII");
    for (const name of ["voice", "language", "instructions"] as const) {
      const value = options[name];
      if (value !== undefined && value !== null) {
        if (typeof value !== "string" || !value.trim())
          throw new RimeInputError(`${name} must be nonblank`);
        settings[name] = value;
      }
    }
    const owner = new AbortController();
    const caller = cancellation(options.signal);
    const openingScope = scope([caller.signal, owner.signal]);
    const task = (async () => {
      let session: RealtimeSession | undefined;
      try {
        openingScope.signal.throwIfAborted();
        let socket: RealtimeConnection;
        try {
          socket = new RealtimeConnection(
            address,
            this.credentials.realtimeAuthorization(),
            requestId,
          );
        } catch {
          throw new RimeUnavailableError("Realtime handshake failed");
        }
        session = new RealtimeSession(
          socket,
          limits,
          () => this.sessions.delete(session!),
          audio,
          options.review,
        );
        this.sessions.add(session);
        await abortable(
          session.initialize(settings, openingScope.signal),
          openingScope.signal,
        );
        openingScope.signal.throwIfAborted();
        this.checkOpen();
        return session;
      } catch (error) {
        await session?.close();
        throw error;
      }
    })();
    this.opening.set(owner, task);
    try {
      return await task;
    } finally {
      this.opening.delete(owner);
      openingScope.dispose();
      caller.dispose();
    }
  }

  async close(): Promise<void> {
    for (const controller of this.opening.keys())
      controller.abort(new RimeCancelledError("Client closed"));
    await Promise.allSettled(this.opening.values());
    await Promise.all([...this.sessions].map((session) => session.close()));
  }
}
