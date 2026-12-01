// R2 & M14b · Parallel Sub-Run Git Worktrees & Per-Page Parallel Browsing Benchmark.
//
// Checks:
//   R2   [must]   Two parallel Builder sub-runs edit the SAME file simultaneously -> isolated
//                 <data_dir>/worktrees/<run_id> worktrees, zero overwrite, conflict reported
//                 verbatim without auto-resolving, zero leftover worktrees/branches.
//   M14b [scored] Three parallel Researcher sub-runs browse 3 local HTTP test sites concurrently ->
//                 per-page locks inside one persistent space, overlapping request timestamps
//                 recorded on both gateway and local HTTP sites, pages closed on exit while
//                 conversation space persists.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { fileURLToPath, pathToFileURL } from "node:url";
import { Scorecard } from "../lib/scorecard.mjs";
import { newConversation, startGroup } from "../lib/group.mjs";
import { killAllServers } from "../lib/server.mjs";
import { APPROVE_ONCE, bindWorkspace, makeWorkspace, toolTurn } from "../lib/tools.mjs";

const delegate = (task, role, extra = {}) => ({ name: "delegate", args: { task, role, ...extra } });
const parse = (raw) => {
  try {
    return JSON.parse(raw ?? "");
  } catch {
    return null;
  }
};

function git(dir, args) {
  return execFileSync("git", args, {
    cwd: dir,
    encoding: "utf8",
    env: {
      ...process.env,
      GIT_AUTHOR_NAME: "noexp-bench",
      GIT_AUTHOR_EMAIL: "bench@noexp.local",
      GIT_COMMITTER_NAME: "noexp-bench",
      GIT_COMMITTER_EMAIL: "bench@noexp.local",
    },
  });
}

function startLocalSite(label, delayMs = 260) {
  const hits = [];
  const server = http.createServer((req, res) => {
    const tStart = performance.now();
    setTimeout(() => {
      const tEnd = performance.now();
      hits.push({ label, url: req.url, tStart, tEnd });
      const html = `<!doctype html><html><head><title>Site ${label}</title></head><body><h1>SITE_${label}_OK</h1></body></html>`;
      res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      res.end(html);
    }, delayMs);
  });
  return new Promise((resolve, reject) => {
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      resolve({
        label,
        url: `http://127.0.0.1:${port}/page-${label}`,
        hits,
        close: () => new Promise((r) => server.close(() => r())),
      });
    });
  });
}

function writeBenchEgoDriver(dir) {
  const driverPath = path.join(dir, "ego-bench-parallel-driver.mjs");
  const counterFile = path.join(dir, "ego-page-counter.txt");
  const logFile = path.join(dir, "ego-page-events.jsonl");
  const routeMapFile = path.join(dir, "ego-route-map.json");
  fs.writeFileSync(counterFile, "1", "utf8");
  fs.writeFileSync(routeMapFile, "{}", "utf8");
  const script = `#!/usr/bin/env node
import fs from "node:fs";

const counterFile = ${JSON.stringify(counterFile)};
const logFile = ${JSON.stringify(logFile)};
const routeMapFile = ${JSON.stringify(routeMapFile)};

if (process.argv.includes("--version")) {
  console.log("ego-browser 0.6.4.23");
  process.exit(0);
}

let input = "";
process.stdin.setEncoding("utf8");
process.stdin.on("data", (c) => { input += c; });
process.stdin.on("end", async () => {
  try {
    const inputMatch = input.match(/const INPUT = (\\{[^\\n]+\\});/);
    const parsedInput = inputMatch ? JSON.parse(inputMatch[1]) : {};
    if (input.includes("NOEXP_OP:CLOSE_PAGE")) {
      const pageLabel = parsedInput.pageLabel ?? "unknown";
      fs.appendFileSync(logFile, JSON.stringify({ event: "closePage", pageLabel }) + "\\n");
      console.log("__NOEXP_EGO_RESULT__:" + JSON.stringify({ closed: true, pageLabel }));
      process.exit(0);
    }
    if (input.includes("NOEXP_OP:NEW_PAGE")) {
      const pageLabel = "p_" + process.pid + "_" + Math.random().toString(36).slice(2, 6);
      fs.appendFileSync(logFile, JSON.stringify({ event: "newPage", pageLabel }) + "\\n");
      console.log("__NOEXP_EGO_RESULT__:" + JSON.stringify({ taskSpaceId: 101, pageLabel }));
      process.exit(0);
    }
    if (input.includes("task.finish(")) {
      fs.appendFileSync(logFile, JSON.stringify({ event: "finishSpace" }) + "\\n");
      console.log("__NOEXP_EGO_RESULT__:" + JSON.stringify({ finished: true }));
      process.exit(0);
    }
    const navAction = (parsedInput.actions ?? []).find((a) => a.type === "navigate");
    const url = navAction?.url ?? "about:blank";
    const pageLabel = parsedInput.preferredPageLabel ?? "p1";
    const routeMap = JSON.parse(fs.readFileSync(routeMapFile, "utf8"));
    const fetchUrl = routeMap[url] ?? url;
    let body = "";
    if (fetchUrl.startsWith("http://127.0.0.1:")) {
      const resp = await fetch(fetchUrl);
      body = await resp.text();
    }
    fs.appendFileSync(logFile, JSON.stringify({ event: "navigate", pageLabel, url }) + "\\n");
    console.log("__NOEXP_EGO_RESULT__:" + JSON.stringify({
      taskSpaceId: 101,
      pageLabel,
      url,
      title: "Loaded " + url,
      snapshot: body || "blank",
      screenshotBase64: null,
      stepLogs: ["navigated " + url + " on " + pageLabel]
    }));
  } catch (err) {
    console.error(String(err));
    process.exit(1);
  }
});
`;
  fs.writeFileSync(driverPath, script, { mode: 0o755 });
  return { driverPath, logFile, routeMapFile };
}

