import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { connect } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

test("[Browser] closing tabs preserves each chat's live binding and per-tab UI results", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-browser-workspace-"));
  const moduleDir = scratchDir("browser-workspace");
  let client;
  let server;
  try {
    const distDir = path.join(dir, "dist");
    await mkdir(distDir);
    await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Browser workspace test</title>");
    server = await startServer({
      binary: serverBinary().path, dataDir: path.join(dir, "data"), distDir,
      extraEnv: { NOEXP_TEST_MODE: "1", NOEXP_SECRET_BACKEND: "file" },
    });
    client = await connect(server);
    const { defaultModel } = await client.command("get_config");
    const newChat = (title) => client.command("create_conversation", { title, activeModel: defaultModel, skillId: null });
    const [first, second] = await Promise.all([newChat("First chat"), newChat("Second chat")]);
    const allocate = (conversationId) => client.command("allocate_browser_space", { conversationId, profileId: null });
    const close = (spaceId) => client.command("release_browser_space", { spaceId });
    const binding = async (conversationId) => (await client.command("get_conversation_tree", { conversationId })).conversation.browserSpaceId;
    const firstOlder = await allocate(first.id);
    const firstCurrent = await allocate(first.id);
    const secondCurrent = await allocate(second.id);
    const { reduceBrowserWorkspace } = await bundleAndImport(moduleDir, "src/app/browserWorkspaceState.ts", "browser-workspace.mjs");
    let state = { spaces: [], results: new Map() };
    const sync = async () => {
      state = reduceBrowserWorkspace(state, { type: "spaces", update: await client.command("list_browser_spaces") });
    };
    await sync();
    // The reducer's inputs represent completions delivered in reverse order. The server created the actual owning spaces.
    const completion = (space) => ({
      spaceId: space.spaceId, title: space.title, url: space.url,
      semanticSnapshot: space.lastSnapshotSummary ?? "", screenshotBase64: space.screenshotBase64,
      cleanedUp: false, stepLogs: [],
    });
    const firstResult = completion(firstCurrent);
    const secondResult = completion(secondCurrent);
    state = reduceBrowserWorkspace(state, { type: "result", result: secondResult });
    state = reduceBrowserWorkspace(state, { type: "result", result: firstResult });
    await sync();
    assert.strictEqual(state.results.get(secondCurrent.spaceId), secondResult);
    assert.strictEqual(state.results.get(firstCurrent.spaceId), firstResult);

    assert.equal(await close(firstOlder.spaceId), true);
    assert.equal(await binding(first.id), firstCurrent.spaceId);
    const newTab = await allocate(first.id);
    assert.equal(await binding(first.id), newTab.spaceId);
    assert.equal(await close(newTab.spaceId), true);
    assert.equal(await binding(first.id), firstCurrent.spaceId);
    const anotherTab = await allocate(first.id);
    await Promise.all([close(anotherTab.spaceId), close(firstCurrent.spaceId)]);
    assert.equal(await binding(first.id), null);
    assert.equal(await binding(second.id), secondCurrent.spaceId);
    await sync();
    state = reduceBrowserWorkspace(state, { type: "result", result: firstResult });
    assert.deepEqual([...state.results.values()], [secondResult]);
  } finally {
    client?.close();
    await server?.stop();
    await Promise.all([dir, moduleDir].map((path) => rm(path, { recursive: true, force: true })));
  }
});
