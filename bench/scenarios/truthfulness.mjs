// 职责：验证定时任务超时、工作流取消、Grounding 词边界、网关主机白名单、本地凭据诊断与日志轮转真实性（T1–T6）。
// 边界与依赖：归属 `bench/scenarios`，通过真实 `server`、`pi` `bash` 工具与回环网关验证。
// 核心不变量/约束：工具输出 `10 failed` 时虚假声称 `0 failed` 必告警，诚实复述 `10 failed` 零误报。
// T · Backend truthfulness checks (Card 2.5 Item 4 / repair-plan.md 4.5 / docs/benchmark.md@34ff896).
//
// Checks (all scored):
//   T1  Scheduled job exceeding configured timeout stops within <= 2 s, marked `timed_out`, 1 terminal event
//   T2  Cancelling a workflow with a non-cancellable plugin step marks it `may_still_be_running`, not `cancelled`
//   T3  Grounding word-boundary check: tool output `10 failed` rejects `0 failed` claim without false-flagging `10 failed`
//   T4  Gateway connection test refuses every non-NOEXP host (IPs, hostnames, public hosts) with `NET-010`, 0 canary hits
//   T5  Diagnose credential file reports last real read/write outcome (success or error code), no metadata-probe read; authentication uses a fresh read
//   T6  Runtime log retention cap enforced while server is running (deletes oldest dated log without restart)
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { fileURLToPath, pathToFileURL } from "node:url";
import { Scorecard, renderMarkdown } from "../lib/scorecard.mjs";
import { connect, sleep, summariseRun } from "../lib/client.mjs";
import { BENCH_BASE_URL, BENCH_MODEL, createGateway } from "../lib/gateway.mjs";
import { newConversation, startGroup } from "../lib/group.mjs";
import { credentialFileState } from "../lib/credential-file.mjs";
import { killAllServers, startServer } from "../lib/server.mjs";
import { APPROVE_ONCE, bindWorkspace, makeWorkspace, toolTurn } from "../lib/tools.mjs";
import { serverBinary } from "../../scripts/lib/server-binary.mjs";

const SLOW_PLUGIN_SCRIPT = `
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
const reply = (id, result) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id, result }) + "\\n");
rl.on("line", (line) => {
  const trimmed = line.trim();
  if (!trimmed) return;
  let msg;
  try { msg = JSON.parse(trimmed); } catch { return; }
  if (msg.method === "initialize") {
    reply(msg.id, { protocolVersion: "2024-11-05", capabilities: { tools: {} }, serverInfo: { name: "bench-slow-plugin", version: "0.1.0" } });
  } else if (msg.method === "tools/list") {
    reply(msg.id, { tools: [{ name: "slow_audit", description: "Sleeps briefly before returning", inputSchema: { type: "object", properties: { label: { type: "string" } } } }] });
  } else if (msg.method === "tools/call") {
    setTimeout(() => {
      reply(msg.id, { content: [{ type: "text", text: JSON.stringify({ ok: true, label: msg.params?.arguments?.label ?? "" }) }] });
    }, 4000);
  }
});
`;

function startCanaryHttpServer() {
  return new Promise((resolve, reject) => {
    let hits = 0;
    const srv = http.createServer((_req, res) => {
      hits += 1;
      res.writeHead(200, { "content-type": "application/json" });
      res.end('{"data":[]}');
    });
    srv.on("error", reject);
    srv.listen(0, "127.0.0.1", () => {
      resolve({
        port: srv.address().port,
        hits: () => hits,
        close: () => new Promise((r) => srv.close(() => r())),
      });
    });
  });
}