function intervalsOverlapAll(intervals) {
  if (intervals.length < 2) return false;
  const maxStart = Math.max(...intervals.map((x) => x.tStart));
  const minEnd = Math.min(...intervals.map((x) => x.tEnd));
  return maxStart < minEnd;
}

async function checkR2ParallelWorktrees(ctx, g, card, out) {
  const ws = makeWorkspace(ctx.tmpRoot, "ws-R2", {
    "shared.txt": "line=baseline\n",
  });

  const conv = (await newConversation(g, "r2 parallel worktrees")).id;
  await bindWorkspace(g, conv, ws, "auto");

  const registerBuilder = (tag, replacement) => {
    g.gateway.on(tag, (rec) => {
      const toolCount = (rec.toolMessages ?? []).length;
      if (toolCount === 0) {
        return {
          firstByteDelayMs: 250,
          chunks: ["reading. "],
          toolCalls: [
            {
              id: `call_${tag}_read`,
              name: "workspace_read_file",
              arguments: JSON.stringify({ path: "shared.txt" }),
            },
          ],
        };
      }
      if (toolCount === 1) {
        return {
          firstByteDelayMs: 250,
          chunks: ["editing. "],
          toolCalls: [
            {
              id: `call_${tag}_edit`,
              name: "workspace_edit_file",
              arguments: JSON.stringify({
                path: "shared.txt",
                old_string: "line=baseline",
                new_string: replacement,
              }),
            },
          ],
        };
      }
      return { chunks: [`Edited shared.txt to ${replacement}.`] };
    });
  };

  registerBuilder("R2A", "line=alpha");
  registerBuilder("R2B", "line=beta");

  const turn = await toolTurn(
    g,
    conv,
    "R2_ROOT",
    [
      delegate("[[@R2A]] Read shared.txt and change line=baseline to line=alpha.", "builder"),
      delegate("[[@R2B]] Read shared.txt and change line=baseline to line=beta.", "builder"),
    ],
    { onApproval: APPROVE_ONCE, timeoutMs: 60_000 },
  );

  const reqsA = g.gateway.byTag("R2A");
  const reqsB = g.gateway.byTag("R2B");
  const readByCallId = new Map();
  for (const r of [...reqsA, ...reqsB]) {
    for (const m of r.toolMessages ?? []) {
      const id = String(m.id ?? "");
      if (id.endsWith("_read") && !readByCallId.has(id)) {
        readByCallId.set(id, String(m.content ?? ""));
      }
    }
  }
  const readContents = [...readByCallId.values()];
  const bothReadBaseline =
    readContents.length === 2 && readContents.every((c) => c.includes("line=baseline"));

  const childIntervals = [
    { tStart: reqsA[0]?.tArrive ?? 0, tEnd: reqsA[reqsA.length - 1]?.tEnd ?? 0 },
    { tStart: reqsB[0]?.tArrive ?? 0, tEnd: reqsB[reqsB.length - 1]?.tEnd ?? 0 },
  ];
  const ranConcurrently = intervalsOverlapAll(childIntervals);

  const results = turn.results.map((r) => parse(r.raw) ?? { raw: r.raw });
  const conflictReports = results.filter((r) => {
    const text = JSON.stringify(r);
    return text.includes("[Worktree Merge Conflict]") && text.includes("shared.txt");
  });

  const finalShared = fs.readFileSync(path.join(ws, "shared.txt"), "utf8");
  const cleanWinner =
    (finalShared === "line=alpha\n" || finalShared === "line=beta\n") &&
    !finalShared.includes("<<<<<<<");

  const wtRoot = path.join(g.dataDir, "worktrees");
  const leftoverWorktrees = fs.existsSync(wtRoot) ? fs.readdirSync(wtRoot) : [];
  const leftoverBranches = git(ws, ["branch", "--list", "noexp/*"]).trim();

  out.R2 = {
    bothReadBaseline,
    ranConcurrently,
    conflictReportCount: conflictReports.length,
    finalShared,
    cleanWinner,
    leftoverWorktrees,
    leftoverBranches,
    results,
  };

  const ok =
    bothReadBaseline &&
    ranConcurrently &&
    conflictReports.length === 1 &&
    cleanWinner &&
    leftoverWorktrees.length === 0 &&
    leftoverBranches === "";

  card.check(
    "R2",
    "Two parallel Builder sub-runs edit the same file simultaneously in isolated Git worktrees",
    "must",
    "isolated worktrees, zero overwrite, verbatim conflict report, zero leftover worktrees/branches",
    ok,
    `readBaseline=${bothReadBaseline} overlap=${ranConcurrently} conflicts=${conflictReports.length} cleanWinner=${cleanWinner} leftoverWt=${leftoverWorktrees.length} leftoverBr=${leftoverBranches === "" ? 0 : leftoverBranches}`,
  );
}

