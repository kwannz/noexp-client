// 职责：记录真实本机驱动版本与未具备的隔离验收环境。
// 边界与依赖：只读探针，不触碰个人浏览器配置或执行全局 Stop。
// 核心不变量：缺少专用配置时跳过实际控制动作，绝不伪称跨 OS 通过。
import { access } from "node:fs/promises";
import { execute, record } from "./execution.mjs";

export function unavailable(reason) {
  return async ctx => ({ ...await record(ctx, { platform: process.platform, reason }, { environmentAvailable: false }, reason), status: "SKIP_ENV" });
}
export async function egoProbe(ctx) {
  const executable = process.env.NOEXP_BENCH_EGO_BIN;
  try { await access(executable); }
  catch { return unavailable("ego-browser 可执行文件不存在")(ctx); }
  const result = await execute(ctx, executable, ["--version"], { timeoutMs: 30000 });
  return { ...await record(ctx, { result, reason: "未提供专用 NOEXP_EGO_CONTRACT_PROFILE 和固定 HTTPS 测试站点；未操作用户日常配置" }, { versionProbeExecuted: true }), status: "SKIP_ENV" };
}
export async function cuaProbe(ctx) {
  const executable = process.env.NOEXP_BENCH_CUA_BIN;
  try { await access(executable); }
  catch { return unavailable("cua-driver 可执行文件不存在")(ctx); }
  const results = [];
  for (const args of [["--version"], ["doctor", "--json"], ["permissions", "status", "--json"]]) results.push(await execute(ctx, executable, args, { timeoutMs: 60000 }));
  return { ...await record(ctx, results, { readonlyProbes: results.length }, "真实版本、健康及权限报告；窗口动作未执行"), status: "PASS_LOCAL_CONTRACT" };
}
