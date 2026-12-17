import { test } from "node:test";
import assert from "node:assert/strict";
import {
  Rime,
  RimeInputError,
  RimeRealtimeError,
  RimeResourceLimitError,
} from "../dist/index.js";
import { Peer } from "./realtime-peer.mjs";

const ADVICE = "Ask the caller for the order number, then look it up.";
const DEFAULT_VIEW = {
  type: "client",
  client: { timeout_ms: 120000 },
  filler: { type: "default" },
};

/** Prism with client delegation, as rimelabs/rime#4846 serves it.
 *
 * Confirms updates with the delegation in effect, takes one answer per
 * delegation and ends it, acknowledges the same answer again, and refuses a
 * different one or one after the timeout with `conflict`. With
 * `knowsDelegation` false it is an older Prism, which refuses a field it does
 * not declare. The base peer checks every outgoing event against the pinned
 * schema. */
class DelegatingPeer extends Peer {
  autoInitialize = false;
  updates = [];
  delegation = null;
  answers = new Map();
  timedOut = new Set();
  refuseAnswersWith = null;
  constructor({ knowsDelegation = true } = {}) {
    super();
    this.knowsDelegation = knowsDelegation;
    this.onRequest = (event) => {
      if (event.type === "session.update") return this.update(event);
      if (
        event.type === "conversation.item.create" &&
        event.item?.type === "function_call_output"
      )
        return this.answer(event);
      this.record(event);
    };
  }
  /** Hand the event to `next`, as the base peer does without `onRequest`. */
  record(event) {
    if (this.waiters.length) this.waiters.shift()(event);
    else this.queue.push(event);
  }
  refuse(event, code, param) {
    this.emit("error", {
      error: {
        code,
        message: code,
        scope: "event",
        owner: { event_id: event.event_id },
        ...(param === undefined ? {} : { param }),
      },
    });
  }
  update(event) {
    const settings = event.session;
    this.updates.push(settings);
    if ("delegation" in settings) {
      if (!this.knowsDelegation)
        return this.refuse(event, "invalid_client_event", "session.delegation");
      if (this.updates.length > 1 && this.delegation === null)
        return this.refuse(
          event,
          "session_setting_fixed",
          "session.delegation.type",
        );
      const current = this.delegation ?? DEFAULT_VIEW;
      const given = settings.delegation;
      this.delegation = {
        type: "client",
        client: { ...current.client, ...given.client },
        filler: given.filler ?? current.filler,
      };
    }
    this.emit("session.updated", {
      prism_request_event_id: event.event_id,
      session: {
        id: "session-1",
        voice: "test",
        ...(this.delegation === null ? {} : { delegation: this.delegation }),
      },
    });
  }
  delegate(delegationId, fields = {}) {
    this.answers.set(delegationId, null);
    this.emit("session.delegation.created", {
      delegation: { id: delegationId, type: "delegation" },
      response_id: "reply-1",
      ...fields,
    });
  }
  timeOut(delegationId) {
    this.timedOut.add(delegationId);
    this.emit("session.delegation.done", {
      delegation_id: delegationId,
      status: "failed",
    });
  }
  answer(event) {
    const { call_id: callId, output } = event.item;
    this.record(event);
    if (this.refuseAnswersWith !== null)
      return this.refuse(event, this.refuseAnswersWith);
    if (!this.answers.has(callId))
      return this.refuse(event, "tool_call_not_found");
    const taken = this.answers.get(callId);
    if (
      (taken === null && this.timedOut.has(callId)) ||
      (taken !== null && taken !== output)
    )
      return this.refuse(event, "conflict");
    this.emit("conversation.item.created", {
      prism_request_event_id: event.event_id,
      item: {
        type: "function_call_output",
        id: `item-${callId}`,
        call_id: callId,
      },
    });
    if (taken === null) {
      this.answers.set(callId, output);
      this.emit("session.delegation.done", {
        delegation_id: callId,
        status: "completed",
        answer: output,
      });
    }
  }
}

