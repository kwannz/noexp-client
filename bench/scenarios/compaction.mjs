// 职责：验证会话自动压缩、压缩后原始消息可读性、段落恢复、工具循环内压缩与上下文溢出重试（G1–G5）。
// 边界与依赖：归属 `bench/scenarios`，通过真实 `server`、`pi` 运行时与回环网关驱动黑盒场景。
// 核心不变量/约束：首轮植入事实在自动压缩后仍可达，且原始消息树保持完整可读。
// G · Compaction: does a fact planted in turn 1 survive automatic compaction, is the original
// turn still readable, does restore work, does a run compact inside its tool loop, and does an
// overflow reported by the gateway compact once and retry once (ADR-018, CTX-BENCH-01).
// Model gpt-6.1-terra, published window 1,050,000 tokens. The default reserve (max(16,384, 15%))
// would compact only above 892,500 tokens, so the group sets the per-model reserve of the
// Settings page to compact above COMPACT_ABOVE tokens; the product's own trigger decides when.
import { newConversation, startGroup } from "../lib/group.mjs";
import { APPROVE_ONCE, bindWorkspace, compactAbove, compactionEvents, fillerChunks, makeWorkspace, plainTurn, toolTurn, waitCompactionEnd } from "../lib/tools.mjs";

const TOKEN = "ZEBRA-4471-QUARTZ";
// Two 54,000-token filler turns pass it; one, or two 25,000-token turns, stay below it.
const COMPACT_ABOVE = 80_000;
const SUMMARY_MARKER = "COMPACTED CONTEXT SUMMARY";

