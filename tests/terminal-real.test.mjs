import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { connect } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { makeWorkspace } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";

test("[Terminal] separate chats run simultaneous commands and stop their own process, including while approval is pending", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-terminal-"));
  const bundleDir = await mkdtemp(path.resolve(".test-cache-terminal-scope-"));
  const originalFetch = globalThis.fetch;
  let server, client, unsubscribe;
  try {
    const distDir = path.join(dir, "dist");
    await mkdir(distDir);
    await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Terminal scope test</title>");
    server = await startServer({
      binary: serverBinary().path, dataDir: path.join(dir, "app"), distDir,
      extraEnv: { NOEXP_TEST_MODE: "1", NOEXP_SECRET_BACKEND: "file" },
    });
    client = await connect(server);
    // Node supplies the origin and cookie that the web shell's browser supplies automatically.
    globalThis.fetch = (input, init) => originalFetch(new URL(input, server.baseUrl), {
      ...init, headers: { ...init.headers, origin: server.baseUrl, cookie: client.cookie },
    });
    const { useTerminalStore, TerminalPane, I18nProvider } = await bundleHarness(bundleDir, "terminal", [
      'export { useTerminalStore } from "@/features/terminal/store";',
      'export { TerminalPane } from "@/features/terminal/TerminalPane";',
      'export { I18nProvider } from "@/core/i18n";',
    ], { liveZustand: true });
    const cwd = makeWorkspace(dir, "workspace", { "note.txt": "Terminal fixture\n" });
    const { defaultModel } = await client.command("get_config");
    const newChat = (title) => client.command("create_conversation", { title, activeModel: defaultModel, skillId: null });
    const [a, b] = await Promise.all([newChat("Terminal A"), newChat("Terminal B")]);
    await Promise.all([a, b].map(({ id }) => client.command("set_conversation_permission", { conversationId: id, mode: "collaborate" })));
    await Promise.all([a, b].map(({ id }) => client.command("bind_workspace", { conversationId: id, workspaceRoot: cwd })));
    const store = useTerminalStore.getState();
    unsubscribe = await store.subscribeStream();
    const waitForAsk = async (conversationId, command, afterRequestId) => {
      const request = await client.waitFor((event) => event.event === "ask:required" &&
        event.payload.conversationId === conversationId && event.payload.requestId !== afterRequestId && event.payload.actionsPreview.includes(`Run command: ${command}`), 5000);
      assert.ok(request, "Collaborate must ask once before executing the test command");
      return request.payload.requestId;
    };
    const approve = async (conversationId, command, afterRequestId) => {
      const requestId = await waitForAsk(conversationId, command, afterRequestId);
      await client.command("resolve_ask", { requestId, approved: true, decision: { decision: "approve_once" }, note: null });
    };
    const render = (conversationId) => renderToStaticMarkup(React.createElement(I18nProvider, null,
      React.createElement(TerminalPane, { conversationId, cwd })));

    const aCommand = "printf a-ready; exec sleep 8";
    const aRun = store.runCommand({ conversationId: a.id, cwd, command: aCommand, timeoutSecs: 12 });
    await approve(a.id, aCommand);
    const output = await client.waitFor((event) => event.event === "terminal:stream_chunk" &&
      event.payload.conversationId === a.id && event.payload.chunk.includes("a-ready"), 5000);
    assert.ok(output, "The child process must produce output before testing concurrent execution");
    assert.match(render(a.id), /terminal-stop-button/);
    assert.doesNotMatch(render(b.id), /terminal-stop-button|a-ready/);
    assert.doesNotMatch(render(null), /a-ready/);

    const bCommand = "printf scoped-command-b";
    const bRun = store.runCommand({ conversationId: b.id, cwd, command: bCommand, timeoutSecs: 5 });
    await approve(b.id, bCommand);
    assert.equal((await bRun)?.stdout, "scoped-command-b");
    const started = performance.now();
    assert.equal(await store.cancelActive(output.payload.execId), true);
    await aRun;
    assert.ok(performance.now() - started < 1000, "The active command must stop in under one second");
    const cancelled = useTerminalStore.getState().entries.find((entry) => entry.execId === output.payload.execId);
    assert.equal(cancelled.status, "cancelled");
    assert.equal(cancelled.manualControl, undefined);
    assert.doesNotMatch(render(a.id), /terminal-stop-button|scoped-command-b/);
    assert.match(render(b.id), /scoped-command-b/);

    const writeCommand = "printf approved > note.txt";
    const pending = store.runCommand({ conversationId: a.id, cwd, command: writeCommand });
    const requestId = await waitForAsk(a.id, writeCommand);
    const entry = useTerminalStore.getState().entries.find((item) => item.command === writeCommand);
    assert.ok(entry?.manualControl);
    const stopStarted = performance.now();
    const stopped = await store.cancelActive(entry.execId);
    if (!stopped) {
      await client.command("resolve_ask", { requestId, approved: false, decision: { decision: "deny" } });
    }
    await pending;
    assert.equal(stopped, true, "Stop must cancel a real pending terminal approval");
    assert.ok(performance.now() - stopStarted < 1000, "A pending approval must cancel in under one second");
    const resolved = await client.waitFor((ev) => ev.event === "ask:resolved" && ev.payload.requestId === requestId, 2000);
    assert.equal(resolved?.payload.approved, false);
    assert.ok(!(await client.command("list_pending_asks")).some((ask) => ask.requestId === requestId));
    const task = (await client.command("list_background_tasks")).find((item) => item.taskId === `term:${entry.execId}`);
    assert.equal(task?.status, "cancelled");
    assert.equal(task.cancellable, false);
    const stoppedEntry = useTerminalStore.getState().entries.find((item) => item.execId === entry.execId);
    assert.equal(stoppedEntry.status, "cancelled");
    assert.equal(stoppedEntry.manualControl, undefined);
    assert.equal(await readFile(path.join(cwd, "note.txt"), "utf8"), "Terminal fixture\n");

    const retry = store.runCommand({ conversationId: a.id, cwd, command: writeCommand });
    await approve(a.id, writeCommand, requestId);
    assert.equal((await retry)?.exitCode, 0);
    assert.equal(await readFile(path.join(cwd, "note.txt"), "utf8"), "approved");
  } finally {
    unsubscribe?.();
    client?.close();
    await server?.stop();
    globalThis.fetch = originalFetch;
    await Promise.all([dir, bundleDir].map((folder) => rm(folder, { recursive: true, force: true })));
  }
});
