#!/usr/bin/env node
// L · First-Token Latency Breakdown (Card 3 / M13 / L1):
// Mounts a real memory palace with seeded entries + binds a real temporary git workspace,
// sends messages to a real local protocol peer, and records measured stages from
// client Send -> gateway receives HTTP request:
//   send_ack, spawn_defer, read_history, compaction_check, memory_recall,
//   workspace_context, tool_probe, prompt_compile, checkpoint, unattributed, total (L1 <= 150 ms).
//
// Exports `runLatency(ctx)` and is also directly runnable via:
//   node bench/scenarios/latency.mjs [--profile=debug|release] [--samples=10] [--strict]
import { BENCH_MODEL } from "../lib/gateway.mjs";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { percentile, sleep, summariseRun } from "../lib/client.mjs";
import { newConversation, startGroup } from "../lib/group.mjs";
import { Scorecard, fmtMs } from "../lib/scorecard.mjs";
import { killAllServers } from "../lib/server.mjs";
import { APPROVE_ONCE, bindWorkspace, makeWorkspace, palaceConfig, toolTurn } from "../lib/tools.mjs";
import { serverBinary } from "../../scripts/lib/server-binary.mjs";

export const L1_TARGET_MS = 150;

const SEED_FACTS = [
  "Project Aurora uses PostgreSQL 16 on port 6543 for staging analytics.",
  "The deployment pipeline runs on build host ironbark with 64 CPU cores.",
  "Release coordinator Mireille approves any invoice over 5000 euros.",
  "On-call rotation switches every Tuesday at noon UTC.",
  "The quarterly report template is located under Atlas/Reports/template.md.",
  "Kenji prefers code reviews scheduled before 11:00 AM local time.",
  "Staging backups write compressed archives to bucket cobalt-archive.",
  "The workspace authentication service rotates signing keys every 45 days.",
  "Benchmark target L1 requires send-to-gateway latency at or below 150 ms.",
  "Streaming deltas are coalesced per animation frame to prevent UI jank.",
  "Memory palaces are isolated per mount and never share SQLite storage files.",
  "Git workspace inspection reports branch name, dirty count, and changed paths.",
  "Tool capability flags merge conversation grants, browser status, and SSH hosts.",
  "Context compaction defers non-overflow summarization until after the turn completes.",
  "SQLite runs in WAL mode with 5000 ms busy timeout for concurrent readers.",
  "Read-before-edit checks enforce grounding receipts against the active run ledger.",
  "Terminal commands execute inside sandbox-exec on macOS with zero shell interpolation.",
  "External MCP plugins launch lazily on first tool invocation rather than app startup.",
  "Broadcast event channels use replay buffers so reconnecting clients recover missed seqs.",
  "Run phase transitions are strictly validated by a single centralized state machine.",
];

function parseBreakdownSummary(summary) {
  const out = {};
  for (const part of String(summary ?? "").trim().split(/\s+/)) {
    const eq = part.indexOf("=");
    if (eq <= 0) continue;
    const key = part.slice(0, eq);
    const val = Number(part.slice(eq + 1));
    if (Number.isFinite(val)) out[key] = val;
  }
  return out;
}

function stats(values) {
  if (!values.length) return { p50: null, p95: null, max: null, mean: null };
  const mean = values.reduce((a, b) => a + b, 0) / values.length;
  return {
    p50: percentile(values, 50),
    p95: percentile(values, 95),
    max: Math.max(...values),
    mean,
  };
}

