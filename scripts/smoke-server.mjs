// Shared installer smoke check: run the actual server with temporary SQLite and credentials.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { startServer } from "../bench/lib/server.mjs";
import { ShellClient, rawRequest } from "../bench/lib/client.mjs";
import { serverBinary } from "./lib/server-binary.mjs";

// Usage: node scripts/smoke-server.mjs [path/to/server]. Without a path, the installer build
// (release, no test features) is built and its executable taken from cargo.
const binary = process.argv[2] ? path.resolve(process.argv[2]) : serverBinary({ profile: "release", features: [] }).path;
const dataDir = await mkdtemp(path.join(tmpdir(), "noexp-installer-smoke-"));
let server;
let client;
try {
  server = await startServer({ binary, dataDir, distDir: path.resolve("dist") });
  const unsent = await rawRequest(server.port, { method: "POST", path: "/api/command", body: { cmd: "get_config" } });
  assert.equal(unsent.status, 401, "a command without a session cookie is rejected");
  client = new ShellClient(server.port);
  assert.equal((await client.openSession()).status, 200, "opening the shell issues a session without a code");
  const config = await client.command("get_config");
  assert.equal(config.apiKey, "", "the isolated installer profile must have no saved key");
  // ADR-016: whatever was built for release must be the official gateway build.
  assert.equal(config.gatewayGray, false, "the release binary must not be a gray build");
  assert.equal(config.gatewayBaseUrl, "https://ai.noexp.net/v1", "the release binary talks to the official gateway");
  const conversations = await client.command("list_conversations", { query: null });
  assert.deepEqual(conversations, [], "the isolated installer profile must have no user conversations");
  console.log(`PASS ${process.platform}: real server startup, automatic session, SQLite, command dispatch and official gateway`);
} finally {
  client?.close();
  if (server) await server.stop();
  await rm(dataDir, { recursive: true, force: true });
}
