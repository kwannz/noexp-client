// FLAKY-LOAD-01: `node --test` runs the test files in parallel and each calls `serverBinary()`,
// which runs the real `cargo build`. Cargo replaces its output file on every build, even when
// nothing was compiled, so a path handed to one test file must not be the file a later build
// call removes and recreates while that test spawns it.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import test from "node:test";
import { serverBinary } from "../scripts/lib/server-binary.mjs";

const helper = new URL("../scripts/lib/server-binary.mjs", import.meta.url).href;

/** Runs `serverBinary()` in a separate process, as a parallel test file would. */
function buildInAnotherProcess() {
  return new Promise((resolve, reject) => {
    const env = { ...process.env };
    if (env.NOEXP_SERVER_BIN_AUTO === "1") {
      delete env.NOEXP_SERVER_BIN;
      delete env.NOEXP_SERVER_BIN_AUTO;
    }
    const child = spawn(process.execPath, ["--input-type=module", "-e", `import(${JSON.stringify(helper)}).then((m) => m.serverBinary())`],
      { env, stdio: ["ignore", "ignore", "pipe"] });
    let stderr = "";
    child.stderr.on("data", (chunk) => { stderr += chunk; });
    child.on("error", reject);
    child.on("close", (code) => (code === 0 ? resolve() : reject(new Error(`serverBinary() in another process exited ${code}: ${stderr}`))));
  });
}

const explicitOverride = Boolean(process.env.NOEXP_SERVER_BIN && process.env.NOEXP_SERVER_BIN_AUTO !== "1");

test("[FLAKY-LOAD-01] the server file handed out stays in place while other test files build", { timeout: 600_000, skip: explicitOverride ? "NOEXP_SERVER_BIN supplies the binary; nothing is built" : false }, async () => {
  const { path: binary } = serverBinary({ ignoreOverride: process.env.NOEXP_SERVER_BIN_AUTO === "1" });
  const before = fs.statSync(binary);
  await buildInAnotherProcess();
  const after = fs.statSync(binary);
  assert.equal(after.ino, before.ino, "another process's build call must not replace the file this process was given");
  assert.equal(after.size, before.size);
});
