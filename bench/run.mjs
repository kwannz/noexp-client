#!/usr/bin/env node
// 职责：编排真实双壳后端、协议网关和全部基准组，输出原始结果及评分。
// 边界与依赖：仅使用独立临时数据和 bench 驱动，外部环境缺失明确记为未测。
// 核心不变量：必过项失败使进程失败；密钥文件权限和系统条目计数来自实际观察。
// noexp black-box benchmark. One command: `node bench/run.mjs`
//
// What it does: builds the frontend and the `server` crate, starts a scripted fake model
// gateway on 127.0.0.1, starts the real server binary on an ephemeral loopback port with a
// database inside a fresh temp directory (one per scenario group), performs the real
// codeless session request -> cookie + CSRF handshake (ADR-011), subscribes to the real event stream, runs the
// scenarios and writes bench/results/<timestamp>.json and bench/results/latest.md.
//
// Options:
//   --only=A,B,C,D,E,I,F,H,G,P,J,K,T,M,L,R,S run only these groups (default: all).
//                         A-E: first wave. I guards, F memory, H delegation, G compaction,
//                         P cross-cutting probes, J external capabilities, K frontend UX,
//                         T backend truthfulness (T1-T6), M dynamic model catalog (M1),
//                         L first-token latency breakdown (L1), R code/plan/hooks (R13/R14/R16),
//                         S credential storage & context isolation: second wave.
//   --skip-build          use the existing dist/ and the already-built server for <profile>
//                         (NOEXP_SERVER_BIN, when set, names the server binary to use)
//   --profile=release     benchmark the release server build (default: debug, as in the README)
//   --quick               skip the two "hangs forever" scenarios and stop the large-history
//                         test at ~150k tokens (for harness development; rows become SKIP)
//   --hang-cap=300        seconds to wait in the "hangs forever" scenarios
//   --large-budget=900    seconds allowed for the large-history test
//   --allow-network-build let cargo reach the network (default: cargo --offline)
//   --label=NAME          write results/<timestamp>-NAME.json and results/latest-NAME.md
//                         instead of latest.md (for side runs such as a release-profile pass)
//   --concurrency=N       max parallel isolated groups (default: min(6, max(2, cpus)))
//   --keep-tmp            keep the temp directory (server databases and logs)
//   --skip-system-keychain do not inventory the user's keychain; S1 is explicitly SKIP
//   --strict              exit 1 when a must-pass check failed or was not observed
//
// Safety: only loopback sockets; the server always gets --db inside the temp directory and
// that directory as its working directory; no API key is ever saved, so nothing is written
// to the OS keychain; every started process is killed on exit, including on failure.
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { Scorecard, renderMarkdown } from "./lib/scorecard.mjs";
import { killAllServers, listFiles } from "./lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { runSmoke } from "./scenarios/smoke.mjs";
import { runReliability } from "./scenarios/reliability.mjs";
import { runPerformance } from "./scenarios/performance.mjs";
import { runSecurity } from "./scenarios/security.mjs";
import { runStatic } from "./scenarios/static.mjs";
import { runGuards } from "./scenarios/guards.mjs";
import { runMemory } from "./scenarios/memory.mjs";
import { runDelegation } from "./scenarios/delegation.mjs";
import { runCompaction } from "./scenarios/compaction.mjs";
import { runProbes } from "./scenarios/probes.mjs";
import { runExternal } from "./scenarios/external.mjs";
import { runKeychain } from "./scenarios/keychain.mjs";
import { runUntrustedContextIsolation } from "./scenarios/s2-untrusted-context.mjs";
import { runUi } from "./scenarios/ui.mjs";
import { runTruthfulness } from "./scenarios/truthfulness.mjs";
import { runModelsCatalog } from "./scenarios/models-catalog.mjs";
import { runLatency } from "./scenarios/latency.mjs";
import { runR13R16 } from "./scenarios/r13-r16.mjs";
import { runR14 } from "./scenarios/r14.mjs";
import { runCard5Plugins } from "./scenarios/card5-plugins.mjs";
import { runR14cR11 } from "./scenarios/r14c-r11.mjs";
import { runR2Parallel } from "./scenarios/r2-parallel.mjs";
import { runR3R10 } from "./scenarios/r3-r10.mjs";
import { runR15Fanout } from "./scenarios/r15-fanout.mjs";
import { runR6R7 } from "./scenarios/r6-r7.mjs";
import { runManagedWorkspaces } from "./scenarios/managed-workspaces.mjs";
import { runCard6ModesR14d } from "./scenarios/card6-modes-r14d.mjs";

