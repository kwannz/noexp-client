// C · Performance: first-delta overhead, 5,000-chunk stream integrity and throughput,
// read-command latency, large-history behaviour, memory and artefact sizes.
import fs from "node:fs";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { percentile, sleep, summariseRun } from "../lib/client.mjs";
import { BENCH_MODEL, estimateTokens } from "../lib/gateway.mjs";
import { newConversation, runTracked, startGroup } from "../lib/group.mjs";
import { fmtBytes, fmtMs, fmtS } from "../lib/scorecard.mjs";

function dirSize(dir) {
  let total = 0;
  let files = 0;
  const walk = (d) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, e.name);
      if (e.isDirectory()) walk(p);
      else if (e.isFile()) {
        total += fs.statSync(p).size;
        files += 1;
      }
    }
  };
  if (fs.existsSync(dir)) walk(dir);
  return { total, files };
}

async function firstDeltaOverhead(g, out, card) {
  g.gateway.on("C1", { firstByteDelayMs: 30, chunks: ["first ", "second ", "third."], chunkDelayMs: 10 });
  const overhead = [];
  const sendToGateway = [];
  const N = 30;
  for (let i = 0; i < N; i += 1) {
    const r = await runTracked(g, { tag: "C1", settleMs: 20 });
    const up = g.gateway.byTag("C1")[i];
    if (r.started && up?.tFirstContent && r.summary.tFirstDelta) {
      overhead.push(r.summary.tFirstDelta - up.tFirstContent);
      sendToGateway.push(up.tArrive - r.send.tSend);
    }
  }
  out.C1 = {
    samples: overhead.length,
    overheadMs: { p50: percentile(overhead, 50), p95: percentile(overhead, 95), max: Math.max(...overhead) },
    sendToGatewayMs: { p50: percentile(sendToGateway, 50), p95: percentile(sendToGateway, 95) },
  };
  const p95 = out.C1.overheadMs.p95;
  if (overhead.length < N) {
    card.skip("C1", "Gateway first content byte -> first delta event at the client", "scored", "p95 <= 50 ms", `only ${overhead.length}/${N} runs produced a measurable first delta`);
  } else {
    card.check("C1", "Gateway first content byte -> first delta event at the client", "scored", "p95 <= 50 ms", p95 <= 50, `p50 ${fmtMs(out.C1.overheadMs.p50)}, p95 ${fmtMs(p95)}, max ${fmtMs(out.C1.overheadMs.max)} (n=${N})`, `Same runs: client send -> gateway receives the request p50 ${fmtMs(out.C1.sendToGatewayMs.p50)}, p95 ${fmtMs(out.C1.sendToGatewayMs.p95)} (small history).`);
  }
}

function stressChunks(n) {
  const spice = ["héllo", "数据", "🙂", "line\nbreak", "tab\there", '"quoted"', "back\\slash", "<b>bold</b>", "a<b&c>d", "{json:1}", "  two spaces", "data: x"];
  const chunks = [];
  for (let i = 0; i < n; i += 1) chunks.push(`${i}:${spice[i % spice.length]};`);
  chunks[0] = `START;${chunks[0]}`;
  chunks[n - 1] = `${chunks[n - 1]}END.`;
  return chunks;
}