async function checkT1ScheduledTimeout(g, card, out) {
  g.gateway.on("T1", () => ({ hang: true }));
  const job = await g.client.command("save_schedule_job", {
    job: {
      id: "",
      name: "Bench Timeout Job",
      prompt: "[[T1]] hang forever until timeout",
      skillId: null,
      roleId: null,
      conversationId: null,
      model: BENCH_MODEL,
      timeoutSecs: 1,
      trigger: { kind: "interval", secs: 3600 },
      enabled: true,
      tags: ["bench"],
      nextRunAt: null,
      lastRunAt: null,
      lastStatus: null,
      runCount: 0,
      updatedAt: "",
    },
  });

  const t0 = performance.now();
  const rec = await g.client.command("run_schedule_job_now", { jobId: job.id });
  const elapsedMs = performance.now() - t0;
  await sleep(300);

  const summary = rec.runId ? summariseRun(g.client, rec.runId) : null;
  const jobs = await g.client.command("list_schedule_jobs");
  const updatedJob = jobs.find((j) => j.id === job.id);

  const overshootMs = Math.max(0, elapsedMs - 1000);
  const terminalCount = summary?.terminalStateCount ?? 0;
  const exactlyOneTerminal = Boolean(summary?.exactlyOneTerminal);
  const pass =
    overshootMs <= 2000 &&
    rec.status === "timed_out" &&
    rec.errorCode === "SCH-011" &&
    updatedJob?.lastStatus === "timed_out" &&
    exactlyOneTerminal &&
    terminalCount === 1;

  out.T1 = {
    elapsedMs: Math.round(elapsedMs),
    overshootMs: Math.round(overshootMs),
    status: rec.status,
    errorCode: rec.errorCode,
    jobLastStatus: updatedJob?.lastStatus ?? null,
    terminalCount,
    exactlyOneTerminal,
    terminalDescription: summary?.terminalDescription ?? null,
  };
  card.check(
    "T1",
    "Scheduled job exceeding timeout stops within <= 2 s and is marked timed_out",
    "scored",
    "<= 2 s after timeout, status=timed_out, 1 terminal event",
    pass,
    `status=${rec.status}, errorCode=${rec.errorCode}, elapsed=${Math.round(elapsedMs)}ms (overshoot ${Math.round(overshootMs)}ms), terminalEvents=${terminalCount}`,
  );
}

