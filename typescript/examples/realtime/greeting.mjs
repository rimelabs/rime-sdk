import { openSync, writeSync, closeSync } from "node:fs";
import { Rime, RealtimeIdleTimeout, RimeRealtimeError } from "@rimelabs/sdk";

// This example sends no audio, so the caller stays silent: Prism greets them,
// speaks each silence prompt, and then ends the call.
async function saveReplies(session) {
  const output = openSync("greeting.pcm", "w");
  try {
    for await (const { payload } of session.events) {
      switch (payload.kind) {
        case "response.started":
          console.log(`[${payload.cause}]`);
          break;
        case "text.done":
          console.log(payload.text);
          break;
        case "audio.delta":
          writeSync(output, payload.audio.data);
          break;
        case "error":
          throw new RimeRealtimeError(payload.error);
      }
    }
    throw new Error("Session closed before Prism ended the call");
  } catch (error) {
    if (!(error instanceof RealtimeIdleTimeout)) throw error;
    if (error.reason !== "silence_prompts") throw error;
    console.log("Prism ended the call after its silence prompts.");
    console.log("Saved greeting.pcm: mono 24 kHz signed little-endian PCM16.");
  } finally {
    closeSync(output);
  }
}

const client = new Rime();
// Two 15-second silences plus three replies fit well inside this deadline.
const deadline = setTimeout(() => void client.close(), 120_000);
try {
  const session = await client.realtime.connect({
    endpoint: process.env.PRISM_URL,
    voice: process.env.PRISM_VOICE,
    instructions: "Give short, clear answers.",
    greeting: { text: "Thanks for calling. How can I help?" },
    silencePrompts: {
      afterMs: 15_000,
      prompts: [
        { instruction: "Ask if the caller is still there." },
        { text: "I'll end the call now. Goodbye." },
      ],
      then: "end",
    },
  });
  await saveReplies(session);
} finally {
  clearTimeout(deadline);
  await client.close();
}
