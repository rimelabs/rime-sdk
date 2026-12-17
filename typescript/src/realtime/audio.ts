import { RimeAudioFormatError, RimeInputError } from "../errors.js";
import { SAMPLE_BYTES, resolvePCMFormat } from "../pcm.js";
import type { AudioChunk, PCMFormat, RealtimeAudioFormat } from "./types.js";
import type { SessionSettings } from "./protocol.js";

export function formatOf(chunk: AudioChunk): Required<PCMFormat> {
  const format = resolvePCMFormat(chunk.format);
  if (
    !(chunk.data instanceof Uint8Array) ||
    chunk.data.length % (SAMPLE_BYTES[format.encoding] * format.channels)
  )
    throw new RimeAudioFormatError(
      "Audio must contain complete frames as Uint8Array",
    );
  if (chunk.data.length > 192000)
    throw new RimeAudioFormatError(
      "Send audio in chunks of at most 192000 bytes",
    );
  return format;
}

/** What a session's audio format decides, both ways. */
export interface SessionAudio {
  readonly name: RealtimeAudioFormat;
  /** The format's name in Prism's session settings and view. */
  readonly wireName: "pcm16" | "audio/PCMU";
  /** The encoding `sendAudio` takes. The SDK converts PCM16 to the 16 kHz
   * mono Prism takes; mu-law is already Prism's 8 kHz mono and goes as is. */
  readonly inputEncoding: Required<PCMFormat>["encoding"];
  /** Each `input_audio_buffer.append` carries 40 ms of what Prism takes. */
  readonly appendBytes: number;
  /** The format of every `audio.delta` chunk. */
  readonly output: Required<PCMFormat>;
}

const SESSION_AUDIO: Readonly<Record<RealtimeAudioFormat, SessionAudio>> =
  Object.freeze({
    pcm16: Object.freeze({
      name: "pcm16",
      wireName: "pcm16",
      inputEncoding: "pcm_s16le",
      appendBytes: 1280,
      output: Object.freeze({
        sampleRate: 24000,
        channels: 1,
        encoding: "pcm_s16le",
      }),
    }),
    mulaw: Object.freeze({
      name: "mulaw",
      wireName: "audio/PCMU",
      inputEncoding: "mulaw",
      appendBytes: 320,
      output: Object.freeze({
        sampleRate: 8000,
        channels: 1,
        encoding: "mulaw",
      }),
    }),
  });

/** The session audio a connect option asks for; omitted means `pcm16`. */
export function sessionAudio(value: unknown = "pcm16"): SessionAudio {
  if (typeof value !== "string" || !Object.hasOwn(SESSION_AUDIO, value))
    throw new RimeInputError("audioFormat must be pcm16 or mulaw");
  return SESSION_AUDIO[value as RealtimeAudioFormat];
}

/** The `session.update` fields that ask Prism for `audio`. PCM16 sends only
 * the input format, as before mu-law: Prism releases without mu-law refuse
 * `output_audio_format`. */
export function audioSettings(
  audio: SessionAudio,
): Pick<SessionSettings, "input_audio_format" | "output_audio_format"> {
  if (audio.name === "pcm16") return { input_audio_format: audio.wireName };
  return {
    input_audio_format: audio.wireName,
    output_audio_format: audio.wireName,
  };
}

/** The format Prism names `wireName` in its session view. `audio/L16` is
 * Prism's other name for `pcm16`. Undefined for a name the SDK cannot play. */
export function namedAudioFormat(
  wireName: string,
): RealtimeAudioFormat | undefined {
  if (wireName === "audio/L16") return "pcm16";
  return Object.values(SESSION_AUDIO).find(
    (audio) => audio.wireName === wireName,
  )?.name;
}