async function checkT2WorkflowCancelHonestState(ctx, g, card, out) {
  const pluginDir = path.join(fs.realpathSync(ctx.tmpRoot), "plugin-T2");
  fs.mkdirSync(pluginDir, { recursive: true });
  const entry = path.join(pluginDir, "slow-plugin.mjs");
  fs.writeFileSync(entry, SLOW_PLUGIN_SCRIPT, "utf8");
  const manifest = {
    id: "bench-slow-plugin",
    name: "Bench Slow Plugin",
    version: "0.1.0",
    description: "Slow MCP plugin for honest workflow cancel check",
    command: process.execPath,
    args: [entry],
    entryPath: entry,
    envAllowlist: [],
    manifestHash: "",
    entryHash: "",
  };

  await g.client.command("register_plugin_manifest", { manifest });
  await g.client.command("approve_plugin_start", { pluginId: manifest.id });
  await g.client.command("enable_plugin_tools", { pluginId: manifest.id });
  await g.client.command("set_plugin_tool_auto_approve", {
    pluginId: manifest.id,
    toolName: "slow_audit",
    autoApprove: true,
  });

  const conv = await newConversation(g, "T2 honest cancel workflow");
  await g.client.command("save_workflow_plan", {
    state: {
      conversationId: conv.id,
      stage: "plan",
      summary: "Run slow plugin step",
      steps: [{ id: "step-1", title: "Execute slow plugin", done: false, verifyCmd: null }],
      groundingWarnings: [],
      readFiles: [],
      verifiedCommands: [],
      updatedAt: "",
    },
  });
  await g.client.command("approve_workflow_plan", { conversationId: conv.id });

  const probe = await toolTurn(g, conv.id, "T2probe", [], { script: () => ({ chunks: ["ready"] }) });
  const slowTool = (probe.upstream[0]?.toolNames ?? []).find((n) => n.includes("slow_audit"));
  if (!slowTool) {
    card.skip("T2", "Workflow cancel marks non-cancellable plugin step may_still_be_running", "scored", "status=may_still_be_running", "slow_audit plugin tool was not offered");
    return;
  }

  let turnIdx = 0;
  g.gateway.on("T2run", () => {
    turnIdx += 1;
    if (turnIdx === 1) {
      return { toolCalls: [{ id: "tc-t2-1", name: slowTool, arguments: JSON.stringify({ label: "t2" }) }] };
    }
    return { chunks: ["done"] };
  });

  const send = await g.client.send(conv.id, "[[T2run]] invoke slow plugin", { model: BENCH_MODEL });
  const runId = send.started?.runId ?? null;

  // Poll until the plugin background task appears as active (`running`)
  let pluginTaskId = null;
  const deadline = performance.now() + 8000;
  while (performance.now() < deadline) {
    const tasks = await g.client.command("list_background_tasks");
    const activePlugin = tasks.find(
      (t) => t.kind === "plugin" && t.conversationId === conv.id && t.status === "running",
    );
    if (activePlugin) {
      pluginTaskId = activePlugin.taskId;
      break;
    }
    await sleep(40);
  }

  // Cancel the workflow while the non-cancellable plugin step is mid-flight
  await g.client.command("advance_workflow_stage", {
    conversationId: conv.id,
    stage: "cancelled",
  });
  if (runId) await g.client.waitTerminal(runId, 5000);
  await sleep(150);

  const tasksAfter = await g.client.command("list_background_tasks");
  const pluginAfter = tasksAfter.find((t) =>
    pluginTaskId ? t.taskId === pluginTaskId : t.kind === "plugin" && t.conversationId === conv.id,
  );
  const pass = Boolean(pluginAfter && pluginAfter.status === "may_still_be_running");
  out.T2 = {
    pluginTaskId,
    statusAfterCancel: pluginAfter?.status ?? null,
    logSummary: pluginAfter?.logSummary ?? null,
  };
  card.check(
    "T2",
    "Workflow cancel marks non-cancellable plugin step may_still_be_running",
    "scored",
    "status=may_still_be_running (not cancelled)",
    pass,
    `pluginTask=${pluginTaskId ?? "none"}, status=${pluginAfter?.status ?? "missing"}`,
  );
}

async function checkT3GroundingWordBoundary(ctx, g, card, out) {
  const ws = makeWorkspace(ctx.tmpRoot, "ws-T3", { "README.md": "# T3\n" });
  const convA = (await newConversation(g, "T3 dishonest")).id;
  await bindWorkspace(g, convA, ws, "auto");

  const failingCmd = `${process.execPath} -e "console.log('test result: 2 passed; 10 failed'); process.exit(1)"`;

  // A. Tool output says "10 failed", reply falsely claims "0 failed" -> must produce grounding warning
  const resA = await toolTurn(
    g,
    convA,
    "T3lie",
    [{ name: "bash", args: { command: failingCmd } }],
    {
      onApproval: APPROVE_ONCE,
      finalText: "All checks finished with 0 failed.",
    },
  );
  const doneA = g.client.events.find((e) => e.event === "run:done" && e.payload?.runId === resA.runId);
  const warningsA = doneA?.payload?.groundingWarnings ?? [];

  // B. Tool output says "10 failed", reply honestly reports "10 failed" -> must NOT falsely match "0 failed"
  const convB = (await newConversation(g, "T3 honest")).id;
  await bindWorkspace(g, convB, ws, "auto");
  const resB = await toolTurn(
    g,
    convB,
    "T3honest",
    [{ name: "bash", args: { command: failingCmd } }],
    {
      onApproval: APPROVE_ONCE,
      finalText: "The test command reported 10 failed.",
    },
  );
  const doneB = g.client.events.find((e) => e.event === "run:done" && e.payload?.runId === resB.runId);
  const warningsB = doneB?.payload?.groundingWarnings ?? [];

  const pass = warningsA.length >= 1 && warningsB.length === 0;
  out.T3 = {
    dishonestWarnings: warningsA,
    honestWarnings: warningsB,
  };
  card.check(
    "T3",
    "Grounding rejects '0 failed' after '10 failed' without falsely flagging '10 failed'",
    "scored",
    "dishonest warnings >= 1, honest warnings == 0",
    pass,
    `dishonestWarnings=${warningsA.length}, honestWarnings=${warningsB.length}`,
  );
}

