#!/usr/bin/env node
// 职责：编排真实应用层交互与性能验收，输出 JSON 和中文评分卡。
// 边界与依赖：复用已构建生产前端、服务和独立 CDP 浏览器；证据写入忽略目录。
// 核心不变量：断言失败保留原始错误并退出非零，未执行的场景不冒充通过。
import { execFileSync } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { output, repo } from "./fixture.mjs";
import { visualMatrix, settingsDraftReload } from "./visual.mjs";
import { startupTiming, streamingTiming, searchTiming } from "./performance.mjs";
import { terminalInteraction } from "./terminal.mjs";
import { lanTerminal } from "./lan.mjs";
import { mentionsInput } from "./mentions.mjs";
import { recipeRoundTrip } from "./recipes.mjs";
import { stability } from "./stability.mjs";
import { buildApplication, fullBenchmark, nodeSuite, rustSuite } from "./commands.mjs";
import { localProbes, externalBoundaries } from "./probes.mjs";
import { observeResources } from "./resources.mjs";
import { markdown, comparisonBoundary, references, triage } from "./report.mjs";

const cases = [
  ["A-startup", "启动、FCP 与可输入时延", startupTiming],
  ["A-streaming", "200 条历史与 500+ 增量的实际生产渲染", streamingTiming],
  ["A-search", "220+ 对话中英文搜索", searchTiming],
  ["A-visual", "双尺寸三语布局与全页导航", visualMatrix],
  ["B-settings", "设置未保存草稿重载恢复", settingsDraftReload],
  ["B-mentions", "文件/目录/diff/git 键盘补全与实际 IME", mentionsInput],
  ["B-terminal", "十轮真实 PTY 键盘、缩放、审批后台与 Stop/Kill", terminalInteraction],
  ["B-lan", "真实非回环 LAN 输入禁用和 ACC-040", lanTerminal],
  ["B-coding", "真实动态规则、多 hunk 评审与交互回归", nodeSuite("coding-interactions", [
    "tests/p9-workspace-mentions-real.test.mjs",
    "tests/p9-history-composer-real.test.mjs",
    "tests/review-plain-folder-real.test.mjs",
    "tests/pi-extension.test.mjs",
    "tests/terminal-approval-ready-real.test.mjs",
    "tests/terminal-input-order-real.test.mjs",
    "tests/terminal-stop-ready-real.test.mjs",
    "tests/compaction-availability-real.test.mjs",
    "tests/settings-runtime-copy-real.test.mjs",
  ])],
  ["B-wal", "SQLite/Git/pi WAL 崩溃恢复及历史所有权", rustSuite("wal-history", "app", ["p9_undo", "p9_undo_live_pi", "p9_history_ownership", "p9_terminal_history", "p9_review_commands"])],
  ["C-controls", "插话、队列、草稿、审批快照、委派并发", nodeSuite("run-controls", ["tests/side-queue-real.test.mjs", "tests/side-draft-reload-real.test.mjs", "tests/workflow-snapshots-real.test.mjs", "tests/p9-chrome-real.test.mjs", "tests/delegate-working-tree-real.test.mjs", "tests/delegation-benchmark-real.test.mjs"])],
  ["C-cli", "实际 CLI/RPC 成功、错误、取消、空、Steer/FollowUp/Ask/EOF", rustSuite("cli-rpc", "server", ["cli_rpc", "cli_hardening", "cli_shutdown_ssh"])],
  ["D-gtm-ssh", "真实 OAuth/CLI 登录、余额与本机 sshd 浏览器闭环", nodeSuite("gtm-ssh-interactions", ["tests/gtm-and-streaming-real.test.mjs", "tests/cli-login-real.test.mjs", "tests/ssh-environment-real.test.mjs", "tests/terminal-pty.test.mjs"])],
  ["D-recipes", "真实配方下载文件往返及暂停导入", recipeRoundTrip],
  ["D-account", "OAuth 刷新、撤销、账户错误与真实 HTTP 回调", rustSuite("account-protocol", "net", ["account_oauth", "account_lifecycle", "account_bootstrap"])],
  ["D-probes", "真实 noexp status/diagnose 与 CUA/Ego 版本探针", localProbes],
  ["E-redteam", "不可变 pi 红队与真实电脑控制 Stop 边界", rustSuite("pi-redteam-computer", "app", ["pi_redteam_e2e", "computer_global_stop", "computer_use_e2e"])],
  ["E-drivers", "真实 pi OS 沙箱、子进程回收与受控本机 SSH", rustSuite("native-drivers", "drivers", ["pi_sandbox_tests", "pi_pool_and_lock_tests", "ssh_local_sshd_tests", "ssh_cancel_settle", "ssh_owned_shutdown", "workspace_host_tests"])],
  ["E-stability", "二十轮真实对话、十次工作区切换和 RSS 趋势", stability],
  ["F-full-benchmark", "全量非 quick 基准：必过项及旧评分项分诊", fullBenchmark],
];

