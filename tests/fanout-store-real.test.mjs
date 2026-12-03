// UX-01: the fanout store against the real server, real SQLite and real Git comparisons.
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { makeWorkspace } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

test("[UX-01] the fanout store refuses a merge or discard while another one is still running", async (t) => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-fanout-store-"));
  const bundleDir = scratchDir("fanout-store");
  const originalFetch = globalThis.fetch;
  const gateway = await createGateway();
  let server, client;
  try {
    const distDir = path.join(dir, "dist");
    await mkdir(distDir);
    await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Fanout store test</title>");
    server = await startServer({ binary: serverBinary().path, dataDir: path.join(dir, "app"), distDir, gatewayPort: gateway.port });
    client = await connect(server, gateway.baseUrl);
    // Node supplies the origin and cookie that the web shell's browser supplies automatically. A held
    // command waits here, before it reaches the server, until the test releases it.
    const sent = [];
    let hold = null;
    globalThis.fetch = async (input, init) => {
      const cmd = init?.body ? JSON.parse(init.body).cmd : null;
      if (cmd) sent.push(cmd);
      if (hold && cmd === hold.cmd) {
        hold.reached();
        await hold.gate;
      }
      return originalFetch(new URL(input, server.baseUrl), { ...init, headers: { ...init.headers, origin: server.baseUrl, cookie: client.cookie } });
    };
    const holdNext = (cmd) => {
      let release, reached;
      const arrived = new Promise((resolve) => { reached = resolve; });
      hold = { cmd, reached, gate: new Promise((resolve) => { release = resolve; }) };
      return { arrived, release: () => { hold = null; release(); } };
    };
    const { useFanoutStore } = await bundleHarness(bundleDir, "fanout-store", [
      'export { useFanoutStore } from "@/features/fanout/store";',
    ], { liveZustand: true });
    gateway.on("ux01-fanout-store", { chunks: ["Candidate reply."] });
    const comparison = async (title) => {
      const task = await client.command("create_conversation", { title, activeModel: BENCH_MODEL, skillId: null });
      await client.command("bind_workspace", { conversationId: task.id, workspaceRoot: makeWorkspace(dir, title.replaceAll(" ", "-"), { "notes.txt": "fixture\n" }) });
      const session = await client.command("start_prompt_fanout", { conversationId: task.id, prompt: "[[ux01-fanout-store]] compare", targets: [BENCH_MODEL, BENCH_MODEL] });
      assert.ok(session.branches.every((branch) => branch.status === "completed"), "Both real agents finish");
      await useFanoutStore.getState().loadForConversation(task.id);
      assert.equal(useFanoutStore.getState().session?.sessionId, session.sessionId, "The store shows the task's comparison");
      return { task, session };
    };
    const serverView = (task) => client.command("get_fanout_session", { conversationId: task.id, sessionId: null });

    await t.test("a discard asked for while a merge runs is refused and never reaches the server", async () => {
      const { task, session } = await comparison("Merge first");
      const branchId = useFanoutStore.getState().selectedBranchId;
      const held = holdNext("merge_fanout_branch");
      const merging = useFanoutStore.getState().mergeSelected(branchId);
      await held.arrived;
      assert.equal(useFanoutStore.getState().mutating, true);
      const before = sent.length;
      assert.equal(await useFanoutStore.getState().discardSession(), null, "The discard is refused");
      assert.equal(sent.slice(before).includes("discard_fanout"), false, "The refused discard is not sent");
      held.release();
      const merged = await merging;
      assert.equal(merged?.sessionId, session.sessionId);
      assert.equal(useFanoutStore.getState().mutating, false);
      assert.equal(useFanoutStore.getState().error, null);
      const after = await serverView(task);
      assert.notEqual(after?.status, "discarded", "The server never discarded the comparison");
      assert.equal(after?.mergeOutcome?.status, merged.mergeOutcome?.status, "The server keeps the merge's own result");
    });

    await t.test("a merge asked for while a discard runs is refused and never reaches the server", async () => {
      const { task } = await comparison("Discard first");
      const branchId = useFanoutStore.getState().selectedBranchId;
      const held = holdNext("discard_fanout");
      const discarding = useFanoutStore.getState().discardSession();
      await held.arrived;
      const before = sent.length;
      assert.equal(await useFanoutStore.getState().mergeSelected(branchId), null, "The merge is refused");
      assert.equal(sent.slice(before).includes("merge_fanout_branch"), false, "The refused merge is not sent");
      held.release();
      assert.equal((await discarding)?.status, "discarded");
      assert.equal(useFanoutStore.getState().outcome, "discarded");
      const after = await serverView(task);
      assert.ok(!after || after.status === "discarded", "The server discarded the comparison");
      assert.equal(after?.mergeOutcome ?? null, null, "Nothing was merged");
    });
  } finally {
    globalThis.fetch = originalFetch;
    client?.close();
    await server?.stop();
    await gateway.close();
    await rm(bundleDir, { recursive: true, force: true });
    await rm(dir, { recursive: true, force: true });
  }
});
