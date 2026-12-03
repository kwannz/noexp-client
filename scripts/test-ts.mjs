/**
 * 职责：`pnpm test:ts` 的统一入口；并行一次性预构建 server 二进制、生产 dist/、Tailwind CSS 并启动共享 Chromium 池，随后调度 node --test 并发执行。
 * 边界与依赖：位于 scripts/ 测试调度层，仅向子进程传递 JS 测试夹具读取的环境变量，绝不修改 Rust 产品代码或放宽任何断言。
 * 核心不变量：退出（含失败、SIGINT、SIGTERM）时严格 LIFO 释放 Chromium 池与临时目录，确保零孤儿进程与零环境残留。
 */
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdtemp, readdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { run as runNodeTests } from "node:test";
import { spec as specReporter } from "node:test/reporters";
import { fileURLToPath } from "node:url";
import { build as viteBuild } from "vite";
import { startChromiumPool } from "./lib/chromium-pool.mjs";
import { compileTailwindCss } from "./lib/test-bundler.mjs";

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const serverHelperUrl = new URL("./lib/server-binary.mjs", import.meta.url).href;

// LPT (longest-processing-time-first) hints for the top critical-path files so they start at t=0
// alongside non-browser tests instead of creating a 12-way Chromium burst.
const HEAVY_FIRST = [
  "side-chat-real.test.mjs",
  "tool-registry-real.test.mjs",
  "tool-panes-real.test.mjs",
  "motion-presence-browser.test.mjs",
  "web-open-session.test.mjs",
  "motion-app-real.test.mjs",
];

async function discoverDefaultTestFiles() {
  const entries = (await readdir(path.join(repoRoot, "tests")))
    .filter((name) => name.endsWith(".test.mjs"))
    .sort();
  const rank = new Map(HEAVY_FIRST.map((name, idx) => [name, idx]));
  entries.sort((a, b) => {
    const ra = rank.has(a) ? rank.get(a) : HEAVY_FIRST.length;
    const rb = rank.has(b) ? rank.get(b) : HEAVY_FIRST.length;
    return ra !== rb ? ra - rb : a.localeCompare(b);
  });
  return entries.map((name) => path.join("tests", name));
}

function detectChromiumExecutable() {
  const explicit = process.env.NOEXP_TEST_CHROMIUM_BIN?.trim();
  if (explicit) return existsSync(explicit) ? explicit : null;
  const windows = [process.env.ProgramFiles, process.env["ProgramFiles(x86)"]].filter(Boolean);
  return [
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
    "/usr/bin/google-chrome",
    ...windows.map((dir) => path.join(dir, "Google", "Chrome", "Application", "chrome.exe")),
  ].find(existsSync) ?? null;
}

function prebuildServerAsync() {
  return new Promise((resolve, reject) => {
    const child = spawn(
      process.execPath,
      ["--input-type=module", "-e", `import(${JSON.stringify(serverHelperUrl)}).then((m) => process.stdout.write(m.serverBinary().path))`],
      { cwd: repoRoot, stdio: ["ignore", "pipe", "pipe"] },
    );
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk) => { stdout += chunk; });
    child.stderr.on("data", (chunk) => { stderr += chunk; });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code === 0 && stdout.trim()) resolve(stdout.trim());
      else reject(new Error(`Server prebuild exited ${code}: ${stderr.trim()}`));
    });
  });
}

function resolveConcurrency() {
  const fromEnv = Number(process.env.NOEXP_TEST_CONCURRENCY);
  if (Number.isInteger(fromEnv) && fromEnv >= 1) return fromEnv;
  const cpus = typeof os.availableParallelism === "function" ? os.availableParallelism() : os.cpus().length;
  // Leave ~25% CPU headroom for Chromium renderer/GPU threads and isolated shutdown watchdogs.
  return Math.max(4, Math.min(12, Math.floor(cpus * 0.75)));
}