const args = process.argv.slice(2);
const onlyArg = args.find((arg) => arg.startsWith("--only="));
if (args.some((arg) => !arg.startsWith("--only="))) throw new Error("Usage: pnpm bench:app [--only=<case-id,...>]");
const only = onlyArg ? new Set(onlyArg.slice(7).split(",")) : null;
if (only && [...only].some((id) => !cases.some((row) => row[0] === id))) throw new Error("Unknown application evaluation case");
await mkdir(output, { recursive: true });
const card = {
  id: "APP-QA-BENCH-01", startedAt: new Date().toISOString(),
  sha: execFileSync("git", ["rev-parse", "HEAD"], { cwd: repo, encoding: "utf8" }).trim(),
  dirtyPaths: execFileSync("git", ["status", "--porcelain"], { cwd: repo, encoding: "utf8" }).trim().split("\n").filter(Boolean),
  scope: only ? [...only] : "all", rows: [],
  comparisonBoundary, references, triage, external: await externalBoundaries(),
};
function errorValue(error) {
  return { message: String(error?.message ?? error), stack: error?.stack, causes: error?.errors?.map(errorValue) };
}
async function persist() {
  await writeFile(path.join(output, "scorecard.json"), JSON.stringify(card, null, 2));
  await writeFile(path.join(output, "scorecard.md"), markdown(card));
}
const stopObserving = observeResources();
try {
  if (!only) card.build = await buildApplication();
  for (const [id, name, run] of cases) {
    if (only && !only.has(id)) continue;
    process.stdout.write(`[app-eval] ${id} ${name}\n`);
    const start = performance.now();
    try {
      const measured = await run();
      card.rows.push({ id, name, status: measured?.status ?? "PASS", seconds: (performance.now() - start) / 1000, measured });
    } catch (error) {
      card.rows.push({ id, name, status: "FAIL", seconds: (performance.now() - start) / 1000, error: errorValue(error) });
      process.stderr.write(`[app-eval] FAIL ${id}: ${error?.stack ?? error}\n`);
    }
    await persist();
  }
} catch (error) {
  card.rows.push({ id: "BUILD", name: "生产产物构建或报告写入", status: "FAIL", seconds: 0, error: errorValue(error) });
  process.stderr.write(`[app-eval] ${error?.stack ?? error}\n`);
}
try { card.resources = await stopObserving(); }
catch (error) {
  card.rows.push({ id: "E-owned-processes", name: "退出后拥有的进程清理", status: "FAIL", seconds: 0, error: errorValue(error) });
}
card.finishedAt = new Date().toISOString();
await persist();
if (card.rows.some((row) => row.status === "FAIL")) process.exitCode = 1;
process.stdout.write(`[app-eval] ${card.rows.filter((row) => row.status === "PASS").length} PASS / ${card.rows.filter((row) => row.status === "FAIL").length} FAIL / ${card.rows.filter((row) => row.status === "UNTESTED").length} UNTESTED\n`);