export function formatBreakdownTable(summary) {
  const stages = [
    ["send_ack_ms", "Send IPC ack (client -> server)"],
    ["spawn_defer_ms", "Spawn defer / task enqueue"],
    ["read_history_ms", "Read history & metadata"],
    ["compaction_check_ms", "Compaction check"],
    ["memory_recall_ms", "Memory palace recall (L5)"],
    ["workspace_context_ms", "Workspace / git context"],
    ["tool_probe_ms", "Tool availability probe"],
    ["prompt_compile_ms", "Prompt compile & budget"],
    ["checkpoint_ms", "Pre-turn checkpoint (including inspection & persistence)"],
    ["pre_request_total_ms", "Runner pre-request wall total (context stages overlap)"],
    ["unattributed_ms", "Outside runner timing (dispatch, trace, HTTP; residual)"],
    ["total_ms", "TOTAL (Send -> gateway arrive)"],
    ["body_done_ms", "Send -> gateway body done"],
    ["first_delta_ms", "Send -> client first delta"],
  ];
  const lines = [
    "| Stage | Cold (ms) | Warm p50 (ms) | Warm p95 (ms) | Warm max (ms) |",
    "|---|---:|---:|---:|---:|",
  ];
  for (const [key, label] of stages) {
    const coldVal = summary.cold?.[key] ?? null;
    const st = summary.warmStats[key] ?? {};
    lines.push(
      `| ${label} | ${fmtMs(coldVal)} | ${fmtMs(st.p50)} | ${fmtMs(st.p95)} | ${fmtMs(st.max)} |`,
    );
  }
  return lines.join("\n");
}

async function measureOneTurn(g, convId, tag, promptText) {
  const beforeCount = g.gateway.byTag(tag).length;
  const send = await g.client.send(convId, `[[${tag}]] ${promptText}`, { model: BENCH_MODEL });
  if (!send.started) {
    throw new Error(`send_message failed for ${tag}: HTTP ${send.status} ${JSON.stringify(send.error)}`);
  }
  const { runId } = send.started;
  const term = await g.client.waitTerminal(runId, 30_000);
  if (!term) {
    throw new Error(`run ${runId} (${tag}) timed out waiting for terminal event`);
  }
  await sleep(20);
  const s = summariseRun(g.client, runId);
  const up = g.gateway.byTag(tag)[beforeCount];
  if (!up) {
    throw new Error(`gateway did not record request for tag ${tag}`);
  }
  const traceRes = await g.client.commandRaw("get_run_trace", {
    runId,
    conversationId: convId,
    limit: 200,
  });
  const traces = Array.isArray(traceRes.json) ? traceRes.json : [];
  const breakdownEv = traces.find((ev) => ev.event === "latency_breakdown");
  const parsed = breakdownEv ? parseBreakdownSummary(breakdownEv.summary) : {};

  const sendAckMs = send.tAck - send.tSend;
  const totalMs = up.tArrive - send.tSend;
  const bodyDoneMs = (up.tBodyDone ?? up.tArrive) - send.tSend;
  const firstDeltaMs = s.tFirstDelta !== null ? s.tFirstDelta - send.tSend : null;
  const spawnDeferMs = parsed.spawn_defer_ms ?? 0;
  const preReqTotalMs = parsed.pre_request_total_ms ?? 0;
  // A residual, not a connection measurement: includes client dispatch / prepare, trace
  // persistence and work after the runner timer (including HTTP). The ack overlaps the runner.
  const unattributedMs = Math.max(0, totalMs - (spawnDeferMs + preReqTotalMs));

  return {
    runId,
    tag,
    recalledCount: traces.filter((ev) => ev.event === "memory_recalled").length,
    send_ack_ms: sendAckMs,
    spawn_defer_ms: spawnDeferMs,
    read_history_ms: parsed.read_history_ms ?? 0,
    compaction_check_ms: parsed.compaction_check_ms ?? 0,
    memory_recall_ms: parsed.memory_recall_ms ?? 0,
    workspace_context_ms: parsed.workspace_context_ms ?? 0,
    tool_probe_ms: parsed.tool_probe_ms ?? 0,
    prompt_compile_ms: parsed.prompt_compile_ms ?? 0,
    pre_request_total_ms: preReqTotalMs,
    checkpoint_ms: parsed.checkpoint_ms ?? null,
    unattributed_ms: unattributedMs,
    total_ms: totalMs,
    body_done_ms: bodyDoneMs,
    first_delta_ms: firstDeltaMs,
    hasTraceBreakdown: Boolean(breakdownEv) && Number.isFinite(parsed.checkpoint_ms),
    hasCheckpoint: traces.some((ev) => ev.event === "turn_checkpoint"),
  };
}

