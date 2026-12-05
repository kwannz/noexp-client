// 职责：测量生产应用启动、大历史流式绘制、全局搜索及尾段恢复。
// 边界与依赖：真实 SQLite 夹具、pi 和 HTTP 协议对端，CDP 只观察及投递输入。
// 核心不变量：零渲染需要有效正向校准；帧、输入和后端搜索耗时分列，不混为一谈。
import assert from "node:assert/strict";
import { writeFile } from "node:fs/promises";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { BENCH_MODEL } from "../lib/gateway.mjs";
import { selectHistoryItem } from "../../tests/helpers/chromium.mjs";
import { seedHistory } from "./seed.mjs";
import { mainThreadProfile, renderObserver } from "./render-observer.mjs";
import { clickElement, composer, navigate, output, percentile, pressKey, screenshot, typeText, until, withApp } from "./fixture.mjs";

export async function startupTiming() {
  return withApp("startup", async (app) => {
    const samples = [];
    for (let i = 0; i < 4; i += 1) {
      const started = performance.now();
      await navigate(app);
      await app.page.evaluate(`document.querySelector(${JSON.stringify(composer)}).select()`);
      await typeText(app.page, composer, `ready-${i}`);
      assert.equal(await app.page.evaluate(`document.querySelector(${JSON.stringify(composer)}).value`), `ready-${i}`);
      const paint = await app.page.evaluate("performance.getEntriesByName('first-contentful-paint')[0]?.startTime ?? null");
      assert.ok(paint > 0, "actual FCP must be observed");
      samples.push({ kind: i ? "warm navigation" : "cold browser profile", fcpMs: paint, composerInputReadyMs: performance.now() - started });
    }
    return { serverReadyMs: app.serverReadyMs, cacheBoundary: "fresh app data and browser profile; OS disk caches are not flushed", samples };
  });
}

export async function streamingTiming() {
  return withApp("streaming", async (app) => {
    const { page, client, gateway } = app;
    const history = await seedHistory(app);
    const tree = await client.command("get_conversation_tree", { conversationId: history.chat.id });
    assert.equal(tree.activePath.length, 200);
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: renderObserver });
    await navigate(app);
    const switchStarted = performance.now();
    await selectHistoryItem(page, history.chat.title);
    await until(() => page.evaluate("document.querySelectorAll('article[data-message-id]').length > 0"), "large history is rendered");
    const historySwitchMs = performance.now() - switchStarted;
    const calibration = await page.evaluate("({ appMounts: appEval.appMounts, historySeen: appEval.historySeen.size, rendererVersion: appEval.renderer?.version })");
    assert.ok(calibration.appMounts > 0 && calibration.historySeen > 0, `React probe must see actual mounted components: ${JSON.stringify(calibration)}`);
    const chunks = ["```ts\n", ...Array.from({ length: 640 }, (_, i) => `export const measured_line_${i} = ${i}; // actual streamed code\n`), "```\nSTREAM_END_DURABLE"];
    gateway.on("app-eval-stream", { chunks, chunkDelayMs: 17 });
    await typeText(page, composer, "[[app-eval-stream]] Continue this code example.");
    await pressKey(page, "Enter", "Enter");
    await until(() => gateway.byTag("app-eval-stream")[0]?.chunksWritten >= 30, "the real pi stream is active", 30000);
    const trace = [];
    const off = page.on("Tracing.dataCollected", ({ value }) => trace.push(...value));
    await page.call("Tracing.start", { categories: "devtools.timeline,disabled-by-default-devtools.timeline,toplevel", transferMode: "ReportEvents" });
    await page.evaluate("appEval.armed = true; console.timeStamp('app-eval-stream-start')");
    const first = gateway.byTag("app-eval-stream")[0].chunksWritten;
    const eventStart = client.events.length;
    await until(() => gateway.byTag("app-eval-stream")[0]?.chunksWritten >= first + 520, "at least 500 deltas observed at 60Hz", 30000);
    const last = gateway.byTag("app-eval-stream")[0].chunksWritten;
    const metrics = await page.evaluate(`(() => {
      appEval.armed = false; console.timeStamp('app-eval-stream-end');
      return { appRenders: appEval.appRenders, historicalRenders: appEval.historyRenders, commits: appEval.commits, frames: appEval.frames, longTasks: appEval.longTasks };
    })()`);
    let completed;
    const done = new Promise((resolve) => { completed = page.on("Tracing.tracingComplete", resolve); });
    await page.call("Tracing.end");
    await done;
    completed(); off();
    const profile = mainThreadProfile(trace);
    await writeFile(path.join(output, "streaming-trace.json"), JSON.stringify({ traceEvents: trace }));
    const frameP50 = percentile(profile.mainThreadWorkPer60HzFrameMs, 0.5);
    const frameP95 = percentile(profile.mainThreadWorkPer60HzFrameMs, 0.95);
    const frameMisses = metrics.frames.reduce((count, ms) => count + Math.max(0, Math.round(ms / (1000 / 60)) - 1), 0);
    const measured = {
      ...history, chat: { id: history.chat.id }, ids: undefined, historySwitchMs, calibration,
      deltasDuringMeasurement: last - first,
      actualDeltaPackets: client.events.slice(eventStart).filter((event) => event.event === "run:delta" && event.payload.conversationId === history.chat.id).length,
      ...metrics, profile,
      mainThreadP50Ms: frameP50, mainThreadP95Ms: frameP95,
      rafIntervalP50Ms: percentile(metrics.frames, 0.5), rafIntervalP95Ms: percentile(metrics.frames, 0.95),
      droppedFrameRatio: frameMisses / (metrics.frames.length + frameMisses),
    };
    await writeFile(path.join(output, "streaming.json"), JSON.stringify(measured, null, 2));
    await screenshot(page, "large-history-streaming");
    await until(() => client.events.some((event) => event.event === "run:done" && event.payload.conversationId === history.chat.id), "real run completes", 20000);
    // Navigate immediately after Done; the backend must have flushed the tail already.
    await navigate(app);
    await selectHistoryItem(page, history.chat.title);
    await until(() => page.evaluate("document.body.innerText.includes('STREAM_END_DURABLE')"), "reload after Done keeps the tail");
    const saved = await client.command("get_conversation_tree", { conversationId: history.chat.id });
    assert.equal(saved.activePath.at(-1).content, chunks.join(""));
    assert.ok(measured.actualDeltaPackets >= 500, `only ${measured.actualDeltaPackets} real RunEvent delta packets were observed`);
    assert.equal(metrics.appRenders, 0, "actual App must not rerender during settled delta-only streaming");
    assert.equal(metrics.historicalRenders, 0, "actual non-streaming ChatMessageItem must not rerender");
    assert.ok(metrics.commits > 0, "live message really commits renders during the measured window");
    assert.ok(frameP95 < 16.6, `main thread work p95 ${frameP95}ms exceeds 16.6ms`);
    return measured;
  });
}