async function bigStream(g, tag, chunks, yieldEvery) {
  g.gateway.on(tag, { chunks, yieldEvery });
  const laggedBefore = g.client.lagged.length;
  const r = await runTracked(g, { tag, timeoutMs: 120_000, settleMs: 800 });
  const up = g.gateway.byTag(tag)[0];
  const sent = up?.sentText ?? "";
  const lag = g.client.lagged.slice(laggedBefore);
  const s = r.summary;
  let firstDiff = -1;
  if (s.deltaText !== sent) {
    const lim = Math.min(s.deltaText.length, sent.length);
    firstDiff = lim;
    for (let i = 0; i < lim; i += 1) {
      if (s.deltaText[i] !== sent[i]) {
        firstDiff = i;
        break;
      }
    }
  }
  const spanMs = s.tLastDelta !== null && up?.tFirstContent ? s.tLastDelta - up.tFirstContent : null;
  return {
    chunks: chunks.length,
    sentBytes: Buffer.byteLength(sent),
    gatewayWriteMs: up?.tLastContent && up?.tFirstContent ? up.tLastContent - up.tFirstContent : null,
    deltaEvents: s.deltaEvents,
    streamedBytes: Buffer.byteLength(s.deltaText),
    streamIdentical: s.deltaText === sent,
    storedIdentical: r.storedContent === sent,
    storedBytes: Buffer.byteLength(r.storedContent ?? ""),
    firstStreamDiffAtChar: firstDiff,
    laggedSignals: lag.length,
    laggedSkipped: lag.reduce((a, l) => a + (l.skipped ?? 0), 0),
    spanMs,
    chunksPerSec: spanMs ? Math.round((chunks.length / spanMs) * 1000) : null,
    terminal: s.terminalDescription,
    wallMs: r.wallMs,
  };
}

async function readLatency(g, out, card, sampleConvId) {
  for (let i = 0; i < 200; i += 1) await newConversation(g, `filler conversation ${i}`);
  const total = (await g.client.command("list_conversations", { query: null })).length;
  const cmds = [
    ["list_conversations", { query: null }],
    ["list_conversations (query)", { query: "filler" }, "list_conversations"],
    ["get_conversation_tree", { conversationId: sampleConvId }],
    ["get_token_budget", { conversationId: sampleConvId }],
    ["get_config", undefined],
    ["list_models", undefined],
    ["list_skills", undefined],
  ];
  const rows = [];
  for (const [label, args, real] of cmds) {
    const times = [];
    let bytes = 0;
    let failures = 0;
    for (let i = 0; i < 50; i += 1) {
      const res = await g.client.commandRaw(real ?? label, args);
      if (res.status !== 200) failures += 1;
      times.push(res.ms);
      bytes = res.text.length;
    }
    rows.push({ command: label, p50: percentile(times, 50), p95: percentile(times, 95), max: Math.max(...times), responseBytes: bytes, failures });
  }
  out.C4 = { conversationsInDb: total, rows };
  const worst = rows.reduce((a, b) => (b.p95 > a.p95 ? b : a));
  const failures = rows.reduce((a, r) => a + r.failures, 0);
  card.check("C4", "Listing and read commands, 50 calls each", "scored", "p95 <= 50 ms for every command", failures === 0 && worst.p95 <= 50, `worst p95 ${fmtMs(worst.p95)} (${worst.command}); ${rows.length} commands, ${total} conversations in the database`, rows.map((r) => `${r.command}: p50 ${fmtMs(r.p50)} / p95 ${fmtMs(r.p95)} / ${fmtBytes(r.responseBytes)}`).join("; "));
}

function bigReplyChunks(turn, chars) {
  const words = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet", "kilo", "lima"];
  const pieces = [`T${turn}-begin `];
  let len = pieces[0].length;
  let i = 0;
  while (len < chars) {
    const w = `${words[(i * 7 + turn) % words.length]}${(i + turn) % 97} `;
    pieces.push(w);
    len += w.length;
    i += 1;
  }
  const text = `${pieces.join("")}T${turn}-end.`;
  const chunks = [];
  for (let p = 0; p < text.length; p += 4096) chunks.push(text.slice(p, p + 4096));
  return chunks;
}

