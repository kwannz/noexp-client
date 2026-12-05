// 职责：隔离执行百场景、保留逐项证据并生成可审计的评分卡。
// 边界与依赖：复用现有命令监督器和进程观察器，只向临时目录写应用数据。
// 核心不变量：超时和缺证据失败，原始失败保留；环境缺口不能伪装完整通过。
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFile, mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { repo } from "../../app-eval/fixture.mjs";
import { observeResources } from "../../app-eval/resources.mjs";
import { execute } from "./execution.mjs";
import { statuses, validateResult } from "./schema.mjs";
import { verifyFile } from "../../../scripts/pi-sidecar.mjs";

export const output = path.join(repo, "bench/results/bench-100");
const protectedFiles = ["crates/app/tests/kernel_contract.rs", "crates/app/tests/pi_redteam_e2e.rs", "crates/app/tests/p8_projection_contract.rs"];
const sha = data => createHash("sha256").update(data).digest("hex");
async function protectedHashes() {
  const files = [...protectedFiles];
  async function walk(dir) {
    for (const item of await readdir(dir, { withFileTypes: true })) {
      const name = path.join(dir, item.name);
      if (item.isDirectory()) await walk(name); else files.push(path.relative(repo, name));
    }
  }
  await walk(path.join(repo, "crates/net/src/responses"));
  return Object.fromEntries(await Promise.all(files.map(async file => [file, sha(await readFile(path.join(repo, file)))])));
}
function isolatedEnv(scratch, binaries) {
  const env = { ...process.env };
  for (const key of Object.keys(env)) {
    if (/^(NOEXP_|OPENAI_|ANTHROPIC_|EGO_BROWSER_|PI_)/.test(key) || /(^|_)(TOKEN|SECRET|PASSWORD|API_KEY|PRIVATE_KEY)(_|$)/i.test(key)) delete env[key];
  }
  const originalHome = os.homedir();
  return { ...env, HOME: scratch, USERPROFILE: scratch, XDG_CONFIG_HOME: path.join(scratch, "config"),
    XDG_DATA_HOME: path.join(scratch, "data"), XDG_CACHE_HOME: path.join(scratch, "cache"),
    CARGO_HOME: process.env.CARGO_HOME || path.join(originalHome, ".cargo"),
    RUSTUP_HOME: process.env.RUSTUP_HOME || path.join(originalHome, ".rustup"),
    NOEXP_TEST_MODE: "1", NOEXP_SECRET_BACKEND: "file", NOEXP_SERVER_BIN: binaries.server.path,
    NOEXP_BENCH_CLI_BIN: binaries.cli.path, NOEXP_TEST_DIST_DIR: path.join(repo, "dist"),
    NOEXP_TEST_CONCURRENCY: "1", NOEXP_GTM_SCREENSHOT_DIR: path.join(output, "screenshots"),
    NOEXP_BENCH_EGO_BIN: path.join(originalHome, ".local/bin/ego-browser"),
    NOEXP_BENCH_CUA_BIN: path.join(originalHome, ".local/bin/cua-driver"),
    NOEXP_PI_BIN: path.join(repo, "third_party/pi/dist", `${process.platform}-${process.arch}`, "package", process.platform === "win32" ? "pi.exe" : "pi"),
  };
}
const escapeCell = value => String(value).replaceAll("|", "\\|").replaceAll("\n", " ");
export function markdown(card) {
  const count = status => card.results.filter(row => row.status === status).length;
  const lines = ["# Track 3 百场景实测", "", `版本 ${card.commit}；平台 ${card.host}；开始 ${card.startedAt}。`, "",
    `已登记执行 ${card.results.length}/100。${statuses.map(status => `${status} ${count(status)}`).join("；")}。`, "",
    "Cursor / Codex / CREAO.ai 仅表示能力对照维度，未对竞品进行同机性能测试。",
    "PASS_LOCAL_CONTRACT 仅证明行内证据说明的本地契约；SKIP_ENV 保留缺少的环境。所有网关对端均为本地协议程序，不消耗外网余额。",
    "原生桌面、真实公网账户、远端 SSH 与异构 OS 安装运行均不由这些结果代替。各场景使用临时 HOME 和应用目录；不盘点用户钥匙串，也不把未测的系统条目变化写成零。首跑浏览器的钥匙串访问尝试及后续隔离修复见 bugs-found.json。", "",
    "| ID | 场景 | 对照 | 路径 | 状态 | 毫秒 | 证据 |", "|---|---|---|---|---|---:|---|"];
  for (const row of card.results) lines.push(`| ${row.id} | ${escapeCell(row.title)} | ${row.benchmarkPeer} | ${row.surface} | ${row.status} | ${Math.round(row.durationMs)} | ${escapeCell(row.evidence)}${row.error ? `；${escapeCell(row.error)}` : ""} |`);
  lines.push("", `进程清理：${JSON.stringify(card.resources ?? "执行中")}。`, "", `门禁异常：${JSON.stringify(card.errors)}。`, "");
  return lines.join("\n");
}
async function persist(card) {
  await writeFile(path.join(output, "scorecard.json"), JSON.stringify(card, null, 1));
  await writeFile(path.join(output, "scorecard.md"), markdown(card));
}
export async function runScenarios(scenarios, options) {
  const chosen = scenarios.filter(row => (!options.groups.length || options.groups.includes(row.group)) && (!options.only.length || options.only.includes(row.id)));
  assert.ok(chosen.length, "selectors must match at least one scenario");
  const startedAt = new Date().toISOString(), runId = startedAt.replace(/[:.]/g, "-");
  const dir = path.join(output, "runs", runId);
  await mkdir(dir, { recursive: true });
  await mkdir(path.join(output, "screenshots"), { recursive: true });
  try { await readFile(path.join(output, "bugs-found.json")); }
  catch (error) { if (error.code !== "ENOENT") throw error; await writeFile(path.join(output, "bugs-found.json"), "[]\n"); }
  const card = { schemaVersion: 1, startedAt, runId, host: `${process.platform}/${process.arch}`, options,
    commit: execFileSync("git", ["rev-parse", "HEAD"], { cwd: repo, encoding: "utf8" }).trim(),
    dirtyPaths: execFileSync("git", ["status", "--porcelain"], { cwd: repo, encoding: "utf8" }).trim().split("\n").filter(Boolean),
    results: [], errors: [] };
  const protectedBefore = await protectedHashes();
  const stopObserving = observeResources();
  const log = message => (options.json ? process.stderr : process.stdout).write(`${message}\n`);
  try {
    const setup = { id: "BUILD", dir, commands: 0 };
    log("[bench:100] building production dist and release server/CLI");
    const manifest = JSON.parse(await readFile(path.join(repo, "third_party/pi/manifest.json"), "utf8"));
    const asset = manifest.assets[`${process.platform}-${process.arch}`];
    assert.ok(asset, "host pi target must exist in the pinned manifest");
    const cache = path.join(dir, "pi-extract"), archive = path.join(cache, asset.asset);
    await mkdir(cache, { recursive: true });
    await copyFile(path.join(repo, "third_party/pi/.cache", asset.asset), archive);
    await verifyFile(archive, asset.sha256, asset.asset);
    await execute(setup, process.execPath, ["scripts/pi-sidecar.mjs", "--prepare-bundle", "--platform", `${process.platform}-${process.arch}`, "--cache", cache]);
    await execute(setup, "pnpm", ["build"]);
    const binariesFile = path.join(dir, "binaries.json");
    await execute(setup, process.execPath, ["--input-type=module", "-e", `
      import {serverBinary} from './scripts/lib/server-binary.mjs';
      import {writeFileSync} from 'node:fs';
      writeFileSync(${JSON.stringify(binariesFile)}, JSON.stringify({server:serverBinary({profile:'release',ignoreOverride:true}),cli:serverBinary({profile:'release',binary:'noexp'})}));
    `], { timeoutMs: 1800000 });
    const binaries = JSON.parse(await readFile(binariesFile, "utf8"));
    card.binaries = Object.fromEntries(await Promise.all(Object.entries(binaries).map(async ([name, value]) => [name, { ...value, sha256: sha(await readFile(value.path)) }])));
    for (const definition of chosen) {
      const relative = path.join("runs", runId, definition.id), caseDir = path.join(output, relative);
      await mkdir(caseDir, { recursive: true });
      const scratch = await mkdtemp(path.join(os.tmpdir(), `noexp-bench100-${definition.id}-`));
      const start = performance.now();
      log(`[bench:100] ${definition.id} ${definition.title}`);
      let result;
      try {
        await execute({ id: definition.id, dir: caseDir, commands: 0 }, process.execPath,
          ["bench/scenarios-100/worker.mjs", definition.id, scratch, caseDir, relative],
          { env: isolatedEnv(scratch, binaries), timeoutMs: 900000 });
        result = JSON.parse(await readFile(path.join(caseDir, "result.json"), "utf8"));
        validateResult(result);
      } catch (error) {
        const { run, ...metadata } = definition;
        result = { ...metadata, durationMs: performance.now() - start, metrics: {}, status: "FAIL", evidence: relative,
          error: String(error.stack ?? error) };
      } finally { await rm(scratch, { recursive: true, force: true }); }
      card.results.push(result);
      log(`[bench:100] ${definition.id} ${result.status} ${Math.round(result.durationMs)}ms${result.error ? ` ${result.error.split("\n")[0]}` : ""}`);
      await persist(card);
      if (options.failFast && result.status === "FAIL") break;
    }
    assert.deepEqual(await protectedHashes(), protectedBefore, "immutable contracts and responses must remain byte-identical");
    card.protectedFiles = protectedBefore;
  } catch (error) { card.errors.push(String(error.stack ?? error)); log(card.errors.at(-1)); }
  try { card.resources = await stopObserving(); }
  catch (error) { card.errors.push(String(error.stack ?? error)); }
  card.finishedAt = new Date().toISOString();
  await persist(card);
  await writeFile(path.join(dir, "scorecard.json"), JSON.stringify(card));
  if (options.json) process.stdout.write(`${JSON.stringify(card)}\n`);
  else log(`[bench:100] ${statuses.map(status => `${status}=${card.results.filter(row => row.status === status).length}`).join(" ")}`);
  return card.errors.length || card.results.some(row => row.status === "FAIL") ? 1 : 0;
}
