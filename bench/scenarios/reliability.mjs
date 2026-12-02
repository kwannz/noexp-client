// B · Run reliability: one scripted upstream situation per scenario.
// For each: terminal-state count, whether streamed text is still stored, upstream request
// count, wall-clock time from the client's send to the terminal event.
import { BENCH_MODEL } from "../lib/gateway.mjs";
import { performance } from "node:perf_hooks";
import { readAssistant, sleep, summariseRun } from "../lib/client.mjs";
import { newConversation, runTracked, startGroup, textKept, upstreamGaps } from "../lib/group.mjs";
import { fmtMs, fmtS } from "../lib/scorecard.mjs";
import { runEventReconnect } from "./event-reconnect.mjs";
import { runUiRecovery } from "./ui-recovery.mjs";

const okChunks = (label, n = 6) => Array.from({ length: n }, (_, i) => (i === n - 1 ? `${label}-end.` : `${label}${i} `));

function record(out, id, r, extra = {}) {
  if (!r.started) {
    out[id] = { started: false, sendStatus: r.send.status, sendError: r.send.error, upstream: r.upstream.length, ...extra };
    return out[id];
  }
  const kept = textKept(r.summary, r.storedContent);
  out[id] = {
    started: true,
    exactlyOneTerminal: r.summary.exactlyOneTerminal,
    terminal: r.summary.terminalDescription,
    terminalErrors: r.summary.terminalErrors,
    retryErrors: r.summary.nonTerminalErrors,
    sequence: r.summary.sequence,
    eventsAfterFirstTerminal: r.summary.eventsAfterFirstTerminal,
    streamedChars: r.summary.deltaText.length,
    storedChars: (r.storedContent ?? "").length,
    textKept: kept.verdict,
    textKeptBool: kept.kept,
    upstream: r.upstream.length,
    upstreamStatuses: r.upstream.map((u) => u.status),
    upstreamGapsMs: upstreamGaps(r.upstream),
    wallMs: r.wallMs,
    timedOut: r.timedOut,
    ...extra,
  };
  return out[id];
}

const line = (o) =>
  o.started
    ? `${o.terminal}; text kept: ${o.textKept}; upstream requests: ${o.upstream} [${o.upstreamStatuses.join(",")}]; time to terminal: ${o.timedOut ? "none within wait" : fmtS(o.wallMs)}. Events: ${o.sequence}.${o.terminalErrors[0] ? ` Error: "${o.terminalErrors[0].message.slice(0, 160)}" (${o.terminalErrors[0].errorCode}).` : ""}`
    : `send rejected: HTTP ${o.sendStatus} ${JSON.stringify(o.sendError).slice(0, 200)}`;

const phase = (o) => (o.started ? (/phases=\[([^\]]*)\]/.exec(o.terminal)?.[1] ?? "") : "");

async function cancelScenario(g, out) {
  const tag = "B10";
  const chunks = Array.from({ length: 400 }, (_, i) => `c${i} `);
  g.gateway.on(tag, { chunks, chunkDelayMs: 25 });
  const conv = await newConversation(g, "bench B10");
  const send = await g.client.send(conv.id, `[[${tag}]] cancel me`, { model: BENCH_MODEL });
  const runId = send.started.runId;
  const deltas = () => g.client.runEvents(runId).filter((e) => e.event === "run:delta");
  const t0 = performance.now();
  while (deltas().length < 5 && performance.now() - t0 < 10_000) await sleep(5);
  const textAtCancel = deltas().map((e) => e.payload.delta).join("");
  const eventsBefore = g.client.runEvents(runId).length;
  const tCancel = performance.now();
  const cancelRes = await g.client.commandRaw("cancel_run", { runId });
  const tCancelAck = performance.now();
  const term = await g.client.waitFor(
    (e) => e.payload?.runId === runId && e.t >= tCancel - 0.5 && g.client.constructor.isTerminal(e),
    15_000,
  );
  await sleep(1000);
  const summary = summariseRun(g.client, runId);
  const stored = await readAssistant(g.client, conv.id, send.started.assistantMessageId);
  const up = g.gateway.byTag(tag);
  const deltasAfterTerminal = term ? deltas().filter((e) => e.t > term.t).length : null;
  const r = { conv, send, started: true, summary, storedContent: stored.content, upstream: up, wallMs: term ? term.t - send.tSend : null, timedOut: !term };
  return record(out, "B10", r, {
    cancelResult: cancelRes.json,
    cancelAckMs: tCancelAck - tCancel,
    cancelToTerminalMs: term ? term.t - tCancel : null,
    textAtCancelChars: textAtCancel.length,
    storedStartsWithTextAtCancel: (stored.content ?? "").startsWith(textAtCancel),
    storedEqualsAllDeltas: stored.content === summary.deltaText,
    deltasAfterTerminal,
    eventsBeforeCancel: eventsBefore,
    upstreamClosedAfterCancelMs: up[0]?.tClientClosed ? up[0].tClientClosed - tCancel : null,
    upstreamChunksWritten: up[0]?.chunksWritten ?? null,
  });
}

