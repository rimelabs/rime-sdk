import { test } from "node:test";
import assert from "node:assert/strict";
import * as grpc from "@grpc/grpc-js";
import {
  Rime,
  RimeAudioFormatError,
  RimeInputError,
  RimeStreamError,
} from "../dist/index.js";
import { policy } from "../dist/stt/policy.js";
import { Peer } from "./realtime-peer.mjs";
import { RecognitionService } from "./stt-service.mjs";

const MULAW = { sampleRate: 8000, channels: 1, encoding: "mulaw" };
const PCMU_ECHO = {
  input_audio_format: "audio/PCMU",
  output_audio_format: "audio/PCMU",
};

/** Opens a session against a peer that confirms `confirmed` in its view, as
 * Prism echoes the formats it accepted. */
async function connect(t, options = {}, confirmed = {}) {
  const peer = await new Peer().start();
  peer.sessionFields = confirmed;
  const client = new Rime({ apiKey: "test" });
  t.after(async () => {
    await client.close();
    await peer.close();
  });
  const session = await client.realtime.connect({
    endpoint: peer.endpoint,
    timeouts: { requestS: 0.4, readyS: 0.5, connectS: 1 },
    ...options,
  });
  return { peer, client, session };
}
function appends(peer) {
  return peer.requests
    .filter((event) => event.type === "input_audio_buffer.append")
    .map((event) => Buffer.from(event.audio, "base64"));
}
/** Every byte value in order, so a reordered or changed byte shows. */
function bytes(length) {
  return Buffer.from(Array.from({ length }, (_, index) => (index * 7) % 256));
}
/** Starts a reply with one message and returns where its audio goes. */
async function message(session, peer) {
  peer.emit("prism.typed_input.ready");
  const sent = session.sendText("hello");
  peer.accepted(await peer.next("response.create"));
  const ref = await sent;
  peer.message();
  return {
    response_id: ref.responseId,
    item_id: "message-1",
    output_index: 0,
    content_index: 0,
  };
}
async function payload(events, kind) {
  for (;;) {
    const item = await events.next();
    assert.equal(item.done, false, `Missing ${kind}`);
    if (item.value.payload.kind === kind) return item.value.payload;
  }
}

test("a mu-law session asks for audio/PCMU both ways and reads it back", async (t) => {
  const { peer, session } = await connect(
    t,
    { audioFormat: "mulaw" },
    PCMU_ECHO,
  );
  assert.equal(peer.settings.input_audio_format, "audio/PCMU");
  assert.equal(peer.settings.output_audio_format, "audio/PCMU");
  assert.equal(session.info.inputAudioFormat, "mulaw");
  assert.equal(session.info.outputAudioFormat, "mulaw");
});

test("a PCM16 session sends the same settings as before", async (t) => {
  for (const options of [{}, { audioFormat: "pcm16" }]) {
    const { peer, session } = await connect(t, options);
    assert.equal(peer.settings.input_audio_format, "pcm16");
    // Prism releases before mu-law refuse a field they do not declare.
    assert.equal("output_audio_format" in peer.settings, false);
    assert.equal(session.info.inputAudioFormat, "pcm16");
    assert.equal(session.info.outputAudioFormat, "pcm16");
  }
});

test("a server that leaves out output_audio_format reads as pcm16", async (t) => {
  const { session } = await connect(t, {}, { input_audio_format: "pcm16" });
  assert.equal(session.info.inputAudioFormat, "pcm16");
  assert.equal(session.info.outputAudioFormat, "pcm16");
});

test("an unknown audioFormat fails before connecting", async (t) => {
  const peer = await new Peer().start();
  const client = new Rime({ apiKey: "test" });
  t.after(async () => {
    await client.close();
    await peer.close();
  });
  for (const audioFormat of ["audio/PCMU", "g711_ulaw", "toString", null, 1])
    await assert.rejects(
      client.realtime.connect({ endpoint: peer.endpoint, audioFormat }),
      RimeInputError,
    );
  assert.equal(peer.sockets.length, 0);
});

test("mu-law chunks reach Prism unchanged in 40 ms appends", async (t) => {
  const { peer, session } = await connect(
    t,
    { audioFormat: "mulaw" },
    PCMU_ECHO,
  );
  const input = bytes(800);
  await session.sendAudio({ data: input, format: MULAW });
  // An odd tail is a whole mu-law sample.
  const tail = bytes(3);
  await session.sendAudio({ data: tail, format: MULAW });
  for (let i = 0; i < 4; i++) await peer.next("input_audio_buffer.append");
  const sent = appends(peer);
  assert.deepEqual(
    sent.map((part) => part.length),
    [320, 320, 160, 3],
  );
  assert.deepEqual(Buffer.concat(sent), Buffer.concat([input, tail]));
});