async function largeHistory(g, out, card, opts) {
  const model = BENCH_MODEL;
  const perTurnTokens = 50_000;
  const maxTurns = opts.quick ? 4 : 22;
  const turns = [];
  const windows = [];
  const firstRequest = g.gateway.requests.length;
  let currentTurn = 0;
  g.gateway.on("CL", (rec) => {
    // A summarisation request quotes old turns (and their tags); only the short live message is a real turn.
    if (rec.lastUserChars > 400) {
      rec.kind = "summary";
      return { chunks: ["## Goal\n- BENCH-SUMMARY: earlier turns contained generated filler words.\n\n## Original Request\n- BENCH-SUMMARY"] };
    }
    rec.kind = "main";
    return { chunks: bigReplyChunks(currentTurn, perTurnTokens * 4), yieldEvery: 5 };
  });
  g.gateway.setDefault((rec) => {
    rec.kind = "untagged";
    return { chunks: ["## Goal\n- BENCH-SUMMARY: earlier turns contained generated filler words.\n\n## Original Request\n- BENCH-SUMMARY"] };
  });
  const conv = await newConversation(g, "bench large history", model);
  const tStart = performance.now();
  let rawHistoryTokens = 0;
  let stopReason = null;
  for (let k = 1; k <= maxTurns; k += 1) {
    currentTurn = k;
    const reqsBefore = g.gateway.requests.length;
    const tB = performance.now();
    const budgetRes = await g.client.commandRaw("get_token_budget", { conversationId: conv.id });
    const budgetMs = performance.now() - tB;
    const budget = budgetRes.json ?? {};
    windows.push({ firstRequest: reqsBefore, turn: k, contextWindow: budget.contextWindow ?? null,
      windowIsEstimated: budget.windowIsEstimated ?? null });
    const send = await g.client.send(conv.id, `[[CL]] turn ${k}: continue.`, { model });
    if (!send.started) {
      stopReason = `turn ${k}: send rejected HTTP ${send.status} ${JSON.stringify(send.error).slice(0, 200)}`;
      break;
    }
    const term = await g.client.waitTerminal(send.started.runId, 240_000);
    await sleep(150);
    const s = summariseRun(g.client, send.started.runId);
    const during = g.gateway.requests.slice(reqsBefore);
    const main = during.find((r) => r.kind === "main") ?? null;
    const others = during.filter((r) => r !== main && r.pathname === "/v1/responses");
    const turn = {
      turn: k,
      rawHistoryTokensBeforeSend: rawHistoryTokens,
      serverBudgetBefore: { totalContextTokens: budget.totalContextTokens, historyTokens: budget.historyTokens, utilizationPct: budget.utilizationPct, activeCompactionsCount: budget.activeCompactionsCount, compactedSavedTokens: budget.compactedSavedTokens, contextWindow: budget.contextWindow, windowIsEstimated: budget.windowIsEstimated },
      getTokenBudgetMs: budgetMs,
      sendAckMs: send.tAck - send.tSend,
      sendToFirstUpstreamMs: during.length ? during[0].tBodyDone - send.tSend : null,
      sendToMainRequestMs: main ? main.tBodyDone - send.tSend : null,
      mainRequestBodyBytes: main?.bodySize ?? null,
      mainRequestMessages: main?.messageCount ?? null,
      otherUpstreamRequests: others.map((r) => ({ kind: r.kind, bodyBytes: r.bodySize, atMs: Math.round(r.tArrive - send.tSend) })),
      terminal: s.terminalDescription,
      terminalError: s.terminalErrors[0]?.message?.slice(0, 240) ?? null,
      wallMs: term ? term.t - send.tSend : null,
      rssMb: Math.round(((g.server.rssKb() ?? 0) / 1024) * 10) / 10,
    };
    turns.push(turn);
    if (main?.completed) rawHistoryTokens += estimateTokens(main.sentText) + 12;
    if (main) main.sentText = "";
    if (!term) {
      stopReason = `turn ${k}: no terminal event within 240 s`;
      await g.client.commandRaw("cancel_run", { runId: send.started.runId });
      break;
    }
    if (!s.terminalPhases.includes("completed")) {
      stopReason = `turn ${k}: run ended ${s.terminalDescription}: ${turn.terminalError ?? ""}`;
      break;
    }
    if (performance.now() - tStart > opts.largeBudgetS * 1000) {
      stopReason = `time budget of ${opts.largeBudgetS} s for the large-history test was used up after turn ${k}`;
      break;
    }
  }
  const tT = performance.now();
  const treeRes = await g.client.commandRaw("get_conversation_tree", { conversationId: conv.id });
  const treeMs = performance.now() - tT;
  const segRes = await g.client.commandRaw("list_compaction_segments", { conversationId: conv.id });
  const segments = Array.isArray(segRes.json) ? segRes.json.map((x) => ({ level: x.level, messageCount: x.messageCount, originalTokens: x.originalTokens, compactedTokens: x.compactedTokens, restored: x.restored })) : segRes.json;
  const responsesInputs = g.gateway.requests.slice(firstRequest)
    .filter((request) => request.pathname === "/v1/responses")
    .map((request) => {
      const budget = windows.findLast((sample) => sample.firstRequest <= request.index);
      return { index: request.index, turn: budget?.turn ?? null, kind: request.kind, status: request.status,
        bodyBytes: request.bodySize, estimatedInputTokens: request.estimatedInputTokens ?? null,
        contextWindow: budget?.contextWindow ?? null, windowIsEstimated: budget?.windowIsEstimated ?? null };
    });
  out.large = { model, perTurnTokens, turns, stopReason, rawHistoryTokensAtEnd: rawHistoryTokens, finalTreeReadMs: treeMs, finalTreeBytes: treeRes.text.length, compactionSegments: segments, responsesInputs };

  const closest = (target) => turns.filter((t) => t.sendToMainRequestMs !== null).reduce((a, t) => (a === null || Math.abs(t.rawHistoryTokensBeforeSend - target) < Math.abs(a.rawHistoryTokensBeforeSend - target) ? t : a), null);
  const describe = (t) => `history ${Math.round(t.rawHistoryTokensBeforeSend / 1000)}k tokens (server budget ${Math.round((t.serverBudgetBefore.totalContextTokens ?? 0) / 1000)}k, ${t.serverBudgetBefore.utilizationPct}%): send -> main request ${fmtMs(t.sendToMainRequestMs)}, body ${fmtBytes(t.mainRequestBodyBytes)}, ${t.otherUpstreamRequests.length} other upstream request(s), turn wall ${fmtS(t.wallMs)}, RSS ${t.rssMb} MB`;

  const t100 = closest(100_000);
  if (t100 && Math.abs(t100.rawHistoryTokensBeforeSend - 100_000) <= 20_000) {
    card.check("C5", "~100k-token history: client send -> gateway receives the request", "scored", "<= 0.5 s", t100.sendToMainRequestMs <= 500, fmtMs(t100.sendToMainRequestMs), describe(t100));
  } else {
    card.skip("C5", "~100k-token history: client send -> gateway receives the request", "scored", "<= 0.5 s", stopReason ?? "history never reached ~100k tokens");
  }
  const t900 = closest(900_000);
  const reached900 = t900 && Math.abs(t900.rawHistoryTokensBeforeSend - 900_000) <= 30_000;
  if (reached900) {
    card.check("C6", "~900k-token history: client send -> gateway receives the request", "scored", "<= 2 s", t900.sendToMainRequestMs <= 2000, fmtMs(t900.sendToMainRequestMs), describe(t900));
    card.check("C8", "Server memory (RSS) at ~900k-token history", "scored", "<= 500 MB", t900.rssMb <= 500, `${t900.rssMb} MB`, `RSS by turn (MB): ${turns.map((t) => t.rssMb).join(", ")}.`);
  } else {
    const why = opts.quick ? "--quick: history built to ~150k tokens only" : (stopReason ?? "history never reached ~900k tokens");
    card.skip("C6", "~900k-token history: client send -> gateway receives the request", "scored", "<= 2 s", why);
    card.skip("C8", "Server memory (RSS) at ~900k-token history", "scored", "<= 500 MB", why);
  }
  const sized = turns.filter((t) => t.mainRequestBodyBytes !== null);
  let shrinkAt = null;
  for (let i = 1; i < sized.length; i += 1) {
    if (sized[i].mainRequestBodyBytes < sized[i - 1].mainRequestBodyBytes) {
      shrinkAt = sized[i];
      break;
    }
  }
  const window = windows[0]?.contextWindow ?? null;
  const maxRaw = sized.length ? sized[sized.length - 1].rawHistoryTokensBeforeSend : 0;
  const sizeLine = `Main request body by turn: ${sized.map((t) => `${Math.round(t.rawHistoryTokensBeforeSend / 1000)}k->${fmtBytes(t.mainRequestBodyBytes)}`).join(", ")}. Compaction segments afterwards: ${JSON.stringify(segments).slice(0, 300)}.${stopReason ? ` Stopped: ${stopReason}.` : ""}`;
  if (shrinkAt) {
    const measured = responsesInputs.length > 0 && responsesInputs.every((r) =>
      Number.isFinite(r.estimatedInputTokens) && Number.isFinite(r.contextWindow) && r.contextWindow > 0);
    const largest = measured ? Math.max(...responsesInputs.map((r) => r.estimatedInputTokens)) : null;
    const withinWindow = measured && responsesInputs.every((r) => r.estimatedInputTokens <= r.contextWindow);
    const compacted = Array.isArray(segments) && segments.some((segment) => !segment.restored && segment.messageCount > 0);
    card.check("C7", "Compaction while history grows", "scored", "request body shrinks; persisted compaction; all observed Responses input estimates fit their reported windows",
      compacted && withinWindow,
      `body shrank after ${Math.round(shrinkAt.rawHistoryTokensBeforeSend / 1000)}k cumulative tokens; ${responsesInputs.length} peer requests, largest estimated input ${largest ?? "unmeasured"} tokens`,
      `${sizeLine} Peer estimates use complete instructions, input and tool definitions (ASCII/4 plus non-ASCII characters). Observed context window ${window ?? "unavailable"}; windowIsEstimated=${windows[0]?.windowIsEstimated ?? "unknown"}.`);
  } else if ((Number.isFinite(window) && window > 0 && maxRaw >= window * 0.95) || (stopReason && !opts.quick && !/time budget/.test(stopReason))) {
    card.check("C7", "Compaction while history grows", "scored", "request body shrinks before history exceeds the context window", false, `no shrink observed up to ${Math.round(maxRaw / 1000)}k tokens of history (window ${window ? Math.round(window / 1000) + "k" : "unavailable"})`, sizeLine);
  } else {
    card.skip("C7", "Compaction while history grows", "scored", "request body shrinks before history exceeds the context window", `history only reached ${Math.round(maxRaw / 1000)}k (window ${window ? Math.round(window / 1000) + "k" : "unavailable"}) (${opts.quick ? "--quick" : stopReason})`);
  }
  card.info("C4x", "Read of the large conversation afterwards (get_conversation_tree)", `${fmtMs(treeMs)} for ${fmtBytes(treeRes.text.length)}`, `Conversation holds about ${Math.round(rawHistoryTokens / 1000)}k tokens; get_token_budget took ${turns.length ? fmtMs(turns[turns.length - 1].getTokenBudgetMs) : "n/a"} before the last turn.`);
}

