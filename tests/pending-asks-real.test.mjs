import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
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

test("[FE-STATE-03] a failed read of the waiting approvals is logged, shown with a retry, and the retry loads the real request", { timeout: 120_000 }, async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-pending-asks-"));
  const bundleDir = await mkdtemp(path.resolve(".test-cache-pending-asks-"));
  const originalFetch = globalThis.fetch;
  const hadWindow = "window" in globalThis;
  let server, client, execution;
  try {
    const distDir = path.join(dir, "dist");
    await mkdir(distDir);
    await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Pending asks test</title>");
    server = await startServer({ binary: serverBinary().path, dataDir: path.join(dir, "app"), distDir });
    client = await connect(server);
    globalThis.window = { location: { href: `${server.baseUrl}/` }, history: { replaceState() {} } };

    // The product transport talks to the real server. Node supplies the origin and cookie a page
    // would; while `refuseReads` is set, list_pending_asks goes out from a foreign origin, and the
    // real server refuses it with its own coded error, as it does for any page it does not serve.
    let refuseReads = false;
    const clientLogs = [];
    globalThis.fetch = async (input, init = {}) => {
      const body = typeof init.body === "string" ? JSON.parse(init.body) : null;
      if (body?.cmd === "report_client_log") clientLogs.push(body.args.entry);
      const origin = refuseReads && body?.cmd === "list_pending_asks" ? "http://elsewhere.invalid" : server.baseUrl;
      return originalFetch(new URL(input, server.baseUrl), {
        ...init, headers: { ...init.headers, origin, cookie: client.cookie },
      });
    };

    const ui = await bundleHarness(bundleDir, "pending-asks", [
      'export { usePendingAsks } from "@/features/ask/store";',
      'export { AskLoadError } from "@/features/ask/AskLoadError";',
    ], { liveZustand: true });
    const render = () => renderToStaticMarkup(React.createElement(ui.AskLoadError));

    // A real request waiting for the user: a terminal command in Collaborate mode asks first.
    const cwd = makeWorkspace(dir, "workspace", { "note.txt": "pending asks\n" });
    const conversation = await client.command("create_conversation", { title: "Pending asks", skillId: null });
    await client.command("set_conversation_permission", { conversationId: conversation.id, mode: "collaborate" });
    await client.command("bind_workspace", { conversationId: conversation.id, workspaceRoot: cwd });
    execution = client.command("execute_terminal_command", {
      req: { execId: "pending-asks", conversationId: conversation.id, command: "printf pending-asks", timeoutSecs: 10 },
    });
    const asked = await client.waitFor((event) => event.event === "ask:required" &&
      event.payload.conversationId === conversation.id, 5000);
    assert.ok(asked, "the command must wait for the user's confirmation");
    const { requestId } = asked.payload;

    // Failure: the read is refused, so the store says so instead of reporting nothing to approve.
    refuseReads = true;
    await ui.usePendingAsks.getState().load();
    const failed = ui.usePendingAsks.getState();
    assert.deepEqual(failed.asks, [], "no request was read");
    assert.ok(failed.loadError, "the failed read is kept as an error, not an empty list");
    assert.equal(failed.loadError.name, "CommandError", "the store keeps the raw command failure");
    assert.match(failed.loadError.message, /Origin/);
    const errorHtml = render();
    assert.match(errorHtml, /role="alert"/);
    assert.match(errorHtml, /Couldn&#x27;t read the requests waiting for your confirmation/);
    assert.match(errorHtml, /<button[^>]*>Retry<\/button>/);
    // The log is forwarded to the backend after the read returns; wait for that request.
    const logDeadline = Date.now() + 5000;
    while (!clientLogs.some((entry) => entry.module === "ask" && entry.event === "list_pending_asks_failed")) {
      assert.ok(Date.now() < logDeadline, "the failure goes through the one client log interface into the backend log");
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
    assert.equal((await client.command("list_pending_asks")).length, 1, "the backend is still waiting for an answer");

    // Retry once the read works: the waiting request appears and the error clears.
    refuseReads = false;
    await ui.usePendingAsks.getState().load();
    const loaded = ui.usePendingAsks.getState();
    assert.equal(loaded.loadError, null);
    assert.deepEqual(loaded.asks.map((ask) => ask.requestId), [requestId]);
    assert.equal(render(), "", "the error leaves once the requests are read");

    await client.command("resolve_ask", { requestId, approved: false, note: null, decision: null });
    await execution.then(() => undefined, () => undefined);
  } finally {
    globalThis.fetch = originalFetch;
    if (!hadWindow) delete globalThis.window;
    await client?.close?.();
    await server?.stop();
    await rm(bundleDir, { recursive: true, force: true });
    await rm(dir, { recursive: true, force: true });
  }
});
