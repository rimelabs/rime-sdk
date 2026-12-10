import { test } from "node:test";
import assert from "node:assert/strict";
import { Rime, RimeInputError, RimeRealtimeError } from "../dist/index.js";
import { Peer } from "./realtime-peer.mjs";

const auto = { type: "auto" };

/** Confirms each update with the added lines the last update named, as Prism
 * does, or refuses every update with `refusal`. With `echo` false it leaves
 * both out of its view, as a Prism release without them does. */
async function confirmingPeer(t, { echo = true } = {}) {
  const peer = await new Peer().start();
  const client = new Rime({ apiKey: "test" });
  t.after(async () => {
    await client.close();
    await peer.close();
  });
  const view = { id: "session-1", voice: "test" };
  if (echo) Object.assign(view, { barge_in_opener: auto, empty_reply: auto });
  peer.autoInitialize = false;
  peer.updates = [];
  peer.refusal = null;
  peer.onRequest = (event) => {
    if (event.type !== "session.update") return;
    peer.updates.push(event.session);
    if (peer.refusal) return peer.fault(event, peer.refusal);
    for (const name of ["barge_in_opener", "empty_reply"])
      if (echo && name in event.session) view[name] = event.session[name];
    peer.emit("session.updated", {
      prism_request_event_id: event.event_id,
      session: view,
    });
  };
  return { peer, client };
}

test("added lines set at connection reach Prism and read back", async (t) => {
  const { peer, client } = await confirmingPeer(t);
  const session = await client.realtime.connect({
    endpoint: peer.endpoint,
    bargeInOpener: { type: "text", text: "Sorry, go ahead." },
    emptyReply: { type: "none" },
  });
  assert.deepEqual(peer.updates[0].barge_in_opener, {
    type: "text",
    text: "Sorry, go ahead.",
  });
  assert.deepEqual(peer.updates[0].empty_reply, { type: "none" });
  assert.deepEqual(peer.invalid, []);
  assert.deepEqual(session.info.bargeInOpener, {
    type: "text",
    text: "Sorry, go ahead.",
  });
  assert.deepEqual(session.info.emptyReply, { type: "none" });
});

test("an update sends only the added line it names", async (t) => {
  const { peer, client } = await confirmingPeer(t);
  const session = await client.realtime.connect({
    endpoint: peer.endpoint,
    bargeInOpener: { type: "none" },
  });

  let info = await session.update({
    emptyReply: { type: "text", text: "Sorry, I missed that." },
  });
  assert.deepEqual(peer.updates[1], {
    empty_reply: { type: "text", text: "Sorry, I missed that." },
  });
  assert.deepEqual(info.emptyReply, {
    type: "text",
    text: "Sorry, I missed that.",
  });
  assert.deepEqual(info.bargeInOpener, { type: "none" });

  info = await session.update({ bargeInOpener: { type: "auto" } });
  assert.deepEqual(peer.updates[2], { barge_in_opener: { type: "auto" } });
  assert.deepEqual(info.bargeInOpener, auto);
  assert.deepEqual(info.emptyReply, {
    type: "text",
    text: "Sorry, I missed that.",
  });
  assert.equal(session.info, info);
  assert.deepEqual(peer.invalid, []);
});

test("unset added lines stay out of the request and read as auto", async (t) => {
  const { peer, client } = await confirmingPeer(t, { echo: false });
  const session = await client.realtime.connect({ endpoint: peer.endpoint });
  assert.equal("barge_in_opener" in peer.updates[0], false);
  assert.equal("empty_reply" in peer.updates[0], false);
  // Prism without these fields says its own lines, as auto does.
  assert.deepEqual(session.info.bargeInOpener, auto);
  assert.deepEqual(session.info.emptyReply, auto);

  await session.update({ voice: "other" });
  assert.deepEqual(peer.updates[1], { voice: "other" });
});

test("Prism's refusal of an added line reaches the caller unchanged", async (t) => {
  const { peer, client } = await confirmingPeer(t);
  const session = await client.realtime.connect({
    endpoint: peer.endpoint,
    emptyReply: { type: "none" },
  });
  peer.refusal = "invalid_client_event";
  await assert.rejects(
    session.update({ bargeInOpener: { type: "text", text: "Go ahead." } }),
    (error) =>
      error instanceof RimeRealtimeError &&
      error.fault.code === "invalid_client_event" &&
      error.fault.scope === "event",
  );
  assert.deepEqual(session.info.bargeInOpener, auto);
  assert.deepEqual(session.info.emptyReply, { type: "none" });
});

test("malformed added lines fail before they are sent", async (t) => {
  const { peer, client } = await confirmingPeer(t);
  for (const value of [
    null,
    "none",
    { type: "unknown" },
    { type: "instructions", text: "Apologize." },
    { type: "text" },
    { type: "text", text: 1 },
    { type: "auto", text: "Hmm." },
    { type: "none", text: "Hmm." },
    { type: "none", language: "en" },
    { type: "text", text: " 　\n" },
    { type: "text", text: "a".repeat(501) },
    { type: "text", text: "\ud800" },
  ]) {
    await assert.rejects(
      client.realtime.connect({ endpoint: peer.endpoint, emptyReply: value }),
      RimeInputError,
    );
    assert.equal(peer.updates.length, 0);
  }
  const session = await client.realtime.connect({ endpoint: peer.endpoint });
  for (const value of [
    { type: "unknown" },
    { type: "text", text: "" },
    { type: "text", text: "a".repeat(501) },
  ])
    await assert.rejects(
      session.update({ bargeInOpener: value }),
      RimeInputError,
    );
  assert.equal(peer.updates.length, 1);
  // 500 scalar values is the limit, counted as Prism counts them.
  const longest = "😀".repeat(500);
  await session.update({ bargeInOpener: { type: "text", text: longest } });
  assert.deepEqual(peer.updates[1], {
    barge_in_opener: { type: "text", text: longest },
  });
});
