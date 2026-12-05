// 职责：执行本轮 release CLI 状态、诊断与一次性提示。
// 边界与依赖：CLI 与服务共用临时凭据文件，只连接已启动的环回网关。
// 核心不变量：状态来自实际进程输出，命令成功必须同时核验输出正文。
import assert from "node:assert/strict";
import { readFile, stat } from "node:fs/promises";
import path from "node:path";
import { startGroup } from "../../lib/group.mjs";
import { repo, output as appOutput } from "../../app-eval/fixture.mjs";
import { execute, record } from "./execution.mjs";
export async function cliProbe(ctx, action) {
  const result = await execute(ctx, process.env.NOEXP_BENCH_CLI_BIN, ["--db", path.join(ctx.scratch, "cli.db"), action]);
  const raw = await readFile(path.join(appOutput, result.log), "utf8");
  const parsed = JSON.parse(raw);
  assert.doesNotMatch(raw, /loopback-only-bench-token/);
  assert.equal((await stat(path.join(ctx.scratch, ".noexp_secret"))).mode & 0o777, 0o600);
  if (action === "status") { assert.equal(parsed.hasApiKey, false); assert.equal(parsed.signedIn, false); }
  else assert.ok(JSON.stringify(parsed).includes("checks") || JSON.stringify(parsed).includes("items"), "structured diagnostic checks required");
  return record(ctx, { command: result.command, result: parsed }, { exitCode: result.exitCode, bytes: Buffer.byteLength(raw) });
}
export async function cliPrompt(ctx) {
  const g = await startGroup({ repo, tmpRoot: ctx.scratch, binary: process.env.NOEXP_SERVER_BIN, distDir: process.env.NOEXP_TEST_DIST_DIR }, ctx.id);
  try {
    const reply = "release-cli-real-answer-中文";
    g.gateway.on(ctx.id, { chunks: [reply] });
    g.client.close(); await g.server.stop();
    const result = await execute(ctx, process.env.NOEXP_BENCH_CLI_BIN,
      ["--db", g.server.dbPath, "--cwd", ctx.scratch, "--mode", "plan", "-p", `[[${ctx.id}]] answer`],
      { env: { NOEXP_TEST_GATEWAY_ADDR: `127.0.0.1:${g.gateway.port}` } });
    const raw = await readFile(path.join(appOutput, result.log), "utf8");
    assert.equal(raw.trim(), reply);
    assert.equal(g.gateway.byTag(ctx.id).length, 1);
    return record(ctx, { stdout: raw, command: result.command }, { exitCode: result.exitCode, requests: 1 });
  } finally { await g.stop(); }
}