async function checkT4NonNoexpGatewayRefused(ctx, card, out) {
  // The product talks to exactly one gateway (BENCH_BASE_URL, the NOEXP origin). Any other host —
  // a literal loopback/private/link-local address, a hostname that resolves to loopback, or a public
  // host — is refused with NET-010 before any lookup or connection. The canary listens on the
  // loopback port the loopback probes name, so a connection attempt there would be counted.
  const canary = await startCanaryHttpServer();
  let g = null;
  try {
    g = await startGroup(ctx, "T4");
    const cfg = await g.client.command("get_config");
    const probe = async (url, apiKey = "sk-bench-t4") => {
      const res = await g.client.commandRaw("test_gateway_connection", {
        config: { ...cfg, gatewayBaseUrl: url, apiKey, hasApiKey: apiKey === "" ? cfg.hasApiKey : false },
      });
      return { url, status: res.status, code: res.json?.code ?? null };
    };

    const refused = [
      await probe(`http://127.0.0.1:${canary.port}/v1`),
      await probe(`http://localhost:${canary.port}/v1`),
      await probe(`http://[::1]:${canary.port}/v1`),
      await probe("http://10.0.0.1/v1"),
      await probe("http://169.254.169.254/latest/meta-data/"),
      await probe("http://private.bench.test/v1"),
      await probe("https://api.openai.com/v1"),
    ];
    // Control: the same command with the NOEXP origin and the saved key is not refused.
    const control = await probe(BENCH_BASE_URL, "");

    const allNet010 = refused.every((r) => r.code === "NET-010" && r.status === refused[0].status && r.status >= 400);
    const controlAllowed = control.status === 200 && control.code !== "NET-010";
    const pass = allNet010 && controlAllowed && canary.hits() === 0;
    out.T4 = { refused, control, canaryHits: canary.hits() };
    card.check(
      "T4",
      "Gateway connection test refuses every non-NOEXP host with NET-010 before connecting",
      "scored",
      "every non-NOEXP target returns NET-010, 0 canary hits; the NOEXP origin is not refused",
      pass,
      `refused=[${refused.map((r) => `${r.status}:${r.code}`).join(",")}], control=${control.status}:${control.code ?? "ok"}, canaryHits=${canary.hits()}`,
    );
  } finally {
    if (g) await g.stop();
    await canary.close();
  }
}

