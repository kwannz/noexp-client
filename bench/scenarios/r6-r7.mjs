// Card 6 Items 4 & 5 standalone benchmark scenarios (docs/benchmark.md:193, M18 R6 & R7).
//
// - R6 (scored): Queue 2 messages during an active run -> dispatched strictly in FIFO order,
//   each producing exactly 1 terminal event; failed & cancelled runs pause queue (never
//   auto-dispatch); `resume_message_queue` dispatches; `inject_run_message` delivers mid-run
//   between tool calls via Card 4's unified `inject`.
// - R7 (scored): Gateway returning `usage` emits exact `run:usage` values (per-turn and
//   cumulative per-conversation); gateway omitting `usage` emits `null` (zero estimation).
//
// Run standalone: `node bench/scenarios/r6-r7.mjs`
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { ShellClient, pointAtGateway } from "../lib/client.mjs";
import { createGateway } from "../lib/gateway.mjs";
import { Scorecard } from "../lib/scorecard.mjs";
import { killAllServers, startServer } from "../lib/server.mjs";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function waitUntil(pred, timeoutMs = 10_000, stepMs = 20) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (await pred()) return true;
    await sleep(stepMs);
  }
  return Boolean(await pred());
}

export async function runR6(ctx) {
  const { card, raw } = ctx;
  const out = (raw.R6 = {});
  let server = null;
  let client = null;
  let gateway = null;
  try {
    const dataDir = path.join(ctx.tmpRoot, "data-R6");
    const wsDir = path.join(ctx.tmpRoot, "ws-R6");
    fs.mkdirSync(wsDir, { recursive: true });
    fs.writeFileSync(path.join(wsDir, "probe.txt"), "R6_PROBE_FILE\n");

    gateway = await createGateway();
    gateway.state.captureText = true;
    server = await startServer({ binary: ctx.binary, dataDir, distDir: ctx.distDir });
    client = new ShellClient(server.port);
    const ex = await client.exchange(server.bootstrapToken);
    if (ex.status !== 200) throw new Error(`auth exchange failed: HTTP ${ex.status}`);
    await client.openEvents();
    await pointAtGateway(client, gateway.baseUrl);
    const cfg = await client.command("get_config");
    await client.command("save_config", {
      config: { ...cfg, maxSelfHealRetries: 0 },
    });

    // --- Part A: Queue 2 messages during active run -> strict FIFO + 1 terminal each ---
    const convOrder = await client.command("create_conversation", {
      title: "R6 FIFO Order",
      activeModel: "gpt-4.1",
      skillId: null,
    });

    const dispatchedOrder = [];
    let activeArrived;
    const activeArrivedPromise = new Promise((r) => {
      activeArrived = r;
    });
    let releaseActive;
    const releaseActivePromise = new Promise((r) => {
      releaseActive = r;
    });

    gateway.on("R6_ACTIVE", async () => {
      dispatchedOrder.push("R6_ACTIVE");
      activeArrived();
      await releaseActivePromise;
      return { chunks: ["done-active"] };
    });
    gateway.on("R6_Q1", () => {
      dispatchedOrder.push("R6_Q1");
      return { chunks: ["done-q1"] };
    });
    gateway.on("R6_Q2", () => {
      dispatchedOrder.push("R6_Q2");
      return { chunks: ["done-q2"] };
    });

    const sentActive = await client.send(convOrder.id, "[[R6_ACTIVE]] first");
    if (sentActive.status !== 200) throw new Error(`send R6_ACTIVE failed: ${sentActive.status}`);
    await activeArrivedPromise;

    await client.command("enqueue_message", {
      conversationId: convOrder.id,
      content: "[[R6_Q1]] second",
      attachments: [],
    });
    await client.command("enqueue_message", {
      conversationId: convOrder.id,
      content: "[[R6_Q2]] third",
      attachments: [],
    });

    releaseActive();

    const fifoCompleted = await waitUntil(() => {
      const dones = client.events.filter(
        (e) => e.event === "run:done" && e.payload?.conversationId === convOrder.id,
      );
      return dones.length >= 3;
    }, 15_000);

    const orderDoneEvents = client.events.filter(
      (e) => e.event === "run:done" && e.payload?.conversationId === convOrder.id,
    );
    const uniqueOrderRunIds = new Set(orderDoneEvents.map((e) => e.payload?.runId));
    const fifoOk =
      fifoCompleted &&
      JSON.stringify(dispatchedOrder) === JSON.stringify(["R6_ACTIVE", "R6_Q1", "R6_Q2"]) &&
      orderDoneEvents.length === 3 &&
      uniqueOrderRunIds.size === 3;

    // --- Part B: Failed run pauses queue; Resume dispatches ---
    const convPause = await client.command("create_conversation", {
      title: "R6 Fail/Cancel Pause",
      activeModel: "gpt-4.1",
      skillId: null,
    });
    let failArrived;
    const failArrivedPromise = new Promise((r) => {
      failArrived = r;
    });
    let releaseFail;
    const releaseFailPromise = new Promise((r) => {
      releaseFail = r;
    });
    let afterFailHits = 0;

    gateway.on("R6_FAIL", async () => {
      failArrived();
      await releaseFailPromise;
      return { status: 500, jsonBody: { error: { message: "bench forced failure" } } };
    });
    gateway.on("R6_AFTER_FAIL", () => {
      afterFailHits += 1;
      return { chunks: ["resumed-after-fail"] };
    });

    const sentFail = await client.send(convPause.id, "[[R6_FAIL]] will fail");
    if (sentFail.status !== 200) throw new Error(`send R6_FAIL failed: ${sentFail.status}`);
    await failArrivedPromise;
    await client.command("enqueue_message", {
      conversationId: convPause.id,
      content: "[[R6_AFTER_FAIL]] hold while failed",
      attachments: [],
    });
    releaseFail();
    await client.waitTerminal(sentFail.started.runId, 10_000);

    const pausedAfterFail = await waitUntil(async () => {
      const snap = await client.command("list_queued_messages", { conversationId: convPause.id });
      return snap.paused === true && snap.items.length === 1;
    }, 5_000);
    await sleep(150);
    const notAutoDispatchedAfterFail = afterFailHits === 0;

    await client.command("resume_message_queue", { conversationId: convPause.id });
    const resumedAfterFail = await waitUntil(() => afterFailHits === 1, 10_000);
    await waitUntil(() => {
      const dones = client.events.filter(
        (e) => e.event === "run:done" && e.payload?.conversationId === convPause.id,
      );
      return dones.length >= 1;
    }, 10_000);

    // --- Part C: Cancelled run pauses queue ---
    let cancelArrived;
    const cancelArrivedPromise = new Promise((r) => {
      cancelArrived = r;
    });
    let afterCancelHits = 0;
    gateway.on("R6_CANCEL", () => {
      cancelArrived();
      return { hang: true };
    });
    gateway.on("R6_AFTER_CANCEL", () => {
      afterCancelHits += 1;
      return { chunks: ["should-stay-paused"] };
    });

    const sentCancel = await client.send(convPause.id, "[[R6_CANCEL]] hang");
    if (sentCancel.status !== 200) throw new Error(`send R6_CANCEL failed: ${sentCancel.status}`);
    await cancelArrivedPromise;
    await client.command("enqueue_message", {
      conversationId: convPause.id,
      content: "[[R6_AFTER_CANCEL]] hold while cancelled",
      attachments: [],
    });
    await client.command("cancel_run", { runId: sentCancel.started.runId });
    await client.waitTerminal(sentCancel.started.runId, 10_000);

    const pausedAfterCancel = await waitUntil(async () => {
      const snap = await client.command("list_queued_messages", { conversationId: convPause.id });
      return snap.paused === true && snap.items.length === 1;
    }, 5_000);
    await sleep(150);
    const notAutoDispatchedAfterCancel = afterCancelHits === 0;

    // --- Part D: Mid-run `inject` delivers between tool calls ---
    const convInject = await client.command("create_conversation", {
      title: "R6 Mid-Run Inject",
      activeModel: "gpt-4.1",
      skillId: null,
    });
    await client.command("bind_workspace", {
      conversationId: convInject.id,
      workspaceRoot: wsDir,
    });
    await client.command("set_conversation_permission", {
      conversationId: convInject.id,
      mode: "collaborate",
    });

    let turn1Arrived;
    const turn1ArrivedPromise = new Promise((r) => {
      turn1Arrived = r;
    });
    let releaseTurn1;
    const releaseTurn1Promise = new Promise((r) => {
      releaseTurn1 = r;
    });
    let turn2SawInjected = false;

    gateway.on("R6_INJECT_BASE", async (rec, seq) => {
      if (seq === 0) {
        turn1Arrived();
        await releaseTurn1Promise;
        return {
          toolCalls: [
            {
              id: "tc_r6_probe",
              name: "workspace_read_file",
              arguments: JSON.stringify({ path: "probe.txt" }),
            },
          ],
        };
      }
      if ((rec.allText ?? "").includes("URGENT_BENCH_INJECT")) {
        turn2SawInjected = true;
      }
      return { chunks: ["saw-inject"] };
    });
    // Also route if lastUserText is the injected message (which has no tag)
    gateway.setDefault((rec) => {
      if ((rec.allText ?? "").includes("URGENT_BENCH_INJECT")) {
        turn2SawInjected = true;
      }
      return { chunks: ["saw-inject"] };
    });

    const sentInject = await client.send(convInject.id, "[[R6_INJECT_BASE]] read probe.txt");
    if (sentInject.status !== 200) throw new Error(`send R6_INJECT_BASE failed: ${sentInject.status}`);
    await turn1ArrivedPromise;

    const injectRes = await client.command("inject_run_message", {
      conversationId: convInject.id,
      runId: sentInject.started.runId,
      content: "URGENT_BENCH_INJECT please also note this",
      queuedMessageId: null,
    });
    releaseTurn1();
    await client.waitTerminal(sentInject.started.runId, 10_000);

    const injectOk =
      injectRes?.mode === "queued_into_active_run" &&
      injectRes?.runId === sentInject.started.runId &&
      turn2SawInjected;

    const passed =
      fifoOk &&
      pausedAfterFail &&
      notAutoDispatchedAfterFail &&
      resumedAfterFail &&
      pausedAfterCancel &&
      notAutoDispatchedAfterCancel &&
      injectOk;

    out.details = {
      dispatchedOrder,
      orderDoneCount: orderDoneEvents.length,
      uniqueOrderRuns: uniqueOrderRunIds.size,
      pausedAfterFail,
      notAutoDispatchedAfterFail,
      resumedAfterFail,
      pausedAfterCancel,
      notAutoDispatchedAfterCancel,
      injectMode: injectRes?.mode ?? null,
      turn2SawInjected,
    };

    card.check(
      "R6",
      "Active-run message queue FIFO dispatch, pause on fail/cancel, and mid-run inject",
      "scored",
      "FIFO 2 queued messages each 1 terminal event; fail/cancel pauses; inject delivers mid-run",
      passed,
      `fifo=${fifoOk} failPause=${pausedAfterFail && notAutoDispatchedAfterFail} resume=${resumedAfterFail} cancelPause=${pausedAfterCancel && notAutoDispatchedAfterCancel} inject=${injectOk}`,
      JSON.stringify(out.details),
    );
  } catch (err) {
    out.error = String(err?.stack ?? err);
    if (!card.has("R6")) {
      card.check(
        "R6",
        "Active-run message queue & mid-run inject",
        "scored",
        "FIFO queue + pause + inject",
        false,
        `aborted: ${String(err?.message ?? err).slice(0, 140)}`,
        out.error,
      );
    }
  } finally {
    if (gateway) await gateway.close();
    if (client) client.close();
    if (server) await server.stop();
  }
}

