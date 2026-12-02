// R2 & M14b · Parallel Sub-Run Git Worktrees & Per-Page Parallel Browsing Benchmark.
//
// Checks:
//   R2   [must]   Two parallel Builder sub-runs edit the SAME file simultaneously -> isolated
//                 <data_dir>/worktrees/<run_id> worktrees, zero overwrite, conflict reported
//                 verbatim without auto-resolving, zero leftover worktrees/branches.
//   M14b [must] Three parallel Researcher sub-runs browse 3 local HTTP test sites concurrently ->
//                 per-page locks inside one persistent space, overlapping request timestamps
//                 recorded on both gateway and local HTTP sites, pages closed on exit while
//                 conversation space persists.
import { execFile, execFileSync } from "node:child_process";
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
import { serverBinary } from "../../scripts/lib/server-binary.mjs";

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

function startLocalSite(label, release) {
  const hits = [];
  const arrived = Promise.withResolvers();
  const page = "/page-" + label;
  const server = http.createServer((req, res) => {
    if (req.url !== page) { res.writeHead(404); res.end(); return; }
    const hit = { label, tStart: performance.now(), tEnd: null };
    hits.push(hit);
    arrived.resolve();
    const send = () => {
      if (res.writableEnded || res.destroyed) return;
      res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      res.end("<!doctype html><title>Site " + label + "</title><h1>SITE_" + label + "_OK</h1>");
      hit.tEnd = performance.now();
    };
    // A serialized browser still finishes so the overlap check yields a measured failure.
    const deadline = setTimeout(send, 6000);
    release.then(() => { clearTimeout(deadline); send(); });
  });
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => resolve({
      label, hits, arrival: arrived.promise,
      url: "http://127.0.0.1:" + server.address().port + page,
      close: () => new Promise((done) => server.close(done)),
    }));
  });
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

async function inspectContractSpace(binary, spaceId, profileId, finish = false) {
  const selection = typeof spaceId === "number" ? JSON.stringify(spaceId)
    : JSON.stringify(spaceId) + ", { profileId: " + JSON.stringify(profileId) + " }";
  const script = "const task = await taskSpace(" + selection + ");\n"
    + (finish ? "await task.finish({ keep: [] }); console.log('NOEXP_PAGES null');"
      : "console.log('NOEXP_PAGES ' + JSON.stringify({ id: task.spaceId, pages: (await task.pages()).map(p => p.label) }));");
  const stdout = await new Promise((resolve, reject) => {
    const process = execFile(binary, ["nodejs"], { encoding: "utf8", timeout: 15000 }, (error, output) => {
      if (error) reject(error); else resolve(output);
    });
    process.stdin.end(script);
  });
  const line = stdout.split("\n").find((line) => line.startsWith("NOEXP_PAGES "));
  if (!line) throw new Error("The real browser did not return its TaskSpace page inventory");
  return JSON.parse(line.slice("NOEXP_PAGES ".length));
}

