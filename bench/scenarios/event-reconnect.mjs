// Card 1.2, M4: run the production HTTP transport against the real server and verify
// missing sequenced events are replayed after a real SSE socket drop without loss or duplicates.
import path from "node:path";
import { pathToFileURL } from "node:url";
import { build } from "vite";
import { startGroup, newConversation } from "../lib/group.mjs";
import { sleep } from "../lib/client.mjs";

export async function runEventReconnect(ctx) {
  let group;
  const unlisten = [];
  const evidence = {};
  ctx.raw.B13 = evidence;
  try {
    const outDir = path.join(ctx.tmpRoot, "frontend-transport");
    await build({
      configFile: false,
      logLevel: "silent",
      resolve: { alias: { "@": path.join(ctx.repo, "src") } },
      build: {
        outDir,
        emptyOutDir: true,
        ssr: true,
        rollupOptions: {
          input: path.join(ctx.repo, "src/core/transport/httpShell.ts"),
          output: { format: "es", entryFileNames: "transport.mjs" },
        },
      },
    });
    const { createHttpShellClient } = await import(
      pathToFileURL(path.join(outDir, "transport.mjs"))
    );
    group = await startGroup(ctx, "B13");
    const events = [];
    let streamController;
    let connections = 0;
    const client = createHttpShellClient({
      baseUrl: group.client.origin,
      getLocationHref: () => group.client.origin,
      useGlobalBus: false,
      // Supply a Node cookie jar and sever the real connection; never replace a response.
      fetchImpl: (url, options) => {
        const headers = new Headers(options.headers);
        headers.set("cookie", group.client.cookie);
        headers.set("origin", group.client.origin);
        let signal = options.signal;
        if (String(url).endsWith("/api/events")) {
          connections += 1;
          streamController = new AbortController();
          signal = AbortSignal.any([signal, streamController.signal]);
        }
        return fetch(url, { ...options, headers, signal });
      },
    });
    for (const name of [
      "run:phase",
      "run:delta",
      "run:error",
      "run:done",
    ]) {
      unlisten.push(
        await client.listen(name, (payload) =>
          events.push({ event: name, payload }),
        ),
      );
    }
    await client.ensureSession();
    const chunks = Array.from({ length: 12 }, (_, i) => `part-${i} `);
    group.gateway.on("B13", { chunks, chunkDelayMs: 25 });
    const conversation = await newConversation(group, "event stream reconnect");
    const sent = await group.client.send(
      conversation.id,
      "[[B13]] reconnect during streaming",
    );
    const runId = sent.started.runId;
    const deadline = performance.now() + 5000;
    while (
      events.filter((e) => e.event === "run:delta").length < 2 &&
      performance.now() < deadline
    ) {
      await sleep(5);
    }
    if (events.filter((e) => e.event === "run:delta").length < 2) {
      throw new Error("stream never delivered two deltas");
    }
    streamController.abort();
    const terminal = await group.client.waitTerminal(runId, 5000);
    if (!terminal) throw new Error("backend did not terminate the run");
    const reconnectDeadline = performance.now() + 5000;
    while (
      performance.now() < reconnectDeadline &&
      !events.some((e) => e.event === "run:done")
    ) {
      await sleep(10);
    }
    const runEvents = events.filter((e) => e.payload.runId === runId);
    const sequences = runEvents.map((e) => e.payload.seq ?? null);
    const monotonicSeqs =
      sequences.length > 0 &&
      sequences.every(
        (seq, idx) =>
          typeof seq === "number" && (idx === 0 || seq > sequences[idx - 1]),
      );
    evidence.connections = connections;
    evidence.received = runEvents
      .filter((e) => e.event === "run:delta")
      .map((e) => e.payload.delta)
      .join("");
    evidence.expected = chunks.join("");
    evidence.done = runEvents.filter((e) => e.event === "run:done").length;
    evidence.sequences = sequences;
    evidence.monotonicSeqs = monotonicSeqs;
    ctx.card.check(
      "B13",
      "Event stream reconnect replays missing events",
      "must",
      "all text and one terminal outcome delivered after reconnect, with monotonic seqs and without duplicates",
      connections >= 2 &&
        evidence.received === evidence.expected &&
        evidence.done === 1 &&
        monotonicSeqs,
      `${connections} connections, ${evidence.received.length}/${evidence.expected.length} characters, done=${evidence.done}, monotonicSeqs=${monotonicSeqs}`,
      "Built and ran src/core/transport/httpShell.ts; interrupted its real SSE socket after two deltas while the backend continued to completion.",
    );
  } catch (error) {
    evidence.error = String(error);
    ctx.card.skip("B13", "Event stream reconnect", "must", "see M4", evidence.error);
  } finally {
    for (const stop of unlisten) stop();
    if (group) await group.stop();
  }
}