async function createExactUsageGateway() {
  let reqIndex = 0;
  const server = http.createServer((req, res) => {
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", () => {
      const url = new URL(req.url, "http://127.0.0.1");
      if (req.method === "GET" && url.pathname.endsWith("/models")) {
        res.writeHead(200, { "content-type": "application/json" });
        res.end(
          JSON.stringify({
            object: "list",
            data: [{ id: "gpt-4.1", object: "model", owned_by: "openai" }],
          }),
        );
        return;
      }
      let body = {};
      try {
        body = JSON.parse(Buffer.concat(chunks).toString("utf8") || "{}");
      } catch {
        body = {};
      }
      const msgs = Array.isArray(body.messages) ? body.messages : [];
      const lastUser = [...msgs].reverse().find((m) => m.role === "user")?.content ?? "";
      reqIndex += 1;

      res.writeHead(200, {
        "content-type": "text/event-stream",
        "cache-control": "no-cache",
        connection: "close",
      });
      res.write(
        `data: ${JSON.stringify({
          id: `r7-${reqIndex}`,
          object: "chat.completion.chunk",
          choices: [{ index: 0, delta: { content: "r7-reply" }, finish_reason: null }],
        })}\n\n`,
      );
      if (String(lastUser).includes("[[R7_WITH_USAGE_1]]")) {
        res.write(
          `data: ${JSON.stringify({
            id: `r7-${reqIndex}`,
            object: "chat.completion.chunk",
            choices: [],
            usage: { prompt_tokens: 777, completion_tokens: 123, total_tokens: 900 },
          })}\n\n`,
        );
      } else if (String(lastUser).includes("[[R7_WITH_USAGE_2]]")) {
        res.write(
          `data: ${JSON.stringify({
            id: `r7-${reqIndex}`,
            object: "chat.completion.chunk",
            choices: [],
            usage: { prompt_tokens: 900, completion_tokens: 100, total_tokens: 1000 },
          })}\n\n`,
        );
      }
      // For [[R7_NO_USAGE]], deliberately omit the `usage` object completely!
      res.write("data: [DONE]\n\n");
      res.end();
    });
  });

  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const port = server.address().port;
  return {
    baseUrl: `http://127.0.0.1:${port}/v1`,
    close: () => new Promise((r) => server.close(r)),
  };
}

