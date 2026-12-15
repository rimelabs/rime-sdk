import { test as nativeTest } from "node:test";
import assert from "node:assert/strict";
import { setTimeout as sleep } from "node:timers/promises";
import {
  Rime,
  RimeInputError,
  RimeRealtimeError,
  RealtimeIdleTimeout,
  runConversation,
} from "../dist/index.js";
import { Peer } from "./realtime-peer.mjs";

const test = (name, body) => nativeTest(name, { timeout: 5000 }, body);

const prompts = {
  afterMs: 15000,
  prompts: [
    { instruction: "Ask if the caller is still there." },
    { text: "I'll end the call now. Goodbye." },
  ],
  then: "end",
};
const wirePrompts = {
  after_ms: 15000,
  prompts: [
    { instruction: "Ask if the caller is still there." },
    { text: "I'll end the call now. Goodbye." },
  ],
  then: "end",
};

async function setup(t, options = {}, fields = {}) {
  const peer = await new Peer().start();
  peer.sessionFields = fields;
  const client = new Rime({ apiKey: "test" });
  t.after(async () => {
    await client.close();
    await peer.close();
  });
  const session = await client.realtime.connect({
    endpoint: peer.endpoint,
    timeouts: { requestS: 1, readyS: 1 },
    ...options,
  });
  return { session, peer, client };
}

test("greeting and silence prompts are omitted unless set", async (t) => {
  const { session, peer } = await setup(t);
  for (const key of ["greeting", "silence_prompts"])
    assert.equal(key in peer.settings, false);
  for (const key of ["greeting", "silencePrompts"])
    assert.equal(key in session.info, false);
});

test("connect sends the greeting and silence prompts as given", async (t) => {
  const { session, peer } = await setup(
    t,
    {
      greeting: { text: "This call is recorded.", interruptible: false },
      silencePrompts: prompts,
    },
    {
      greeting: { text: "This call is recorded.", interruptible: false },
      silence_prompts: wirePrompts,
    },
  );
  assert.deepEqual(peer.settings.greeting, {
    text: "This call is recorded.",
    interruptible: false,
  });
  assert.deepEqual(peer.settings.silence_prompts, wirePrompts);
  assert.deepEqual(peer.invalid, []);
  assert.deepEqual(session.info.greeting, {
    text: "This call is recorded.",
    interruptible: false,
  });
  assert.deepEqual(session.info.silencePrompts, prompts);
});

for (const [interruptible, then] of [
  [undefined, undefined],
  [true, "wait"],
  [false, "end"],
]) {
  test(`interruptible ${interruptible} and then ${then} are sent only when set`, async (t) => {
    const unset = interruptible === undefined;
    const { session, peer } = await setup(
      t,
      {
        greeting: { instruction: "Greet the caller.", interruptible },
        silencePrompts: { afterMs: 5000, prompts: [{ text: "Hello?" }], then },
      },
      // Prism confirms both with its defaults filled in.
      {
        greeting: {
          instruction: "Greet the caller.",
          interruptible: unset ? true : interruptible,
        },
        silence_prompts: {
          after_ms: 5000,
          prompts: [{ text: "Hello?" }],
          then: unset ? "wait" : then,
        },
      },
    );
    assert.deepEqual(peer.settings.greeting, {
      instruction: "Greet the caller.",
      ...(unset ? {} : { interruptible }),
    });
    assert.deepEqual(peer.settings.silence_prompts, {
      after_ms: 5000,
      prompts: [{ text: "Hello?" }],
      ...(unset ? {} : { then }),
    });
    assert.deepEqual(peer.invalid, []);
    assert.deepEqual(session.info.greeting, {
      instruction: "Greet the caller.",
      interruptible: unset ? true : interruptible,
    });
    assert.deepEqual(session.info.silencePrompts, {
      afterMs: 5000,
      prompts: [{ text: "Hello?" }],
      then: unset ? "wait" : then,
    });
  });
}

test("update replaces the silence prompts and off sends null", async (t) => {
  const { session, peer } = await setup(
    t,
    { silencePrompts: prompts },
    { silence_prompts: wirePrompts },
  );
  peer.autoInitialize = false;
  const replacing = session.update({
    silencePrompts: { afterMs: 30000, prompts: [{ text: "Still there?" }] },
  });
  const replace = await peer.next("session.update");
  assert.deepEqual(replace.session, {
    silence_prompts: {
      after_ms: 30000,
      prompts: [{ text: "Still there?" }],
    },
  });
  // Prism confirms the prompts with its default then filled in.
  peer.emit("session.updated", {
    prism_request_event_id: replace.event_id,
    session: {
      id: "session-1",
      silence_prompts: {
        after_ms: 30000,
        prompts: [{ text: "Still there?" }],
        then: "wait",
      },
    },
  });
  assert.deepEqual((await replacing).silencePrompts, {
    afterMs: 30000,
    prompts: [{ text: "Still there?" }],
    then: "wait",
  });
  const stopping = session.update({ silencePrompts: "off" });
  const stop = await peer.next("session.update");
  assert.deepEqual(stop.session, { silence_prompts: null });
  peer.emit("session.updated", {
    prism_request_event_id: stop.event_id,
    session: { id: "session-1" },
  });
  assert.equal("silencePrompts" in (await stopping), false);
  assert.deepEqual(peer.invalid, []);
});

