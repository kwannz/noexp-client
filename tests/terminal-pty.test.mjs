/**
 * 职责：通过真实 HTTP 服务验证 PTY、后台保留与应用退出的资源闭环。
 * 边界与依赖：临时 SQLite、临时工作区和真实 shell；复用基准客户端及服务生命周期。
 * 核心不变量：退出不等待长命令自然结束；后台子进程与待审批请求全部结束。
 */
import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";
import { connect, sleep } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";

function alive(pid) {
  try { process.kill(pid, 0); return true; }
  catch (error) { if (error.code === "ESRCH") return false; throw error; }
}

async function eventually(predicate, message) {
  const deadline = Date.now() + 2000;
  while (Date.now() < deadline) {
    if (await predicate()) return;
    await sleep(10);
  }
  assert.fail(message);
}

test("[P9-PTY] server exit ends attached and detached process groups plus pending approvals", { skip: process.platform === "win32" }, async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-pty-exit-"));
  const bundleDir = await mkdtemp(path.resolve(".test-cache-pty-approval-"));
  let server, client;
  const children = [];
  const pending = [];
  try {
    const distDir = path.join(dir, "dist");
    const cwd = path.join(dir, "workspace");
    await mkdir(distDir);
    await mkdir(cwd);
    await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>PTY exit</title>");
    server = await startServer({ binary: serverBinary().path, dataDir: path.join(dir, "data"), distDir });
    client = await connect(server);
    const chat = await client.command("create_conversation", { title: "PTY exit", activeModel: null, skillId: null });
    await client.command("set_conversation_permission", { conversationId: chat.id, mode: "collaborate" });
    await client.command("bind_workspace", { conversationId: chat.id, workspaceRoot: cwd });
    const launch = (execId, command) => {
      const running = client.commandRaw("execute_interactive_terminal", {
        req: { execId, command, conversationId: chat.id, timeoutSecs: 60 }, size: { rows: 24, cols: 80 },
      }).catch((error) => error);
      pending.push(running);
    };
    const waitAsk = async (execId, ruleId) => {
      const ask = await client.waitFor((event) => event.event === "ask:required" &&
        (ruleId ? event.payload.ruleId === ruleId : event.payload.actionsPreview.some((action) => action.includes(execId))), 3000);
      assert.ok(ask, `real approval request for ${execId}`);
      return ask.payload.requestId;
    };
    const approve = (requestId) => client.command("resolve_ask", {
      requestId, approved: true, decision: { decision: "approve_once" }, note: null,
    });
    for (const id of ["attached", "detached"]) {
      launch(id, `sleep 60 & echo $! > ${id}.pid; printf ${id}-ready; wait`);
      await approve(await waitAsk(id));
      const output = await client.waitFor((event) => event.event === "terminal:stream_chunk" &&
        event.payload.execId === id && event.payload.chunk.includes(`${id}-ready`), 3000);
      assert.ok(output, "the real child must start before exercising exit");
      children.push(Number((await readFile(path.join(cwd, `${id}.pid`), "utf8")).trim()));
    }
    const detach = client.command("detach_terminal", { execId: "detached" });
    const requestId = await waitAsk("detached", "fixed.terminal_detach");
    const request = client.events.find((event) => event.event === "ask:required" && event.payload.requestId === requestId).payload;
    const { AskBanner, I18nProvider } = await bundleHarness(bundleDir, "pty-ask", [
      'export { AskBanner } from "@/features/ask/AskBanner";',
      'export { I18nProvider } from "@/core/i18n";',
    ]);
    for (const [locale, wording] of [["en", "Keep this command in the background"], ["zh-CN", "在后台继续执行此命令"], ["zh-TW", "在背景繼續執行此指令"]]) {
      const html = renderToStaticMarkup(React.createElement(I18nProvider, { initialLocale: locale },
        React.createElement(AskBanner, { approvals: [request], onResolve: async () => false })));
      assert.ok(html.includes(wording));
      assert.ok(html.includes("sleep 60"));
      assert.doesNotMatch(html, /HIGH-RISK SSH|高危 SSH|高風險 SSH|fixed\.terminal_detach/);
    }
    await approve(requestId);
    assert.equal((await detach).detached, true);
    launch("pending", "printf pending-should-not-run > pending.txt");
    await waitAsk("pending");
    const stopped = await server.stop();
    assert.equal(stopped.forced, false, "server must gracefully shut down while PTY HTTP calls remain open");
    assert.equal(stopped.code, 0);
    assert.ok(stopped.stopMs < 3000, `shutdown took ${stopped.stopMs} ms`);
    await Promise.all(pending);
    await eventually(() => children.every((pid) => !alive(pid)), "terminal descendants survived server exit");
    await assert.rejects(readFile(path.join(cwd, "pending.txt")), { code: "ENOENT" });
  } finally {
    client?.close();
    await server?.stop();
    for (const pid of children) { if (alive(pid)) process.kill(pid, "SIGKILL"); }
    await Promise.all([dir, bundleDir].map((folder) => rm(folder, { recursive: true, force: true })));
  }
});