export async function runR7(ctx) {
  const { card, raw } = ctx;
  const out = (raw.R7 = {});
  let server = null;
  let client = null;
  let gateway = null;
  try {
    const dataDir = path.join(ctx.tmpRoot, "data-R7");
    gateway = await createExactUsageGateway();
    server = await startServer({ binary: ctx.binary, dataDir, distDir: ctx.distDir });
    client = new ShellClient(server.port);
    const ex = await client.exchange(server.bootstrapToken);
    if (ex.status !== 200) throw new Error(`auth exchange failed: HTTP ${ex.status}`);
    await client.openEvents();
    await pointAtGateway(client, gateway.baseUrl);

    // Conversation A: gateway reports exact usage across 2 turns
    const convExact = await client.command("create_conversation", {
      title: "R7 Exact Gateway Usage",
      activeModel: "gpt-4.1",
      skillId: null,
    });
    const s1 = await client.send(convExact.id, "[[R7_WITH_USAGE_1]] first");
    await client.waitTerminal(s1.started.runId, 10_000);
    const s2 = await client.send(convExact.id, "[[R7_WITH_USAGE_2]] second");
    await client.waitTerminal(s2.started.runId, 10_000);

    // Conversation B: gateway omits `usage` completely -> MUST emit null (zero estimation)
    const convNull = await client.command("create_conversation", {
      title: "R7 Omitted Usage Null",
      activeModel: "gpt-4.1",
      skillId: null,
    });
    const s3 = await client.send(
      convNull.id,
      "[[R7_NO_USAGE]] Please write a reply without gateway usage metadata.",
    );
    await client.waitTerminal(s3.started.runId, 10_000);

    const exactEvents = client.events
      .filter((e) => e.event === "run:usage" && e.payload?.conversationId === convExact.id)
      .map((e) => e.payload);
    const nullEvents = client.events
      .filter((e) => e.event === "run:usage" && e.payload?.conversationId === convNull.id)
      .map((e) => e.payload);

    const exact1 = exactEvents[0] ?? null;
    const exact2 = exactEvents[1] ?? null;
    const omitted = nullEvents[0] ?? null;

    const exactOk =
      exactEvents.length === 2 &&
      exact1?.inputTokens === 777 &&
      exact1?.outputTokens === 123 &&
      exact1?.contextTokens === 777 &&
      exact1?.conversationInputTokens === 777 &&
      exact1?.conversationOutputTokens === 123 &&
      exact2?.inputTokens === 900 &&
      exact2?.outputTokens === 100 &&
      exact2?.contextTokens === 900 &&
      exact2?.conversationInputTokens === 1677 &&
      exact2?.conversationOutputTokens === 223;

    const nullOk =
      nullEvents.length === 1 &&
      omitted?.inputTokens === null &&
      omitted?.outputTokens === null &&
      omitted?.contextTokens === null &&
      omitted?.conversationInputTokens === null &&
      omitted?.conversationOutputTokens === null;

    out.details = { exact1, exact2, omitted };

    card.check(
      "R7",
      "Gateway-only token usage events (exact when present, null with zero estimation when omitted)",
      "scored",
      "exact gateway numbers + cumulative totals; null when omitted",
      exactOk && nullOk,
      `exactOk=${exactOk} nullOk=${nullOk}`,
      JSON.stringify(out.details),
    );
  } catch (err) {
    out.error = String(err?.stack ?? err);
    if (!card.has("R7")) {
      card.check(
        "R7",
        "Gateway-only token usage events",
        "scored",
        "exact when present, null when omitted",
        false,
        `aborted: ${String(err?.message ?? err).slice(0, 140)}`,
        out.error,
      );
    }
  } finally {
    if (gateway) await gateway.close();
    if (client) client.close();
    if (server) await server.stop();
  }
}

export async function runR6R7(ctx) {
  await runR6(ctx);
  await runR7(ctx);
}

const isMain =
  process.argv[1] &&
  path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));

if (isMain) {
  const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
  const binary = path.join(
    repo,
    "target",
    "debug",
    process.platform === "win32" ? "server.exe" : "server",
  );
  const distDir = path.join(repo, "dist");
  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-bench-r6-r7-"));
  const card = new Scorecard();
  const raw = {};
  try {
    await runR6R7({ repo, binary, distDir, tmpRoot, card, raw });
    for (const r of card.rows) {
      process.stdout.write(
        `${r.status.padEnd(4)} ${r.id.padEnd(4)} ${r.name} — ${r.measured}\n  ${r.detail}\n`,
      );
    }
    const failed = card.rows.some((r) => r.status !== "PASS");
    process.exitCode = failed ? 1 : 0;
  } finally {
    killAllServers();
    fs.rmSync(tmpRoot, { recursive: true, force: true });
  }
}