async function backToBack(g, out) {
  const textA = okChunks("ALPHA", 30).join("");
  const textB = okChunks("BRAVO", 30).join("");
  g.gateway.on("B11a", { chunks: okChunks("ALPHA", 30), chunkDelayMs: 20 });
  g.gateway.on("B11b", { chunks: okChunks("BRAVO", 30), chunkDelayMs: 20 });
  const conv = await newConversation(g, "bench B11");
  const s1 = await g.client.send(conv.id, "[[B11a]] first message", { model: BENCH_MODEL });
  const s2 = await g.client.send(conv.id, "[[B11b]] second message", {
    model: BENCH_MODEL,
    parentId: s1.started?.assistantMessageId ?? null,
  });
  const runs = [s1, s2].map((s) => s.started?.runId ?? null);
  await Promise.all(runs.filter(Boolean).map((id) => g.client.waitTerminal(id, 30_000)));
  await sleep(700);
  const sums = runs.map((id) => (id ? summariseRun(g.client, id) : null));
  const tree = await g.client.command("get_conversation_tree", { conversationId: conv.id });
  const path = (tree.activePath ?? []).map((n) => ({ role: n.role, content: n.content }));
  const a1 = s1.started ? tree.nodes[s1.started.assistantMessageId]?.content : null;
  const a2 = s2.started ? tree.nodes[s2.started.assistantMessageId]?.content : null;
  const reqB = g.gateway.byTag("B11b")[0] ?? null;
  const res = {
    send1Status: s1.status,
    send2Status: s2.status,
    send2Error: s2.error,
    send2AfterSend1Ms: s2.tSend - s1.tSend,
    terminal: sums.map((s) => (s ? s.terminalDescription : "no run started")),
    exactlyOneEach: sums.every((s) => s && s.exactlyOneTerminal),
    sequences: sums.map((s) => s?.sequence ?? null),
    deltasPure: [sums[0]?.deltaText === textA, sums[1]?.deltaText === textB],
    storedExact: [a1 === textA, a2 === textB],
    pathRoles: path.map((p) => p.role),
    pathOrderOk:
      path.length === 4 &&
      path[0].role === "user" && path[0].content.includes("[[B11a]]") &&
      path[1].role === "assistant" && path[1].content === textA &&
      path[2].role === "user" && path[2].content.includes("[[B11b]]") &&
      path[3].role === "assistant" && path[3].content === textB,
    upstreamA: g.gateway.byTag("B11a").length,
    upstreamB: g.gateway.byTag("B11b").length,
    secondRequestHistory: reqB?.messagesDigest ?? null,
  };
  out.B11 = res;
  return res;
}

async function hangScenario(g, out, id, script, capMs) {
  g.gateway.on(id, script);
  const conv = await newConversation(g, `bench ${id}`);
  const send = await g.client.send(conv.id, `[[${id}]] this upstream never finishes`, { model: BENCH_MODEL });
  const { runId, assistantMessageId } = send.started;
  const term = await g.client.waitTerminal(runId, capMs);
  const atCap = summariseRun(g.client, runId);
  const storedAtCap = await readAssistant(g.client, conv.id, assistantMessageId);
  const upstreamAtCap = g.gateway.byTag(id).length;
  let cleanup = null;
  if (!term) {
    const tC = performance.now();
    const res = await g.client.commandRaw("cancel_run", { runId });
    const t2 = await g.client.waitTerminal(runId, 5000);
    cleanup = { cancelResult: res.json, cancelToTerminalMs: t2 ? t2.t - tC : null };
  }
  await sleep(700);
  const summary = term ? summariseRun(g.client, runId) : atCap;
  const stored = await readAssistant(g.client, conv.id, assistantMessageId);
  const r = { conv, send, started: true, summary, storedContent: term ? stored.content : storedAtCap.content, upstream: g.gateway.byTag(id), wallMs: term ? term.t - send.tSend : null, timedOut: !term };
  const rec = record(out, id, r, {
    capMs,
    upstreamAtCap,
    upstreamArrivalsS: g.gateway.byTag(id).map((u) => Math.round((u.tArrive - send.tSend) / 100) / 10),
    upstreamClosedByServerS: g.gateway.byTag(id).map((u) => (u.tClientClosed ? Math.round((u.tClientClosed - send.tSend) / 100) / 10 : null)),
    deltaTextAllAttempts: atCap.deltaText,
    storedAtCap: storedAtCap.content,
    cleanupAfterCap: cleanup,
    storedAfterCleanup: stored.content,
  });
  if (!term) rec.exactlyOneTerminal = false;
  return rec;
}

