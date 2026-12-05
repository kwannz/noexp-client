// 职责：在独立 HOME 内执行一个具名场景并提交真实结果。
// 边界与依赖：只接受父执行器传入的临时路径，复用场景登记与进程回收观察。
// 核心不变量：运行异常或资源残留均失败，报告先持久化再退出。
import { writeFile, readdir, stat, copyFile, mkdir } from "node:fs/promises";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { scenarios } from "./registry.mjs";
import { observeResources } from "../app-eval/resources.mjs";
import { validateResult } from "./lib/schema.mjs";
import { output as appOutput } from "../app-eval/fixture.mjs";
import { stopTestBundler } from "../../scripts/lib/test-bundler.mjs";

const [id, scratch, dir, relative] = process.argv.slice(2);
const definition = scenarios.find(row => row.id === id);
if (!definition) throw new Error(`unknown scenario ${id}`);
const { run, ...metadata } = definition;
const start = performance.now();
const startedWall = Date.now();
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
// Preserve shared fixture diagnostics before the next scenario can overwrite their filenames.
const artifacts = [];
for (const subdir of ["", "screenshots"]) {
  const sourceDir = path.join(appOutput, subdir);
  let names;
  try { names = await readdir(sourceDir); }
  catch (error) { if (error.code === "ENOENT") continue; throw error; }
  for (const name of names) {
    const source = path.join(sourceDir, name), info = await stat(source);
    if (!info.isFile() || info.mtimeMs < startedWall) continue;
    const targetDir = path.join(dir, "fixture", subdir);
    await mkdir(targetDir, { recursive: true });
    await copyFile(source, path.join(targetDir, name));
    artifacts.push(`${relative}/fixture/${subdir ? subdir + "/" : ""}${name}`);
    if (name.endsWith(".png")) {
      const screenshots = path.resolve(dir, "../../..", "screenshots");
      await mkdir(screenshots, { recursive: true });
      await copyFile(source, path.join(screenshots, `${path.basename(path.dirname(dir))}-${id}-${name}`));
    }
  }
}
await writeFile(path.join(dir, "artifacts.json"), JSON.stringify(artifacts));
// Vite/SSR probes share esbuild's process-wide compiler; this worker owns that lifetime.
stopTestBundler();
try {
  const resources = await stopObserving();
  await writeFile(path.join(dir, "resources.json"), JSON.stringify(resources));
  result.metrics = { ...result.metrics, observedProcesses: resources.sampledIdentities, remainingProcesses: resources.remaining.length };
} catch (error) { result.status = "FAIL"; result.error = [result.error, error.stack ?? String(error)].filter(Boolean).join("\n"); }
result.durationMs = performance.now() - start;
validateResult(result);
await writeFile(path.join(dir, "result.json"), JSON.stringify(result));