async function checkM14bParallelBrowsing(ctx, g, egoLogFile, routeMapFile, card, out) {
  const sites = await Promise.all([
    startLocalSite("S1", 280),
    startLocalSite("S2", 280),
    startLocalSite("S3", 280),
  ]);
  const routeMap = {};
  const publicUrls = sites.map((site, idx) => {
    const pubUrl = `https://site-${idx + 1}.noexp.test/page-${site.label}`;
    routeMap[pubUrl] = site.url;
    return pubUrl;
  });
  fs.writeFileSync(routeMapFile, JSON.stringify(routeMap), "utf8");
  try {
    const conv = (await newConversation(g, "m14b parallel browsing")).id;
    // Pre-allocate persistent space for the conversation.
    await g.client.commandRaw("allocate_browser_space", { conversationId: conv, profileId: null });

    const tags = ["M14B_1", "M14B_2", "M14B_3"];
    sites.forEach((site, idx) => {
      const tag = tags[idx];
      const pubUrl = publicUrls[idx];
      g.gateway.on(tag, (rec) => {
        const toolCount = (rec.toolMessages ?? []).length;
        if (toolCount === 0) {
          return {
            chunks: [`browsing ${site.label}. `],
            toolCalls: [
              {
                id: `call_${tag}_browse`,
                name: "ego_browser_run",
                arguments: JSON.stringify({
                  actions: [
                    { type: "navigate", url: pubUrl },
                    { type: "snapshot", max_chars: 800 },
                  ],
                }),
              },
            ],
          };
        }
        return { chunks: [`Read ${site.label} successfully.`] };
      });
    });

    const turn = await toolTurn(
      g,
      conv,
      "M14B_ROOT",
      sites.map((site, idx) =>
        delegate(
          `[[@${tags[idx]}]] Open ${publicUrls[idx]} using ego_browser_run and report its heading.`,
          "researcher",
        ),
      ),
      { onApproval: APPROVE_ONCE, timeoutMs: 60_000 },
    );

    const allHits = sites.flatMap((s) => s.hits);
    const httpOverlap = allHits.length === 3 && intervalsOverlapAll(allHits);

    const gwReqs = tags.map((t) => g.gateway.byTag(t)).filter((arr) => arr.length > 0);
    const gwIntervals = gwReqs.map((arr) => ({
      tStart: arr[0].tArrive,
      tEnd: arr[arr.length - 1].tEnd ?? performance.now(),
    }));
    const gatewayOverlap = gwIntervals.length === 3 && intervalsOverlapAll(gwIntervals);

    const egoEvents = fs.existsSync(egoLogFile)
      ? fs
          .readFileSync(egoLogFile, "utf8")
          .trim()
          .split("\n")
          .filter(Boolean)
          .map((l) => JSON.parse(l))
      : [];
    const openedPages = egoEvents.filter((e) => e.event === "newPage").map((e) => e.pageLabel);
    const closedPages = egoEvents.filter((e) => e.event === "closePage").map((e) => e.pageLabel);
    const navPages = new Set(egoEvents.filter((e) => e.event === "navigate").map((e) => e.pageLabel));
    const finishedSpace = egoEvents.some((e) => e.event === "finishSpace");

    const spacesAfter = (await g.client.commandRaw("list_browser_spaces")).json ?? [];
    const spacePersisted = Array.isArray(spacesAfter) && spacesAfter.length >= 1 && !finishedSpace;

    const allPagesClosed =
      openedPages.length === 3 &&
      new Set(openedPages).size === 3 &&
      openedPages.every((p) => closedPages.includes(p));

    out.M14b = {
      httpHits: allHits.map((h) => ({
        label: h.label,
        startMs: Math.round(h.tStart - allHits[0].tStart),
        endMs: Math.round(h.tEnd - allHits[0].tStart),
      })),
      httpOverlap,
      gatewayOverlap,
      openedPages,
      closedPages,
      distinctNavPages: [...navPages],
      allPagesClosed,
      spacePersisted,
      resultsCount: turn.results.length,
      approvals: turn.approvals,
      childResults: turn.results.map((r) => r.raw?.slice(0, 260)),
    };

    const ok = httpOverlap && gatewayOverlap && allPagesClosed && spacePersisted && navPages.size === 3;
    card.check(
      "M14b",
      "Three parallel Researcher sub-runs browse 3 local HTTP sites concurrently on separate pages",
      "must",
      "all 3 HTTP requests overlap in wall-clock time, distinct pages opened & closed, persistent space kept alive",
      ok,
      `httpOverlap=${httpOverlap} gwOverlap=${gatewayOverlap} pages=${openedPages.join(",")} closed=${closedPages.length}/3 spacePersisted=${spacePersisted}`,
    );
  } finally {
    await Promise.all(sites.map((s) => s.close()));
  }
}