test("invalid greeting and silence prompts fail before sending", async (t) => {
  const { session, peer, client } = await setup(t);
  const line = { text: "Hello?" };
  for (const greeting of [
    null,
    "Hello",
    {},
    { interruptible: false },
    { text: "Hi.", instruction: "Greet the caller." },
    { text: 1 },
    { instruction: null },
    { text: "\uD800" },
    { text: "Hi.", interruptible: "no" },
    { text: "Hi.", waitForCallerMs: 3000 },
  ])
    await assert.rejects(
      client.realtime.connect({ endpoint: peer.endpoint, greeting }),
      RimeInputError,
    );
  const invalidPrompts = [
    null,
    { afterMs: 15000.5, prompts: [line] },
    { afterMs: "15000", prompts: [line] },
    { prompts: [line] },
    { afterMs: 15000 },
    { afterMs: 15000, prompts: line },
    { afterMs: 15000, prompts: ["Hello?"] },
    { afterMs: 15000, prompts: [{ text: "Hi.", instruction: "Ask." }] },
    { afterMs: 15000, prompts: [{ text: "Hi.", interruptible: false }] },
    { afterMs: 15000, prompts: [line], then: 1 },
    // A hole in a sparse array is no line, though map() would skip it.
    { afterMs: 15000, prompts: new Array(1) },
  ];
  for (const silencePrompts of invalidPrompts)
    await assert.rejects(
      client.realtime.connect({ endpoint: peer.endpoint, silencePrompts }),
      RimeInputError,
    );
  for (const silencePrompts of [...invalidPrompts, "on"])
    await assert.rejects(session.update({ silencePrompts }), RimeInputError);
  assert.equal(peer.requests.length, 1);
});

for (const [afterMs, count, then] of [
  [1000, 1, "wait"],
  [90000, 1, "wait"],
  [15000, 0, "wait"],
  [15000, 6, "wait"],
  [15000, 1, "hang_up"],
])
  test(`Prism owns the limits: afterMs ${afterMs}, ${count} prompts, then ${then}`, async (t) => {
    const { session, peer } = await setup(t);
    peer.autoInitialize = false;
    const line = { text: "Hello?" };
    const updating = session.update({
      silencePrompts: { afterMs, prompts: Array(count).fill(line), then },
    });
    const request = await peer.next("session.update");
    assert.deepEqual(request.session, {
      silence_prompts: {
        after_ms: afterMs,
        prompts: Array(count).fill(line),
        then,
      },
    });
    // Take the schema's verdict, so the peer's close check passes.
    assert.deepEqual(
      peer.invalid.splice(0).map(({ event }) => event),
      [request],
      "the schema, like Prism, refuses the value",
    );
    peer.fault(request, "invalid_client_event");
    await assert.rejects(
      updating,
      (error) =>
        error instanceof RimeRealtimeError &&
        error.fault.code === "invalid_client_event",
    );
    assert.equal("silencePrompts" in session.info, false);
  });

for (const [options, wire] of [
  [
    { say: "I'm transferring you now.", interruptible: false },
    { say: "I'm transferring you now.", interruptible: false },
  ],
  [{ say: "One moment." }, { say: "One moment." }],
  [
    { instruction: "Read the disclosure.", interruptible: false },
    { prism_instruction: "Read the disclosure.", interruptible: false },
  ],
  [{ interruptible: false }, { interruptible: false }],
  [
    { instruction: "Ask if the caller is still there." },
    { prism_instruction: "Ask if the caller is still there." },
  ],
]) {
  test(`requestReply sends ${JSON.stringify(options)} as ${JSON.stringify(wire)}`, async (t) => {
    const { session, peer } = await setup(t);
    peer.emit("prism.typed_input.ready");
    const pending = session.requestReply(options);
    const request = await peer.next("response.create");
    const { metadata, ...fields } = request.response;
    assert.deepEqual(fields, wire);
    assert.equal(metadata.prism_cause, "proactive");
    peer.accepted(request);
    assert.equal((await pending).responseId, "reply-1");
  });
}

