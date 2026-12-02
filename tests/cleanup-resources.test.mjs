import assert from "node:assert/strict";
import http from "node:http";
import { mkdtemp, rm, stat } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { cleanupResources } from "./helpers/cleanup.mjs";

test("[NC-CL-10] cleanup closes the real server and removes its directory after a prior release fails", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-cleanup-"));
  const server = http.createServer((req, res) => res.end("running"));
  await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
  try {
    let failure;
    try {
      await cleanupResources([
        () => rm(dir), // Node rejects removing a directory without recursive: true.
        () => new Promise(resolve => server.close(resolve)),
        () => rm(dir, { recursive: true }),
      ]);
    } catch (error) { failure = error; }
    assert.equal(server.listening, false, "an earlier release error must not leave the HTTP server alive");
    await assert.rejects(stat(dir), { code: "ENOENT" });
    assert.ok(failure instanceof AggregateError);
    assert.equal(failure.errors.length, 1);
    assert.equal(failure.errors[0].code, "ERR_FS_EISDIR");
  } finally {
    await new Promise(resolve => server.close(resolve));
    await rm(dir, { recursive: true, force: true });
  }
});

test("[NC-CL-10] cleanup reports the original operation error together with a real release error", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-cleanup-errors-"));
  let bodyError;
  try { await stat(path.join(dir, "missing")); } catch (error) { bodyError = error; }
  await assert.rejects(cleanupResources([
    () => rm(dir),
    () => rm(dir, { recursive: true }),
  ], bodyError), error => error instanceof AggregateError && error.errors[0] === bodyError && error.errors[1].code === "ERR_FS_EISDIR");
  await assert.rejects(stat(dir), { code: "ENOENT" });
});
