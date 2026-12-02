import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";

async function waitFor(condition, description) {
  const deadline = Date.now() + 10000;
  while (!condition()) {
    assert.ok(Date.now() < deadline, description);
    await delay(15);
  }
}

test("[UI-Audit-10] HTTP transport accepts lower live stream IDs after a real server restart", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-http-resync-"));
  const distDir = path.join(dir, "dist");
  const servers = [];
  let stopListening;
  try {
    await mkdir(distDir);
    await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Local HTTP shell</title>");
    const binary = serverBinary().path;
    for (const generation of ["prior", "fresh"]) {
      servers.push(await startServer({
        binary, distDir, dataDir: path.join(dir, generation),
        extraEnv: { NOEXP_TEST_MODE: "1", NOEXP_SECRET_BACKEND: "file" },
      }));
    }
    const [prior, fresh] = servers;
    const { createHttpShellClient } = await bundleAndImport(dir, "src/core/transport/httpShell.ts", "http-shell.mjs");
    let destination = prior;
    let cookie = "";
    const requests = [];
    const resyncs = [];
    const received = [];

    // Node fetch has no cookie jar. Keep the two ephemeral loopback ports behind one
    // logical origin, forwarding actual request bodies, SSE bytes and abort signals.
    const client = createHttpShellClient({
      baseUrl: prior.baseUrl,
      useGlobalBus: false,
      async fetchImpl(input, init) {
        const url = new URL(input);
        const target = new URL(url.pathname + url.search, destination.baseUrl);
        const headers = new Headers(init.headers);
        headers.set("origin", target.origin);
        if (cookie) headers.set("cookie", cookie);
        const response = await fetch(target, { ...init, headers });
        const newCookie = response.headers.get("set-cookie");
        if (newCookie) cookie = newCookie.split(";", 1)[0];
        if (response.ok && target.pathname === "/api/events") {
          requests.push({ origin: target.origin, cursor: headers.get("last-event-id") });
        }
        return response;
      },
      onTransportResync: (reason) => resyncs.push(reason.kind),
    });

    async function createPalace() {
      return client.sendCommand({ cmd: "save_palace", args: { palace: {
        id: "resync-evidence", name: "Cursor regression", backend: "embedded_sqlite",
        externalUrl: null, externalApiKey: null, hasExternalApiKey: false,
        embeddingModel: "text-embedding-3-small", embeddingDim: 1536, chunkSize: 500,
        chunkOverlap: 50, keywordOnly: true, updatedAt: "",
      } } });
    }
    async function remember(palaceId, content) {
      return client.sendCommand({ cmd: "remember_entry", args: {
        palaceId, room: "notes", content, conversationId: null, messageId: null, source: "explicit_user",
      } });
    }

    await client.exchangeAccessCode(prior.bootstrapToken);
    const firstPalace = await createPalace();
    stopListening = await client.listen("memory:remembered", ({ entry }) => received.push(entry.content));
    await waitFor(() => requests.length === 1, "The client should connect to the original SSE stream");
    await remember(firstPalace.id, "before restart one");
    await remember(firstPalace.id, "before restart two");
    await waitFor(() => received.length === 2, "Both original SQLite writes should arrive through SSE");
    const before = await client.replayEvents({ sinceId: 0 });
    assert.ok(before.headStreamId >= 2);

    destination = fresh;
    cookie = "";
    await client.exchangeAccessCode(fresh.bootstrapToken);
    const nextPalace = await createPalace();
    const initial = await client.replayEvents({ sinceId: 0 });
    assert.ok(initial.headStreamId < before.headStreamId);
    await prior.stop();
    await waitFor(() => resyncs.includes("lagged"), "The restarted server should require a cursor reset");
    assert.ok(resyncs.includes("reconnected"));
    assert.deepEqual(requests, [
      { origin: prior.baseUrl, cursor: null },
      { origin: fresh.baseUrl, cursor: String(before.headStreamId) },
    ]);

    await remember(nextPalace.id, "after restart");
    const after = await client.replayEvents({ sinceId: 0 });
    assert.ok(after.headStreamId <= before.headStreamId, "The new event must have an ID the old cursor would discard");
    await waitFor(() => received.includes("after restart"), "The live event after the cursor reset must reach the same listener");
    assert.deepEqual(received, ["before restart one", "before restart two", "after restart"]);
  } finally {
    stopListening?.();
    await Promise.all(servers.filter((server) => server.isRunning()).map((server) => server.stop()));
    await rm(dir, { recursive: true, force: true });
  }
});