test("invalid say or interruptible fails before sending", async (t) => {
  const { session, peer } = await setup(t);
  // A tool call with its result recorded, so a report request for it is
  // otherwise valid.
  peer.emit("prism.typed_input.ready");
  const reply = session.requestReply();
  peer.accepted(await peer.next("response.create"));
  await reply;
  peer.tool();
  let call;
  for await (const { payload } of session.events)
    if (payload.kind === "tool.call") {
      call = payload.call;
      break;
    }
  const result = session.submitToolResult(call, "shipped");
  peer.ack(await peer.next("conversation.item.create"));
  await result;
  peer.ended();
  peer.emit("prism.typed_input.ready");
  const sent = peer.requests.length;
  for (const options of [
    { say: "Hi.", instruction: "Greet the caller." },
    { say: "Your order shipped.", toolCall: call },
    { say: " " },
    { say: 1 },
    { say: "Hi.", interruptible: "no" },
  ])
    await assert.rejects(session.requestReply(options), RimeInputError);
  assert.equal(peer.requests.length, sent);
  const report = session.requestReply({
    instruction: "Tell the caller the order shipped.",
    interruptible: false,
    toolCall: call,
  });
  const request = await peer.next("response.create");
  assert.equal(request.response.prism_call_id, call.callId);
  assert.equal(request.response.interruptible, false);
  peer.accepted(request, "report");
  await report;
});

test("idle timeout reports why Prism closed the session", async (t) => {
  for (const [reason, seconds] of [
    ["idle_timeout", 300],
    ["silence_prompts", 15],
  ]) {
    const { session, peer } = await setup(t);
    peer.emit("session.idle_timeout", {
      reason,
      idle_timeout_s: seconds,
    });
    await assert.rejects(session.events.next(), (error) => {
      assert.ok(error instanceof RealtimeIdleTimeout);
      assert.equal(error.reason, reason);
      assert.equal(error.idleTimeoutS, seconds);
      return true;
    });
  }
});

for (const interruptible of [true, false]) {
  test(`speech ${interruptible ? "cuts" : "does not cut"} a say with interruptible ${interruptible}`, async (t) => {
    // Speech interrupts other replies in this session.
    const { session, peer } = await setup(
      t,
      {},
      { prism_effective_interrupt_response: true },
    );
    peer.autoInitialize = false;
    const playback = new Playback();
    const controller = new AbortController();
    const events = [];
    const running = runConversation(session, {
      source: silentSource,
      playback,
      signal: controller.signal,
      onEvent: (event) => void events.push(event.payload),
    });
    void running.catch(() => {});
    t.after(async () => {
      // A failed assertion leaves outputs open; the runner waits for them.
      for (const output of playback.outputs.values()) output.done.resolve(0);
      controller.abort();
      await running.catch(() => {});
    });
    peer.emit("prism.typed_input.ready");
    const pending = session.requestReply({
      say: "I'm transferring you to billing now.",
      interruptible,
    });
    peer.accepted(await peer.next("response.create"), "say");
    await pending;
    peer.message("say", "say");
    const coordinates = {
      response_id: "say",
      item_id: "say",
      output_index: 0,
      content_index: 0,
    };
    peer.emit("response.audio.delta", {
      ...coordinates,
      delta: Buffer.alloc(960).toString("base64"),
    });
    peer.emit("input_audio_buffer.speech_started", {
      item_id: "user",
      audio_start_ms: 0,
    });
    await until(() => events.some((e) => e.kind === "speech.started"));
    const output = playback.outputs.get("say");
    assert.equal(output.interrupted, interruptible);
    peer.emit("response.audio.delta", {
      ...coordinates,
      delta: Buffer.alloc(960).toString("base64"),
    });
    peer.ended("say");
    await until(() => events.some((e) => e.kind === "response.ended"));
    if (!interruptible) assert.equal(output.writes.length, 2);
    output.done.resolve(40);
    const report = await peer.next(
      interruptible ? "conversation.item.truncate" : "prism.playback.drained",
    );
    assert.equal(interruptible ? report.item_id : report.response_id, "say");
  });
}

class Output {
  writes = [];
  interrupted = false;
  done = (() => {
    let resolve;
    const promise = new Promise((yes) => (resolve = yes));
    return { promise, resolve };
  })();
  write(chunk) {
    this.writes.push(chunk);
  }
  end() {}
  interrupt() {
    this.interrupted = true;
  }
  completion() {
    return this.done.promise;
  }
}
class Playback {
  outputs = new Map();
  open(ref) {
    const output = new Output();
    this.outputs.set(ref.itemId, output);
    return output;
  }
  interrupt(outputs) {
    for (const ref of outputs) this.outputs.get(ref.itemId).interrupt();
  }
  async stop() {}
}
const silentSource = { read: (signal) => sleep(60_000, null, { signal }) };
async function until(condition) {
  const deadline = Date.now() + 1500;
  while (!condition()) {
    if (Date.now() > deadline) throw new Error("Condition did not become true");
    await sleep(1);
  }
}

