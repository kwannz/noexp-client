import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import http from "node:http";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { connect } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";

test("a queued RunEngine turn terminates while its cold model directory is unresponsive", async (t) => {
  const home = await mkdtemp(path.join(tmpdir(), "noexp-directory-timeout-"));
  const distDir = path.join(home, "dist");
  await mkdir(distDir);
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Directory timeout</title>");
  const routes = [];
  const gateway = http.createServer((req, res) => {
    routes.push([req.method, req.url]);
    if (req.method === "GET" && req.url === "/v1/models") return;
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ id: "unexpected", status: "completed", output: [] }));
  });
  gateway.listen(0, "127.0.0.1");
  await once(gateway, "listening");
  let server;
  let client;
  t.after(async () => {
    client?.close();
    await server?.stop();
    gateway.closeAllConnections();
    await new Promise((resolve) => gateway.close(resolve));
    await rm(home, { recursive: true, force: true });
  });
  const port = gateway.address().port;
  server = await startServer({
    binary: serverBinary().path, dataDir: path.join(home, "profile"), distDir,
    gatewayPort: port, extraEnv: { NOEXP_TEST_GATEWAY_FIRST_BYTE_MS: "200" },
  });
  client = await connect(server, `http://127.0.0.1:${port}/v1`);
  const conversation = await client.command("create_conversation", { title: "Model directory timeout" });
  const sent = await client.send(conversation.id, "Hello");
  assert.equal(sent.status, 200);
  const { runId } = sent.started;
  const terminal = await client.waitFor(
    (event) => event.payload?.runId === runId && event.event === "run:error" && event.payload.terminal,
    1500,
  );
  assert.deepEqual(routes, [["GET", "/v1/models"]]);
  assert.ok(terminal, "the 200 ms directory budget must produce a terminal error before the 1.5 s guard");
  assert.match(terminal.payload.message, /first.byte timeout/i);
  assert.equal(client.runEvents(runId).filter((event) =>
    event.event === "run:error" && event.payload.terminal).length, 1);
});