async function opened(t, peer, options = {}) {
  await peer.start();
  const client = new Rime({ apiKey: "test" });
  t.after(async () => {
    await client.close();
    await peer.close();
  });
  return client.realtime.connect({
    endpoint: peer.endpoint,
    timeouts: { requestS: 1 },
    ...options,
  });
}

async function nextPayload(events, kind) {
  let timer;
  const deadline = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error(`No ${kind}`)), 1000);
  });
  try {
    for (;;) {
      const { value, done } = await Promise.race([events.next(), deadline]);
      if (done) throw new Error(`No ${kind}`);
      if (value.payload.kind === kind) return value.payload;
    }
  } finally {
    clearTimeout(timer);
  }
}

test("connect sends delegation and reads back Prism's defaults", async (t) => {
  const peer = new DelegatingPeer();
  const session = await opened(t, peer, { delegation: {} });
  assert.deepEqual(peer.updates[0].delegation, { type: "client" });
  assert.deepEqual(session.info.delegation, {
    type: "client",
    timeoutMs: 120000,
    filler: { type: "default" },
  });
});

test("a delegation may name its type", async (t) => {
  const peer = new DelegatingPeer();
  const session = await opened(t, peer, {
    delegation: { type: "client", timeoutMs: 60000 },
  });
  assert.deepEqual(peer.updates[0].delegation, {
    type: "client",
    client: { timeout_ms: 60000 },
  });
  assert.equal(session.info.delegation.type, "client");
});

test("an update sends only the delegation settings it names", async (t) => {
  const peer = new DelegatingPeer();
  const session = await opened(t, peer, {
    delegation: {
      timeoutMs: 60000,
      filler: { type: "text", text: "One moment while I check." },
    },
  });
  assert.deepEqual(peer.updates[0].delegation, {
    type: "client",
    client: { timeout_ms: 60000 },
    filler: { type: "text", text: "One moment while I check." },
  });
  await session.update({ instructions: "Be brief." });
  assert.equal("delegation" in peer.updates[1], false);
  const info = await session.update({
    delegation: { filler: { type: "none" } },
  });
  assert.deepEqual(peer.updates[2].delegation, {
    type: "client",
    filler: { type: "none" },
  });
  assert.deepEqual(info.delegation, {
    type: "client",
    timeoutMs: 60000,
    filler: { type: "none" },
  });
});

test("a session without delegation sends none", async (t) => {
  const peer = new DelegatingPeer({ knowsDelegation: false });
  const session = await opened(t, peer);
  assert.equal("delegation" in peer.updates[0], false);
  assert.equal(session.info.delegation, null);
});

test("a server too old for delegation refuses it by name", async (t) => {
  const peer = new DelegatingPeer({ knowsDelegation: false });
  await assert.rejects(
    opened(t, peer, { delegation: {} }),
    (error) =>
      error instanceof RimeRealtimeError &&
      error.fault.code === "invalid_client_event" &&
      error.fault.parameter === "session.delegation",
  );
  assert.deepEqual(peer.updates[0].delegation, { type: "client" });
});

test("a later update cannot turn delegation on", async (t) => {
  const peer = new DelegatingPeer();
  const session = await opened(t, peer);
  await assert.rejects(
    session.update({ delegation: { timeoutMs: 60000 } }),
    (error) =>
      error instanceof RimeRealtimeError &&
      error.fault.code === "session_setting_fixed",
  );
  assert.deepEqual(peer.updates[1].delegation, {
    type: "client",
    client: { timeout_ms: 60000 },
  });
  assert.equal(session.info.delegation, null);
});