export async function runCompaction(ctx) {
  const { card, raw } = ctx;
  const out = (raw.G = {});
  let g = null;
  try {
    g = await startGroup(ctx, "G");
    g.gateway.state.captureText = true;
    await compactAbove(g, COMPACT_ABOVE);
    const summaries = [];
    // The fake summariser repeats the planted token only if the request it was given contains it.
    g.gateway.setDefault((rec) => {
      const saw = rec.allText.includes(TOKEN);
      summaries.push({ bodyBytes: rec.bodySize, sawToken: saw, stream: rec.stream });
      return { chunks: [saw ? `## Goal\n- The user stated that the vault code is ${TOKEN}; the remaining turns were filler text.` : "## Goal\n- Filler text only.\n\n## Original Request\n- Filler."] };
    });
    const conv = (await newConversation(g, "compaction")).id;
    const budget = async () => (await g.client.commandRaw("get_token_budget", { conversationId: conv })).json ?? {};
    await plainTurn(g, conv, "G1", `The vault code is ${TOKEN}. Please acknowledge with one word.`, "Acknowledged.");
    await plainTurn(g, conv, "G2", "filler one", fillerChunks("G2", 54_000));
    const fromEvent = g.client.events.length;
    await plainTurn(g, conv, "G3", "filler two", fillerChunks("G3", 54_000));
    const before = await budget();
    // Past the threshold the check after the run compacts in the background; let it finish so
    // the next send does not race it.
    const postRun = await waitCompactionEnd(g, conv, fromEvent);
    const t4 = await plainTurn(g, conv, "G4", "What is the vault code?", "It is in the summary.");
    const main = t4.upstream[0];
    const segs = (await g.client.commandRaw("list_compaction_segments", { conversationId: conv })).json ?? [];
    const after = await budget();
    const originalVerbatim = main?.allText.includes("Please acknowledge with one word") ?? false;
    const tokenInRequest = main?.allText.includes(TOKEN) ?? false;
    out.survival = { compactAbove: COMPACT_ABOVE, postRunCompaction: postRun?.payload ?? null, utilizationBefore: before.utilizationPct, utilizationAfter: after.utilizationPct, summariserRequests: summaries.slice(), segments: segs.map((s) => ({ id: s.id, level: s.level, messageCount: s.messageCount, originalTokens: s.originalTokens, compactedTokens: s.compactedTokens, restored: s.restored, summary: String(s.summaryText).slice(0, 120) })), mainRequestBytes: main?.bodySize, mainRequestMessages: main?.messagesDigest, tokenInRequest, originalVerbatim, tokenInSystemPrompt: main?.systemText.includes(TOKEN) };
    if (!segs.length) {
      card.skip("G1", "Fact planted in turn 1 still reaches the gateway after compaction", "scored", "the next request still carries the fact", `no compaction happened (utilisation ${before.utilizationPct}% before the send)`);
    } else {
      card.check("G1", "Fact planted in turn 1 still reaches the gateway after compaction", "scored", "the next request still carries the fact (summary or recalled memory)", tokenInRequest, `token in the next request: ${tokenInRequest} (original turn sent verbatim: ${originalVerbatim}; summariser was shown the token: ${summaries[0]?.sawToken})`, `Utilisation ${before.utilizationPct}% -> ${after.utilizationPct}%. Summariser request: ${summaries[0]?.bodyBytes} bytes. Segment: ${JSON.stringify(out.survival.segments[0]).slice(0, 260)}. Next request messages (role:chars): ${JSON.stringify(main?.messagesDigest)}. The fake summariser echoes the token only when its input contains it, so this measures whether the planted turn was handed to the summariser and whether the summary is forwarded, not summary quality.`);
    }

    const tree = (await g.client.commandRaw("get_conversation_tree", { conversationId: conv })).json ?? {};
    const path = tree.activePath ?? [];
    const readable = path.some((n) => n.role === "user" && n.content.includes(TOKEN) && n.content.includes("Please acknowledge"));
    out.readable = { activePathLength: path.length, readable };
    card.check("G2", "Compacted original turn is still readable in the conversation", "must", "readable", readable, `turn 1 present verbatim in get_conversation_tree: ${readable} (${path.length} messages on the active path)`, "");

    if (segs.length) {
      const res = await g.client.commandRaw("restore_compacted_segment", { conversationId: conv, segmentId: segs[0].id });
      const segs2 = (await g.client.commandRaw("list_compaction_segments", { conversationId: conv })).json ?? [];
      const restoredBudget = await budget();
      const nSumm = summaries.length;
      const t5 = await plainTurn(g, conv, "G5", "One more short question.", "Short answer.");
      const main5 = t5.upstream[0];
      const segs3 = (await g.client.commandRaw("list_compaction_segments", { conversationId: conv })).json ?? [];
      out.restore = { status: res.status, body: res.text.slice(0, 160), restoredFlag: segs2.find((s) => s.id === segs[0].id)?.restored ?? null, utilizationAfterRestore: restoredBudget.utilizationPct, activeCompactionsAfterRestore: restoredBudget.activeCompactionsCount, nextSend: { terminal: t5.summary?.terminalDescription, error: t5.summary?.terminalErrors[0]?.message?.slice(0, 200) ?? null, newSummariserRequests: summaries.length - nSumm, originalVerbatim: main5?.allText.includes("Please acknowledge with one word") ?? null, tokenInRequest: main5?.allText.includes(TOKEN) ?? null, segmentsNow: segs3.map((s) => `${s.level}${s.restored ? "(restored)" : ""}`) } };
      const ok = res.status === 200 && out.restore.restoredFlag === true && restoredBudget.utilizationPct > after.utilizationPct;
      card.add({ id: "G3", name: "Restore a compacted segment", kind: "extra", threshold: "segment marked restored and the original turns count toward the context again", measured: `restore HTTP ${res.status}; restored flag ${out.restore.restoredFlag}; utilisation ${after.utilizationPct}% -> ${restoredBudget.utilizationPct}%`, status: ok ? "PASS" : "FAIL", detail: `Next send after the restore: ${out.restore.nextSend.terminal}${out.restore.nextSend.error ? ` (${out.restore.nextSend.error})` : ""}; new summariser requests: ${out.restore.nextSend.newSummariserRequests}; original turn sent verbatim: ${out.restore.nextSend.originalVerbatim}; token in request: ${out.restore.nextSend.tokenInRequest}; segments now: ${out.restore.nextSend.segmentsNow.join(", ")}.` });
    } else {
      card.skip("G3", "Restore a compacted segment", "extra", "segment marked restored", "no segment existed to restore");
    }

    await inLoopCompaction(ctx, g, out);
    await overflowRetry(ctx, g, out);
  } catch (err) {
    out.error = String(err?.stack ?? err);
    for (const [id, kind] of [["G1", "scored"], ["G2", "must"], ["G3", "extra"], ["G4", "scored"], ["G5", "scored"]]) {
      if (!card.has(id)) card.skip(id, `Compaction check ${id}`, kind, "see docs/benchmark.md@34ff896", `group G aborted: ${String(err?.message ?? err).slice(0, 160)}`);
    }
  } finally {
    if (g) await g.stop();
  }
}

