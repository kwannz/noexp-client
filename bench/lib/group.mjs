// A "group" is one fresh temp data directory + one real server process + one fake gateway
// + one authenticated client session.
import path from "node:path";
import { BENCH_MODEL, createGateway } from "./gateway.mjs";
import { startServer } from "./server.mjs";
import { connect, readAssistant, sleep, summariseRun } from "./client.mjs";

export async function startGroup(ctx, name, extraOpts = {}) {
  const dataDir = path.join(ctx.tmpRoot, `data-${name}`);
  const gateway = await createGateway();
  let server = null;
  let client = null;
  try {
    server = await startServer({ binary: ctx.binary, dataDir, distDir: ctx.distDir, ...extraOpts, gatewayPort: gateway.port });
    client = await connect(server, gateway.baseUrl);
  } catch (err) {
    if (server) await server.stop();
    await gateway.close();
    throw err;
  }
  const group = {
    name,
    dataDir,
    gateway,
    server,
    client,
    async stop() {
      group.client.close();
      const exit = await group.server.stop();
      await gateway.close();
      return exit;
    },
  };
  return group;
}

export async function newConversation(g, title, model = BENCH_MODEL) {
  return g.client.command("create_conversation", { title, activeModel: model, skillId: null });
}

/**
 * Sends one tagged message in a fresh conversation and observes the run to its terminal state.
 * `settleMs` keeps listening after the first terminal signal so duplicates are caught.
 */
export async function runTracked(g, { tag, model = BENCH_MODEL, content, timeoutMs = 30_000, settleMs = 500, conversationId = null, parentId = null }) {
  const conv = conversationId ? { id: conversationId } : await newConversation(g, `bench ${tag}`, model);
  const send = await g.client.send(conv.id, content ?? `[[${tag}]] benchmark message`, { model, parentId });
  if (!send.started) return { conv, send, started: false, upstream: g.gateway.byTag(tag) };
  const { runId, assistantMessageId } = send.started;
  const term = await g.client.waitTerminal(runId, timeoutMs);
  await sleep(settleMs);
  const summary = summariseRun(g.client, runId);
  const stored = await readAssistant(g.client, conv.id, assistantMessageId);
  return {
    conv,
    send,
    started: true,
    runId,
    assistantMessageId,
    summary,
    storedContent: stored.content,
    activePath: stored.activePath,
    upstream: g.gateway.byTag(tag),
    wallMs: term ? term.t - send.tSend : null,
    timedOut: !term,
  };
}

/** Gaps between consecutive upstream requests: end of response N to arrival of request N+1. */
export function upstreamGaps(reqs) {
  const gaps = [];
  for (let i = 1; i < reqs.length; i += 1) {
    const prevEnd = reqs[i - 1].tEnd ?? reqs[i - 1].tClientClosed ?? reqs[i - 1].tArrive;
    gaps.push(Math.round(reqs[i].tArrive - prevEnd));
  }
  return gaps;
}

/** "kept" when the stored assistant message still contains what the client was shown last. */
export function textKept(summary, storedContent) {
  const shown = summary.textSinceLastReset;
  if (!shown) return { verdict: "n/a (no text streamed)", kept: null };
  const stored = storedContent ?? "";
  if (stored === shown) return { verdict: "yes (stored == streamed)", kept: true };
  if (stored.includes(shown.trim())) return { verdict: "yes (stored contains streamed)", kept: true };
  return { verdict: `NO (streamed ${shown.length} chars, stored ${stored.length} chars)`, kept: false };
}
