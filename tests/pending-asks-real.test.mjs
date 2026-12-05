// 职责：用真实服务端验证审批读取失败、重试及快照与事件交错后的状态。
// 边界与依赖：复用生产传输和状态库，仅改变真实 HTTP 响应的交付顺序与请求来源。
// 核心不变量：失败保留已知请求并明确报错；旧读取不能覆盖新请求或新一代读取结果。
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import fc from "fast-check";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { connect } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { makeWorkspace } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";

test("[FE-STATE-03][P9-ASK-SNAPSHOT] approval reads retain visible failures and newer state across retries", { timeout: 120_000 }, async () => {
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
    let heldRead;
    const holdNextRead = () => {
      let release, captured;
      const gate = new Promise((resolve) => { release = resolve; });
      const response = new Promise((resolve) => { captured = resolve; });
      heldRead = { gate, captured };
      return { release, response };
    };
    const clientLogs = [];
    globalThis.fetch = async (input, init = {}) => {
      const body = typeof init.body === "string" ? JSON.parse(init.body) : null;
      if (body?.cmd === "report_client_log") clientLogs.push(body.args.entry);
      const origin = refuseReads && body?.cmd === "list_pending_asks" ? "http://elsewhere.invalid" : server.baseUrl;
      const response = await originalFetch(new URL(input, server.baseUrl), {
        ...init, headers: { ...init.headers, origin, cookie: client.cookie },
      });
      if (body?.cmd === "list_pending_asks" && heldRead) {
        const held = heldRead;
        heldRead = null;
        held.captured(response.status);
        await held.gate;
      }
      return response;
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
    execution.catch(() => undefined);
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

    // A failed replacement read must retain both the old request and the actual new SSE request.
    const olderSnapshot = holdNextRead();
    const staleLoad = ui.usePendingAsks.getState().load();
    assert.equal(await olderSnapshot.response, 200);
    const nextExecution = client.command("execute_terminal_command", {
      req: { execId: "pending-asks-next", conversationId: conversation.id, command: "printf pending-next", timeoutSecs: 10 },
    });
    nextExecution.catch(() => undefined);
    const nextAsk = await client.waitFor((event) => event.event === "ask:required" && event.payload.summary.includes("printf pending-next"), 5000);
    ui.usePendingAsks.getState().setAsks((asks) => [...asks, nextAsk.payload]);
    refuseReads = true;
    olderSnapshot.release();
    await staleLoad;
    const waitingIds = [requestId, nextAsk.payload.requestId].sort();
    assert.deepEqual(ui.usePendingAsks.getState().asks.map((ask) => ask.requestId).sort(), waitingIds);
    assert.ok(ui.usePendingAsks.getState().loadError, "the failed replacement read remains visible");
    assert.match(render(), /role="alert"/);

    // An older real HTTP error must not overwrite a newer successful retry.
    const olderFailure = holdNextRead();
    const oldFailedLoad = ui.usePendingAsks.getState().load();
    assert.equal(await olderFailure.response, 403);
    refuseReads = false;
    await ui.usePendingAsks.getState().load();
    olderFailure.release();
    await oldFailedLoad;
    assert.equal(ui.usePendingAsks.getState().loadError, null);
    assert.deepEqual(ui.usePendingAsks.getState().asks.map((ask) => ask.requestId).sort(), waitingIds);

    await fc.assert(fc.asyncProperty(
      fc.array(fc.tuple(fc.boolean(), fc.nat()), { minLength: 1, maxLength: 4 }), fc.boolean(),
      async (oldReads, newestFails) => {
        const pending = [];
        for (const [fails, order] of oldReads) {
          refuseReads = fails;
          const hold = holdNextRead();
          const task = ui.usePendingAsks.getState().load();
          assert.equal(await hold.response, fails ? 403 : 200);
          pending.push({ ...hold, task, order });
        }
        refuseReads = newestFails;
        await ui.usePendingAsks.getState().load();
        for (const old of pending.toSorted((a, b) => a.order - b.order)) {
          old.release();
          await old.task;
          assert.equal(ui.usePendingAsks.getState().loadError !== null, newestFails);
          assert.deepEqual(ui.usePendingAsks.getState().asks.map((ask) => ask.requestId).sort(), waitingIds);
        }
      },
    ), { numRuns: 200 });
    refuseReads = false;
    await ui.usePendingAsks.getState().load();

    // An older successful response must not revive a request removed by a newer read.
    const olderSuccess = holdNextRead();
    const oldSuccessfulLoad = ui.usePendingAsks.getState().load();
    assert.equal(await olderSuccess.response, 200);
    await client.command("resolve_ask", { requestId, approved: false, note: null, decision: null });
    await execution.then(() => undefined, () => undefined);
    const resolved = await client.waitFor((event) => event.event === "ask:resolved" && event.payload.requestId === requestId, 5000);
    assert.ok(resolved, "the server must publish the real approval resolution");
    ui.usePendingAsks.getState().setAsks((asks) => asks.filter((ask) => ask.requestId !== resolved.payload.requestId));
    await ui.usePendingAsks.getState().load();
    olderSuccess.release();
    await oldSuccessfulLoad;
    assert.deepEqual(ui.usePendingAsks.getState().asks.map((ask) => ask.requestId), [nextAsk.payload.requestId]);
    assert.equal(ui.usePendingAsks.getState().loadError, null);
    await client.command("resolve_ask", { requestId: nextAsk.payload.requestId, approved: false, note: null, decision: null });
    await nextExecution.then(() => undefined, () => undefined);
  } finally {
    globalThis.fetch = originalFetch;
    if (!hadWindow) delete globalThis.window;
    await client?.close?.();
    await server?.stop();
    await rm(bundleDir, { recursive: true, force: true });
    await rm(dir, { recursive: true, force: true });
  }
});
