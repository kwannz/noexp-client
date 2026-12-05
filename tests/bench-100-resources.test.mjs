// 职责：验证百场景工作进程结束前释放真实编译器子进程。
// 边界与依赖：使用现有 SSR 构建器、真实 esbuild 和进程身份观察器。
// 核心不变量：先确认编译器确实运行，释放后必须无仍存活的所属进程。
import assert from "node:assert/strict";
import test from "node:test";
import { buildBrowserIife, stopTestBundler } from "../scripts/lib/test-bundler.mjs";
import { descendantProcesses } from "../bench/lib/processes.mjs";
import { observeResources } from "../bench/app-eval/resources.mjs";
test("BENCH-100-01 isolated scenario worker releases the actual shared compiler", async t => {
  t.after(stopTestBundler);
  const finish = observeResources();
  await buildBrowserIife("src/core/account/recovery.ts");
  assert.ok(descendantProcesses(process.pid).some(item => /esbuild.*--service/.test(item.command)));
  stopTestBundler();
  const result = await finish();
  assert.deepEqual(result.remaining, []);
});