test("a delegated call reaches the caller and its answer reaches Prism", async (t) => {
  const peer = new DelegatingPeer();
  const session = await opened(t, peer, { delegation: {} });
  const events = session.events;
  peer.delegate("call_6aad71312c2946fab1210919", { expert: "expert-1" });
  const started = await nextPayload(events, "delegation.started");
  assert.deepEqual(started.delegation, {
    sessionId: "session-1",
    delegationId: "call_6aad71312c2946fab1210919",
  });
  assert.deepEqual(started.response, {
    sessionId: "session-1",
    responseId: "reply-1",
  });
  assert.equal(started.expert, "expert-1");

  const output = JSON.stringify({ answer: ADVICE });
  await session.answerDelegation(started.delegation, output);
  const answer = await peer.next("conversation.item.create");
  assert.deepEqual(answer.item, {
    type: "function_call_output",
    call_id: "call_6aad71312c2946fab1210919",
    output,
  });
  assert.deepEqual(await nextPayload(events, "delegation.ended"), {
    kind: "delegation.ended",
    delegation: started.delegation,
    status: "completed",
    answer: output,
  });
});

test("the same answer twice is sent once and a different one is refused", async (t) => {
  const peer = new DelegatingPeer();
  const session = await opened(t, peer, { delegation: {} });
  const events = session.events;
  peer.delegate("call-1");
  const started = await nextPayload(events, "delegation.started");
  await session.answerDelegation(started.delegation, ADVICE);
  await session.answerDelegation(started.delegation, ADVICE);
  assert.equal(
    (await peer.next("conversation.item.create")).item.output,
    ADVICE,
  );
  assert.equal(peer.queue.length, 0);
  await assert.rejects(
    session.answerDelegation(started.delegation, "Something else."),
    RimeInputError,
  );
  assert.equal(peer.queue.length, 0);
});

test("an answer after the timeout gets Prism's conflict", async (t) => {
  const peer = new DelegatingPeer();
  const session = await opened(t, peer, { delegation: {} });
  const events = session.events;
  peer.delegate("call-1");
  const started = await nextPayload(events, "delegation.started");
  peer.timeOut("call-1");
  const ended = await nextPayload(events, "delegation.ended");
  assert.equal(ended.status, "failed");
  assert.equal(ended.answer, null);
  await assert.rejects(
    session.answerDelegation(started.delegation, ADVICE),
    (error) =>
      error instanceof RimeRealtimeError && error.fault.code === "conflict",
  );
  assert.equal(
    (await peer.next("conversation.item.create")).item.output,
    ADVICE,
  );
});

test("a refused answer is not recorded and can be sent again", async (t) => {
  const peer = new DelegatingPeer();
  const session = await opened(t, peer, { delegation: {} });
  const events = session.events;
  peer.delegate("call-1");
  const started = await nextPayload(events, "delegation.started");
  peer.refuseAnswersWith = "tool_call_not_found";
  await assert.rejects(
    session.answerDelegation(started.delegation, ADVICE),
    (error) =>
      error instanceof RimeRealtimeError &&
      error.fault.code === "tool_call_not_found",
  );
  peer.refuseAnswersWith = null;
  await session.answerDelegation(started.delegation, ADVICE);
  for (let sent = 0; sent < 2; sent++)
    assert.equal(
      (await peer.next("conversation.item.create")).item.call_id,
      "call-1",
    );
  const ended = await nextPayload(events, "delegation.ended");
  assert.equal(ended.status, "completed");
  assert.equal(ended.answer, ADVICE);
});

test("a failed answer reaches Prism as written", async (t) => {
  const peer = new DelegatingPeer();
  const session = await opened(t, peer, { delegation: {} });
  const events = session.events;
  peer.delegate("call-1");
  const started = await nextPayload(events, "delegation.started");
  await session.answerDelegation(started.delegation, '{"status": "failed"}');
  assert.equal(
    (await peer.next("conversation.item.create")).item.output,
    '{"status": "failed"}',
  );
});

test("unknown or foreign delegations are refused before sending", async (t) => {
  const peer = new DelegatingPeer();
  const session = await opened(t, peer, { delegation: {} });
  const events = session.events;
  peer.delegate("call-1");
  await nextPayload(events, "delegation.started");
  for (const ref of [
    { sessionId: "session-1", delegationId: "call-never" },
    { sessionId: "session-2", delegationId: "call-1" },
    { sessionId: "session-1" },
  ])
    await assert.rejects(session.answerDelegation(ref, ADVICE), RimeInputError);
  assert.equal(peer.queue.length, 0);
});