for (const [interruptible, echoed] of [
  [undefined, true],
  [true, true],
  [false, true],
  [false, false],
]) {
  // Unset, Prism lets the caller cut the greeting off, so the runner cuts it too.
  const cut = interruptible !== false;
  test(`speech ${cut ? "cuts" : "does not cut"} a greeting with interruptible ${interruptible}, ${echoed ? "echoed" : "not echoed"}`, async (t) => {
    const greeting = { text: "This call is recorded.", interruptible };
    // Speech interrupts other replies in this session. The runner follows the
    // greeting the client sent, even when the session view leaves it out.
    const { session, peer } = await setup(
      t,
      { greeting },
      {
        ...(echoed ? { greeting } : {}),
        prism_effective_interrupt_response: true,
      },
    );
    assert.equal(session.info.interruptOnSpeech, true);
    peer.autoInitialize = false;
    const playback = new Playback();
    const controller = new AbortController();
    const events = [];
    const running = runConversation(session, {
      source: silentSource,
      playback,
      signal: controller.signal,
      onEvent: (event) => void events.push(event.payload),
    });
    void running.catch(() => {});
    t.after(async () => {
      // A failed assertion leaves outputs open; the runner waits for them.
      for (const output of playback.outputs.values()) output.done.resolve(0);
      controller.abort();
      await running.catch(() => {});
    });
    peer.emit("response.created", {
      response: { id: "greeting", metadata: { prism_cause: "greeting" } },
    });
    peer.message("greeting", "greeting");
    const coordinates = {
      response_id: "greeting",
      item_id: "greeting",
      output_index: 0,
      content_index: 0,
    };
    peer.emit("response.audio.delta", {
      ...coordinates,
      delta: Buffer.alloc(960).toString("base64"),
    });
    peer.emit("input_audio_buffer.speech_started", {
      item_id: "user",
      audio_start_ms: 0,
    });
    await until(() => events.some((e) => e.kind === "speech.started"));
    assert.equal(
      events.find((e) => e.kind === "response.started").cause,
      "greeting",
    );
    const output = playback.outputs.get("greeting");
    assert.equal(output.interrupted, cut);
    peer.emit("response.audio.delta", {
      ...coordinates,
      delta: Buffer.alloc(960).toString("base64"),
    });
    peer.ended("greeting");
    await until(() => events.some((e) => e.kind === "response.ended"));
    if (!cut) assert.equal(output.writes.length, 2);
    output.done.resolve(40);
    const report = await peer.next(
      cut ? "conversation.item.truncate" : "prism.playback.drained",
    );
    assert.equal(cut ? report.item_id : report.response_id, "greeting");
  });
}

test("speech cuts a newer reply but not a greeting still playing", async (t) => {
  // Prism has finished the greeting, but its audio still plays here when the
  // caller speaks over the next reply. Only the next reply is cut.
  const greeting = { text: "This call is recorded.", interruptible: false };
  const { session, peer } = await setup(
    t,
    { greeting },
    { greeting, prism_effective_interrupt_response: true },
  );
  peer.autoInitialize = false;
  const playback = new Playback();
  const controller = new AbortController();
  const events = [];
  const running = runConversation(session, {
    source: silentSource,
    playback,
    signal: controller.signal,
    onEvent: (event) => void events.push(event.payload),
  });
  void running.catch(() => {});
  t.after(async () => {
    for (const output of playback.outputs.values()) output.done.resolve(0);
    controller.abort();
    await running.catch(() => {});
  });
  const audio = (id) =>
    peer.emit("response.audio.delta", {
      response_id: id,
      item_id: id,
      output_index: 0,
      content_index: 0,
      delta: Buffer.alloc(960).toString("base64"),
    });
  peer.emit("response.created", {
    response: { id: "greeting", metadata: { prism_cause: "greeting" } },
  });
  peer.message("greeting", "greeting");
  audio("greeting");
  peer.ended("greeting");
  peer.emit("response.created", { response: { id: "next" } });
  peer.message("next", "next");
  audio("next");
  await until(() => playback.outputs.has("next"));
  peer.emit("input_audio_buffer.speech_started", {
    item_id: "user",
    audio_start_ms: 0,
  });
  await until(() => events.some((e) => e.kind === "speech.started"));
  assert.equal(playback.outputs.get("greeting").interrupted, false);
  assert.equal(playback.outputs.get("next").interrupted, true);
  playback.outputs.get("greeting").done.resolve(40);
  const drained = await peer.next("prism.playback.drained");
  assert.equal(drained.response_id, "greeting");
  assert.equal(drained.played_ms, 40);
  playback.outputs.get("next").done.resolve(3);
  const cut = await peer.next("conversation.item.truncate");
  assert.equal(cut.item_id, "next");
  assert.equal(cut.audio_end_ms, 3);
});