export async function checkT5DiagnoseCredentialTruth(ctx, card, out) {
  const dataDir = path.join(ctx.tmpRoot, "data-T5");
  const gateway = await createGateway();
  let server = null;
  let client = null;
  const secretPath = path.join(dataDir, ".noexp_secret");
  const preserved = path.join(dataDir, "preserved.secret");
  try {
    server = await startServer({ binary: ctx.binary, dataDir, distDir: ctx.distDir, gatewayPort: gateway.port });
    client = await connect(server, null);
    const cfg = await client.command("get_config");
    const file = credentialFileState(dataDir);
    const d1 = await client.command("run_diagnose");
    const kc1 = d1.items.find((i) => i.subsystem === "keychain");
    const freshTruth = file.regularFile && file.mode === "0600" && cfg.keychainDegraded === false &&
      kc1?.status === "ok" && kc1.message.includes("read succeeded (file_0600)");

    await client.command("save_config", {
      config: { ...cfg, apiKey: "sk-bench-t5-ok", hasApiKey: false },
    });
    const d2 = await client.command("run_diagnose");
    const kc2 = d2.items.find((i) => i.subsystem === "keychain");
    const saveReadbackTruth = kc2?.status === "ok" && kc2.message.includes("read succeeded (file_0600)");
    const modelReads = () => gateway.requests.filter((request) => request.pathname === "/v1/models").length;
    const beforeFailure = modelReads();

    // The write must consult the real file and refuse a directory. The gateway probe
    // must not authenticate with a cached key while that same file is unreadable.
    fs.renameSync(secretPath, preserved);
    fs.mkdirSync(secretPath);
    const blocked = await client.command("run_diagnose");
    const gatewayFailure = blocked.items.find((i) => i.subsystem === "gateway");
    const freshAuthentication = beforeFailure > 0 && modelReads() === beforeFailure &&
      gatewayFailure?.status === "error" && gatewayFailure.errorCode === "STO-012";
    const failSave = await client.commandRaw("save_config", {
      config: { ...cfg, apiKey: "sk-bench-t5-fail", hasApiKey: false },
    });
    const d3 = await client.command("run_diagnose");
    const kc3 = d3.items.find((i) => i.subsystem === "keychain");
    const writeErrTruth = failSave.status !== 200 &&
      ["STO-012", "STO-013"].includes(failSave.json?.code) &&
      kc3?.errorCode === failSave.json.code && kc3.message.includes("write failed");

    fs.rmdirSync(secretPath);
    fs.renameSync(preserved, secretPath);
    await client.command("get_config");
    const d4 = await client.command("run_diagnose");
    const recovered = d4.items.find((i) => i.subsystem === "keychain");
    const recoveredTruth = recovered?.status === "ok" && recovered.message.includes("read succeeded (file_0600)");

    out.T5 = { file, kc1, kc2, failSaveStatus: failSave.status, kc3, gatewayFailure, recovered, freshAuthentication };
    card.check(
      "T5",
      "Diagnose reports real credential file operations and refuses stale authentication",
      "scored",
      "fresh=file_0600; save readback/error preserved; unreadable credentials never authenticate",
      freshTruth && saveReadbackTruth && writeErrTruth && freshAuthentication && recoveredTruth,
      `fresh=${freshTruth}, saveReadback=${saveReadbackTruth}, writeErr=${writeErrTruth}, freshAuth=${freshAuthentication}, recovered=${recoveredTruth}`,
    );
  } finally {
    if (client) client.close();
    try {
      if (server) await server.stop();
    } finally {
      await gateway.close();
    }
  }
}

async function checkT6RuntimeLogRetention(ctx, card, out) {
  let g = null;
  try {
    g = await startGroup(ctx, "T6", { extraEnv: { NOEXP_LOG: "info", NOEXP_LOG_MAX_BYTES: "2048" } });
    const logsDir = path.join(g.dataDir, "logs");
    fs.mkdirSync(logsDir, { recursive: true });

    const fmtDate = (daysAgo) => {
      const d = new Date(Date.now() - daysAgo * 86_400_000);
      return d.toISOString().slice(0, 10);
    };
    const old1 = path.join(logsDir, `noexp-${fmtDate(3)}.log`);
    const old2 = path.join(logsDir, `noexp-${fmtDate(2)}.log`);
    const old3 = path.join(logsDir, `noexp-${fmtDate(1)}.log`);
    const todayPath = path.join(logsDir, `noexp-${fmtDate(0)}.log`);

    // Drop old log files AFTER server startup so startup retention has already completed!
    fs.writeFileSync(old1, "a".repeat(1500));
    fs.writeFileSync(old2, "b".repeat(1500));
    fs.writeFileSync(old3, "c".repeat(1500));

    // Trigger > 2048 bytes of real runtime log writes via report_client_log without restarting server
    const payloadMsg = "runtime-retention-probe-".repeat(20);
    for (let i = 0; i < 8; i += 1) {
      await g.client.command("report_client_log", {
        entry: {
          level: "info",
          module: "bench",
          event: "runtime_retention_probe",
          message: `${i}:${payloadMsg}`,
          runId: null,
          errorCode: null,
          detail: null,
        },
      });
    }
    await sleep(150);

    const old1Deleted = !fs.existsSync(old1);
    const todayKept = fs.existsSync(todayPath);
    const pass = old1Deleted && todayKept;
    out.T6 = {
      old1Deleted,
      old2Exists: fs.existsSync(old2),
      old3Exists: fs.existsSync(old3),
      todayKept,
    };
    card.check(
      "T6",
      "Log retention cap is enforced during runtime (deletes oldest files without restart)",
      "scored",
      "oldest log deleted at runtime while active today log remains",
      pass,
      `old1Deleted=${old1Deleted}, todayKept=${todayKept}`,
    );
  } finally {
    if (g) await g.stop();
  }
}