async function checkM14bParallelBrowsing(g, binary, profile, card, out) {
  const title = "Three parallel Researcher sub-runs browse 3 local HTTP sites concurrently on separate pages";
  const threshold = "three overlapping page requests and model runs, three closed child pages, retained conversation space";
  const profiles = await g.client.command("list_browser_profiles");
  const dedicated = profiles.find((item) =>
    item.name === "noexp-contract" && !item.isDefault && (item.id === profile || item.name === profile));
  if (!dedicated) {
    card.skip("M14b", title, "must", threshold, "No dedicated non-default noexp-contract profile matches NOEXP_EGO_CONTRACT_PROFILE.");
    return;
  }
  const conv = (await newConversation(g, "m14b parallel browsing")).id;
  const allocated = await g.client.command("allocate_browser_space", {
    conversationId: conv, profileId: dedicated.id,
  });
  const sites = [];
  let before;
  const release = Promise.withResolvers();
  try {
    for (const label of ["S1", "S2", "S3"]) sites.push(await startLocalSite(label, release.promise));
    // Open only the named space just allocated for this conversation in the verified contract profile.
    before = await inspectContractSpace(binary, "noexp-" + allocated.spaceId, dedicated.id);
    const tags = sites.map((site, idx) => "M14B_" + (idx + 1));
    for (const [index, site] of sites.entries()) {
      g.gateway.on(tags[index], (request) => {
        const tool = request.toolMessages?.find((message) => message.id === "call_" + tags[index] + "_browse");
        if (tool) return { chunks: [String(tool.content)] };
        return { chunks: ["Reading the requested page."], toolCalls: [{
          id: "call_" + tags[index] + "_browse", name: "ego_browser_run",
          arguments: JSON.stringify({ actions: [
            { type: "navigate", url: site.url }, { type: "snapshot", max_chars: 800 },
          ] }),
        }] };
      });
    }
    const running = toolTurn(g, conv, "M14B_ROOT", sites.map((site, index) =>
      delegate("[[@" + tags[index] + "]] Open " + site.url + " using ego_browser_run and report its heading.", "researcher"),
    ), { onApproval: APPROVE_ONCE, timeoutMs: 60000 });
    let during = null;
    try {
      const allArrived = Promise.all(sites.map((site) => site.arrival)).then(() => true);
      if (await Promise.race([allArrived, running.then(() => false)])) {
        during = await inspectContractSpace(binary, before.id);
      }
    } finally {
      release.resolve();
    }
    const turn = await running;
    const after = await inspectContractSpace(binary, before.id);
    const spaces = await g.client.command("list_browser_spaces");
    const visits = sites.flatMap((site) => site.hits);
    const httpOverlap = sites.every((site) => site.hits.length === 1)
      && visits.every((hit) => hit.tEnd !== null) && intervalsOverlapAll(visits);
    const requests = tags.map((tag) => g.gateway.byTag(tag));
    const gatewayOverlap = requests.every((list) => list.length > 0) && intervalsOverlapAll(
      requests.map((list) => ({ tStart: list[0].tArrive, tEnd: list.at(-1).tEnd })),
    );
    const summaries = requests.map((list, index) => list.flatMap((request) => request.toolMessages ?? [])
      .find((message) => message.id === "call_" + tags[index] + "_browse")?.content ?? "");
    const headings = summaries.map((summary, index) => String(summary).includes("SITE_" + sites[index].label + "_OK"));
    const opened = during?.pages.filter((label) => !before.pages.includes(label)) ?? [];
    const closed = opened.filter((label) => !after.pages.includes(label));
    const spacePersisted = after.id === before.id && spaces.some((s) => s.spaceId === allocated.spaceId && s.conversationId === conv);
    const ok = !turn.timedOut && httpOverlap && gatewayOverlap && headings.every(Boolean)
      && new Set(opened).size === 3 && closed.length === 3 && spacePersisted;
    out.M14b = { httpOverlap, gatewayOverlap, headings, opened, closed, spacePersisted, summaries, visits };
    card.check("M14b", title, "must", threshold, ok,
      "HTTP overlap=" + httpOverlap + " gateway overlap=" + gatewayOverlap + " child headings=" + headings.filter(Boolean).length
      + "/3 distinct pages=" + new Set(opened).size + " closed=" + closed.length + "/3 space persisted=" + spacePersisted,
      summaries.some((summary) => String(summary).includes("BRW-021"))
        ? "The product's private-network guard rejected the direct loopback destinations (BRW-021)." : "");
  } finally {
    release.resolve();
    try {
      if (before) await inspectContractSpace(binary, before.id, undefined, true);
    } finally {
      await Promise.all(sites.map((site) => site.close()));
      await g.client.command("release_browser_space", { spaceId: allocated.spaceId });
    }
  }
}

export async function runR2Parallel(ctx) {
  const { card, raw } = ctx;
  const out = (raw.R2_PARALLEL = {});
  const gitGroup = await startGroup(ctx, "R2Parallel");
  try {
    gitGroup.gateway.state.captureText = true;
    await checkR2ParallelWorktrees(ctx, gitGroup, card, out);
  } finally {
    await gitGroup.stop();
  }

  const profile = process.env.NOEXP_EGO_CONTRACT_PROFILE?.trim();
  const binary = process.env.EGO_BROWSER_BIN?.trim();
  if (!profile || !binary) {
    const missing = [!profile && "NOEXP_EGO_CONTRACT_PROFILE", !binary && "EGO_BROWSER_BIN"].filter(Boolean);
    out.M14b = { missing };
    card.skip("M14b", "Three parallel Researcher sub-runs on separate pages in a persistent conversation space", "must",
      "three overlapping page requests and model runs, three closed child pages, retained conversation space",
      "Real browser isolation requires " + missing.join(" and ") + ". The full researcher path also applies S-10 to loopback navigation.");
    return;
  }

  const browserGroup = await startGroup(ctx, "M14b", { extraEnv: { EGO_BROWSER_BIN: binary } });
  try {
    browserGroup.gateway.state.captureText = true;
    await checkM14bParallelBrowsing(browserGroup, binary, profile, card, out);
  } catch (error) {
    card.check("M14b", "Three parallel Researcher sub-runs on separate pages in a persistent conversation space", "must",
      "three overlapping page requests and model runs, three closed child pages, retained conversation space", false, String(error.message));
  } finally {
    await browserGroup.stop();
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
  const binary = serverBinary({ build: false }).path;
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