test("mu-law replies arrive unchanged as 8 kHz mono mu-law", async (t) => {
  const { peer, session } = await connect(
    t,
    { audioFormat: "mulaw" },
    PCMU_ECHO,
  );
  const events = session.events;
  const coordinates = await message(session, peer);
  for (const length of [1, 320, 161]) {
    const data = bytes(length);
    peer.emit("response.audio.delta", {
      ...coordinates,
      delta: data.toString("base64"),
    });
    const audio = (await payload(events, "audio.delta")).audio;
    assert.deepEqual(Buffer.from(audio.data), data);
    assert.deepEqual(audio.format, MULAW);
  }
});

test("PCM16 replies stay 24 kHz and an odd byte count still fails", async (t) => {
  const { peer, session } = await connect(t);
  const events = session.events;
  const coordinates = await message(session, peer);
  const data = bytes(4);
  peer.emit("response.audio.delta", {
    ...coordinates,
    delta: data.toString("base64"),
  });
  const audio = (await payload(events, "audio.delta")).audio;
  assert.deepEqual(Buffer.from(audio.data), data);
  assert.deepEqual(audio.format, {
    sampleRate: 24000,
    channels: 1,
    encoding: "pcm_s16le",
  });
  peer.emit("response.audio.delta", {
    ...coordinates,
    delta: bytes(3).toString("base64"),
  });
  await assert.rejects(payload(events, "audio.delta"), RimeStreamError);
});

test("a chunk in the other format is refused before anything is sent", async (t) => {
  const pcm16Chunk = { data: bytes(640) };
  const mulawChunk = { data: bytes(320), format: MULAW };
  for (const [audioFormat, refused, accepted] of [
    ["mulaw", pcm16Chunk, mulawChunk],
    ["pcm16", mulawChunk, pcm16Chunk],
  ]) {
    const confirmed = audioFormat === "mulaw" ? PCMU_ECHO : {};
    const { peer, session } = await connect(t, { audioFormat }, confirmed);
    await assert.rejects(session.sendAudio(refused), RimeAudioFormatError);
    // Socket writes keep order, so a refused chunk sent anyway would come first.
    await session.sendAudio(accepted);
    await peer.next("input_audio_buffer.append");
    assert.equal(appends(peer).length, 1);
    if (audioFormat === "mulaw")
      assert.deepEqual(appends(peer)[0], mulawChunk.data);
  }
});

test("mu-law audio must be 8 kHz mono", async (t) => {
  const { peer, session } = await connect(
    t,
    { audioFormat: "mulaw" },
    PCMU_ECHO,
  );
  for (const format of [
    { encoding: "mulaw" },
    { sampleRate: 16000, encoding: "mulaw" },
    { sampleRate: 24000, channels: 1, encoding: "mulaw" },
    { sampleRate: 8000, channels: 2, encoding: "mulaw" },
    { sampleRate: 8000, encoding: "alaw" },
  ])
    await assert.rejects(
      session.sendAudio({ data: bytes(320), format }),
      RimeAudioFormatError,
    );
  await session.sendAudio({ data: bytes(2), format: MULAW });
  await peer.next("input_audio_buffer.append");
  assert.equal(appends(peer).length, 1);
});

test("speech-to-text refuses mu-law before it connects", async (t) => {
  const service = await new RecognitionService().start();
  t.after(() => service.close());
  const before = { ...policy };
  Object.assign(policy, { target: service.target });
  t.after(() => Object.assign(policy, before));
  t.mock.method(grpc.credentials, "createSsl", () =>
    grpc.credentials.createInsecure(),
  );
  const client = new Rime({ apiKey: "test-key" });
  t.after(() => client.close());
  async function* source() {
    yield bytes(320);
  }
  // Mu-law at another rate gets the same answer, not mu-law's own rule, which
  // would point to a format speech-to-text then refuses.
  for (const inputFormat of [MULAW, { encoding: "mulaw" }])
    assert.throws(
      () => client.stt.stream(source(), { language: "en", inputFormat }),
      (error) =>
        error instanceof RimeAudioFormatError &&
        error.message === "Speech-to-text takes PCM16 audio only",
    );
  assert.equal(service.calls.length, 0);
});
