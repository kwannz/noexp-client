// T · Backend truthfulness checks (Card 2.5 Item 4 / repair-plan.md 4.5 / benchmark.md:173-178).
//
// Checks (all scored):
//   T1  Scheduled job exceeding configured timeout stops within <= 2 s, marked `timed_out`, 1 terminal event
//   T2  Cancelling a workflow with a non-cancellable plugin step marks it `may_still_be_running`, not `cancelled`
//   T3  Grounding word-boundary check: tool output `10 failed` rejects `0 failed` claim without false-flagging `10 failed`
//   T4  Address policy DNS resolution: domain resolving to blocked IP gets same `NET-041` as direct IP (0 canary hits)
//   T5  Diagnose keychain reports last real read/write outcome (success or error code), no extra read during diagnose
//   T6  Runtime log retention cap enforced while server is running (deletes oldest dated log without restart)
import dgram from "node:dgram";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { fileURLToPath, pathToFileURL } from "node:url";
import { Scorecard, renderMarkdown } from "../lib/scorecard.mjs";
import { connect, sleep, summariseRun } from "../lib/client.mjs";
import { createGateway } from "../lib/gateway.mjs";
import { newConversation, startGroup } from "../lib/group.mjs";
import { killAllServers, startServer } from "../lib/server.mjs";
import { APPROVE_ONCE, bindWorkspace, makeWorkspace, toolTurn } from "../lib/tools.mjs";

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

