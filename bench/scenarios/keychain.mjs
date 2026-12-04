// 职责：验证完整测试套件（`pnpm test`）执行前后系统钥匙串 `ai.noexp.workspace` 条目数绝对不变（S1）。
// 边界与依赖：归属 `bench/scenarios`，在文件密钥后端模式下运行全量 TS 与 Rust 测试并只读统计 macOS 钥匙串。
// 核心不变量/约束：自动化测试严禁向真实系统钥匙串写入或泄漏任何条目（`before === after`）。
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const TEST_SUITE_TIMEOUT_MS = 300_000;

function keychainEntryCount() {
  const result = spawnSync("security", ["dump-keychain"], { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  if (result.error || result.status !== 0) {
    throw new Error("Cannot count system keychain entries; security output withheld");
  }
  return [...result.stdout.matchAll(/"svce"<blob>="ai\.noexp\.workspace"/g)].length;
}

export async function runKeychain(ctx) {
  const { repo, card, raw } = ctx;
  const id = "S1";
  const name = "Full test suite leaves system keychain entry count unchanged";
  const threshold = "full suite passes; ai.noexp.workspace entry count unchanged";
  if (process.platform !== "darwin") {
    card.skip(id, name, "must", threshold, "System keychain inventory is only implemented for macOS");
    return;
  }
  const before = keychainEntryCount();
  const result = spawnSync("pnpm", ["test"], {
    cwd: repo,
    env: {
      ...process.env,
      NOEXP_TEST_MODE: "1",
      NOEXP_SECRET_BACKEND: "file",
      NOEXP_TEST_CONCURRENCY: process.env.NOEXP_TEST_CONCURRENCY ?? "4",
    },
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
    timeout: TEST_SUITE_TIMEOUT_MS,
  });
  const after = keychainEntryCount();
  const logDir = path.join(repo, ".test-cache", "keychain");
  fs.mkdirSync(logDir, { recursive: true });
  const logPath = path.join(logDir, `${Date.now()}.log`);
  fs.writeFileSync(logPath, result.stdout + result.stderr);
  raw.S = { before, after, testExitCode: result.status, testSignal: result.signal, log: path.relative(repo, logPath) };
  card.check(id, name, "must", threshold,
    !result.error && result.status === 0 && before === after,
    `tests exit ${result.status}; entries ${before} -> ${after}`,
    `Test configuration: NOEXP_TEST_MODE=1 NOEXP_SECRET_BACKEND=file. Full output: ${raw.S.log}. Keychain inventory is read-only; only counts are retained.`);
}