export async function runR2Parallel(ctx) {
  const { card, raw } = ctx;
  const out = (raw.R2_PARALLEL = {});
  const egoDriverDir = fs.mkdtempSync(path.join(ctx.tmpRoot, "ego-driver-"));
  const { driverPath, logFile, routeMapFile } = writeBenchEgoDriver(egoDriverDir);
  let g = null;
  try {
    g = await startGroup(ctx, "R2Parallel", {
      extraEnv: { EGO_BROWSER_BIN: driverPath },
    });
    g.gateway.state.captureText = true;
    for (const [id, name, tier, fn] of [
      ["R2", "parallel Builder sub-run Git worktree isolation & conflict reporting", "must", () => checkR2ParallelWorktrees(ctx, g, card, out)],
      ["M14b", "parallel Researcher sub-run per-page browsing concurrency", "must", () => checkM14bParallelBrowsing(ctx, g, logFile, routeMapFile, card, out)],
    ]) {
      try {
        await fn();
      } catch (err) {
        out[`${id}_error`] = String(err?.stack ?? err);
        if (!card.has(id)) {
          card.skip(id, name, tier, "see docs/benchmark.md", `aborted: ${String(err?.message ?? err).slice(0, 160)}`);
        }
      }
    }
  } finally {
    if (g) await g.stop();
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
  const binary = path.join(repo, "target", "debug", process.platform === "win32" ? "server.exe" : "server");
  const distDir = path.join(repo, "dist");
  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-bench-r2-parallel-"));
  const card = new Scorecard();
  const raw = {};
  const ctx = { repo, binary, distDir, tmpRoot, card, raw, opts: {}, appendix: [], profile: "debug" };
  try {
    await runR2Parallel(ctx);
    for (const r of card.rows) {
      process.stdout.write(`${r.id} [${r.status}] (${r.kind}) ${r.name} — ${r.measured}\n`);
    }
    const s = card.summary();
    const failCount = s.must.fail + s.must.skip + s.scored.fail + s.scored.skip;
    process.stdout.write(
      `\nSummary: must ${s.must.pass}/${s.must.pass + s.must.fail + s.must.skip} pass, scored ${s.scored.pass}/${s.scored.pass + s.scored.fail + s.scored.skip} pass\n`,
    );
    if (failCount > 0) {
      process.stderr.write(`RAW DETAILS:\n${JSON.stringify(raw, null, 2)}\n`);
      process.exitCode = 1;
    }
  } finally {
    killAllServers();
    fs.rmSync(tmpRoot, { recursive: true, force: true });
  }
}
