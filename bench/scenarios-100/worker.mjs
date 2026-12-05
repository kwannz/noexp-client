// 职责：在独立 HOME 内执行一个具名场景并提交真实结果。
// 边界与依赖：只接受父执行器传入的临时路径，复用场景登记与进程回收观察。
// 核心不变量：运行异常或资源残留均失败，报告先持久化再退出。
import { writeFile } from "node:fs/promises";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { scenarios } from "./registry.mjs";
import { observeResources } from "../app-eval/resources.mjs";
import { validateResult } from "./lib/schema.mjs";

const [id, scratch, dir, relative] = process.argv.slice(2);
const definition = scenarios.find(row => row.id === id);
if (!definition) throw new Error(`unknown scenario ${id}`);
const { run, ...metadata } = definition;
const start = performance.now();
const stopObserving = observeResources();
let result;
function describe(error) {
  return [String(error.stack ?? error), ...(error.errors ?? []).map(describe)].join("\nCaused by: ");
}
try {
  result = { ...metadata, status: "PASS", ...await run({ id, scratch, dir, relative, commands: 1 }) };
} catch (error) {
  result = { ...metadata, status: "FAIL", metrics: {}, evidence: relative, error: describe(error) };
}
try {
  const resources = await stopObserving();
  await writeFile(path.join(dir, "resources.json"), JSON.stringify(resources));
  result.metrics = { ...result.metrics, observedProcesses: resources.sampledIdentities, remainingProcesses: resources.remaining.length };
} catch (error) { result.status = "FAIL"; result.error = `${result.error ?? ""}\n${error.stack ?? error}`; }
result.durationMs = performance.now() - start;
validateResult(result);
await writeFile(path.join(dir, "result.json"), JSON.stringify(result));