export async function runPerformance(ctx) {
  const { card, raw, opts } = ctx;
  const out = (raw.C = {});
  let g = null;
  try {
    g = await startGroup(ctx, "C");
    out.rssStartMb = (g.server.rssKb() ?? 0) / 1024;

    await firstDeltaOverhead(g, out, card);

    const chunks = stressChunks(5000);
    const burst = await bigStream(g, "C2", chunks, 50);
    const paced = await bigStream(g, "C2p", chunks, 1);
    out.C2 = { burst, paced };
    const integrity = (b) => `stream identical: ${b.streamIdentical} (${b.deltaEvents} delta events, ${b.streamedBytes}/${b.sentBytes} bytes${b.firstStreamDiffAtChar >= 0 ? `, first difference at char ${b.firstStreamDiffAtChar}` : ""}); stored identical: ${b.storedIdentical}; system:lagged signals: ${b.laggedSignals} (skipped ${b.laggedSkipped} events)`;
    card.check("C2", "5,000-chunk stream: nothing lost or reordered", "must", "byte-identical to what the gateway sent", burst.streamIdentical && burst.storedIdentical, `live stream identical: ${burst.streamIdentical}; stored identical: ${burst.storedIdentical}`, `Burst (gateway wrote 5,000 chunks in ${fmtMs(burst.gatewayWriteMs)}): ${integrity(burst)}. Paced variant (one chunk per event-loop turn, written in ${fmtMs(paced.gatewayWriteMs)}): ${integrity(paced)}.`);
    card.check("C3", "5,000-chunk stream: throughput to the client", "scored", ">= 2,000 chunks/s", burst.chunksPerSec !== null && burst.chunksPerSec >= 2000, burst.chunksPerSec === null ? "no deltas received" : `${burst.chunksPerSec} chunks/s`, `5,000 gateway chunks reached the client as ${burst.deltaEvents} delta events over ${fmtMs(burst.spanMs)} (gateway first write -> last delta at the client); run wall time ${fmtS(burst.wallMs)}. Paced variant: ${paced.chunksPerSec} chunks/s.`);

    const sample = g.client.events.find((e) => e.event === "run:done")?.payload.conversationId;
    await readLatency(g, out, card, sample);
    out.rssAfterSmallMb = (g.server.rssKb() ?? 0) / 1024;

    await largeHistory(g, out, card, opts);
    out.rssEndMb = (g.server.rssKb() ?? 0) / 1024;
    out.lagged = g.client.lagged;

    const orig = ctx.binaryOrig ?? ctx.binary;
    const bin = fs.statSync(orig).size;
    const dist = dirSize(ctx.distDir);
    const otherProfile = orig.includes(`${path.sep}debug${path.sep}`) ? orig.replace(`${path.sep}debug${path.sep}`, `${path.sep}release${path.sep}`) : null;
    const otherSize = otherProfile && fs.existsSync(otherProfile) ? fs.statSync(otherProfile).size : null;
    const dbFiles = fs.readdirSync(g.dataDir).filter((f) => f.startsWith("bench.db")).map((f) => `${f} ${fmtBytes(fs.statSync(path.join(g.dataDir, f)).size)}`);
    out.sizes = { binaryBytes: bin, distBytes: dist.total, distFiles: dist.files, otherProfileBinaryBytes: otherSize, dbFiles };
    card.info("C9", "Server RSS before / after", `${out.rssStartMb.toFixed(1)} MB at start, ${out.rssAfterSmallMb.toFixed(1)} MB after C1-C4, ${out.rssEndMb.toFixed(1)} MB after the large-history test`, `Database files at the end: ${dbFiles.join(", ")}.`);
    card.info("C10", "Binary and dist/ size", `server binary (${ctx.profile}) ${fmtBytes(bin)}; dist/ ${fmtBytes(dist.total)} in ${dist.files} files`, otherSize ? `An existing release binary at target/release/server is ${fmtBytes(otherSize)} (not rebuilt by this run).` : "");
  } catch (err) {
    out.error = String(err?.stack ?? err);
    for (const [id, kind] of [["C1", "scored"], ["C2", "must"], ["C3", "scored"], ["C4", "scored"], ["C5", "scored"], ["C6", "scored"], ["C7", "scored"], ["C8", "scored"]]) {
      if (!card.has(id)) card.skip(id, `Check ${id}`, kind, "see docs/benchmark.md@34ff896", `group C aborted: ${String(err?.message ?? err).slice(0, 160)}`);
    }
  } finally {
    if (g) await g.stop();
  }
}
