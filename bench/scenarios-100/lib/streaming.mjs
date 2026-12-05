// 职责：通过真实 pi、网关套接字和浏览器测量流式完整性及终态耐久性。
// 边界与依赖：直接组合 app-eval 夹具及 bench/lib 的真实运行追踪器。
// 核心不变量：逐字对比网关、事件与 SQLite 正文；计时只来自实际采样。
import assert from "node:assert/strict";
import { performance } from "node:perf_hooks";
import { runTracked } from "../../lib/group.mjs";
import { withApp, navigate, until, percentile } from "../../app-eval/fixture.mjs";
import { selectHistoryItem } from "../../../tests/helpers/chromium.mjs";
import { record } from "./execution.mjs";
import { capture } from "./account.mjs";

export async function wsFallback(ctx) {
  return withApp(ctx.id, async app => {
    const config = await app.client.command("get_config");
    await app.client.command("save_config", { config: { ...config, gatewayTransport: "websocket" } });
    const chat = await app.client.command("create_conversation", { title: "Visible fallback" });
    await navigate(app); await selectHistoryItem(app.page, chat.title);
    app.gateway.on(ctx.id, { chunks: ["SSE_FALLBACK_", "COMPLETED"], chunkDelayMs: 250 });
    const run = await runTracked(app, { tag: ctx.id, conversationId: chat.id });
    await record(ctx, { run, events: app.client.runEvents(run.runId), requests: app.gateway.requests });
    assert.deepEqual(run.summary?.terminalPhases, ["completed"]);
    assert.equal(run.storedContent, "SSE_FALLBACK_COMPLETED");
    const events = app.client.runEvents(run.runId);
    assert.ok(JSON.stringify(events).includes("NET-015"), "fallback must be visible, never silent");
    const notices = events.filter(e => e.event === "run:error" && e.payload.errorCode === "NET-015");
    assert.equal(notices.length, 1);
    assert.equal(notices[0].payload.terminal, false);
    await until(() => app.page.evaluate("document.body.innerText.includes('NET-015')"), "fallback notice is visible in the production chat");
    return record(ctx, { events, stored: run.storedContent }, { requests: app.gateway.requests.length });
  });
}
export async function firstToken(ctx) {
  return withApp(ctx.id, async app => {
    const samples = [];
    for (let i = 0; i < 12; i++) {
      const tag = `${ctx.id}-${i}`;
      app.gateway.on(tag, { chunks: [`measured-${i}`] });
      const run = await runTracked(app, { tag, settleMs: 0 });
      assert.equal(run.storedContent, `measured-${i}`);
      const delta = app.client.runEvents(run.runId).find(event => event.event === "run:delta");
      const upstream = app.gateway.byTag(tag)[0];
      assert.ok(delta && upstream.tFirstContent);
      samples.push({ ttftMs: delta.t - run.send.tSend, localOverheadMs: delta.t - upstream.tFirstContent, wallMs: run.wallMs });
    }
    const p95 = percentile(samples.map(r => r.localOverheadMs), .95);
    assert.ok(p95 <= 50, `C1 local overhead p95 ${p95}ms > 50ms`);
    return record(ctx, samples, { samples: samples.length, localOverheadP95Ms: p95, ttftP95Ms: percentile(samples.map(r => r.ttftMs), .95) });
  });
}
export async function burstMarkdown(ctx) {
  return withApp(ctx.id, async app => {
    const chunks = Array.from({ length: 1500 }, (_, i) => `\n### line ${i}\n\n\x60\x60\x60js\nconst n${i} = ${i};\n\x60\x60\x60\n`);
    assert.ok(Buffer.byteLength(chunks.join("")) > 20000);
    app.gateway.on(ctx.id, { chunks, chunkDelayMs: 0 });
    const started = performance.now();
    const run = await runTracked(app, { tag: ctx.id, timeoutMs: 60000, settleMs: 0 });
    const elapsed = performance.now() - started;
    assert.equal(run.storedContent, chunks.join(""));
    const streamed = app.client.runEvents(run.runId).filter(e => e.event === "run:delta").map(e => e.payload.delta).join("");
    assert.equal(streamed, chunks.join(""));
    await navigate(app);
    await selectHistoryItem(app.page, run.conv.title);
    await until(() => app.page.evaluate("document.body.innerText.includes('const n1499 = 1499')"), "entire burst renders", 30000);
    return { ...await record(ctx, { bytes: Buffer.byteLength(streamed), elapsed, blocks: chunks.length }, { bytes: Buffer.byteLength(streamed), bytesPerSecond: Buffer.byteLength(streamed) / elapsed * 1000 }), screenshot: await capture(ctx, app.page, "burst") };
  });
}
export async function markdownEdges(ctx) {
  return withApp(ctx.id, async app => {
    const chunks = ["# Incremental\n\n", "````js\nconst inside = '```';\n", "````\n\n", "| A | B |\n|---|---|\n", "| 中文 | 42 |\n\n", "```python\nprint('unclosed')"];
    app.gateway.on(ctx.id, { chunks, chunkDelayMs: 120 });
    const chat = await app.client.command("create_conversation", { title: "Markdown edge stream" });
    await navigate(app); await selectHistoryItem(app.page, chat.title);
    const run = await runTracked(app, { tag: ctx.id, conversationId: chat.id });
    assert.equal(run.storedContent, chunks.join(""));
    await until(() => app.page.evaluate(`document.querySelector('table')?.innerText.includes('中文')`), "streamed Markdown table is parsed");
    assert.ok(await app.page.evaluate(`document.body.innerText.includes("print('unclosed')")`));
    assert.ok(await app.page.evaluate(`document.body.innerText.includes(${JSON.stringify("const inside = '```';")})`));
    return { ...await record(ctx, { chunks, persisted: run.storedContent }, { chunks: chunks.length }), screenshot: await capture(ctx, app.page, "markdown") };
  });
}
export async function flushReload(ctx) {
  return withApp(ctx.id, async app => {
    const chunks = ["durable-prefix ", "尾段完整落盘"];
    app.gateway.on(ctx.id, { chunks, chunkDelayMs: 5 });
    const chat = await app.client.command("create_conversation", { title: "Flush before terminal" });
    await navigate(app); await selectHistoryItem(app.page, chat.title);
    const sent = await app.client.send(chat.id, `[[${ctx.id}]] flush now`);
    assert.ok(sent.started);
    const terminal = await app.client.waitTerminal(sent.started.runId, 30000);
    assert.ok(terminal);
    await navigate(app); await selectHistoryItem(app.page, chat.title);
    await until(() => app.page.evaluate(`document.body.innerText.includes('尾段完整落盘')`), "immediate reload retained tail");
    const tree = await app.client.command("get_conversation_tree", { conversationId: chat.id });
    const last = tree.activePath.at(-1);
    assert.equal(last.content, chunks.join(""));
    assert.ok(last.tokenUsage && last.tokenUsage.completionTokens > 0, "usage must be committed before terminal");
    return record(ctx, { content: last.content, usage: last.tokenUsage }, { characters: last.content.length });
  });
}