const benchDir = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(benchDir, "..");
const say = (msg) => process.stderr.write(`[bench ${new Date().toISOString().slice(11, 19)}] ${msg}\n`);

const DEFAULT_CONCURRENCY = Math.min(6, Math.max(2, os.cpus().length));

function parseArgs(argv) {
  const opts = { only: null, skipBuild: false, profile: "debug", quick: false, hangCapS: 300, largeBudgetS: 900, offline: true, keepTmp: false, skipSystemKeychain: false, strict: false, label: null, concurrency: DEFAULT_CONCURRENCY };
  for (const a of argv) {
    if (a === "--help" || a === "-h") {
      const src = fs.readFileSync(fileURLToPath(import.meta.url), "utf8").split("\n");
      process.stdout.write(`${src.slice(1, src.findIndex((l) => l.startsWith("import "))).map((l) => l.replace(/^\/\/ ?/, "")).join("\n")}\n`);
      process.exit(0);
    } else if (a.startsWith("--only=")) opts.only = new Set(a.slice(7).toUpperCase().split(","));
    else if (a === "--skip-build") opts.skipBuild = true;
    else if (a.startsWith("--profile=")) opts.profile = a.slice(10);
    else if (a === "--quick") opts.quick = true;
    else if (a.startsWith("--hang-cap=")) opts.hangCapS = Number(a.slice(11));
    else if (a.startsWith("--large-budget=")) opts.largeBudgetS = Number(a.slice(15));
    else if (a === "--allow-network-build") opts.offline = false;
    else if (a.startsWith("--label=")) opts.label = a.slice(8).replace(/[^A-Za-z0-9_-]/g, "");
    else if (a.startsWith("--concurrency=")) opts.concurrency = Math.max(1, Math.floor(Number(a.slice(14))));
    else if (a === "--keep-tmp") opts.keepTmp = true;
    else if (a === "--skip-system-keychain") opts.skipSystemKeychain = true;
    else if (a === "--strict") opts.strict = true;
    else {
      process.stderr.write(`unknown option ${a}\n`);
      process.exit(2);
    }
  }
  if (!["debug", "release"].includes(opts.profile)) {
    process.stderr.write("--profile must be debug or release\n");
    process.exit(2);
  }
  if (!Number.isFinite(opts.concurrency) || opts.concurrency < 1) {
    process.stderr.write("--concurrency must be a positive integer\n");
    process.exit(2);
  }
  return opts;
}

/**
 * Runs isolated benchmark tasks in a bounded concurrency pool (LPT priority order),
 * capturing each task's Scorecard rows and appendix independently so they merge in
 * canonical order after completion.
 */
async function runBoundedPool(tasks, concurrency, baseCtx) {
  const scheduled = [...tasks].sort((a, b) => b.weight - a.weight || a.order - b.order);
  const outputs = new Map();
  let cursor = 0;
  const workerCount = Math.min(concurrency, scheduled.length);

  await Promise.all(
    Array.from({ length: workerCount }, async () => {
      while (cursor < scheduled.length) {
        const idx = cursor;
        cursor += 1;
        const task = scheduled[idx];
        const subCard = new Scorecard();
        const subAppendix = [];
        say(`group ${task.id}: ${task.label} [parallel]`);
        const g0 = Date.now();
        await task.fn({ ...baseCtx, card: subCard, appendix: subAppendix });
        say(`group ${task.id} done in ${((Date.now() - g0) / 1000).toFixed(1)} s`);
        outputs.set(task.order, { subCard, subAppendix });
      }
    }),
  );

  return outputs;
}