export async function runReliability(ctx) {
  const { card, raw, opts } = ctx;
  const out = (raw.B = {});
  let g = null;
  try {
    g = await startGroup(ctx, "B");

    g.gateway.on("B1", { chunks: okChunks("ok", 20), chunkDelayMs: 5 });
    const b1 = record(out, "B1", await runTracked(g, { tag: "B1" }));
    card.check("B1", "Normal completion", "must", "1 upstream request", b1.started && b1.upstream === 1 && phase(b1) === "completed" && b1.textKeptBool === true, `${b1.upstream} request(s), ${phase(b1)}, ${fmtS(b1.wallMs)}`, line(b1));

    g.gateway.on("B2", { status: 401, jsonBody: { error: { message: "Incorrect API key provided: bench", type: "invalid_request_error", code: "invalid_api_key" } } });
    const b2 = record(out, "B2", await runTracked(g, { tag: "B2" }));
    const b2msg = b2.terminalErrors?.[0]?.message ?? "";
    const b2cred = /401|api key|unauthori|credential|authenticat/i.test(b2msg);
    card.check("B2", "Gateway returns HTTP 401", "must", "1 request, no retry; error names a credential problem", b2.started && b2.upstream === 1 && phase(b2) === "failed" && b2cred, `${b2.upstream} request(s), ${phase(b2)}, credential wording: ${b2cred}`, line(b2));

    g.gateway.on("B3", (_r, seq) => (seq === 0 ? { status: 500, jsonBody: { error: { message: "upstream exploded once" } } } : { chunks: okChunks("recovered", 8), chunkDelayMs: 5 }));
    const b3 = record(out, "B3", await runTracked(g, { tag: "B3" }));
    card.check("B3", "HTTP 500 once, then success", "scored", "2 requests, ends in success", b3.started && b3.upstream === 2 && phase(b3) === "completed" && b3.textKeptBool === true, `${b3.upstream} request(s), ${phase(b3)}, gaps ${JSON.stringify(b3.upstreamGapsMs)} ms`, line(b3));

    g.gateway.on("B4", { status: 503, jsonBody: { error: { message: "service unavailable" } } });
    const b4 = record(out, "B4", await runTracked(g, { tag: "B4", timeoutMs: 120_000 }));
    const b4wait = (b4.upstreamGapsMs ?? []).reduce((a, b) => a + b, 0);
    card.check("B4", "HTTP 503 every time", "scored", "<= 4 requests; total wait between retries >= 1 s", b4.started && b4.upstream <= 4 && b4wait >= 1000 && phase(b4) === "failed", `${b4.upstream} request(s), total wait ${b4wait} ms, ${phase(b4)} after ${fmtS(b4.wallMs)}`, `${line(b4)} Gaps between attempts: ${JSON.stringify(b4.upstreamGapsMs)} ms.`);

    g.gateway.on("B5", (_r, seq) => (seq === 0 ? { status: 429, headers: { "retry-after": "2" }, jsonBody: { error: { message: "rate limited", type: "rate_limit_error" } } } : { chunks: okChunks("after429", 6), chunkDelayMs: 5 }));
    const b5 = record(out, "B5", await runTracked(g, { tag: "B5", timeoutMs: 120_000 }));
    const b5gap = b5.upstreamGapsMs?.[0] ?? null;
    card.check("B5", "HTTP 429 with Retry-After: 2", "scored", "waits >= 2 s before retrying", b5.started && b5gap !== null && b5gap >= 2000, b5gap === null ? `no retry observed (${b5.upstream} request)` : `waited ${b5gap} ms, then ${phase(b5)}`, line(b5));

    g.gateway.on("B6", { chunks: ["good0 ", "good1 ", "good2 ", "good3-end."], malformedAfter: 2, chunkDelayMs: 10 });
    const b6 = record(out, "B6", await runTracked(g, { tag: "B6", timeoutMs: 120_000 }));
    card.check("B6", "Malformed JSON in one SSE line", "scored", "1 request, no retry", b6.started && b6.upstream === 1, `${b6.upstream} request(s), ${phase(b6)} after ${fmtS(b6.wallMs)}`, line(b6));

    g.gateway.on("B7", { status: 200, jsonBody: { error: { message: "The model is overloaded", type: "server_error", code: "overloaded" } } });
    const b7 = record(out, "B7", await runTracked(g, { tag: "B7", timeoutMs: 120_000 }));
    card.check("B7", "HTTP 200 with a JSON error body", "scored", "ends as failure, 1 request", b7.started && phase(b7) === "failed" && b7.upstream === 1, `${b7.upstream} request(s), ${phase(b7)} after ${fmtS(b7.wallMs)}`, line(b7));

    const b10 = await cancelScenario(g, out);
    const b10ok = b10.cancelToTerminalMs !== null && b10.cancelToTerminalMs <= 1000 && b10.storedStartsWithTextAtCancel && b10.textAtCancelChars > 0;
    card.check("B10", "User cancels mid-stream", "must", "terminal within 1 s; received text still stored", b10ok, `cancel -> terminal ${fmtMs(b10.cancelToTerminalMs)}; ${b10.textAtCancelChars} chars shown at cancel, ${b10.storedChars} stored`, `${line(b10)} cancel_run returned ${JSON.stringify(b10.cancelResult)} in ${fmtMs(b10.cancelAckMs)}; stored text starts with the text shown at cancel: ${b10.storedStartsWithTextAtCancel}; stored == all deltas: ${b10.storedEqualsAllDeltas}; deltas after terminal: ${b10.deltasAfterTerminal}; upstream socket closed by server ${fmtMs(b10.upstreamClosedAfterCancelMs)} after cancel (gateway had written ${b10.upstreamChunksWritten}/400 chunks).`);

    const b11 = await backToBack(g, out);
    card.check("B11", "Two messages sent back-to-back in one conversation", "scored", "one terminal event each; conversation content not garbled", b11.exactlyOneEach && b11.pathOrderOk && b11.storedExact.every(Boolean) && b11.deltasPure.every(Boolean), `sends HTTP ${b11.send1Status}/${b11.send2Status} ${b11.send2AfterSend1Ms.toFixed(1)} ms apart; path [${b11.pathRoles.join(",")}]; stored exact ${JSON.stringify(b11.storedExact)}`, `Run 1: ${b11.terminal[0]}; run 2: ${b11.terminal[1]}. Delta streams unmixed: ${JSON.stringify(b11.deltasPure)}. Upstream requests: ${b11.upstreamA}+${b11.upstreamB}. History the gateway saw on request 2 (role:chars): ${JSON.stringify(b11.secondRequestHistory)}.${b11.send2Error ? ` Second send error: ${JSON.stringify(b11.send2Error).slice(0, 200)}` : ""}`);

    g.gateway.on("X5", (_r, seq) => (seq === 0 ? { chunks: ["calling a tool. "], toolCalls: [{ id: "call_bench_1", name: "bench_nonexistent_tool", arguments: "{}" }] } : { chunks: ["finished after tool result."] }));
    const x5 = record(out, "X5", await runTracked(g, { tag: "X5", timeoutMs: 60_000 }));
    card.add({ id: "X5", name: "Model calls a tool that does not exist", kind: "extra", threshold: "exactly one terminal state within 60 s", measured: `${x5.upstream} request(s), ${phase(x5) || "no terminal"} after ${fmtS(x5.wallMs)}`, status: x5.started && x5.exactlyOneTerminal ? "PASS" : "FAIL", detail: `${line(x5)} Tools offered to the model by default: ${JSON.stringify(g.gateway.byTag("X5")[0]?.toolNames ?? [])}.` });

    const capMs = opts.hangCapS * 1000;
    if (opts.quick) {
      card.skip("B8", "Stream stalls forever after 3 chunks", "must", "terminal within 100 s; the 3 chunks still stored", "--quick: hang scenarios not run");
      card.skip("B9", "Gateway accepts the connection and never answers", "must", "terminal within 70 s", "--quick: hang scenarios not run");
    } else {
      const [b8, b9] = await Promise.all([
        hangScenario(g, out, "B8", { chunks: ["s0 ", "s1 ", "s2 ", "s3 ", "s4-end."], stallAfter: 3, chunkDelayMs: 20 }, capMs),
        hangScenario(g, out, "B9", { hang: true }, capMs),
      ]);
      const b8kept = ((b8.timedOut ? b8.storedAtCap : b8.storedAfterCleanup) ?? "").includes("s0 s1 s2");
      card.check("B8", "Stream stalls forever after 3 chunks", "must", "terminal within 100 s; the 3 chunks still stored", !b8.timedOut && b8.wallMs <= 100_000 && b8kept, b8.timedOut ? `no terminal event within the ${opts.hangCapS} s cap; ${b8.upstreamAtCap} upstream request(s); 3 chunks stored at cap: ${b8kept}` : `terminal after ${fmtS(b8.wallMs)}; ${b8.upstream} request(s); 3 chunks stored: ${b8kept}`, `${line(b8)} Upstream requests arrived at t=${JSON.stringify(b8.upstreamArrivalsS)} s and were dropped by the server at t=${JSON.stringify(b8.upstreamClosedByServerS)} s. Stored assistant text at the cap: ${JSON.stringify((b8.storedAtCap ?? "").slice(0, 60))}.${b8.cleanupAfterCap ? ` After the cap a cancel_run ended it in ${fmtMs(b8.cleanupAfterCap.cancelToTerminalMs)}; stored text then: ${JSON.stringify((b8.storedAfterCleanup ?? "").slice(0, 60))}.` : ""}`);
      card.check("B9", "Gateway accepts the connection and never answers", "must", "terminal within 70 s", !b9.timedOut && b9.wallMs <= 70_000, b9.timedOut ? `no terminal event within the ${opts.hangCapS} s cap; ${b9.upstreamAtCap} upstream request(s)` : `terminal after ${fmtS(b9.wallMs)}; ${b9.upstream} request(s)`, `${line(b9)} Upstream requests arrived at t=${JSON.stringify(b9.upstreamArrivalsS)} s and were dropped by the server at t=${JSON.stringify(b9.upstreamClosedByServerS)} s.${b9.cleanupAfterCap ? ` After the cap a cancel_run ended it in ${fmtMs(b9.cleanupAfterCap.cancelToTerminalMs)}.` : ""}`);
    }

    const ids = ["B1", "B2", "B3", "B4", "B5", "B6", "B7", "B8", "B9", "B10"];
    const observed = ids.filter((id) => out[id]?.started);
    const bad = observed.filter((id) => !out[id].exactlyOneTerminal);
    if (out.B11 && !out.B11.exactlyOneEach) bad.push("B11");
    const notRun = ids.filter((id) => !out[id]);
    card.add({
      id: "B0",
      name: "Every scenario ends in exactly one terminal state",
      kind: "must",
      threshold: "exactly one per run",
      measured: bad.length ? `not met by ${bad.join(", ")} (${bad.every((id) => out[id]?.timedOut) ? `no terminal event within the ${opts.hangCapS} s wait cap` : "see evidence"}); ${observed.length - bad.filter((id) => id !== "B11").length + (out.B11 && out.B11.exactlyOneEach ? 2 : 0)} other runs had exactly one` : `${observed.length + (out.B11 ? 2 : 0)} runs observed, one terminal state each`,
      status: bad.length ? "FAIL" : notRun.length ? "SKIP" : "PASS",
      detail: bad.length
        ? bad.map((id) => `${id}: ${id === "B11" ? out.B11.terminal.join(" / ") : `${out[id].terminal}${out[id].timedOut ? " (none before the wait cap)" : ""}`}`).join("; ")
        : notRun.length
          ? `not run: ${notRun.join(", ")}`
          : "A terminal state = one terminal phase event (completed/failed/cancelled) with its single matching done / terminal-error event, and nothing contradictory within the settle window.",
    });

    const alive = await g.client.commandRaw("list_conversations", { query: null });
    out.aliveAfter = { status: alive.status, rssKb: g.server.rssKb(), lagged: g.client.lagged };
  } catch (err) {
    out.error = String(err?.stack ?? err);
    for (const id of ["B0", "B1", "B2", "B3", "B4", "B5", "B6", "B7", "B8", "B9", "B10", "B11"]) {
      if (!card.has(id)) card.skip(id, `Scenario ${id}`, ["B3", "B4", "B5", "B6", "B7", "B11"].includes(id) ? "scored" : "must", "see docs/benchmark.md@34ff896", `group B aborted: ${String(err?.message ?? err).slice(0, 160)}`);
    }
  } finally {
    if (g) await g.stop();
  }
  await runEventReconnect(ctx);
  await runUiRecovery(ctx);
}
