import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import path from "node:path";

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

