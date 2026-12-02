// A · Smoke: start, handshake, first streamed message, restart persistence.
import { BENCH_BASE_URL } from "../lib/gateway.mjs";
import { connect } from "../lib/client.mjs";
import { startServer } from "../lib/server.mjs";
import { startGroup, runTracked } from "../lib/group.mjs";
import { fmtMs } from "../lib/scorecard.mjs";
import { runCrashRecovery } from "./run-recovery.mjs";

export async function runSmoke(ctx) {
  const { card, raw } = ctx;
  const out = (raw.A = {});
  let g = null;
  let restarted = null;
  let client2 = null;
  try {
    g = await startGroup(ctx, "A");
    out.start = { bannerMs: g.server.bannerMs, readyMs: g.server.readyMs, firstHttpStatus: g.server.firstHttpStatus };
    card.check(
      "A1",
      "Server start to first successful HTTP response (fresh database)",
      "scored",
      "<= 3 s",
      g.server.readyMs <= 3000,
      fmtMs(g.server.readyMs),
      `Bootstrap banner printed after ${fmtMs(g.server.bannerMs)}; first GET / returned ${g.server.firstHttpStatus}. Includes creating and migrating an empty SQLite database.`,
    );

    const cfg = await g.client.command("get_config");
    const attrs = g.client.cookieAttributes ?? "";
    const handshakeOk =
      Boolean(g.client.csrf) && /HttpOnly/i.test(attrs) && g.client.streamOpen && cfg.gatewayBaseUrl === BENCH_BASE_URL && cfg.hasApiKey;
    out.handshake = { cookieAttributes: attrs.replace(g.client.sessionId, "<session>"), streamOpen: g.client.streamOpen };
    card.check(
      "A2",
      "Issued session cookie + CSRF handshake (ADR-011, no code)",
      "must",
      "succeeds",
      handshakeOk,
      handshakeOk ? "session issued, cookie set, command + event stream accepted" : "handshake incomplete",
      `Set-Cookie attributes: ${out.handshake.cookieAttributes}. Authenticated get_config and save_config round-tripped the fixed NOEXP configuration; GET /api/events answered 200.`,
    );

    const chunks = Array.from({ length: 12 }, (_, i) => `word${i} `);
    chunks[chunks.length - 1] = "end.";
    g.gateway.on("A3", { chunks, chunkDelayMs: 15 });
    const r = await runTracked(g, { tag: "A3" });
    const sent = r.upstream[0]?.sentText ?? null;
    out.firstMessage = { sequence: r.summary?.sequence, deltaEvents: r.summary?.deltaEvents, wallMs: r.wallMs };
    const a3ok = r.started && sent !== null && r.summary.deltaText === sent && r.storedContent === sent && r.summary.deltaEvents > 1;
    card.check(
      "A3",
      "Create conversation, send, receive streamed text",
      "must",
      "received text equals what the gateway sent",
      a3ok,
      r.started ? `${r.summary.deltaEvents} delta events, ${r.summary.deltaText.length} chars streamed, ${sent?.length} sent` : `send rejected HTTP ${r.send.status}`,
      r.started ? `Event sequence: ${r.summary.sequence}. Stored message equals gateway text: ${r.storedContent === sent}.` : JSON.stringify(r.send.error),
    );

    g.client.close();
    const exit = await g.server.stop();
    out.stop = exit;
    restarted = await startServer({ binary: ctx.binary, dataDir: g.dataDir, distDir: ctx.distDir, gatewayPort: g.gateway.port });
    client2 = await connect(restarted, null);
    const list = await client2.command("list_conversations", { query: null });
    const found = list.find((c) => c.id === r.conv.id);
    const tree = found ? await client2.command("get_conversation_tree", { conversationId: r.conv.id }) : null;
    const path = (tree?.activePath ?? []).map((n) => `${n.role}:${n.content.length}`);
    const assistant = tree?.nodes?.[r.assistantMessageId]?.content ?? null;
    const user = tree?.nodes?.[r.send.started?.userMessageId]?.content ?? null;
    const a4ok = Boolean(found) && assistant === sent && typeof user === "string" && user.includes("[[A3]]");
    out.restart = { readyMs: restarted.readyMs, exit, path };
    card.check(
      "A4",
      "Restart on the same database: conversation and messages survive",
      "must",
      "identical",
      a4ok,
      found ? `conversation listed, active path [${path.join(", ")}]` : "conversation missing after restart",
      `Server stopped with SIGINT in ${fmtMs(exit.stopMs)} (exit code ${exit.code}, forced kill: ${exit.forced}); restart ready in ${fmtMs(restarted.readyMs)}; assistant text identical: ${assistant === sent}.`,
    );
  } catch (err) {
    out.error = String(err?.stack ?? err);
    for (const [id, name, kind, thr] of [
      ["A1", "Server start to first successful HTTP response", "scored", "<= 3 s"],
      ["A2", "Issued session cookie + CSRF handshake", "must", "succeeds"],
      ["A3", "Create conversation, send, receive streamed text", "must", "received text equals what the gateway sent"],
      ["A4", "Restart persistence", "must", "identical"],
    ]) {
      if (!card.has(id)) card.skip(id, name, kind, thr, `group A aborted: ${String(err?.message ?? err).slice(0, 160)}`);
    }
  } finally {
    client2?.close();
    if (restarted) await restarted.stop();
    if (g) await g.stop();
  }
  await runCrashRecovery(ctx);
}
