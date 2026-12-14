import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import Ajv from "ajv";
import { parse } from "yaml";
import { Rime, RimeInputError, RimeRealtimeError } from "../dist/index.js";
import { Peer } from "./realtime-peer.mjs";

/** Session settings as a Prism server without the language field reads them. */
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
  delete contract.components.schemas.clientSessionSettings.properties.language;
  return new Ajv({ strict: false, validateFormats: false }).compile({
    $ref: "#/components/schemas/clientSessionSettings",
    components: contract.components,
  });
}

async function serve(t, peer = new Peer()) {
  await peer.start();
  const client = new Rime({ apiKey: "test" });
  t.after(async () => {
    await client.close();
    await peer.close();
  });
  return { peer, client };
}

/** Publishes the language each update leaves in force, as Prism does: "es-MX"
 * is "es". `refuse` returns an error code for an update Prism would refuse. */
function resolvingPeer(refuse = () => null) {
  const peer = new Peer();
  peer.autoInitialize = false;
  peer.updates = [];
  let language = "en";
  peer.onRequest = (event) => {
    if (event.type !== "session.update") return;
    peer.updates.push(event.session);
    const code = refuse(event.session);
    if (code) return peer.fault(event, code);
    if (peer.updates.length === 1 && "language" in event.session)
      language = event.session.language.split("-")[0];
    peer.emit("session.updated", {
      prism_request_event_id: event.event_id,
      session: { id: "session-1", voice: "test", language },
    });
  };
  return peer;
}

for (const language of [undefined, "es", "de-DE"])
  test(`connect sends language ${language} only when given`, async (t) => {
    const { peer, client } = await serve(t);
    const session = await client.realtime.connect({
      endpoint: peer.endpoint,
      language,
    });
    assert.deepEqual(peer.invalid, []);
    if (language === undefined)
      assert.equal("language" in peer.settings, false);
    else assert.equal(peer.settings.language, language);
    // The test server's session.updated names no language, as servers before
    // the field do.
    assert.equal(session.info.language, null);
  });

test("info reports the language the server resolved", async (t) => {
  const { peer, client } = await serve(t, resolvingPeer());
  const session = await client.realtime.connect({
    endpoint: peer.endpoint,
    language: "es-MX",
  });
  assert.equal(peer.updates[0].language, "es-MX");
  assert.equal(session.info.language, "es");
  // The first update fixes the language, so a later update leaves it out.
  const info = await session.update({ instructions: "Billing" });
  assert.deepEqual(peer.updates[1], { instructions: "Billing" });
  assert.equal(info.language, "es");
  assert.equal(session.info.language, "es");
});

test("a session without a language reports the deployment default", async (t) => {
  const { peer, client } = await serve(t, resolvingPeer());
  const session = await client.realtime.connect({ endpoint: peer.endpoint });
  assert.equal("language" in peer.updates[0], false);
  assert.equal(session.info.language, "en");
});

test("a language the deployment does not speak is refused", async (t) => {
  const { peer, client } = await serve(
    t,
    resolvingPeer((settings) =>
      settings.language === "xx" ? "invalid_language" : null,
    ),
  );
  await assert.rejects(
    client.realtime.connect({ endpoint: peer.endpoint, language: "xx" }),
    (error) =>
      error instanceof RimeRealtimeError &&
      error.fault.code === "invalid_language",
  );
});

test("only an omitted language connects to an older server", async (t) => {
  const older = olderServerSettings();
  const { peer, client } = await serve(
    t,
    resolvingPeer((settings) =>
      older(settings) ? null : "invalid_client_event",
    ),
  );
  const session = await client.realtime.connect({ endpoint: peer.endpoint });
  await session.close();
  await assert.rejects(
    client.realtime.connect({ endpoint: peer.endpoint, language: "en" }),
    (error) =>
      error instanceof RimeRealtimeError &&
      error.fault.code === "invalid_client_event",
  );
});

for (const language of ["", "   ", "\t", 1, true, ["es"]])
  test(`language ${JSON.stringify(language)} never opens the transport`, async (t) => {
    const { peer, client } = await serve(t);
    await assert.rejects(
      client.realtime.connect({ endpoint: peer.endpoint, language }),
      (error) =>
        error instanceof RimeInputError &&
        error.message === "language must be nonblank",
    );
    assert.equal(peer.sockets.length, 0);
  });