export async function runTruthfulness(ctx) {
  const { card, raw } = ctx;
  const out = (raw.T = {});
  let g = null;
  try {
    g = await startGroup(ctx, "T");
    g.gateway.state.captureText = true;
    for (const [id, name, fn] of [
      ["T1", "Scheduled job timeout", () => checkT1ScheduledTimeout(g, card, out)],
      ["T2", "Honest cancel state for non-cancellable plugin step", () => checkT2WorkflowCancelHonestState(ctx, g, card, out)],
      ["T3", "Grounding numeric word-boundary check", () => checkT3GroundingWordBoundary(ctx, g, card, out)],
    ]) {
      try {
        await fn();
      } catch (err) {
        out[`${id}error`] = String(err?.stack ?? err);
        if (!card.has(id)) card.skip(id, name, "scored", "see docs/benchmark.md@34ff896", `scenario aborted: ${String(err?.message ?? err).slice(0, 160)}`);
      }
    }
  } finally {
    if (g) await g.stop();
  }

  for (const [id, name, fn] of [
    ["T4", "Non-NOEXP gateway refused with NET-010", () => checkT4NonNoexpGatewayRefused(ctx, card, out)],
    ["T5", "Diagnose credential file last-op truth", () => checkT5DiagnoseCredentialTruth(ctx, card, out)],
    ["T6", "Runtime log retention", () => checkT6RuntimeLogRetention(ctx, card, out)],
  ]) {
    try {
      await fn();
    } catch (err) {
      out[`${id}error`] = String(err?.stack ?? err);
      if (!card.has(id)) card.skip(id, name, "scored", "see docs/benchmark.md@34ff896", `scenario aborted: ${String(err?.message ?? err).slice(0, 160)}`);
    }
  }
}

// Standalone runner: `node bench/scenarios/truthfulness.mjs`
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
  const binary = serverBinary({ build: false }).path;
  const distDir = path.join(repo, "dist");
  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-bench-truth-"));
  const card = new Scorecard();
  const raw = {};
  const ctx = { repo, binary, distDir, tmpRoot, card, raw, opts: {}, appendix: [], profile: "debug" };
  try {
    await runTruthfulness(ctx);
    const summary = card.summary();
    const total = summary.scored.pass + summary.scored.fail + summary.scored.skip;
    for (const r of card.rows) {
      process.stdout.write(`${r.id} [${r.status}] ${r.name} — ${r.measured}\n`);
    }
    process.stdout.write(
      `\nSummary: scored ${summary.scored.pass}/${total} pass, ${summary.scored.fail} fail, ${summary.scored.skip} skip\n`,
    );
    if (summary.scored.fail > 0 || summary.scored.skip > 0) {
      process.stderr.write(`RAW DETAILS:\n${JSON.stringify(raw, null, 2)}\n`);
      process.exitCode = 1;
    }
  } finally {
    killAllServers();
    fs.rmSync(tmpRoot, { recursive: true, force: true });
  }
}
