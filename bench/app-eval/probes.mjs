// 职责：记录真实 CLI、驱动版本及外部验收环境边界。
// 边界与依赖：只读本机探针；CLI 使用临时数据库和默认本地密钥后端。
// 核心不变量：缺失的公网账户、远端主机和原生证明器明确未测，不以协议对端替代。
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtemp, rm, stat, readFile, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { command } from "./commands.mjs";
import { repo, output } from "./fixture.mjs";

export async function localProbes() {
  const dataDir = await mkdtemp(path.join(os.tmpdir(), "noexp-app-cli-probe-"));
  const executable = path.join(repo, "target/debug/noexp");
  const env = { ...process.env, NOEXP_SECRET_BACKEND: undefined };
  const rows = [];
  try {
    for (const action of ["status", "diagnose"]) {
      rows.push(await command(`cli-${action}`, executable, ["--db", path.join(dataDir, "profile.db"), action], { env, timeoutMs: 60000 }));
    }
    const secret = await stat(path.join(dataDir, ".noexp_secret"));
    assert.ok(secret.isFile());
    assert.equal(secret.mode & 0o777, 0o600);
    const status = JSON.parse(await readFile(path.join(output, "cli-status.log"), "utf8"));
    assert.equal(status.hasApiKey, false);
    const cua = path.join(os.homedir(), ".local/bin/cua-driver");
    rows.push(await command("cua-version", cua, ["--version"], { timeoutMs: 30000 }));
    rows.push(await command("cua-doctor", cua, ["doctor", "--json"], { timeoutMs: 60000 }));
    rows.push(await command("cua-permissions", cua, ["permissions", "status", "--json"], { timeoutMs: 60000 }));
    const ego = path.join(os.homedir(), ".local/bin/ego-browser");
    rows.push(await command("ego-version", ego, ["--version"], { timeoutMs: 30000 }));
    return { rows, credentialFile: { regularFile: true, mode: "0600" }, scope: "独立临时目录，无凭据首启；公网账户不包含在此探针结果中" };
  } finally { await rm(dataDir, { recursive: true, force: true }); }
}

export async function externalBoundaries() {
  const kani = spawnSync("cargo", ["kani", "--version"], { encoding: "utf8", timeout: 15000 });
  const tlc = spawnSync("tlc", ["-help"], { encoding: "utf8", timeout: 15000 });
  const rows = [
    { id: "PUBLIC-GATEWAY", status: "UNTESTED", reason: "未提供用于本次隔离验收的真实 ai.noexp.net 已登录账号；OAuth/计费协议回归使用允许的外部 HTTP 对端，不能代替公网账户验收" },
    { id: "REMOTE-SSH", status: "UNTESTED", reason: process.env.NOEXP_ACCEPT_SSH_HOST ? "已检测到远端别名配置，须另附实际远端验收记录；本套件 SSH 只连接临时本机 sshd" : "NOEXP_ACCEPT_SSH_HOST 未配置；本机受控 sshd 独立执行" },
    { id: "NATIVE-KANI", status: "UNTESTED", reason: kani.status === 0 ? "已安装；原生证明以 verify:formal --require-native 的独立记录为准" : "cargo-kani 未安装，保留 SKIP-NATIVE" },
    { id: "NATIVE-TLC", status: "UNTESTED", reason: tlc.status === 0 ? "已安装；原生模型检查以 verify:formal --require-native 的独立记录为准" : "tlc 未安装，保留 SKIP-NATIVE" },
    { id: "EGO-PROFILE-HTTPS", status: "UNTESTED", reason: "未提供专用 Ego 测试配置与 HTTPS 固件；保留 M14b 的环境说明。已另行真实 Ego 空间手动巡检" },
    { id: "OTHER-NATIVE-OS", status: "UNTESTED", reason: "本机是 macOS；没有 Linux/Windows 原生 UI 与沙箱验收机器" },
    { id: "COMPETITOR-TIMING", status: "UNTESTED", reason: "未运行同硬件、同工作负载的 Codex/Cursor 性能试验；对照表仅表示能力维度" },
  ];
  await writeFile(path.join(output, "external-boundaries.json"), JSON.stringify(rows, null, 2));
  return rows;
}