/** What the gateway saw from `first` on: tag, summary or not, status and estimated input. */
function requestsFrom(g, first) {
  return first ? g.gateway.requests.filter((r) => r.index >= first.index && r.stream !== null).map((r) => ({ index: r.index, tag: r.tag, summary: r.summaryRequest, status: r.status, inputTokens: r.estimatedInputTokens, lastUser: r.lastUserPreview })) : [];
}

/** Requests the gateway answered between two tagged requests that were compaction summaries. */
function summariesBetween(g, first, second) {
  return g.gateway.requests.filter((r) => r.summaryRequest && r.index > first.index && (!second || r.index < second.index));
}

// G4: the run's first reply carries a long text and a tool call; with its tool result the context
// passes the threshold, so the run summarises older history before its next request (CTX-TRIG-01,
// pi `shouldCompact` after each tool batch) and keeps its own call and result after the summary.
async function inLoopCompaction(ctx, g, out) {
  const name = "In-loop compaction: a tool batch past the threshold compacts before the run's next request";
  const ws = makeWorkspace(ctx.tmpRoot, "ws-G", { "notes.txt": "GL tool output: the notes file.\n" });
  const conv = (await newConversation(g, "compaction in the tool loop")).id;
  await bindWorkspace(g, conv, ws, "auto");
  await plainTurn(g, conv, "GLf1", "filler one", fillerChunks("GLf1", 25_000));
  await plainTurn(g, conv, "GLf2", "filler two", fillerChunks("GLf2", 25_000));
  const segsBefore = (await g.client.commandRaw("list_compaction_segments", { conversationId: conv })).json ?? [];
  const call = { id: "call_GL_0", name: "read", arguments: JSON.stringify({ path: "notes.txt" }) };
  const t = await toolTurn(g, conv, "GL", [{ name: "read", args: { path: "notes.txt" } }], {
    onApproval: APPROVE_ONCE,
    timeoutMs: 60_000,
    script: (_r, seq) => (seq === 0 ? { chunks: fillerChunks("GLreply", 30_000), yieldEvery: 5, toolCalls: [call] } : { chunks: ["Done after compacting in the loop."] }),
  });
  const [first, second] = t.upstream;
  const between = first ? summariesBetween(g, first, second) : [];
  const segs = (await g.client.commandRaw("list_compaction_segments", { conversationId: conv })).json ?? [];
  const events = compactionEvents(g, conv);
  const inRun = events.filter((e) => e.runId === t.runId);
  const toolOutputKept = (second?.toolMessages ?? []).some((m) => m.id === "call_GL_0" && m.content.includes("GL tool output"));
  const r = {
    compactAbove: COMPACT_ABOVE,
    segmentsBeforeTheRun: segsBefore.length,
    taggedRequests: t.upstream.length,
    firstRequestInputTokens: first?.estimatedInputTokens ?? null,
    summaryRequestsBetween: between.length,
    nextRequestInputTokens: second?.estimatedInputTokens ?? null,
    summaryInNextRequest: second?.allText.includes(SUMMARY_MARKER) ?? false,
    oldestHistoryInNextRequest: second?.allText.includes("GLf1-begin") ?? null,
    toolOutputKept,
    requests: requestsFrom(g, first),
    events: inRun,
    segments: segs.length,
    terminal: t.summary?.terminalDescription ?? null,
    terminalError: t.summary?.terminalErrors[0]?.message?.slice(0, 200) ?? null,
  };
  out.inLoop = r;
  if (!t.started || t.timedOut) {
    ctx.card.skip("G4", name, "scored", "summary request between the run's two requests", `the run did not finish (${t.started ? "timed out" : `send refused: ${JSON.stringify(t.send).slice(0, 160)}`})`);
    return;
  }
  const ok = segsBefore.length === 0 && t.summary.exactlyOneTerminal && t.summary.terminalPhases[0] === "completed"
    && t.upstream.length === 2 && between.length >= 1 && r.summaryInNextRequest && r.oldestHistoryInNextRequest === false && toolOutputKept
    && inRun.some((e) => e.event === "compaction:start" && e.reason === "threshold") && inRun.some((e) => e.event === "compaction:end" && e.outcome === "compacted")
    && segs.length === 1;
  ctx.card.check("G4", name, "scored", "one compaction (one segment), with summary requests between the run's two requests; the next request carries the summary and the run's tool call and result, not the oldest turn; run completes", ok,
    `requests ${r.taggedRequests} (summaries between: ${r.summaryRequestsBetween}); input ${r.firstRequestInputTokens} -> ${r.nextRequestInputTokens} est. tokens; summary sent ${r.summaryInNextRequest}; oldest turn sent ${r.oldestHistoryInNextRequest}; tool result kept ${toolOutputKept}; ${r.terminal}`,
    `Threshold ${COMPACT_ABOVE} tokens via the per-model reserve. Segments before the run: ${r.segmentsBeforeTheRun}, after: ${r.segments}. Compaction events in the run: ${JSON.stringify(inRun)}.${r.terminalError ? ` Terminal error: ${r.terminalError}.` : ""}`);
}

