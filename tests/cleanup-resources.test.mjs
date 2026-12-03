import assert from "node:assert/strict";
import http from "node:http";
import { execFile } from "node:child_process";
import { mkdtemp, readFile, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { cleanupResources, deferCleanup } from "./helpers/cleanup.mjs";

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

test("[TEST-CLEANUP-01] resources registered with deferCleanup are released newest first, and every one is released after a failure", async () => {
  // node:test runs t.after hooks in registration order and skips the rest after one throws;
  // the helper must release a test's resources in reverse and keep going past errors.
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-defer-cleanup-"));
  try {
    const helper = new URL("./helpers/cleanup.mjs", import.meta.url).href;
    const log = path.join(dir, "released.log");
    const fixture = path.join(dir, "fixture.test.mjs");
    await writeFile(fixture, `
import http from "node:http";
import { appendFileSync } from "node:fs";
import { mkdir, rm, writeFile } from "node:fs/promises";
import test from "node:test";
import { deferCleanup } from ${JSON.stringify(helper)};
test("resources", async (t) => {
  const work = ${JSON.stringify(path.join(dir, "work"))};
  await mkdir(work);
  deferCleanup(t, async () => { await rm(work, { recursive: true }); appendFileSync(${JSON.stringify(log)}, "dir\\n"); });
  const server = http.createServer((req, res) => res.end("ok"));
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  deferCleanup(t, () => new Promise((resolve) => server.close(() => { appendFileSync(${JSON.stringify(log)}, "server\\n"); resolve(); })));
  deferCleanup(t, () => { appendFileSync(${JSON.stringify(log)}, "browser\\n"); throw new Error("browser did not stop"); });
  await writeFile(work + "/open-file", "still in use");
});
`);
    const run = await new Promise((resolve) => execFile(process.execPath, ["--test", "--test-timeout=20000", fixture], {
      encoding: "utf8", timeout: 30_000,
      // Without this the child reports to our runner instead of exiting with its own status.
      env: Object.fromEntries(Object.entries(process.env).filter(([key]) => key !== "NODE_TEST_CONTEXT")),
    }, (error, stdout, stderr) => resolve({ killed: error?.killed === true, status: error ? error.code : 0, stdout: stdout + stderr })));
    assert.notEqual(run.killed, true, "the fixture's own process must exit instead of hanging on a live server");
    assert.notEqual(run.status, 0, "a release failure still fails the test");
    assert.match(run.stdout, /browser did not stop/);
    assert.deepEqual((await readFile(log, "utf8")).trim().split("\n"), ["browser", "server", "dir"]);
    await assert.rejects(stat(path.join(dir, "work")), { code: "ENOENT" });
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