function startLocalDnsServer(records) {
  return new Promise((resolve, reject) => {
    const sock = dgram.createSocket("udp4");
    let queries = 0;
    sock.on("error", reject);
    sock.on("message", (msg, rinfo) => {
      if (msg.length < 12) return;
      queries += 1;
      let pos = 12;
      const labels = [];
      while (pos < msg.length && msg[pos] !== 0) {
        const len = msg[pos];
        pos += 1;
        if (pos + len > msg.length) return;
        labels.push(msg.subarray(pos, pos + len).toString("ascii").toLowerCase());
        pos += len;
      }
      if (pos + 5 > msg.length) return;
      const qend = pos + 5;
      const qtype = msg.readUInt16BE(pos + 1);
      const qname = labels.join(".");
      const answers = [];
      for (const rec of records) {
        if (rec.name !== qname) continue;
        if (qtype === 1 && rec.type === "A") answers.push(rec);
        if (qtype === 28 && rec.type === "AAAA") answers.push(rec);
      }
      const chunks = [];
      const header = Buffer.alloc(12);
      msg.copy(header, 0, 0, 2);
      header[2] = 0x81;
      header[3] = 0x80;
      header.writeUInt16BE(1, 4);
      header.writeUInt16BE(answers.length, 6);
      chunks.push(header, msg.subarray(12, qend));
      for (const ans of answers) {
        const rdata = ans.type === "A" ? Buffer.from(ans.bytes) : Buffer.from(ans.bytes);
        const rr = Buffer.alloc(12);
        rr[0] = 0xc0;
        rr[1] = 0x0c;
        rr.writeUInt16BE(ans.type === "A" ? 1 : 28, 2);
        rr.writeUInt16BE(1, 4);
        rr.writeUInt32BE(60, 6);
        rr.writeUInt16BE(rdata.length, 10);
        chunks.push(rr, rdata);
      }
      sock.send(Buffer.concat(chunks), rinfo.port, rinfo.address);
    });
    sock.bind(0, "127.0.0.1", () => {
      const addr = sock.address();
      resolve({
        addr: `127.0.0.1:${addr.port}`,
        queries: () => queries,
        close: () => new Promise((r) => sock.close(() => r())),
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
      model: "gpt-4.1",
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

  const send = await g.client.send(conv.id, "[[T2run]] invoke slow plugin", { model: "gpt-4.1" });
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
    [{ name: "workspace_terminal_exec", args: { command: failingCmd } }],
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
    [{ name: "workspace_terminal_exec", args: { command: failingCmd } }],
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

async function checkT4AddressPolicyDns(ctx, card, out) {
  const dns = await startLocalDnsServer([
    { name: "loopback.bench.test", type: "A", bytes: [127, 0, 0, 1] },
    { name: "private.bench.test", type: "A", bytes: [10, 0, 0, 1] },
    { name: "linklocal.bench.test", type: "A", bytes: [169, 254, 169, 254] },
    { name: "ipv6loop.bench.test", type: "AAAA", bytes: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1] },
  ]);
  const canary = await startCanaryHttpServer();
  let g = null;
  try {
    g = await startGroup(ctx, "T4", { extraEnv: { NOEXP_DNS_SERVER: dns.addr } });
    const cfg = await g.client.command("get_config");
    const probe = async (url) => {
      const res = await g.client.commandRaw("test_gateway_connection", {
        config: { ...cfg, gatewayBaseUrl: url, apiKey: "sk-bench-t4", hasApiKey: false },
      });
      return { url, status: res.status, code: res.json?.code ?? null };
    };

    const direct = await probe(`http://127.0.0.1:${canary.port}/v1`);
    const resolved = [
      await probe(`http://loopback.bench.test:${canary.port}/v1`),
      await probe("http://private.bench.test/v1"),
      await probe("http://linklocal.bench.test/latest/meta-data/"),
      await probe(`http://ipv6loop.bench.test:${canary.port}/v1`),
    ];

    const allNet041 =
      direct.code === "NET-041" &&
      resolved.every((r) => r.code === "NET-041" && r.status === direct.status);
    const pass = allNet041 && canary.hits() === 0 && dns.queries() >= 4;
    out.T4 = { direct, resolved, canaryHits: canary.hits(), dnsQueries: dns.queries() };
    card.check(
      "T4",
      "Address policy rejects domains resolving to blocked IPs with NET-041",
      "scored",
      "all DNS-blocked domains return NET-041, 0 canary hits",
      pass,
      `direct=${direct.code}, resolved=[${resolved.map((r) => r.code).join(",")}], canaryHits=${canary.hits()}, dnsQueries=${dns.queries()}`,
    );
  } finally {
    if (g) await g.stop();
    await canary.close();
    await dns.close();
  }
}

async function checkT5DiagnoseKeychainTruth(ctx, card, out) {
  const dataDir = path.join(ctx.tmpRoot, "data-T5");
  const gateway = await createGateway();
  let server = null;
  let client = null;
  const secretPath = path.join(dataDir, ".noexp_secret");
  try {
    server = await startServer({ binary: ctx.binary, dataDir, distDir: ctx.distDir });
    // Connect WITHOUT saving gateway config first so no secret read/write has occurred yet!
    client = await connect(server, null);

    const d1 = await client.command("run_diagnose");
    const kc1 = d1.items.find((i) => i.subsystem === "keychain");
    const freshTruth =
      kc1?.status === "ok" && String(kc1.message ?? "").toLowerCase().includes("not yet");

    // Now perform a real secret write via save_config
    const cfg = await client.command("get_config");
    await client.command("save_config", {
      config: { ...cfg, gatewayBaseUrl: gateway.baseUrl, apiKey: "sk-bench-t5-ok", hasApiKey: false },
    });
    const d2 = await client.command("run_diagnose");
    const kc2 = d2.items.find((i) => i.subsystem === "keychain");
    const writeOkTruth =
      kc2?.status === "ok" &&
      String(kc2.message ?? "").toLowerCase().includes("succeeded") &&
      String(kc2.message ?? "").toLowerCase().includes("file_0600");

    // Force a real write failure (make .noexp_secret a directory or read-only file) and verify diagnose surfaces the real error code
    fs.chmodSync(secretPath, 0o400);
    // Make parent dir temporarily unable to chmod/replace? Wait: root/owner can chmod back;
    // replacing file with a subdirectory reliably fails OpenOptions::open with EISDIR -> STO-013!
    fs.rmSync(secretPath, { force: true });
    fs.mkdirSync(secretPath);
    const failSave = await client.commandRaw("save_config", {
      config: { ...cfg, gatewayBaseUrl: gateway.baseUrl, apiKey: "sk-bench-t5-fail", hasApiKey: false },
    });
    const d3 = await client.command("run_diagnose");
    const kc3 = d3.items.find((i) => i.subsystem === "keychain");
    const writeErrTruth =
      failSave.status !== 200 &&
      kc3?.errorCode === "STO-013" &&
      String(kc3.message ?? "").toLowerCase().includes("write");

    const pass = freshTruth && writeOkTruth && writeErrTruth;
    out.T5 = { kc1, kc2, failSaveStatus: failSave.status, kc3 };
    card.check(
      "T5",
      "Diagnose keychain reports last real read/write outcome without extra probe reads",
      "scored",
      "fresh=not_yet_accessed, write_ok=succeeded, write_err=STO-013",
      pass,
      `fresh=${freshTruth}, writeOk=${writeOkTruth}, writeErr=${writeErrTruth} (kc3=${kc3?.errorCode ?? "none"})`,
    );
  } finally {
    try {
      fs.rmSync(secretPath, { recursive: true, force: true });
    } catch {
      // ignore cleanup
    }
    if (client) client.close();
    if (server) await server.stop();
    await gateway.close();
  }
}

async function checkT6RuntimeLogRetention(ctx, card, out) {
  let g = null;
  try {
    g = await startGroup(ctx, "T6", { extraEnv: { NOEXP_LOG_MAX_BYTES: "2048" } });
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
        if (!card.has(id)) card.skip(id, name, "scored", "see docs/benchmark.md", `scenario aborted: ${String(err?.message ?? err).slice(0, 160)}`);
      }
    }
  } finally {
    if (g) await g.stop();
  }

  for (const [id, name, fn] of [
    ["T4", "Address policy DNS resolution", () => checkT4AddressPolicyDns(ctx, card, out)],
    ["T5", "Diagnose keychain last-op truth", () => checkT5DiagnoseKeychainTruth(ctx, card, out)],
    ["T6", "Runtime log retention", () => checkT6RuntimeLogRetention(ctx, card, out)],
  ]) {
    try {
      await fn();
    } catch (err) {
      out[`${id}error`] = String(err?.stack ?? err);
      if (!card.has(id)) card.skip(id, name, "scored", "see docs/benchmark.md", `scenario aborted: ${String(err?.message ?? err).slice(0, 160)}`);
    }
  }
}

// Standalone runner: `node bench/scenarios/truthfulness.mjs`
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
  const binary = path.join(repo, "target", "debug", process.platform === "win32" ? "server.exe" : "server");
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
