/**
 * 职责：`pnpm test:ts` 的属性与契约测试合并入口，自动发现 `tests/*.test.mjs` 与 `tests/props/*.test.mjs` 并交由 `scripts/test-ts.mjs` 单次预构建并发执行。
 * 边界与依赖：仅位于 `tests/props/` 测试目录，复用 `scripts/test-ts.mjs`，不触碰任何产品代码与构建门禁脚本。
 * 核心不变量/约束：显式传入 CLI 参数时原样透传；无参全量运行时保留 `HEAVY_FIRST` 关键路径调度顺序并转发退出信号与状态码。
 */
import { spawn } from "node:child_process";
import { readdir } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");

const HEAVY_FIRST = [
  "side-chat-real.test.mjs",
  "tool-registry-real.test.mjs",
  "tool-panes-real.test.mjs",
  "motion-presence-browser.test.mjs",
  "web-open-session.test.mjs",
  "motion-app-real.test.mjs",
];

async function listSuiteFiles(relDir) {
  try {
    const entries = await readdir(path.join(repoRoot, relDir), { withFileTypes: true });
    return entries
      .filter((entry) => entry.isFile() && entry.name.endsWith(".test.mjs"))
      .map((entry) => entry.name)
      .sort();
  } catch (err) {
    if (err && err.code === "ENOENT") return [];
    throw err;
  }
}

async function discoverAllTargets() {
  const rootFiles = await listSuiteFiles("tests");
  const rank = new Map(HEAVY_FIRST.map((name, idx) => [name, idx]));
  rootFiles.sort((a, b) => {
    const ra = rank.has(a) ? rank.get(a) : HEAVY_FIRST.length;
    const rb = rank.has(b) ? rank.get(b) : HEAVY_FIRST.length;
    return ra !== rb ? ra - rb : a.localeCompare(b);
  });
  const propFiles = await listSuiteFiles(path.join("tests", "props"));
  return [
    ...rootFiles.map((name) => path.join("tests", name)),
    ...propFiles.map((name) => path.join("tests", "props", name)),
  ];
}

const userArgs = process.argv.slice(2);
const targets = userArgs.length > 0 ? userArgs : await discoverAllTargets();
const child = spawn(process.execPath, [path.join("scripts", "test-ts.mjs"), ...targets], {
  cwd: repoRoot,
  env: process.env,
  stdio: "inherit",
});

for (const sig of ["SIGINT", "SIGTERM"]) {
  process.on(sig, () => {
    if (child.exitCode === null && child.signalCode === null) {
      child.kill(sig);
    }
  });
}

child.on("error", (err) => {
  process.stderr.write(`[test:ts] ${err.stack ?? err.message}\n`);
  process.exit(1);
});

child.on("exit", (code, signal) => {
  if (signal) {
    process.exit(signal === "SIGINT" ? 130 : 143);
  }
  process.exit(code ?? 1);
});