export async function searchTiming() {
  return withApp("search", async (app) => {
    const { client, page } = app;
    for (let i = 0; i < 220; i += 1) await client.command("create_conversation", { title: `Search-${i} 搜索验收 ${i}`, activeModel: BENCH_MODEL });
    await navigate(app);
    const samples = [];
    for (const query of ["Search-17", "搜索验收"]) {
      const backend = [];
      for (let i = 0; i < 40; i += 1) {
        const response = await client.commandRaw("list_conversations", { query });
        assert.equal(response.status, 200);
        assert.ok(response.json.length > 0 && response.json.every((chat) => chat.title.includes(query)));
        backend.push(response.ms);
      }
      await clickElement(page, 'button[aria-label="Search chats"]');
      await until(() => page.evaluate("!!document.querySelector('input[role=combobox]')"), "global search input");
      const uiStart = performance.now();
      await typeText(page, 'input[role=combobox]', query);
      const inputEchoMs = performance.now() - uiStart;
      await until(() => page.evaluate(`document.querySelector('[role=listbox]')?.getAttribute('aria-busy') === 'false' && document.querySelector('[role=listbox]')?.innerText.includes(${JSON.stringify(query)})`), "real filtered search results");
      samples.push({ query, backendP50Ms: percentile(backend, 0.5), backendP95Ms: percentile(backend, 0.95), backendSamplesMs: backend, inputEchoMs, inputToResultsMs: performance.now() - uiStart });
      await screenshot(page, query.startsWith("Search") ? "search-ascii" : "search-chinese");
      await pressKey(page, "Escape", "Escape");
    }
    await writeFile(path.join(output, "search.json"), JSON.stringify(samples, null, 2));
    for (const sample of samples) assert.ok(sample.backendP95Ms < 15, `${sample.query}: backend p95 ${sample.backendP95Ms}ms must be <15ms`);
    return { conversations: (await client.command("list_conversations", { query: null })).length, samples };
  });
}
