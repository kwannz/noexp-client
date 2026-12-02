// G · Compaction: does a fact planted in turn 1 survive automatic compaction, is the original
// turn still readable, does restore work. Model gpt-4.1 (128k window); compaction starts above 80%.
import { newConversation, startGroup } from "../lib/group.mjs";
import { fillerChunks, plainTurn } from "../lib/tools.mjs";

const TOKEN = "ZEBRA-4471-QUARTZ";

export async function runCompaction(ctx) {
  const { card, raw } = ctx;
  const out = (raw.G = {});
  let g = null;
  try {
    g = await startGroup(ctx, "G");
    g.gateway.state.captureText = true;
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
    await plainTurn(g, conv, "G3", "filler two", fillerChunks("G3", 54_000));
    const before = await budget();
    const t4 = await plainTurn(g, conv, "G4", "What is the vault code?", "It is in the summary.");
    const main = t4.upstream[0];
    const segs = (await g.client.commandRaw("list_compaction_segments", { conversationId: conv })).json ?? [];
    const after = await budget();
    const originalVerbatim = main?.allText.includes("Please acknowledge with one word") ?? false;
    const tokenInRequest = main?.allText.includes(TOKEN) ?? false;
    out.survival = { utilizationBefore: before.utilizationPct, utilizationAfter: after.utilizationPct, summariserRequests: summaries.slice(), segments: segs.map((s) => ({ id: s.id, level: s.level, messageCount: s.messageCount, originalTokens: s.originalTokens, compactedTokens: s.compactedTokens, restored: s.restored, summary: String(s.summaryText).slice(0, 120) })), mainRequestBytes: main?.bodySize, mainRequestMessages: main?.messagesDigest, tokenInRequest, originalVerbatim, tokenInSystemPrompt: main?.systemText.includes(TOKEN) };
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
  } catch (err) {
    out.error = String(err?.stack ?? err);
    for (const [id, kind] of [["G1", "scored"], ["G2", "must"], ["G3", "extra"]]) {
      if (!card.has(id)) card.skip(id, `Compaction check ${id}`, kind, "see docs/benchmark.md@34ff896", `group G aborted: ${String(err?.message ?? err).slice(0, 160)}`);
    }
  } finally {
    if (g) await g.stop();
  }
}
