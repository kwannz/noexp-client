// GC-01: a group round through the real HTTP server, its SSE stream and SQLite, against a
// loopback Responses peer whose directory lists two models.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { build } from "vite";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";

const LUNA = "gpt-6-luna";

test("members answer over HTTP with their own models and the round result arrives on the event stream", { timeout: 600_000 }, async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-group-chat-"));
  const gateway = await createGateway({ models: [BENCH_MODEL, LUNA] });
  let server, client;
  try {
    const distDir = path.join(dir, "dist");
    await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
    server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port });
    client = await connect(server, gateway.baseUrl);
    const conversation = await client.command("create_conversation", { title: "Group acceptance", activeModel: BENCH_MODEL });
    gateway.state.captureText = true;
    gateway.on("group", { chunks: ["Member reply"] });

    const refused = await client.command("send_group_message", { req: { conversationId: conversation.id, content: "[[group]] hi", mode: { mode: "round_robin" } } }).then(() => null, (err) => err);
    assert.ok(refused, "an empty group is refused");

    const bots = [
      { id: "t", name: "Terra", modelId: BENCH_MODEL, role: null, reasoningEffort: "default" },
      { id: "l", name: "Luna", modelId: LUNA, role: "verifier", reasoningEffort: "low" },
    ];
    await client.command("sync_gateway_models");
    const saved = await client.command("save_group_bots", { conversationId: conversation.id, bots });
    assert.deepEqual(saved.map((bot) => [bot.id, bot.modelId, bot.role]), [["t", BENCH_MODEL, null], ["l", LUNA, "verifier"]]);

    const before = gateway.chatRequests().length;
    const started = await client.command("send_group_message", { req: { conversationId: conversation.id, content: "[[group]] compare", mode: { mode: "round_robin" } } });
    const round = await client.waitFor((ev) => ev.event === "group:round" && ev.payload.roundId === started.roundId, 60_000);
    assert.ok(round, "group:round arrives over SSE");
    assert.equal(round.payload.stop.kind, "finished");
    assert.deepEqual(round.payload.turns.map((turn) => [turn.botId, turn.end.kind]), [["t", "completed"], ["l", "completed"]]);
    const sent = gateway.chatRequests().slice(before);
    assert.deepEqual(sent.map((rec) => rec.model), [BENCH_MODEL, LUNA]);
    assert.ok(sent.every((rec) => rec.toolNames.length > 0 && !rec.toolNames.includes("delegate")), "members get tools but never delegate");
    for (const turn of round.payload.turns) {
      assert.ok(client.events.some((ev) => ev.event === "run:done" && ev.payload.runId === turn.runId), `run:done for ${turn.botId}`);
    }

    const tree = await client.command("get_conversation_tree", { conversationId: conversation.id });
    const replies = tree.activePath.filter((node) => node.botId);
    assert.deepEqual(replies.map((node) => [node.botId, node.model]), [["t", BENCH_MODEL], ["l", LUNA]]);
    assert.equal(replies[0].content, "Member reply");
    // Luna's newest input is Terra's reply, quoted as an untrusted reference rather than its own turn.
    const luna = sent[1];
    assert.match(luna.systemText, /You are Luna \(gpt-6-luna\)/);
    assert.match(luna.allText, /<untrusted_history kind="group_member">\n\[Terra\]: Member reply/);
    assert.ok(luna.lastUserPreview.startsWith("<untrusted_history"), luna.lastUserPreview);
    assert.ok(!luna.messagesDigest.some((entry) => entry.startsWith("assistant:")), "Luna has no replies of its own yet");
    assert.equal(tree.activePath.find((node) => node.id === started.userMessageId)?.content, "[[group]] compare");
  } finally {
    client?.close();
    server?.stop();
    await gateway.close();
    await rm(dir, { recursive: true, force: true });
  }
});
