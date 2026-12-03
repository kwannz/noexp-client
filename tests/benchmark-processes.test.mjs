import test from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { descendantProcesses } from "../bench/lib/processes.mjs";
import { HarnessError, renderMarkdown, Scorecard } from "../bench/lib/scorecard.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";

const IDLE = "setTimeout(() => {}, 60000)";

// Bench J1 aborted with "spawnSync ps ENOBUFS": the helper read every process's full command line
// into the default 1 MiB buffer. Unrelated processes with long command lines must not matter.
test("[BENCH-J1-01] descendantProcesses finds a server's child while other processes' command lines exceed 1 MiB", async (t) => {
  const noise = [1, 2, 3].map(() => spawn(process.execPath, ["-e", IDLE, "n".repeat(400 * 1024)], { stdio: "ignore" }));
  const marker = `bench-j1-child-${process.pid}`;
  const root = spawn(process.execPath, ["-e", `
    const child = require("node:child_process").spawn(process.execPath, ["-e", ${JSON.stringify(IDLE)}, ${JSON.stringify(marker)}], { stdio: "ignore" });
    process.stdout.write(String(child.pid) + "\\n");
    ${IDLE};
  `], { stdio: ["ignore", "pipe", "ignore"] });
  deferCleanup(t, () => {
    for (const p of [...noise, root]) p.kill("SIGKILL");
  });
  const [line] = await once(root.stdout, "data");
  const childPid = Number(String(line).trim());
  deferCleanup(t, () => process.kill(childPid, "SIGKILL"));

  const found = descendantProcesses(root.pid);
  assert.deepEqual(found.map((p) => ({ pid: p.pid, ppid: p.ppid })), [{ pid: childPid, ppid: root.pid }]);
  assert.ok(found[0].command.includes(marker), `the child's command line must be read: ${found[0].command}`);
  assert.deepEqual(descendantProcesses(childPid), []);
});

test("[BENCH-J1-01] a process table that cannot be read is a harness error on the scorecard, not 'not observed'", (t) => {
  const path = process.env.PATH;
  deferCleanup(t, () => { process.env.PATH = path; });
  process.env.PATH = "";
  let thrown;
  try {
    descendantProcesses(process.pid);
  } catch (err) {
    thrown = err;
  }
  process.env.PATH = path;
  assert.ok(thrown instanceof HarnessError, `expected a HarnessError, got ${thrown}`);

  const card = new Scorecard();
  card.aborted("J1", "Demo MCP plugin", "scored", "callable", thrown);
  card.aborted("J2", "Managed terminal stop", "scored", "within 1 s", new Error("HTTP 500 from start_terminal"));
  const [harness, product] = card.rows;
  assert.equal(harness.measured, "harness error");
  assert.match(harness.detail, /^benchmark harness error, not a product result: ps -axo pid=,ppid= could not run/);
  assert.equal(product.measured, "not observed");
  assert.equal(product.detail, "scenario aborted: HTTP 500 from start_terminal");
  const markdown = renderMarkdown(card, { startedAt: "now", commit: "test", profile: "debug", durationS: 0, host: "test" });
  assert.match(markdown, /\| J1 \| Demo MCP plugin \| scored \| callable \| harness error \| SKIP \(benchmark harness error, not a product result: /);
});