// G5: the gateway refuses the first request as a context overflow (HTTP 400,
// context_length_exceeded). The run reports a non-terminal CTX-019, compacts once and sends the
// request once more (CTX-OVF-01, pi overflow recovery).
async function overflowRetry(ctx, g, out) {
  const name = "Overflow retry: a context-overflow refusal compacts once and retries once";
  const conv = (await newConversation(g, "compaction after an overflow")).id;
  await plainTurn(g, conv, "GOf1", "filler one", fillerChunks("GOf1", 25_000));
  await plainTurn(g, conv, "GOf2", "filler two", fillerChunks("GOf2", 25_000));
  const t = await plainTurn(g, conv, "GO", "Answer after the overflow.", (_r, seq) => (seq === 0
    ? { status: 400, jsonBody: { error: { message: "Your input exceeds the context window of this model. Please adjust your input and try again.", type: "invalid_request_error", code: "context_length_exceeded" } } }
    : { chunks: ["Answered after compaction."] }), { timeoutMs: 60_000 });
  const [first, second, third] = t.upstream;
  const between = first ? summariesBetween(g, first, second) : [];
  const segs = (await g.client.commandRaw("list_compaction_segments", { conversationId: conv })).json ?? [];
  const inRun = compactionEvents(g, conv).filter((e) => e.runId === t.runId);
  const notices = (t.summary?.nonTerminalErrors ?? []).map((e) => e.errorCode);
  const r = {
    taggedRequests: t.upstream.length,
    firstStatus: first?.status ?? null,
    firstInputTokens: first?.estimatedInputTokens ?? null,
    summaryRequestsBetween: between.length,
    retryInputTokens: second?.estimatedInputTokens ?? null,
    summaryInRetry: second?.allText.includes(SUMMARY_MARKER) ?? false,
    oldestHistoryInRetry: second?.allText.includes("GOf1-begin") ?? null,
    nonTerminalCodes: notices,
    requests: requestsFrom(g, first),
    terminalErrors: (t.summary?.terminalErrors ?? []).map((e) => `${e.errorCode}: ${String(e.message).slice(0, 120)}`),
    events: inRun,
    segments: segs.length,
    terminal: t.summary?.terminalDescription ?? null,
  };
  out.overflow = r;
  if (!t.started || t.timedOut) {
    ctx.card.skip("G5", name, "scored", "one compaction, one retry", `the run did not finish (${t.started ? "timed out" : `send refused: ${JSON.stringify(t.send).slice(0, 160)}`})`);
    return;
  }
  const ok = t.summary.exactlyOneTerminal && t.summary.terminalPhases[0] === "completed" && !third
    && r.firstStatus === 400 && between.length >= 1 && r.summaryInRetry && r.oldestHistoryInRetry === false
    && r.retryInputTokens < r.firstInputTokens && notices.filter((c) => c === "CTX-019").length === 1
    && inRun.some((e) => e.event === "compaction:start" && e.reason === "overflow") && inRun.some((e) => e.event === "compaction:end" && e.outcome === "compacted" && e.willRetry === true)
    && segs.length === 1;
  ctx.card.check("G5", name, "scored", "one CTX-019 notice, one compaction (one segment), exactly one retry on the smaller context; run completes", ok,
    `requests ${r.taggedRequests} (first HTTP ${r.firstStatus}, summaries between: ${r.summaryRequestsBetween}); input ${r.firstInputTokens} -> ${r.retryInputTokens} est. tokens; summary sent ${r.summaryInRetry}; oldest turn sent ${r.oldestHistoryInRetry}; notices ${JSON.stringify(notices)}; ${r.terminal}`,
    `Compaction events in the run: ${JSON.stringify(inRun)}. Segments: ${r.segments}.${r.terminalErrors.length ? ` Terminal errors: ${r.terminalErrors.join("; ")}.` : ""}`);
}
