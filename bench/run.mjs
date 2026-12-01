#!/usr/bin/env node
// noexp black-box benchmark. One command: `node bench/run.mjs`
//
// What it does: builds the frontend and the `server` crate, starts a scripted fake model
// gateway on 127.0.0.1, starts the real server binary on an ephemeral loopback port with a
// database inside a fresh temp directory (one per scenario group), performs the real
// bootstrap-token -> cookie + CSRF handshake, subscribes to the real event stream, runs the
// scenarios and writes bench/results/<timestamp>.json and bench/results/latest.md.
//
// Options:
//   --only=A,B,C,D,E,I,F,H,G,P,J,K,T,M,L,R,S run only these groups (default: all).
//                         A-E: first wave. I guards, F memory, H delegation, G compaction,
//                         P cross-cutting probes, J external capabilities, K frontend UX,
//                         T backend truthfulness (T1-T6), M dynamic model catalog (M1),
//                         L first-token latency breakdown (L1), R code/plan/hooks (R13/R14/R16),
//                         S keychain & context isolation: second wave.
//   --skip-build          use the existing dist/ and target/<profile>/server
//   --profile=release     benchmark target/release/server (default: debug, as in the README)
//   --quick               skip the two "hangs forever" scenarios and stop the large-history
//                         test at ~150k tokens (for harness development; rows become SKIP)
//   --hang-cap=300        seconds to wait in the "hangs forever" scenarios
//   --large-budget=900    seconds allowed for the large-history test
//   --allow-network-build let cargo reach the network (default: cargo --offline)
//   --label=NAME          write results/<timestamp>-NAME.json and results/latest-NAME.md
//                         instead of latest.md (for side runs such as a release-profile pass)
//   --keep-tmp            keep the temp directory (server databases and logs)
//   --strict              exit 1 when a must-pass check failed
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
import { runCard6ModesR14d } from "./scenarios/card6-modes-r14d.mjs";

const benchDir = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(benchDir, "..");
const say = (msg) => process.stderr.write(`[bench ${new Date().toISOString().slice(11, 19)}] ${msg}\n`);

function parseArgs(argv) {
  const opts = { only: null, skipBuild: false, profile: "debug", quick: false, hangCapS: 300, largeBudgetS: 900, offline: true, keepTmp: false, strict: false, label: null };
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
    else if (a === "--keep-tmp") opts.keepTmp = true;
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
  return opts;
}