export async function runLatency(ctx) {
  const { card, raw } = ctx;
  const warmSamples = ctx.opts?.latencySamples ?? 10;
  const out = (raw.L = {});
  let g = null;
  try {
    g = await startGroup(ctx, "L");
    g.gateway.setDefault(() => ({ chunks: ["ok."] }));
    g.gateway.on("L1C", () => ({ chunks: ["cold ", "reply."] }));
    g.gateway.on("L1W", () => ({ chunks: ["warm ", "reply."] }));
    g.gateway.on("L1S", () => ({ chunks: ["seed ", "ack."] }));

    // 1. Real memory palace with 20 seeded entries.
    const palaceId = `bench-lat-${Math.random().toString(36).slice(2, 8)}`;
    const saveRes = await g.client.commandRaw("save_palace", palaceConfig(palaceId, "latency-palace"));
    if (saveRes.status !== 200) {
      throw new Error(`save_palace failed: ${saveRes.status} ${saveRes.text}`);
    }
    for (const fact of SEED_FACTS) {
      const rem = await g.client.commandRaw("remember_entry", {
        palaceId,
        room: "engineering",
        content: fact,
        conversationId: null,
        messageId: null,
        source: "explicit_user",
      });
      if (rem.status !== 200) {
        throw new Error(`remember_entry failed: ${rem.status} ${rem.text}`);
      }
    }

    // 2. Real temporary git workspace with AGENTS.md, README.md, source files & dirty file.
    const ws = makeWorkspace(ctx.tmpRoot, "ws-L", {
      "AGENTS.md": "# Latency Bench Workspace\nFollow project conventions and keep startup fast.\n",
      "README.md": "# Demo Repo\nBenchmark workspace for L1 latency verification.\n",
      "src/main.rs": "fn main() { println!(\"hello\"); }\n",
      "src/lib.rs": "pub fn answer() -> u32 { 42 }\n",
      "Cargo.toml": "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    });
    fs.writeFileSync(path.join(ws, "src/lib.rs"), "pub fn answer() -> u32 { 43 }\n");
    fs.writeFileSync(path.join(ws, "notes.tmp"), "untracked working note\n");

    // 3. Create conversation, mount palace, bind workspace, seed realistic multi-turn history.
    const conv = await newConversation(g, "latency benchmark", BENCH_MODEL);
    const mountRes = await g.client.commandRaw("mount_palaces", {
      conversationId: conv.id,
      palaceIds: [palaceId],
    });
    if (mountRes.status !== 200) {
      throw new Error(`mount_palaces failed: ${mountRes.status} ${mountRes.text}`);
    }
    const bind = await bindWorkspace(g, conv.id, ws, "auto");
    if (bind.bindStatus !== 200) {
      throw new Error(`bind_workspace failed: ${bind.bindStatus}`);
    }

    // Cold first turn (immediately after server startup, before any caches warm up).
    const cold = await measureOneTurn(
      g,
      conv.id,
      "L1C",
      "What port does Project Aurora PostgreSQL staging analytics run on?",
    );

    // Seed a couple extra turns + a retry sibling branch so history has non-trivial tree shape.
    const seed1 = await g.client.send(conv.id, "[[L1S]] Summarize the deployment host ironbark.", {
      model: BENCH_MODEL,
    });
    if (!seed1.started) throw new Error(`seed turn was not started: ${seed1.status} ${JSON.stringify(seed1.error)}`);
    const seedEnd = await g.client.waitTerminal(seed1.started.runId, 30_000);
    if (!seedEnd) throw new Error("seed turn did not finish within 30 s");
    const retry = await g.client.commandRaw("retry_message_with_model", {
      req: {
        conversationId: conv.id,
        targetAssistantId: seed1.started.assistantMessageId,
        model: BENCH_MODEL,
        enableThinking: false,
        enableBrowser: false,
      },
    });
    if (retry.status !== 200 || !retry.json?.runId) {
      throw new Error(`seed retry was refused: ${retry.status} ${retry.text}`);
    }
    const retryEnd = await g.client.waitTerminal(retry.json.runId, 30_000);
    if (!retryEnd) throw new Error("seed retry did not finish within 30 s");
    const seedRetry = { runId: retry.json.runId, assistantMessageId: retry.json.assistantMessageId, terminal: retryEnd.event, phase: retryEnd.payload?.phase ?? null };

    const warm = [];
    const queries = [
      "What port does Project Aurora staging database use?",
      "Which build server runs the deployment pipeline?",
      "Who approves invoices over 5000 euros?",
      "When does on-call rotation switch?",
      "Where is the quarterly report template stored?",
      "What is the L1 send-to-gateway latency target?",
      "Which bucket stores staging backups?",
      "How often does workspace auth rotate signing keys?",
      "What mode does SQLite run in?",
      "How does macOS sandbox terminal commands?",
    ];
    for (let i = 0; i < warmSamples; i += 1) {
      const q = queries[i % queries.length];
      warm.push(await measureOneTurn(g, conv.id, "L1W", q));
    }

    const keys = [
      "send_ack_ms",
      "spawn_defer_ms",
      "read_history_ms",
      "compaction_check_ms",
      "memory_recall_ms",
      "workspace_context_ms",
      "tool_probe_ms",
      "prompt_compile_ms",
      "pre_request_total_ms",
      "checkpoint_ms",
      "unattributed_ms",
      "total_ms",
      "body_done_ms",
      "first_delta_ms",
    ];
    const warmStats = Object.fromEntries(
      keys.map((k) => [k, stats(warm.map((r) => r[k]).filter((v) => v !== null))]),
    );
    const table = formatBreakdownTable({ cold, warmStats });
    out.L1 = {
      palaceId,
      seededFacts: SEED_FACTS.length,
      workspace: ws,
      seedRetry,
      cold,
      warm,
      warmStats,
      table,
    };

    const warmP95 = warmStats.total_ms.p95;
    const warmP50 = warmStats.total_ms.p50;
    const allHaveTrace = cold.hasTraceBreakdown && warm.every((r) => r.hasTraceBreakdown);
    const pureChatZeroCheckpoints =
      !cold.hasCheckpoint &&
      cold.checkpoint_ms === 0 &&
      warm.every((r) => !r.hasCheckpoint && r.checkpoint_ms === 0);

    // Verify conservative lazy checkpoint DOES materialize on a mutating tool turn (after warm Q&A samples).
    const mutTurn = await toolTurn(
      g,
      conv.id,
      "L1M",
      [{ name: "write", args: { path: "lazy_cp_probe.txt", content: "created\n" } }],
      { onApproval: APPROVE_ONCE, finalText: "wrote lazy_cp_probe." },
    );
    const mutTracesRes = mutTurn.runId
      ? await g.client.commandRaw("get_run_trace", {
          runId: mutTurn.runId,
          conversationId: conv.id,
          limit: 200,
        })
      : { json: [] };
    const mutTraces = Array.isArray(mutTracesRes.json) ? mutTracesRes.json : [];
    const lazyMutatingCheckpoint = mutTraces.some((ev) => ev.event === "turn_checkpoint");
    out.L1.pureChatZeroCheckpoints = pureChatZeroCheckpoints;
    out.L1.lazyMutatingCheckpoint = lazyMutatingCheckpoint;

    const checkpointsOk = pureChatZeroCheckpoints && lazyMutatingCheckpoint;
    const recalledHits = warm.filter((r) => r.recalledCount > 0).length;
    const ok = allHaveTrace && checkpointsOk && warmP95 !== null && warmP95 <= L1_TARGET_MS;
    card.check(
      "L1",
      "First-token pre-request latency (mounted palace + bound git workspace): Send -> gateway arrive",
      "scored",
      `p95 <= ${L1_TARGET_MS} ms`,
      ok,
      `warm p50 ${fmtMs(warmP50)}, p95 ${fmtMs(warmP95)}, max ${fmtMs(warmStats.total_ms.max)}; cold ${fmtMs(cold.total_ms)} (n=${warm.length})`,
      `trace_ok=${allHaveTrace}, checkpoints_ok=${checkpointsOk} (pure_chat_zero=${pureChatZeroCheckpoints}, lazy_mutating=${lazyMutatingCheckpoint}), recalled_turns=${recalledHits}/${warm.length}; breakdown p50: defer=${fmtMs(warmStats.spawn_defer_ms.p50)}, hist=${fmtMs(warmStats.read_history_ms.p50)}, compact=${fmtMs(warmStats.compaction_check_ms.p50)}, mem=${fmtMs(warmStats.memory_recall_ms.p50)}, ws=${fmtMs(warmStats.workspace_context_ms.p50)}, tools=${fmtMs(warmStats.tool_probe_ms.p50)}, compile=${fmtMs(warmStats.prompt_compile_ms.p50)}, checkpoint=${fmtMs(warmStats.checkpoint_ms.p50)}, unattributed=${fmtMs(warmStats.unattributed_ms.p50)}`,
    );
    if (ctx.appendix) {
      ctx.appendix.push({
        title: "First-Token Latency Breakdown (L1)",
        body: table,
      });
    }
  } catch (err) {
    out.error = String(err?.stack ?? err);
    if (!card.has("L1")) {
      card.skip(
        "L1",
        "First-token pre-request latency (mounted palace + bound git workspace)",
        "scored",
        `p95 <= ${L1_TARGET_MS} ms`,
        `group L aborted: ${String(err?.message ?? err).slice(0, 200)}`,
      );
    }
  } finally {
    if (g) await g.stop();
  }
}

async function runStandalone() {
  const here = path.dirname(fileURLToPath(import.meta.url));
  const repo = path.resolve(here, "../..");
  const argv = process.argv.slice(2);
  let profile = "debug";
  let latencySamples = 10;
  let strict = false;
  for (const arg of argv) {
    if (arg.startsWith("--profile=")) profile = arg.slice(10);
    else if (arg.startsWith("--samples=")) latencySamples = Math.max(1, Number(arg.slice(10)) || 10);
    else if (arg === "--strict") strict = true;
  }
  let binary;
  try {
    binary = serverBinary({ build: false, profile }).path;
  } catch (err) {
    process.stderr.write(`${err.message}\n`);
    process.exit(2);
  }
  const distDir = path.join(repo, "dist");
  if (!fs.existsSync(path.join(distDir, "index.html"))) {
    process.stderr.write(`Missing frontend dist at ${distDir}. Run \`pnpm build\` first.\n`);
    process.exit(2);
  }

  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-latency-"));
  const card = new Scorecard();
  const raw = {};
  const appendix = [];
  const ctx = {
    repo,
    binary,
    binaryOrig: binary,
    distDir,
    tmpRoot,
    card,
    raw,
    appendix,
    profile,
    opts: { latencySamples },
  };
  try {
    await runLatency(ctx);
  } finally {
    killAllServers();
    fs.rmSync(tmpRoot, { recursive: true, force: true });
  }

  const row = card.rows.find((r) => r.id === "L1");
  process.stdout.write("\n=== First-Token Latency Breakdown (L1) ===\n\n");
  if (raw.L?.L1?.table) {
    process.stdout.write(`${raw.L.L1.table}\n\n`);
  }
  if (row) {
    process.stdout.write(`${row.status} ${row.id} — ${row.measured}\n${row.detail}\n`);
  }
  if (raw.L?.error) {
    process.stderr.write(`${raw.L.error}\n`);
    process.exit(1);
  }
  if (strict && (!row || row.status !== "PASS")) {
    process.exit(1);
  }
  if (!row || row.status === "FAIL" || row.status === "SKIP") {
    process.exit(1);
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  runStandalone().catch((err) => {
    process.stderr.write(`${err?.stack ?? err}\n`);
    killAllServers();
    process.exit(1);
  });
}
