// 职责：验证实际本地 0600 凭据文件及完整测试前后系统钥匙串条目数不变（S1）。
// 边界与依赖：真实 server 使用独立数据目录，全量测试后仅保留 macOS 钥匙串条目计数。
// 核心不变量：不读写旧系统凭据；文件类型、权限与诊断均来自实际运行结果。
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { connect } from "../lib/client.mjs";
import { credentialFileState } from "../lib/credential-file.mjs";
import { startServer } from "../lib/server.mjs";

// Bounds the full Node/Rust suite, including official and gray Rust targets.
// S1 checks completion and credential isolation; elapsed time is not a score threshold.
const TEST_SUITE_TIMEOUT_MS = 600_000;

async function observeLocalCredentials(ctx) {
  const dataDir = path.join(ctx.tmpRoot, "data-S1");
  const server = await startServer({ binary: ctx.binary, dataDir, distDir: ctx.distDir });
  let client;
  try {
    client = await connect(server, null);
    const config = await client.command("get_config");
    const report = await client.command("run_diagnose");
    const item = report.items.find((entry) => entry.subsystem === "keychain");
    return {
      ...credentialFileState(dataDir),
      reportedFile: item?.status === "ok" && item.message.includes("file_0600"),
      noDegradation: config.keychainDegraded === false,
    };
  } finally {
    if (client) client.close();
    await server.stop();
  }
}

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
  const name = "Local credentials use a 0600 file and leave system keychain entries unchanged";
  const threshold = "real file_0600 storage; full suite passes; ai.noexp.workspace entry count unchanged";
  if (ctx.opts.skipSystemKeychain) {
    card.skip(id, name, "must", threshold, "System keychain inventory explicitly disabled; no entry-count claim is made. File storage and full tests are verified separately.");
    return;
  }
  if (process.platform !== "darwin") {
    card.skip(id, name, "must", threshold, "System keychain inventory is only implemented for macOS");
    return;
  }
  const before = keychainEntryCount();
  let credentialBefore;
  try {
    credentialBefore = await observeLocalCredentials(ctx);
  } catch (error) {
    credentialBefore = { error: String(error?.message ?? error) };
  }
  const testStarted = performance.now();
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
  const testDurationMs = performance.now() - testStarted;
  const after = keychainEntryCount();
  let credentialAfter;
  try {
    credentialAfter = credentialFileState(path.join(ctx.tmpRoot, "data-S1"));
  } catch (error) {
    credentialAfter = { error: String(error?.message ?? error) };
  }
  const logDir = path.join(repo, ".test-cache", "keychain");
  fs.mkdirSync(logDir, { recursive: true });
  const logPath = path.join(logDir, `${Date.now()}.log`);
  fs.writeFileSync(logPath, result.stdout + result.stderr);
  const credentialFile = { before: credentialBefore, after: credentialAfter };
  raw.S = {
    before,
    after,
    credentialFile,
    testExitCode: result.status,
    testSignal: result.signal,
    testErrorCode: result.error?.code ?? null,
    testDurationMs,
    testTimeoutMs: TEST_SUITE_TIMEOUT_MS,
    log: path.relative(repo, logPath),
  };
  const filePassed = credentialBefore.regularFile && credentialBefore.mode === "0600" &&
    credentialBefore.reportedFile && credentialBefore.noDegradation &&
    credentialAfter.regularFile && credentialAfter.mode === "0600";
  card.check(id, name, "must", threshold,
    Boolean(filePassed) && !result.error && result.status === 0 && before === after,
    `file=${JSON.stringify(credentialFile)}; tests exit ${result.status}; entries ${before} -> ${after}`,
    `Test configuration: NOEXP_TEST_MODE=1 NOEXP_SECRET_BACKEND=file. Full output: ${raw.S.log}. Keychain inventory is read-only; only counts are retained.`);
}
