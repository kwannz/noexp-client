// Card 5 · M15 Plugin Architecture benchmark scenario (standalone; wired by merge).
//
// Checks:
//   M15a [must]   Paginated tools/list (nextCursor), full server restart -> enabled plugin lazy-starts & succeeds
//   M15b [must]   Concurrent calls to same resident plugin overlap in wall-clock time (no global lock)
//   M15c [must]   Plugin tool cancel completes in < 1s + result.isError mapped to explicit error
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { fileURLToPath, pathToFileURL } from "node:url";
import { connect, sleep } from "../lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../lib/gateway.mjs";
import { newConversation } from "../lib/group.mjs";
import { Scorecard } from "../lib/scorecard.mjs";
import { killAllServers, startServer } from "../lib/server.mjs";
import { toolTurn } from "../lib/tools.mjs";

const listPs = () =>
  execFileSync("ps", ["-axo", "pid=,ppid=,command="], { encoding: "utf8" })
    .split("\n")
    .map((line) => /^\s*(\d+)\s+(\d+)\s+(.*)$/.exec(line))
    .filter(Boolean)
    .map((m) => ({ pid: Number(m[1]), ppid: Number(m[2]), command: m[3] }));

const pluginDescendants = (rootPid, scriptPath) => {
  const all = listPs();
  const out = [];
  let frontier = [rootPid];
  while (frontier.length > 0) {
    const next = all.filter((p) => frontier.includes(p.ppid));
    out.push(...next);
    frontier = next.map((p) => p.pid);
  }
  return out.filter((p) => p.command.includes(scriptPath));
};

function parsePluginPayload(rawResult) {
  const outer = JSON.parse(rawResult);
  const text = outer?.result?.content?.[0]?.text ?? "{}";
  return JSON.parse(text);
}

