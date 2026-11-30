import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import Ajv from "ajv";
import { parse } from "yaml";
import {
  REASONING_EFFORTS,
  Rime,
  RimeInputError,
  RimeRealtimeError,
  RimeStreamError,
} from "../dist/index.js";
import { Peer } from "./realtime-peer.mjs";

/** Session settings as a Prism server without the field reads them. */
function olderServerSettings() {
  const contract = parse(
    readFileSync(
      new URL(
        "../../conformance/prism/speech_to_speech.asyncapi.yaml",
        import.meta.url,
      ),
      "utf8",
    ),
  );
  const components = structuredClone(contract.components);
  delete components.schemas.clientSessionSettings.properties.reasoning;
  return new Ajv({ strict: false, validateFormats: false }).compile({
    $ref: "#/components/schemas/clientSessionSettings",
    components,
  });
}

async function open(t, options = {}, configure = () => {}) {
  const peer = await new Peer().start();
  configure(peer);
  const client = new Rime({ apiKey: "test" });
  t.after(async () => {
    await client.close();
    await peer.close();
  });
  const session = await client.realtime.connect({
    endpoint: peer.endpoint,
    ...options,
  });
  return { peer, session, client };
}

for (const effort of [undefined, "none", "low", "medium", "max"]) {
  test(`connect omits or sends the reasoning effort: ${effort}`, async (t) => {
    const { peer, session } = await open(t, { reasoningEffort: effort });
    if (effort === undefined) assert.equal("reasoning" in peer.settings, false);
    else assert.deepEqual(peer.settings.reasoning, { effort });
    // The test server's session.updated publishes no effort.
    assert.equal(session.info.reasoningEffort, undefined);
    assert.deepEqual(peer.invalid, []);
  });
}

test("connect reports the effort the server publishes", async (t) => {
  const { session } = await open(t, {}, (peer) => {
    peer.sessionFields = { reasoning: { effort: "none" } };
  });
  assert.equal(session.info.reasoningEffort, "none");
});

test("only an omitted effort connects to an older server", async (t) => {
  // An older server refuses any effort, none included.
  const older = (peer) => {
    const reads = olderServerSettings();
    peer.refuseSettings = (settings) => !reads(settings);
  };
  const { session } = await open(t, {}, older);
  assert.equal(session.info.reasoningEffort, undefined);
  await assert.rejects(
    open(t, { reasoningEffort: "none" }, older),
    (error) =>
      error instanceof RimeRealtimeError &&
      error.fault.code === "invalid_client_event",
  );
});

test("the exported efforts can't be changed", () => {
  assert.throws(() => REASONING_EFFORTS.push("high"), TypeError);
});

for (const [requested, sent, echoed, reported] of [
  // The server's value wins, whatever was asked.
  [
    { reasoningEffort: "max" },
    { reasoning: { effort: "max" } },
    { effort: "low" },
    "low",
  ],
  [
    { reasoningEffort: "low" },
    { reasoning: { effort: "low" } },
    { effort: "medium" },
    "medium",
  ],
  [
    { reasoningEffort: "none" },
    { reasoning: { effort: "none" } },
    { effort: "max" },
    "max",
  ],
  // An update of another setting sends no effort and reports the one in force.
  [
    { instructions: "Be brief." },
    { instructions: "Be brief." },
    { effort: "none" },
    "none",
  ],
  // A value this SDK does not know.
  [
    { reasoningEffort: "max" },
    { reasoning: { effort: "max" } },
    { effort: "turbo" },
    "unknown",
  ],
]) {
  test(`the session reports the echoed effort: ${reported}`, async (t) => {
    const { peer, session } = await open(t);
    peer.autoInitialize = false;
    const pending = session.update(requested);
    const q = await peer.next("session.update");
    assert.deepEqual(q.session, sent);
    peer.emit("session.updated", {
      prism_request_event_id: q.event_id,
      session: { id: "session-1", reasoning: echoed },
    });
    assert.equal((await pending).reasoningEffort, reported);
    assert.equal(session.info.reasoningEffort, reported);
  });
}

for (const value of ["high", "minimal", "unknown", "", null, 1, true]) {
  test(`invalid effort fails before opening the socket: ${JSON.stringify(value)}`, async (t) => {
    const peer = await new Peer().start();
    const client = new Rime({ apiKey: "test" });
    t.after(async () => {
      await client.close();
      await peer.close();
    });
    await assert.rejects(
      client.realtime.connect({
        endpoint: peer.endpoint,
        reasoningEffort: value,
      }),
      RimeInputError,
    );
    assert.equal(peer.sockets.length, 0);
  });
}

test("invalid effort sends no update", async (t) => {
  const { peer, session } = await open(t);
  const sent = peer.requests.length;
  await assert.rejects(
    session.update({ reasoningEffort: "high" }),
    RimeInputError,
  );
  assert.equal(peer.requests.length, sent);
});

for (const reasoning of [null, [], {}, { effort: 1 }, { effort: null }]) {
  test(`a malformed echo fails the update: ${JSON.stringify(reasoning)}`, async (t) => {
    const { peer, session } = await open(t);
    peer.autoInitialize = false;
    const pending = session.update({ reasoningEffort: "low" });
    const q = await peer.next("session.update");
    peer.emit("session.updated", {
      prism_request_event_id: q.event_id,
      session: { id: "session-1", reasoning },
    });
    await assert.rejects(pending, (error) => {
      assert.ok(error instanceof RimeStreamError);
      assert.match(error.message, /session\.reasoning/);
      return true;
    });
  });
}
