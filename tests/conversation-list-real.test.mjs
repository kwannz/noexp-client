// 职责：验证真实会话搜索与 PE10-ORDER-01 任意乱序回包。
// 边界与依赖：真实 HTTP 服务和产品状态库，仅延迟真实响应交付。
// 核心不变量：过期响应不得覆盖最新查询，真实临时数据隔离。
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";
import test from "node:test";
import fc from "fast-check";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";

test("[GOV-030] every conversation-list refresh keeps the active search and keeps side chats out of the sidebar", async (t) => {
  // Bundles must sit inside the repo so they resolve the project's node_modules.
  const cacheDir = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", ".test-cache");
  await mkdir(cacheDir, { recursive: true });
  const dir = await mkdtemp(path.join(cacheDir, "conversation-list-"));
  const distDir = path.join(dir, "dist");
  await mkdir(distDir);
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Local HTTP shell</title>");
  const server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "app") });
  const realFetch = globalThis.fetch;
  const hadWindow = "window" in globalThis;
  t.after(async () => {
    globalThis.fetch = realFetch;
    if (!hadWindow) delete globalThis.window;
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  });

  // The product HTTP transport runs unchanged against the real server. Node fetch has
  // no cookie jar or page origin, so this shim supplies both. It can also hold one
  // real list response back, to reproduce a slow refresh racing a newer one.
  globalThis.window = {
    location: { href: `${server.baseUrl}/` },
    history: { replaceState() {} },
  };
  let cookie = "";
  let holdNextList = null;
  globalThis.fetch = async (input, init = {}) => {
    const target = new URL(String(input), server.baseUrl);
    const headers = new Headers(init.headers);
    headers.set("origin", target.origin);
    if (cookie) headers.set("cookie", cookie);
    const hold = target.pathname === "/api/command" && JSON.parse(init.body).cmd === "list_conversations" ? holdNextList : null;
    if (hold) holdNextList = null;
    const response = await realFetch(target, { ...init, headers });
    const setCookie = response.headers.get("set-cookie");
    if (setCookie) cookie = setCookie.split(";", 1)[0];
    if (hold) { hold.captured?.(); await hold; }
    return response;
  };

  const ui = await bundleHarness(path.join(dir, "modules"), "conversation-list", [
    'export { ipc } from "@/core/transport";',
    'export { useConversationList } from "@/app/conversationList";',
  ]);
  const list = () => ui.useConversationList.getState();
  const ids = () => list().conversations.map((c) => c.id);

  const alpha = await ui.ipc.createConversation({ title: "Alpha plan" });
  const beta = await ui.ipc.createConversation({ title: "Beta notes" });
  const side = await ui.ipc.forkConversation({ conversationId: alpha.id });
  await ui.ipc.renameConversation(side.id, "Alpha side");
  assert.equal(side.parentConversationId, alpha.id);

  await list().refresh();
  assert.deepEqual(new Set(ids()), new Set([alpha.id, beta.id]), "the unfiltered sidebar holds main chats only");

  // A refresh triggered by anything (run done, rename, workspace action) applies the search box.
  list().setQuery("alpha");
  const result = await list().refresh();
  assert.deepEqual(ids(), [alpha.id], "a side chat that matches the search still stays out of the sidebar");
  assert.equal(result.query, "alpha");
  assert.deepEqual(result.conversations.map((c) => c.id), [alpha.id]);

  // A slow refresh for an older query must not overwrite the newer list.
  list().setQuery("");
  let release;
  holdNextList = new Promise((resolve) => { release = resolve; });
  const stale = list().refresh();
  list().setQuery("beta");
  await list().refresh();
  assert.deepEqual(ids(), [beta.id]);
  release();
  const staleResult = await stale;
  assert.equal(staleResult.query, "", "the caller still learns which query its own result answers");
  assert.deepEqual(ids(), [beta.id], "the late unfiltered response is dropped");

  await fc.assert(fc.asyncProperty(
    fc.array(fc.tuple(fc.constantFrom("alpha", "beta", "absent"), fc.nat()), { minLength: 2, maxLength: 6 }),
    async (requests) => {
      const pending = [];
      for (const [query, order] of requests) {
        let release, captured;
        const arrived = new Promise((resolve) => { captured = resolve; });
        holdNextList = new Promise((resolve) => { release = resolve; });
        holdNextList.captured = captured;
        list().setQuery(query);
        pending.push({ order, release, task: list().refresh() });
        await arrived;
      }
      const query = requests.at(-1)[0];
      for (const entry of pending.toSorted((a, b) => a.order - b.order)) {
        entry.release();
        await entry.task;
      }
      assert.equal(list().listedQuery, query);
      assert.deepEqual(ids(), query === "alpha" ? [alpha.id] : query === "beta" ? [beta.id] : []);
    },
  ), { numRuns: 200 });
  list().setQuery("beta");
  await list().refresh();

  list().patch(beta.id, { title: "Beta renamed", tags: ["urgent"] });
  assert.deepEqual(list().conversations.map((c) => [c.title, c.tags]), [["Beta renamed", ["urgent"]]]);
  list().patch(alpha.id, { title: "Not listed" });
  assert.deepEqual(ids(), [beta.id], "patching a chat outside the current list does not add it");

  // Side chat lookup reads the unfiltered list through the same owner, without touching the sidebar.
  const all = await list().listAll();
  assert.ok(all.some((c) => c.id === side.id && c.parentConversationId === alpha.id));
  assert.deepEqual(ids(), [beta.id]);
});
