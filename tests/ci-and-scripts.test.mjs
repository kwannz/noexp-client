import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";

const rootDir = path.resolve(".");

test("package.json exposes unified test scripts [A-02]", async () => {
  const pkgRaw = await readFile(path.join(rootDir, "package.json"), "utf8");
  const pkg = JSON.parse(pkgRaw);
  const scripts = pkg.scripts ?? {};

  assert.equal(typeof scripts.typecheck, "string", "scripts.typecheck must exist");
  assert.equal(typeof scripts["test:ts"], "string", "scripts.test:ts must exist");
  assert.equal(typeof scripts["test:rust"], "string", "scripts.test:rust must exist");
  assert.equal(typeof scripts.test, "string", "scripts.test must exist");
  assert.match(scripts.test, /typecheck/, "scripts.test must run typecheck");
  assert.match(scripts.test, /test:ts/, "scripts.test must run TS/Node tests");
  assert.match(scripts.test, /test:rust/, "scripts.test must run Rust tests");
});

test("[A-02] the Rust test entry point runs cargo without a shell and reports its exit status", { timeout: 600_000 }, () => {
  const launch = (...args) => spawnSync(process.execPath, ["scripts/test-rust.mjs", ...args], {
    cwd: rootDir, encoding: "utf8", maxBuffer: 64 * 1024 * 1024,
  });
  const passed = launch("-p", "kernel", "--test", "env_flag");
  assert.equal(passed.status, 0, passed.stderr);
  assert.match(passed.stdout, /test env_flag_accepts_one_vocabulary_and_rejects_everything_else \.\.\. ok/);
  const missing = launch("-p", "kernel", "--test", "a02_no_such_test_target");
  assert.notEqual(missing.status, 0);
  assert.match(missing.stderr, /a02_no_such_test_target/);
});

test("[A-02] rebuilt modules load again from real paths containing URL punctuation", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp test #"));
  const filename = path.join(dir, "module %1.mjs");
  try {
    await writeFile(filename, "export const revision = 1;");
    assert.equal((await importBuiltFile(filename)).revision, 1);
    await writeFile(filename, "export const revision = 2;");
    assert.equal((await importBuiltFile(filename)).revision, 2);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