function step(label, cmd, args) {
  say(`${label}: ${cmd} ${args.join(" ")}`);
  const t0 = Date.now();
  const res = spawnSync(cmd, args, { cwd: repo, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  const tail = `${res.stdout ?? ""}${res.stderr ?? ""}`.trim().split("\n").slice(-12).join("\n");
  return { command: `${cmd} ${args.join(" ")}`, exitCode: res.status, seconds: (Date.now() - t0) / 1000, tail, spawnError: res.error ? String(res.error.message) : null };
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
  const binary = path.join(repo, "target", opts.profile, process.platform === "win32" ? "server.exe" : "server");
  const distDir = path.join(repo, "dist");

  const builds = [];
  if (!opts.skipBuild) {
    builds.push(step("build frontend", "pnpm", ["build"]));
    const cargoArgs = ["build", "-p", "server"];
    if (opts.profile === "release") cargoArgs.push("--release");
    if (opts.offline) cargoArgs.push("--offline");
    builds.push(step("build server", "cargo", cargoArgs));
  }
  raw.builds = builds;
  const buildFailed = builds.find((b) => b.exitCode !== 0);
  if (buildFailed || !fs.existsSync(binary) || !fs.existsSync(path.join(distDir, "index.html"))) {
    const why = buildFailed ? `\`${buildFailed.command}\` exited ${buildFailed.exitCode}: ${buildFailed.tail.slice(-300)}` : `missing ${fs.existsSync(binary) ? "dist/index.html" : binary}`;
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
  const binaryInfo = { path: path.relative(repo, binary), exists: fs.existsSync(binary) };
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
    if (!card.has("A1")) {
      const groups = [
        ["A", "smoke", runSmoke],
        ["D", "security boundary", runSecurity],
        ["B", "run reliability", runReliability],
        ["C", "performance", runPerformance],
        ["I", "guard precision", runGuards],
        ["F", "memory palaces", runMemory],
        ["H", "delegation", runDelegation],
        ["G", "compaction", runCompaction],
        ["P", "cross-cutting probes", runProbes],
        ["J", "external capabilities", runExternal],
        ["K", "frontend UX", runUi],
        ["T", "backend truthfulness", runTruthfulness],
        ["M", "dynamic model catalog & MCP plugins (M1, M15a-c)", async (c) => {
          await runModelsCatalog(c);
          await runCard5Plugins(c);
        }],
        ["L", "first-token latency breakdown", runLatency],
        ["R", "code tools, prompt/plan, review/fanout, modes/skills, queue/usage & hooks (R2/R3/R6/R7/R10/R11/R13/R14/R15/R16/M5/M6/M14b)", async (c) => {
          await runR13R16(c);
          await runR14(c);
          await runR14cR11(c);
          await runR2Parallel(c);
          await runR3R10(c);
          await runR15Fanout(c);
          await runR6R7(c);
          await runCard6ModesR14d(c);
        }],
      ];
      for (const [id, label, fn] of groups) {
        if (!want(id)) continue;
        say(`group ${id}: ${label}`);
        const g0 = Date.now();
        await fn(ctx);
        say(`group ${id} done in ${((Date.now() - g0) / 1000).toFixed(1)} s`);
      }
      if ((want("D") || want("S") || want("S2")) && !card.has("S2")) {
        say("check S2: untrusted project context boundary isolation");
        const g0 = Date.now();
        await runUntrustedContextIsolation(ctx);
        say(`check S2 done in ${((Date.now() - g0) / 1000).toFixed(1)} s`);
      }
    }
    if (want("E")) {
      say("group E: static facts");
      await runStatic(ctx);
    }
    if (want("S")) {
      say("group S: keychain isolation");
      const g0 = Date.now();
      await runKeychain(ctx);
      say(`group S done in ${((Date.now() - g0) / 1000).toFixed(1)} s`);
    }

    // Where did the servers write?
    const dataFiles = listFiles(tmpRoot);
    const after = Object.fromEntries(Object.entries(watched).map(([k, d]) => [k, snapshot(d)]));
    const untouched = Object.fromEntries(Object.keys(watched).map((k) => [k, JSON.stringify(before[k]) === JSON.stringify(after[k])]));
    const tmpNoexpNew = fs.readdirSync(os.tmpdir()).filter((n) => n.startsWith("noexp-") && !tmpNoexpBefore.has(n) && path.join(os.tmpdir(), n) !== tmpRoot);
    const patterns = [...new Set(dataFiles.map((f) => f.path.replace(/^server-under-test$/, "server-under-test (copy of the binary, created by bench)").replace(/^(ws-[^/]+|plugin-J)\/.*$/, "$1/… (throwaway workspace or plugin copy, created by bench)").replace(/^data-[A-Z]\//, "<data>/").replace(/server-output-\d+\.log/, "server-output-*.log (stdout+stderr captured by bench)").replace(/^(<data>\/(ego-browser-stub\.sh|external-program-calls\.log))$/, "$1 (created by bench)").replace(/\d{4}-\d{2}-\d{2}/, "YYYY-MM-DD")))].sort();
    const calls = {};
    for (const f of dataFiles.filter((x) => x.path.endsWith("external-program-calls.log"))) {
      calls[f.path.split("/")[0]] = fs.readFileSync(path.join(tmpRoot, f.path), "utf8").trim().split("\n");
    }
    const callLines = Object.entries(calls).map(([k, v]) => `${k}: ${v.join(" | ")}`);
    if (dataFiles.length) {
      card.info("X6", "External programs the server ran on its own", callLines.length ? `${Object.values(calls).flat().length} call(s) to the ego-browser binary` : "no call reached the stub", `The server resolves an ego-browser binary (EGO_BROWSER_BIN, then ~/.local/bin, PATH, /opt/homebrew/bin, /usr/local/bin) and executes it with --version on the first message after each start; nothing in the request asks for a browser. The benchmark points EGO_BROWSER_BIN at a stub that records the call, prints a version and exits 0 (a success is cached for the life of the process; a failing binary is re-executed on every message). Recorded: ${callLines.join("; ") || "none"}.`);
    }
    raw.writes = {
      externalProgramCalls: calls, tmpRoot, filePatterns: patterns, files: dataFiles, watchedDirsExistedBefore: Object.fromEntries(Object.entries(before).map(([k, v]) => [k, v.exists])), watchedDirsUnchanged: untouched, newNoexpTempEntries: tmpNoexpNew, serverOpenFilesGroupD: raw.D?.openFiles ?? null };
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
    thresholdSource: "docs/benchmark.md",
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
  process.exit(opts.strict && s.must.fail > 0 ? 1 : 0);
}

main().catch((err) => {
  process.stderr.write(`bench failed: ${err?.stack ?? err}\n`);
  killAllServers();
  process.exit(2);
});