async function main() {
  const userArgs = process.argv.slice(2);
  const hasExplicitConcurrency = userArgs.some((arg) => arg === "--test-concurrency" || arg.startsWith("--test-concurrency="));
  const testTargets = userArgs.length > 0 ? userArgs : await discoverDefaultTestFiles();
  const concurrency = resolveConcurrency();

  const scratch = await mkdtemp(path.join(os.tmpdir(), "noexp-test-ts-"));
  let pool = null;
  let testChild = null;
  let cleaning = null;

  async function cleanup() {
    if (cleaning) return cleaning;
    cleaning = (async () => {
      if (testChild && testChild.exitCode === null && testChild.signalCode === null) {
        try { testChild.kill("SIGTERM"); } catch { /* exited */ }
      }
      if (pool) {
        await pool.stop().catch((err) => {
          process.stderr.write(`[test-ts] failed to stop Chromium pool: ${err.message}\n`);
        });
      }
      await rm(scratch, { recursive: true, force: true }).catch(() => {});
    })();
    return cleaning;
  }

  for (const sig of ["SIGINT", "SIGTERM"]) {
    process.once(sig, () => {
      cleanup().finally(() => process.exit(sig === "SIGINT" ? 130 : 143));
    });
  }

  try {
    const childEnv = { ...process.env };
    const prebuildTasks = [];

    if (!childEnv.NOEXP_SERVER_BIN?.trim()) {
      prebuildTasks.push(
        prebuildServerAsync().then((serverPath) => {
          childEnv.NOEXP_SERVER_BIN = serverPath;
          childEnv.NOEXP_SERVER_BIN_AUTO = "1";
        }),
      );
    }

    if (!childEnv.NOEXP_TEST_DIST_DIR?.trim()) {
      const distDir = path.join(scratch, "dist");
      prebuildTasks.push(
        viteBuild({ root: repoRoot, logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } }).then(() => {
          childEnv.NOEXP_TEST_DIST_DIR = distDir;
        }),
      );
    }

    if (!childEnv.NOEXP_TEST_TAILWIND_CSS?.trim()) {
      const cssFile = path.join(scratch, "tailwind.css");
      prebuildTasks.push(
        compileTailwindCss().then(async (css) => {
          await writeFile(cssFile, css);
          childEnv.NOEXP_TEST_TAILWIND_CSS = cssFile;
        }),
      );
    }

    const chromiumBin = detectChromiumExecutable();
    if (chromiumBin && !childEnv.NOEXP_TEST_CHROMIUM_BROKER?.trim()) {
      prebuildTasks.push(
        startChromiumPool(chromiumBin, { eager: true }).then((started) => {
          pool = started;
          childEnv.NOEXP_TEST_CHROMIUM_BROKER = started.brokerUrl;
          childEnv.NOEXP_TEST_CHROMIUM_TOKEN = started.token;
          childEnv.NOEXP_TEST_CHROMIUM_POOL_BIN = chromiumBin;
        }),
      );
    }

    await Promise.all(prebuildTasks);

    const hasCustomFlags = userArgs.some((arg) => arg.startsWith("-"));
    let exitCode = 0;

    if (!hasCustomFlags) {
      // Programmatic `node:test` `run()` preserves LPT file order (CLI `node --test` re-sorts
      // alphabetically, delaying late-alphabet heavy files like `side-chat-real.test.mjs`).
      // Each file still runs in its own isolated child process (`isolation: "process"`).
      Object.assign(process.env, childEnv);
      const files = testTargets.map((target) => path.resolve(repoRoot, target));
      let failed = false;
      const stream = runNodeTests({ files, concurrency, isolation: "process" });
      stream.on("test:fail", () => { failed = true; });
      const formatted = stream.compose(specReporter);
      formatted.pipe(process.stdout);
      await new Promise((resolve, reject) => {
        formatted.once("end", resolve);
        formatted.once("error", reject);
        stream.once("error", reject);
      });
      exitCode = failed ? 1 : 0;
    } else {
      const nodeArgs = ["--test"];
      if (!hasExplicitConcurrency) nodeArgs.push(`--test-concurrency=${concurrency}`);
      nodeArgs.push(...testTargets);

      exitCode = await new Promise((resolve, reject) => {
        testChild = spawn(process.execPath, nodeArgs, {
          cwd: repoRoot,
          env: childEnv,
          stdio: "inherit",
        });
        testChild.once("error", reject);
        testChild.once("close", (code, signal) => {
          if (signal) resolve(1);
          else resolve(code ?? 1);
        });
      });
    }

    await cleanup();
    process.exit(exitCode);
  } catch (err) {
    process.stderr.write(`[test-ts] ${err.stack ?? err.message}\n`);
    await cleanup();
    process.exit(1);
  }
}

await main();
