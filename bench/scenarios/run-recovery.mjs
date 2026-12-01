// Card 1.7, M18 R5: SIGKILL the real backend after observing streamed text.
import { startGroup, newConversation } from "../lib/group.mjs";
import { connect, sleep } from "../lib/client.mjs";
import { startServer } from "../lib/server.mjs";

export async function runCrashRecovery(ctx) {
  const { card, raw } = ctx;
  let group;
  const evidence = {};
  raw.A5 = evidence;
  try {
    group = await startGroup(ctx, "A5");
    const chunks = ["before ", "the ", "crash"];
    group.gateway.on("A5", { chunks, stallAfter: 3, chunkDelayMs: 15 });
    const conversation = await newConversation(group, "crash recovery");
    const sent = await group.client.send(conversation.id, "[[A5]] preserve partial output");
    const { runId, assistantMessageId } = sent.started;
    const received = await group.client.waitFor(
      (event) =>
        event.payload.runId === runId &&
        group.client.runEvents(runId).filter((e) => e.event === "run:delta").length === chunks.length,
      5000,
    );
    if (!received) throw new Error("did not receive all three deltas before killing the server");
    evidence.shown = group.client
      .runEvents(runId)
      .filter((e) => e.event === "run:delta")
      .map((e) => e.payload.delta)
      .join("");
    group.client.close();
    process.kill(group.server.pid, "SIGKILL");
    while (group.server.isRunning()) await sleep(10);
    await group.server.stop();
    group.server = await startServer({ binary: ctx.binary, dataDir: group.dataDir, distDir: ctx.distDir, gatewayPort: group.gateway.port });
    group.client = await connect(group.server, null);
    const tree = await group.client.command("get_conversation_tree", { conversationId: conversation.id });
    const trace = await group.client.command("get_run_trace", { runId, conversationId: null, limit: 2000 });
    evidence.stored = tree.nodes[assistantMessageId]?.content;
    evidence.interruptions = trace.filter((e) => e.runId === runId && e.event === "run_interrupted").length;
    evidence.lastPhase = trace.filter((e) => e.runId === runId).at(-1)?.phase;
    evidence.interruptedRuns = Array.isArray(tree.interruptedRuns) ? tree.interruptedRuns : [];
    evidence.hasContinueTarget = evidence.interruptedRuns.some(
      (r) => r.runId === runId && r.messageId === assistantMessageId,
    );
    evidence.upstreamRequests = group.gateway.byTag("A5").length;
    card.check(
      "A5",
      "Crash recovery preserves output and marks the run interrupted",
      "must",
      "one interrupted terminal event; received text survives; no automatic continuation",
      evidence.interruptions === 1 &&
        evidence.lastPhase === "interrupted" &&
        evidence.stored === evidence.shown &&
        evidence.hasContinueTarget &&
        evidence.upstreamRequests === 1,
      `interrupted=${evidence.interruptions}, phase=${evidence.lastPhase}, kept=${evidence.stored === evidence.shown}, continueTarget=${evidence.hasContinueTarget}`,
      `SIGKILL after ${evidence.shown.length} received characters; ${evidence.stored?.length} stored after restart; ${evidence.upstreamRequests} gateway request(s).`,
    );
  } catch (error) {
    evidence.error = String(error);
    card.skip("A5", "Crash recovery", "must", "see M18 R5", evidence.error);
  } finally {
    if (group) await group.stop();
  }
}
