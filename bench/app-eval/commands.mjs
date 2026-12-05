// 职责：执行可复跑的既有真实交互、内核和全量基准，并保存逐命令证据。
// 边界与依赖：只启动项目现有入口；不改变测试断言、环境门槛或性能阈值。
// 核心不变量：退出码、失败数与跳过数分别记录，命令退出零不能掩盖基准失败。
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createWriteStream } from "node:fs";
import { finished } from "node:stream/promises";
import { readFile, readdir, copyFile } from "node:fs/promises";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { setTimeout as delay } from "node:timers/promises";
import { descendantProcesses, processStates } from "../lib/processes.mjs";
import { repo, output } from "./fixture.mjs";

export async function command(id, executable, args, options = {}) {
  const log = path.join(output, `${id}.log`), stream = createWriteStream(log);
  const start = performance.now();
  const child = spawn(executable, args, { cwd: repo, env: { ...process.env, ...options.env }, stdio: ["ignore", "pipe", "pipe"] });
  child.stdout.pipe(stream, { end: false }); child.stderr.pipe(stream, { end: false });
  let timer, timedOut = false, reap = Promise.resolve();
  async function stopOwned() {
    const owned = processStates([child.pid, ...descendantProcesses(child.pid).map((item) => item.pid)]);
    const identities = new Set(owned.map((item) => `${item.pid}:${item.startedAt}`));
    const signal = (name) => {
      for (const item of processStates(owned.map((entry) => entry.pid)).reverse()) {
        if (!identities.has(`${item.pid}:${item.startedAt}`)) continue;
        try { process.kill(item.pid, name); } catch (error) { if (error.code !== "ESRCH") throw error; }
      }
    };
    signal("SIGTERM");
    await delay(5000);
    signal("SIGKILL");
  }
  const code = await new Promise((resolve, reject) => {
    timer = setTimeout(() => { timedOut = true; reap = stopOwned(); reap.catch(reject); }, options.timeoutMs ?? 1800000);
    child.once("error", reject);
    child.once("close", (exitCode, signal) => resolve({ exitCode, signal }));
  }).finally(() => { clearTimeout(timer); stream.end(); });
  await finished(stream);
  await reap;
  const text = await readFile(log, "utf8");
  assert.equal(timedOut, false, `${id} exceeded its watchdog; see ${log}`);
  assert.equal(code.exitCode, 0, `${id} failed (${code.signal ?? code.exitCode}); see ${log}\n${text.slice(-1800)}`);
  const node = Object.fromEntries(["tests", "pass", "fail", "cancelled", "skipped"].map((name) => [name, Number(new RegExp(`ℹ ${name} (\\d+)`).exec(text)?.[1] ?? 0)]));
  const rust = [...text.matchAll(/test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored/g)].map((m) => ({ pass: Number(m[1]), fail: Number(m[2]), ignored: Number(m[3]) }));
  assert.equal(node.fail + node.cancelled + rust.reduce((sum, row) => sum + row.fail, 0), 0);
  return { command: [executable, ...args], seconds: (performance.now() - start) / 1000, log: path.relative(output, log), ...code, node, rust, skippedLines: text.split("\n").filter((line) => /# SKIP|\[SKIP|ignored$/.test(line)) };
}

export const nodeSuite = (id, files) => async () => {
  const result = await command(id, process.execPath, ["scripts/test-ts.mjs", ...files]);
  assert.ok(result.node.pass > 0, `${id} must execute passing tests`);
  return result;
};
export const rustSuite = (id, crate, targets) => async () => {
  const features = crate === "drivers" ? [] : ["--features", crate === "server" ? "test-gateway" : "net/test-gateway"];
  const result = await command(id, "cargo", ["test", "-p", crate, ...features, "--locked", ...targets.flatMap((name) => ["--test", name])]);
  assert.ok(result.rust.reduce((sum, row) => sum + row.pass, 0) > 0, `${id} must execute passing tests`);
  return result;
};

export async function buildApplication() {
  return { frontend: await command("build-frontend", "pnpm", ["build"]), binaries: await command("build-server", "cargo", ["build", "-p", "server", "--features", "test-gateway", "--locked"]) };
}

export async function fullBenchmark() {
  const label = `app-eval-${Date.now()}`;
  const execution = await command("full-benchmark", process.execPath, ["bench/run.mjs", "--skip-build", `--label=${label}`]);
  const file = (await readdir(path.join(repo, "bench/results"))).find((name) => name.endsWith(`-${label}.json`));
  assert.ok(file, "full benchmark must produce structured evidence");
  const source = path.join(repo, "bench/results", file), target = path.join(output, "benchmark.json");
  await copyFile(source, target);
  const results = JSON.parse(await readFile(source, "utf8"));
  assert.equal(results.meta.options.quick, false);
  const rows = results.scorecard;
  assert.ok(Array.isArray(rows), "benchmark rows required");
  assert.equal(rows.filter((row) => row.kind === "must" && row.status === "FAIL").length, 0, "all must-pass assertions remain enforced");
  for (const id of ["B8", "B9", "B0", "S1"]) assert.equal(rows.find((row) => row.id === id)?.status, "PASS", `${id} must execute`);
  return { execution, artifact: "benchmark.json", meta: results.meta, rows, raw: results.raw };
}