test("a delegation whose call was deleted ends cancelled", async (t) => {
  const peer = new DelegatingPeer();
  const session = await opened(t, peer, { delegation: {} });
  const events = session.events;
  peer.delegate("call-1");
  const started = await nextPayload(events, "delegation.started");
  peer.emit("session.delegation.done", {
    delegation_id: "call-1",
    status: "cancelled",
  });
  const ended = await nextPayload(events, "delegation.ended");
  assert.deepEqual(ended, {
    kind: "delegation.ended",
    delegation: started.delegation,
    status: "cancelled",
    answer: null,
  });
});

test("unknown statuses and delegation events do not fail the session", async (t) => {
  const peer = new DelegatingPeer();
  const session = await opened(t, peer, { delegation: {} });
  const events = session.events;
  peer.delegate("call-1");
  peer.emit("session.delegation.progress", {
    delegation_id: "call-1",
    note: "still looking",
  });
  peer.emit("session.delegation.done", {
    delegation_id: "call-1",
    status: "handed_off",
  });
  await nextPayload(events, "delegation.started");
  const ended = await nextPayload(events, "delegation.ended");
  assert.equal(ended.status, "unknown");
  assert.equal(ended.answer, null);
  await session.update({ instructions: "Still here." });
});

test("malformed delegation settings fail before they are sent", async (t) => {
  const peer = new DelegatingPeer();
  const session = await opened(t, peer);
  const client = new Rime({ apiKey: "test" });
  t.after(() => client.close());
  for (const delegation of [
    "client",
    { type: "other" },
    { timeoutMs: 999 },
    { timeoutMs: 300001 },
    { timeoutMs: 1500.5 },
    { timeoutMs: true },
    { filler: { type: "auto" } },
    { filler: { type: "text" } },
    { filler: { type: "text", text: " " } },
    { filler: { type: "text", text: "a".repeat(501) } },
    { filler: { type: "text", text: "\ud800" } },
    { filler: { type: "none", text: "One moment." } },
  ]) {
    await assert.rejects(
      client.realtime.connect({ endpoint: peer.endpoint, delegation }),
      RimeInputError,
    );
    await assert.rejects(session.update({ delegation }), RimeInputError);
  }
  assert.equal(peer.updates.length, 1);
});

test("a misspelled delegation field fails instead of being dropped", async (t) => {
  const peer = new DelegatingPeer();
  const session = await opened(t, peer);
  const client = new Rime({ apiKey: "test" });
  t.after(() => client.close());
  for (const [delegation, field] of [
    [{ timeout_ms: 60000 }, "timeout_ms"],
    [{ timeout: 60000 }, "timeout"],
    [{ filler: { type: "default", txt: "One moment." } }, "txt"],
    [
      { filler: { type: "text", text: "Hi.", instructions: "Be brief." } },
      "instructions",
    ],
  ]) {
    const named = (error) =>
      error instanceof RimeInputError && error.message.includes(field);
    await assert.rejects(
      client.realtime.connect({ endpoint: peer.endpoint, delegation }),
      named,
    );
    await assert.rejects(session.update({ delegation }), named);
  }
  assert.equal(peer.updates.length, 1);
});

test("delegations are bounded: 128 open, the newest 128 ended kept", async () => {
  const { Delegations } = await import("../dist/realtime/delegation.js");
  const delegations = new Delegations();
  for (let i = 0; i < 128; i++) delegations.start(`open-${i}`);
  assert.throws(
    () => delegations.start("one-too-many"),
    RimeResourceLimitError,
  );
  for (let i = 0; i < 128; i++) delegations.end(`open-${i}`);
  for (let i = 0; i < 128; i++) {
    delegations.start(`late-${i}`);
    delegations.end(`late-${i}`);
  }
  assert.equal(delegations.knows("open-0"), false);
  assert.equal(delegations.knows("late-0"), true);
  assert.equal(delegations.knows("late-127"), true);
});
