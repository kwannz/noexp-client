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
  const locked = await rawRequest(server.port, { path: "/api/auth/session" });
  assert.equal(locked.status, 401, "an unauthenticated session must stay locked");
  client = new ShellClient(server.port);
  assert.equal((await client.exchange(server.accessCode)).status, 200);
  const config = await client.command("get_config");
  assert.equal(config.apiKey, "", "the isolated installer profile must have no saved key");
  const conversations = await client.command("list_conversations", { query: null });
  assert.deepEqual(conversations, [], "the isolated installer profile must have no user conversations");
  console.log(`PASS ${process.platform}: real server startup, session lock/unlock, SQLite and command dispatch`);
} finally {
  client?.close();
  if (server) await server.stop();
  await rm(dataDir, { recursive: true, force: true });
}