export async function runCard5Plugins(ctx) {
  const { card, raw, repo } = ctx;
  const out = (raw.M15 = {});
  const dataDir = path.join(ctx.tmpRoot, "data-m15");
  const pluginDir = path.join(fs.realpathSync(ctx.tmpRoot), "plugin-m15");
  fs.mkdirSync(pluginDir, { recursive: true });
  const entry = path.join(pluginDir, "m15-server.mjs");
  fs.copyFileSync(path.join(repo, "examples", "mcp-demo-plugin", "m15-server.mjs"), entry);

  const manifest = {
    id: "bench-m15",
    name: "Bench M15 Plugin",
    version: "0.1.0",
    description: "Real Node MCP plugin for M15 benchmark",
    command: "node",
    args: [entry],
    entryPath: entry,
    envAllowlist: [],
    manifestHash: "",
    entryHash: "",
  };

  const gateway = await createGateway();
  let server = null;
  let client = null;

  try {
    // --- Session 1: register, discover paginated tools, enable, set auto_approve, then stop server ---
    server = await startServer({ binary: ctx.binary, dataDir, distDir: ctx.distDir, gatewayPort: gateway.port });
    client = await connect(server, gateway.baseUrl);

    await client.command("register_plugin_manifest", { manifest });
    const discovered = await client.command("approve_plugin_start", { pluginId: manifest.id });
    const discoveredTools = (discovered.tools ?? []).map((t) => t.name);
    await client.command("enable_plugin_tools", { pluginId: manifest.id });
    for (const toolName of ["echo_text", "slow_work", "fail_tool"]) {
      await client.command("set_plugin_tool_auto_approve", {
        pluginId: manifest.id,
        toolName,
        autoApprove: true,
      });
    }

    // Tear down server #1 to simulate full application restart.
    client.close();
    client = null;
    await server.stop();
    server = null;

    // --- Session 2: restart real server on same SQLite DB ---
    server = await startServer({ binary: ctx.binary, dataDir, distDir: ctx.distDir, gatewayPort: gateway.port });
    client = await connect(server, gateway.baseUrl);
    const g = { server, client, gateway };

    const listedAfterRestart = await client.command("list_plugins");
    const recAfterRestart = listedAfterRestart.find((p) => p.manifest?.id === manifest.id);
    const procsOnStartup = pluginDescendants(server.pid, entry);

    const conv = (await newConversation(g, "M15 Card 5")).id;
    const echoTool = `plugin__${manifest.id}__echo_text`;
    const slowTool = `plugin__${manifest.id}__slow_work`;
    const failTool = `plugin__${manifest.id}__fail_tool`;

    // M15a: Call enabled plugin immediately after restart without re-enabling!
    const restartTurn = await toolTurn(
      g,
      conv,
      "M15A_RESTART",
      [{ name: echoTool, args: { text: "after-server-restart" } }],
      { timeoutMs: 20_000 },
    );
    const restartRaw = restartTurn.results[0]?.raw ?? "";
    const restartParsed = restartRaw.startsWith("{") ? parsePluginPayload(restartRaw) : null;
    const procsAfterCall = pluginDescendants(server.pid, entry);

    const paginatedOk =
      discoveredTools.length === 4 &&
      discoveredTools.includes("echo_text") &&
      discoveredTools.includes("slow_work") &&
      discoveredTools.includes("fail_tool") &&
      discoveredTools.includes("protocol_anomaly");
    const lazyAtStartup = recAfterRestart?.status === "enabled" && procsOnStartup.length === 0;
    const callableAfterRestart =
      restartParsed?.echo === "after-server-restart" &&
      Number.isFinite(restartParsed?.pid) &&
      procsAfterCall.length === 1;

    out.m15a = {
      discoveredTools,
      statusAfterRestart: recAfterRestart?.status ?? null,
      procsOnStartup: procsOnStartup.length,
      procsAfterCall: procsAfterCall.length,
      restartParsed,
    };
    card.check(
      "M15a",
      "Paginated tools/list + app restart lazy-starts enabled plugin without re-enabling",
      "must",
      "4 paginated tools; 0 procs on startup; callable immediately after restart and resident",
      paginatedOk && lazyAtStartup && callableAfterRestart,
      `tools=${discoveredTools.length} startupProcs=${procsOnStartup.length} afterCallProcs=${procsAfterCall.length} echo=${restartParsed?.echo ?? "ERR"}`,
    );

    // M15b: Two concurrent 250ms calls to the same resident plugin overlap in wall-clock time.
    const tConc0 = performance.now();
    const concTurn = await toolTurn(
      g,
      conv,
      "M15B_CONC",
      [
        { name: echoTool, args: { text: "agent-alpha", delayMs: 250 } },
        { name: echoTool, args: { text: "agent-beta", delayMs: 250 } },
      ],
      { timeoutMs: 20_000 },
    );
    const concWallMs = Math.round(performance.now() - tConc0);
    // Measure exact tool-batch wall time between first upstream response end and second upstream request arrival.
    const up0 = concTurn.upstream[0];
    const up1 = concTurn.upstream[1];
    const toolBatchMs =
      up0?.tEnd != null && up1?.tArrive != null ? Math.round(up1.tArrive - up0.tEnd) : concWallMs;

    const pAlpha = (concTurn.results[0]?.raw ?? "").startsWith("{")
      ? parsePluginPayload(concTurn.results[0].raw)
      : null;
    const pBeta = (concTurn.results[1]?.raw ?? "").startsWith("{")
      ? parsePluginPayload(concTurn.results[1].raw)
      : null;
    const sameResidentPid =
      Number.isFinite(pAlpha?.pid) &&
      pAlpha.pid === pBeta?.pid &&
      pAlpha.pid === restartParsed?.pid;
    const overlapped = toolBatchMs < 450;

    out.m15b = {
      toolBatchMs,
      concWallMs,
      pAlpha,
      pBeta,
      sameResidentPid,
      overlapped,
    };
    card.check(
      "M15b",
      "Concurrent calls to same resident plugin overlap without global serialization lock",
      "must",
      "both 250ms calls succeed on same PID in < 450ms tool batch wall time",
      pAlpha?.echo === "agent-alpha" && pBeta?.echo === "agent-beta" && sameResidentPid && overlapped,
      `toolBatch=${toolBatchMs}ms samePid=${sameResidentPid} alpha=${pAlpha?.echo ?? "ERR"} beta=${pBeta?.echo ?? "ERR"}`,
    );

    // M15c: Cancel in-flight plugin tool call in < 1s + verify isError=true maps to explicit error.
    const failTurn = await toolTurn(
      g,
      conv,
      "M15C_ISERR",
      [{ name: failTool, args: { message: "bench-simulated-tool-error" } }],
      { timeoutMs: 20_000 },
    );
    const failRaw = String(failTurn.results[0]?.raw ?? "");
    const isErrorMapped =
      failRaw.includes("PLG-008") && failRaw.includes("bench-simulated-tool-error");

    const cancelConv = (await newConversation(g, "M15 Cancel")).id;
    const cancelTag = "M15C_CANCEL";
    gateway.on(cancelTag, (_rec, seq) => {
      if (seq === 0) {
        return {
          chunks: ["calling slow plugin tool"],
          toolCalls: [
            {
              id: "call_M15C_SLOW",
              name: slowTool,
              arguments: JSON.stringify({ delayMs: 10_000, ignoreCancel: false }),
            },
          ],
        };
      }
      return { chunks: ["done"] };
    });

    const sent = await client.send(cancelConv, `[[${cancelTag}]] run slow plugin`, {
      model: BENCH_MODEL,
    });
    const runId = sent.started?.runId;
    // Wait until executing_tool phase actually starts before issuing cancel_run.
    const execPhaseEv = await client.waitFor(
      (ev) =>
        ev.payload?.runId === runId &&
        ev.event === "run:phase" &&
        ev.payload?.phase === "executing_tool",
      5000,
    );
    await sleep(60);

    const tCancel0 = performance.now();
    await client.command("cancel_run", { runId });
    const term = await client.waitTerminal(runId, 5000);
    const cancelMs = Math.round(performance.now() - tCancel0);
    const termLabel = term ? `${term.event}:${term.payload?.phase ?? "ok"}` : "timeout";
    const cancelledSubSecond =
      Boolean(execPhaseEv) &&
      Boolean(term) &&
      term.payload?.phase === "cancelled" &&
      cancelMs < 1000;

    out.m15c = {
      isErrorMapped,
      failRaw: failRaw.slice(0, 200),
      reachedExecutingTool: Boolean(execPhaseEv),
      cancelMs,
      terminal: termLabel,
      cancelledSubSecond,
    };
    card.check(
      "M15c",
      "Plugin tool cancellation completes < 1s and result.isError maps to explicit PLG-008 error",
      "must",
      "executing_tool -> cancel_run -> cancelled in < 1000ms; isError=true returns PLG-008",
      cancelledSubSecond && isErrorMapped,
      `cancel=${cancelMs}ms terminal=${termLabel} isErrorMapped=${isErrorMapped}`,
    );
  } finally {
    if (client) client.close();
    if (server) await server.stop();
    await gateway.close();
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
  const binary = path.join(
    repo,
    "target",
    "debug",
    process.platform === "win32" ? "server.exe" : "server",
  );
  const distDir = path.join(repo, "dist");
  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-bench-card5-plugins-"));
  const card = new Scorecard();
  const raw = {};
  const ctx = {
    repo,
    binary,
    distDir,
    tmpRoot,
    card,
    raw,
    opts: {},
    appendix: [],
    profile: "debug",
  };
  try {
    await runCard5Plugins(ctx);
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
