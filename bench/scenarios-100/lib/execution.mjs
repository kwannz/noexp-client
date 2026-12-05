// 职责：将既有真实测试、应用探针和基准行接入逐场景证据。
// 边界与依赖：复用 app-eval 命令监督器、Scorecard 与真实服务夹具。
// 核心不变量：零匹配、跳过及异常不能成为 PASS，原有断言原样执行。
import assert from "node:assert/strict";
import { copyFile, mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { command } from "../../app-eval/commands.mjs";
import { output as appOutput, repo } from "../../app-eval/fixture.mjs";
import { Scorecard } from "../../lib/scorecard.mjs";

export async function record(ctx, details, metrics = {}, boundary = "") {
  await writeFile(path.join(ctx.dir, "observations.json"), JSON.stringify(details));
  return { metrics, evidence: `${ctx.relative}/observations.json${boundary ? `；${boundary}` : ""}` };
}
export async function execute(ctx, executable, args, options = {}) {
  await mkdir(appOutput, { recursive: true });
  const label = `bench100-${ctx.id}-${ctx.commands++}`;
  try {
    return await command(label, executable, args, { timeoutMs: 600000, ...options });
  } finally {
    try { await copyFile(path.join(appOutput, `${label}.log`), path.join(ctx.dir, `${label}.log`)); }
    catch (error) { if (error.code !== "ENOENT") throw error; }
  }
}
export function nodeCase(file, pattern, boundary = "") {
  return async ctx => {
    const args = ["scripts/test-ts.mjs", "--test-reporter=spec", "--test-concurrency=1", `--test-name-pattern=${pattern}`, file];
    const result = await execute(ctx, process.execPath, args);
    assert.ok(result.node.tests > 0, "selected Node tests must exist");
    assert.ok(result.node.pass > 0 || result.node.skipped > 0, "test reporter must contain outcomes");
    const measured = await record(ctx, result, { passed: result.node.pass, skipped: result.node.skipped }, boundary);
    return { ...measured, status: result.node.skipped ? "SKIP_ENV" : boundary ? "PASS_LOCAL_CONTRACT" : "PASS" };
  };
}
export function rustCase(crate, target, filter, boundary = "") {
  return async ctx => {
    const result = await execute(ctx, "cargo", ["test", "--locked", "-p", crate,
      ...(crate === "drivers" || crate === "store" || crate === "kernel" ? [] : ["--features", crate === "server" ? "test-gateway" : "net/test-gateway"]),
      ...(target === "lib" ? ["--lib"] : ["--test", target]), filter, "--", "--nocapture", "--test-threads=1"]);
    const passed = result.rust.reduce((n, r) => n + r.pass, 0);
    const ignored = result.rust.reduce((n, r) => n + r.ignored, 0);
    assert.ok(passed + ignored > 0, `Rust selector matched no tests: ${crate}/${target}/${filter}`);
    const log = await readFile(path.join(appOutput, result.log), "utf8");
    const skipped = /(?:\[SKIP|\bSKIP:|skipping .*requires|skipping .*unavailable)/i.test(log) || ignored > 0;
    return { ...await record(ctx, result, { passed, ignored }, boundary || "真实 Rust 产品代码契约；非桌面 GUI 验收"),
      status: skipped ? "SKIP_ENV" : "PASS_LOCAL_CONTRACT" };
  };
}
export function appCase(run, summarize = () => ({})) {
  return async ctx => {
    const measured = await run();
    return record(ctx, measured, summarize(measured));
  };
}
export function legacyCase(run, expectedIds) {
  return async ctx => {
    const card = new Scorecard(), raw = {};
    await run({ repo, binary: process.env.NOEXP_SERVER_BIN, distDir: process.env.NOEXP_TEST_DIST_DIR,
      tmpRoot: ctx.scratch, card, raw, opts: { quick: false, hangCapS: 110 } });
    await record(ctx, { rows: card.rows, raw });
    for (const id of expectedIds) {
      const row = card.rows.find(item => item.id === id);
      assert.ok(row, `missing benchmark observation ${id}`);
      assert.equal(row.status, "PASS", `${id}: ${row.measured}; ${row.detail}`);
    }
    return { metrics: { observations: expectedIds.length }, evidence: `${ctx.relative}/observations.json` };
  };
}
export function sequence(...runs) {
  return async ctx => {
    const values = [];
    for (const [index, run] of runs.entries()) {
      const step = `step-${index + 1}`;
      const child = { ...ctx, dir: path.join(ctx.dir, step), relative: `${ctx.relative}/${step}` };
      await mkdir(child.dir, { recursive: true });
      values.push(await run(child));
      ctx.commands = child.commands;
    }
    return { ...await record(ctx, values, { checks: values.length }),
      status: values.some(r => r.status === "SKIP_ENV") ? "SKIP_ENV" : values.some(r => r.status === "PASS_LOCAL_CONTRACT") ? "PASS_LOCAL_CONTRACT" : "PASS" };
  };
}