function step(label, cmd, args) {
  say(`${label}: ${cmd} ${args.join(" ")}`);
  const t0 = Date.now();
  const res = spawnSync(cmd, args, { cwd: repo, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  const tail = `${res.stdout ?? ""}${res.stderr ?? ""}`.trim().split("\n").slice(-12).join("\n");
  return { command: `${cmd} ${args.join(" ")}`, exitCode: res.status, seconds: (Date.now() - t0) / 1000, tail, spawnError: res.error ? String(res.error.message) : null };
}

/** Builds (or with --skip-build only locates) the server through the shared helper. */
function serverStep(opts) {
  say(`${opts.skipBuild ? "locate" : "build"} server (${opts.profile})`);
  const t0 = Date.now();
  try {
    const found = serverBinary({ build: !opts.skipBuild, profile: opts.profile, offline: opts.offline });
    const record = { command: found.command ?? "NOEXP_SERVER_BIN", exitCode: 0, seconds: (Date.now() - t0) / 1000, tail: found.path, spawnError: null };
    return { binary: found.path, record };
  } catch (err) {
    const record = { command: "server binary", exitCode: 1, seconds: (Date.now() - t0) / 1000, tail: String(err.message), spawnError: null };
    return { binary: null, record };
  }
}

/** Read-only snapshot (names, sizes, mtimes) used to prove a directory was not touched. */
function snapshot(dir) {
  if (!fs.existsSync(dir)) return { exists: false, entries: [] };
  const entries = [];
  const walk = (d, depth) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, e.name);
      let st;
      try {
        st = fs.statSync(p);
      } catch {
        continue;
      }
      entries.push(`${path.relative(dir, p)}|${st.size}|${st.mtimeMs}`);
      if (e.isDirectory() && depth < 3) walk(p, depth + 1);
    }
  };
  walk(dir, 0);
  return { exists: true, entries: entries.sort() };
}

