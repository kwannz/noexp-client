import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync, realpathSync } from "node:fs";
import { readdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

// A child process bundles a React component into a scratch folder the way the UI tests do,
// renders it with the repository's own react-dom, reports the folder, then ends as `how` says.
function runChild(how) {
  const script = `
    import React from "react";
    import { renderToStaticMarkup } from "react-dom/server";
    import { scratchDir } from ${JSON.stringify(pathToFileURL(path.join(REPO, "scripts/lib/scratch-dir.mjs")).href)};
    import { bundleHarness } from ${JSON.stringify(pathToFileURL(path.join(REPO, "tests/helpers/ssr.mjs")).href)};
    const dir = scratchDir("scratch-probe");
    const mod = await bundleHarness(dir, "probe", [
      'import React, { useState } from "react";',
      'export function Probe() { const [n] = useState(7); return <b>{n}</b>; }',
    ]);
    const html = renderToStaticMarkup(React.createElement(mod.Probe));
    process.stdout.write(JSON.stringify({ dir, html }) + "\\n");
    ${how === "kill" ? 'process.kill(process.pid, "SIGKILL");' : ""}
  `;
  return new Promise((resolve, reject) => {
    const child = spawn(process.execPath, ["--input-type=module", "-e", script], { cwd: REPO, stdio: ["ignore", "pipe", "pipe"] });
    let out = "";
    let err = "";
    child.stdout.on("data", (chunk) => { out += chunk; });
    child.stderr.on("data", (chunk) => { err += chunk; });
    child.on("error", reject);
    child.on("close", (code, signal) => {
      const line = out.trim().split("\n").pop();
      if (!line?.startsWith("{")) reject(new Error(`child printed no result (code ${code}, signal ${signal}): ${err}`));
      else resolve({ code, signal, ...JSON.parse(line) });
    });
  });
}

test("[DBG-01] scratch folders live under the OS temp folder, resolve the repo's packages, and go away with the process", async () => {
  const before = new Set(await readdir(REPO));
  const done = await runChild("exit");
  assert.equal(done.code, 0);
  assert.equal(done.html, "<b>7</b>", "a hook-using bundle in the scratch folder must share the repo's single React");
  const temp = realpathSync(tmpdir());
  assert.ok(realpathSync(path.dirname(path.dirname(done.dir))) === temp, `${done.dir} must sit under ${temp}`);
  assert.equal(existsSync(path.dirname(done.dir)), false, "the scratch root must be removed when the process exits");
  assert.ok(existsSync(path.join(REPO, "node_modules", "react")), "removing the scratch root must not touch the linked node_modules");

  const killed = await runChild("kill");
  assert.equal(killed.signal, "SIGKILL");
  const added = (await readdir(REPO)).filter((name) => !before.has(name));
  assert.deepEqual(added, [], "a killed run must leave nothing new in the repository root");
  await import("node:fs/promises").then(({ rm }) => rm(path.dirname(killed.dir), { recursive: true, force: true }));
});