const gitInfo = () => {
  try {
    const commit = execFileSync("git", ["rev-parse", "--short", "HEAD"], { cwd: repo, encoding: "utf8" }).trim();
    const dirty = execFileSync("git", ["status", "--porcelain"], { cwd: repo, encoding: "utf8" }).trim().split("\n").filter(Boolean);
    return { commit, dirtyPaths: dirty };
  } catch {
    return { commit: "unknown", dirtyPaths: [] };
  }
};

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const startedAt = new Date();
  const stamp = startedAt.toISOString().replace(/[:.]/g, "-").slice(0, 19);
  const card = new Scorecard();
  const raw = {};
  const appendix = [];
  const want = (g) => !opts.only || opts.only.has(g);
  const distDir = path.join(repo, "dist");

  const builds = [];
  if (!opts.skipBuild) builds.push(step("build frontend", "pnpm", ["build"]));
  const server = serverStep(opts);
  builds.push(server.record);
  const binary = server.binary;
  raw.builds = builds;
  const buildFailed = builds.find((b) => b.exitCode !== 0);
  if (buildFailed || !fs.existsSync(path.join(distDir, "index.html"))) {
    const why = buildFailed ? `\`${buildFailed.command}\` exited ${buildFailed.exitCode}: ${buildFailed.tail.slice(-300)}` : "missing dist/index.html";
    card.skip("A1", "Server start", "scored", "<= 3 s", `build step failed, nothing could be started: ${why}`);
    say(`cannot run: ${why}`);
  }

  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-bench-"));
  const home = os.homedir();
  const watched = {
    realAppData: path.join(home, "Library", "Application Support", "ai.noexp.workspace"),
    legacyAppData: path.join(home, "Library", "Application Support", "ai.prism.workspace"),
    xdgAppData: path.join(home, ".local", "share", "ai.noexp.workspace"),
  };
  const before = Object.fromEntries(Object.entries(watched).map(([k, d]) => [k, snapshot(d)]));
  const tmpNoexpBefore = new Set(fs.readdirSync(os.tmpdir()).filter((n) => n.startsWith("noexp-")));
  // Run a private copy of the binary so a concurrent rebuild cannot swap it mid-benchmark, and
  // record exactly which build was measured.
  const binaryInfo = binary ? { path: path.relative(repo, binary), exists: fs.existsSync(binary) } : { path: null, exists: false };
  let pinned = binary;
  if (binaryInfo.exists) {
    pinned = path.join(tmpRoot, "server-under-test");
    fs.copyFileSync(binary, pinned);
    fs.chmodSync(pinned, 0o755);
    const st = fs.statSync(binary);
    binaryInfo.builtAt = st.mtime.toISOString();
    binaryInfo.bytes = st.size;
    binaryInfo.sha256 = createHash("sha256").update(fs.readFileSync(binary)).digest("hex");
    const newer = [];
    const walkRs = (d) => {
      for (const e of fs.readdirSync(d, { withFileTypes: true })) {
        const p = path.join(d, e.name);
        if (e.isDirectory()) {
          if (!e.name.startsWith(".") && e.name !== "target") walkRs(p);
        } else if (/\.(rs|toml)$/.test(e.name) && fs.statSync(p).mtimeMs > st.mtimeMs) newer.push(path.relative(repo, p));
      }
    };
    walkRs(path.join(repo, "crates"));
    binaryInfo.sourcesNewerThanBinary = newer;
  }
  raw.binary = binaryInfo;
  const ctx = { repo, binary: pinned, binaryOrig: binary, distDir, tmpRoot, card, raw, opts, appendix, profile: opts.profile };

  const cleanup = () => {
    killAllServers();
    if (!opts.keepTmp) fs.rmSync(tmpRoot, { recursive: true, force: true });
  };
  for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) {
    process.on(sig, () => {
      cleanup();
      process.exit(130);
    });
  }
  process.on("uncaughtException", (err) => {
    process.stderr.write(`uncaught: ${err?.stack ?? err}\n`);
    cleanup();
    process.exit(2);
  });
  process.on("unhandledRejection", (err) => {
    process.stderr.write(`unhandled rejection: ${err?.stack ?? err}\n`);
    cleanup();
    process.exit(2);
  });

  const t0 = Date.now();
  try {
    const buildOk = !card.has("A1");
    // Canonical order slots for deterministic scorecard & appendix merging across parallel + serial phases.
    const allResults = new Map();

    // Phase 1: Isolated non-timing-sensitive groups (W, A, D, B, I, F, H, G, J, K, M, R, S2, E)
    // run in a bounded concurrency pool on ephemeral loopback ports (0) with disjoint dataDirs.
    const parallelTasks = [];
    if (buildOk) {
      const serverParallelSpecs = [
        { order: 10, group: "W", id: "W", label: "managed local workspaces", weight: 2, fn: runManagedWorkspaces },
        { order: 20, group: "A", id: "A", label: "smoke", weight: 2, fn: runSmoke },
        { order: 30, group: "D", id: "D", label: "security boundary", weight: 2, fn: runSecurity },
        { order: 40, group: "B", id: "B", label: "run reliability", weight: 15, fn: runReliability },
        { order: 60, group: "I", id: "I", label: "guard precision", weight: 20, fn: runGuards },
        { order: 70, group: "F", id: "F", label: "memory palaces", weight: 4, fn: runMemory },
        { order: 80, group: "H", id: "H", label: "delegation", weight: 10, fn: runDelegation },
        { order: 90, group: "G", id: "G", label: "compaction", weight: 3, fn: runCompaction },
        { order: 110, group: "J", id: "J", label: "external capabilities", weight: 3, fn: runExternal },
        { order: 120, group: "K", id: "K", label: "frontend UX", weight: 2, fn: runUi },
        { order: 140, group: "M", id: "M/catalog", label: "dynamic model catalog (M1)", weight: 2, fn: runModelsCatalog },
        { order: 141, group: "M", id: "M/plugins", label: "MCP plugins (M15a-c)", weight: 2, fn: runCard5Plugins },
        { order: 160, group: "R", id: "R/r13-r16", label: "code tools & hooks (R13/R16)", weight: 5, fn: runR13R16 },
        { order: 161, group: "R", id: "R/r14", label: "plan & reasoning (R14a-b)", weight: 4, fn: runR14 },
        { order: 162, group: "R", id: "R/r14c-r11", label: "roles & watch_regex (R14c/R11)", weight: 3, fn: runR14cR11 },
        { order: 163, group: "R", id: "R/r2-parallel", label: "parallel worktrees (R2/M14b)", weight: 3, fn: runR2Parallel },
        { order: 164, group: "R", id: "R/r3-r10", label: "rollback & commit hooks (R3/R10)", weight: 4, fn: runR3R10 },
        { order: 165, group: "R", id: "R/r15-fanout", label: "prompt fanout (R15a)", weight: 3, fn: runR15Fanout },
        { order: 166, group: "R", id: "R/r6-r7", label: "queue & token usage (R6/R7)", weight: 3, fn: runR6R7 },
        { order: 167, group: "R", id: "R/card6-modes", label: "modes, skills & title (R14d/M5/M6/R9)", weight: 4, fn: runCard6ModesR14d },
      ];
      for (const spec of serverParallelSpecs) {
        if (want(spec.group)) parallelTasks.push(spec);
      }
      if (want("D") || want("S") || want("S2")) {
        parallelTasks.push({
          order: 170,
          group: "S2",
          id: "S2",
          label: "untrusted project context boundary isolation",
          weight: 1,
          fn: runUntrustedContextIsolation,
        });
      }
    }
    if (want("E")) {
      parallelTasks.push({
        order: 180,
        group: "E",
        id: "E",
        label: "static facts",
        weight: 3,
        fn: runStatic,
      });
    }

    if (parallelTasks.length > 0) {
      const p0 = Date.now();
      say(`parallel pool: ${parallelTasks.length} task(s), concurrency=${Math.min(opts.concurrency, parallelTasks.length)}`);
      const parallelOutputs = await runBoundedPool(parallelTasks, opts.concurrency, ctx);
      for (const [order, out] of parallelOutputs) allResults.set(order, out);
      say(`parallel pool done in ${((Date.now() - p0) / 1000).toFixed(1)} s`);
    }

    // Phase 2: Timing-, resource- and keychain-sensitive groups (C, P, T, L, S) run strictly
    // serially and exclusively with zero background benchmark load.
    const serialSpecs = [];
    if (buildOk) {
      if (want("C")) serialSpecs.push({ order: 50, id: "C", label: "performance", fn: runPerformance });
      if (want("P")) serialSpecs.push({ order: 100, id: "P", label: "cross-cutting probes", fn: runProbes });
      if (want("T")) serialSpecs.push({ order: 130, id: "T", label: "backend truthfulness", fn: runTruthfulness });
      if (want("L")) serialSpecs.push({ order: 150, id: "L", label: "first-token latency breakdown", fn: runLatency });
    }
    if (want("S")) serialSpecs.push({ order: 190, id: "S", label: "credential isolation", fn: runKeychain });

    for (const spec of serialSpecs) {
      const subCard = new Scorecard();
      const subAppendix = [];
      say(`group ${spec.id}: ${spec.label} [serial]`);
      const g0 = Date.now();
      await spec.fn({ ...ctx, card: subCard, appendix: subAppendix });
      say(`group ${spec.id} done in ${((Date.now() - g0) / 1000).toFixed(1)} s`);
      allResults.set(spec.order, { subCard, subAppendix });
    }

    for (const order of [...allResults.keys()].sort((a, b) => a - b)) {
      const { subCard, subAppendix } = allResults.get(order);
      card.rows.push(...subCard.rows);
      appendix.push(...subAppendix);
    }

    // Where did the servers write?
    const dataFiles = listFiles(tmpRoot);
    const after = Object.fromEntries(Object.entries(watched).map(([k, d]) => [k, snapshot(d)]));
    const untouched = Object.fromEntries(Object.keys(watched).map((k) => [k, JSON.stringify(before[k]) === JSON.stringify(after[k])]));
    const tmpNoexpNew = fs.readdirSync(os.tmpdir()).filter((n) => n.startsWith("noexp-") && !tmpNoexpBefore.has(n) && path.join(os.tmpdir(), n) !== tmpRoot);
    const patterns = [...new Set(dataFiles.map((f) => f.path.replace(/^server-under-test$/, "server-under-test (copy of the binary, created by bench)").replace(/^(ws-[^/]+|plugin-J)\/.*$/, "$1/… (throwaway workspace or plugin copy, created by bench)").replace(/^data-[A-Z]\//, "<data>/").replace(/server-output-\d+\.log/, "server-output-*.log (stdout+stderr captured by bench)").replace(/\d{4}-\d{2}-\d{2}/, "YYYY-MM-DD")))].sort();
    if (dataFiles.length) {
      card.info("X6", "External programs launched by the server", "not measured", "This run did not collect a child-process trace.");
    }
    raw.writes = {
      externalProgramCalls: null, tmpRoot, filePatterns: patterns, files: dataFiles, watchedDirsExistedBefore: Object.fromEntries(Object.entries(before).map(([k, v]) => [k, v.exists])), watchedDirsUnchanged: untouched, newNoexpTempEntries: tmpNoexpNew, serverOpenFilesGroupD: raw.D?.openFiles ?? null };
    if (dataFiles.length) {
      appendix.unshift({
        title: "Where the server wrote",
        body: [`Each group ran with \`--db <tmp>/data-<group>/bench.db\` and that directory as working directory. Files found afterwards:`, "", ...patterns.map((p) => `- \`${p}\``), "", `User application-data directories unchanged during the run: ${Object.entries(untouched).map(([k, v]) => `${k}=${v}${before[k].exists ? "" : " (does not exist)"}`).join(", ")}.`, `New \`noexp-*\` entries in the system temp directory other than the benchmark's own: ${tmpNoexpNew.length ? tmpNoexpNew.join(", ") : "none"}.`].join("\n"),
      });
    }
  } finally {
    killAllServers();
  }

  const durationS = Math.round((Date.now() - t0) / 1000);
  const git = gitInfo();
  const meta = {
    startedAt: startedAt.toISOString(),
    durationS,
    commit: git.commit,
    dirtyPaths: git.dirtyPaths,
    profile: opts.profile,
    options: { ...opts, only: opts.only ? [...opts.only] : null },
    host: `${os.type()} ${os.release()} ${os.arch()}, ${os.cpus()[0]?.model ?? "cpu"} x${os.cpus().length}, ${Math.round(os.totalmem() / 1024 ** 3)} GB RAM, Node ${process.version}`,
    thresholdSource: "docs/benchmark.md@34ff896",
    binary: binaryInfo,
  };
  const resultsDir = path.join(benchDir, "results");
  fs.mkdirSync(resultsDir, { recursive: true });
  const jsonPath = path.join(resultsDir, opts.label ? `${stamp}-${opts.label}.json` : `${stamp}.json`);
  const mdPath = path.join(resultsDir, opts.label ? `latest-${opts.label}.md` : "latest.md");
  fs.writeFileSync(jsonPath, `${JSON.stringify({ meta, summary: card.summary(), scorecard: card.rows, raw }, null, 2)}\n`);
  const md = renderMarkdown(card, { ...meta, appendix });
  fs.writeFileSync(mdPath, md);
  if (!opts.keepTmp) fs.rmSync(tmpRoot, { recursive: true, force: true });
  else say(`temp directory kept: ${tmpRoot}`);

  const s = card.summary();
  process.stdout.write(`\n${card.rows.map((r) => `${r.status.padEnd(4)} ${r.id.padEnd(4)} ${r.name} — ${r.measured}${r.status === "SKIP" ? ` (${r.detail})` : ""}`).join("\n")}\n\n`);
  process.stdout.write(`Verdict: ${s.verdict}\nmust-pass ${s.must.pass} pass / ${s.must.fail} fail / ${s.must.skip} skip; scored ${s.scored.pass} pass / ${s.scored.fail} fail / ${s.scored.skip} skip\n`);
  process.stdout.write(`Wrote ${path.relative(repo, jsonPath)} and ${path.relative(repo, mdPath)}\n`);
  process.exit(opts.strict && !s.mustPassComplete ? 1 : 0);
}

main().catch((err) => {
  process.stderr.write(`bench failed: ${err?.stack ?? err}\n`);
  killAllServers();
  process.exit(2);
});
