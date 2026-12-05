// 职责：通过真实 Composer 压缩历史，并校验用量仪表与预算抽屉。
// 边界与依赖：生产浏览器、真实 pi 和 SQLite；仅模型回复来自本地协议网关。
// 核心不变量：压缩必须产生持久历史段，显示百分比必须等于实际事件中的上报数值。
import assert from "node:assert/strict";
import { withApp, navigate, composer, typeText, pressKey, clickElement, until } from "../../app-eval/fixture.mjs";
import { runTracked } from "../../lib/group.mjs";
import { selectHistoryItem } from "../../../tests/helpers/chromium.mjs";
import { record } from "./execution.mjs";
import { capture } from "./account.mjs";

export async function compactUi(ctx) {
  return withApp(ctx.id, async app => {
    const config = await app.client.command("get_config");
    await app.client.command("save_config", { config: { ...config, compaction: { ...config.compaction, keepRecentTokens: 1 } } });
    const chat = await app.client.command("create_conversation", { title: "Manual compact budget" });
    await navigate(app); await selectHistoryItem(app.page, chat.title);
    let last;
    for (let i = 0; i < 3; i++) {
      const tag = `${ctx.id}-${i}`;
      app.gateway.on(tag, { chunks: [`Documented turn ${i}: ` + "local context details ".repeat(100)] });
      last = await runTracked(app, { tag, conversationId: chat.id, settleMs: 0 });
      assert.deepEqual(last.summary.terminalPhases, ["completed"]);
    }
    const usage = app.client.runEvents(last.runId).filter(event => event.event === "run:usage").at(-1)?.payload;
    assert.ok(usage && usage.contextTokens > 0 && usage.contextWindow > 0);
    await until(() => app.page.evaluate(`document.querySelector('[data-testid=usage-meter-label]')?.textContent === ${JSON.stringify(`${Math.round(usage.contextTokens / usage.contextWindow * 100)}%`)}`), "meter matches the actual gateway usage ratio");
    await clickElement(app.page, '[data-testid=composer-usage-meter] button');
    const meter = await app.page.evaluate(`document.querySelector('[data-testid=usage-meter-popover]').innerText`);
    assert.match(meter, /Last Turn Input/);
    await clickElement(app.page, '[data-testid=composer-usage-meter] button');
    await typeText(app.page, composer, "/compact retain the documented turns");
    await pressKey(app.page, "Enter", "Enter");
    const segments = await until(async () => {
      const value = await app.client.command("list_compaction_segments", { conversationId: chat.id });
      return value.length > 0 && value;
    }, "slash compaction persists a real history segment", 30000);
    assert.ok(segments[0].summaryText.length > 0);
    const budget = await app.client.command("get_token_budget", { conversationId: chat.id });
    assert.ok(budget.activeCompactionsCount > 0);
    await clickElement(app.page, '[data-tool-entry=budget]');
    await until(() => app.page.evaluate(`document.querySelector('[role=dialog]')?.innerText.includes('Compacted')`), "budget drawer shows persisted compaction");
    const drawer = await app.page.evaluate(`document.querySelector('[role=dialog]').innerText`);
    assert.ok(drawer.includes(`${budget.utilizationPct.toFixed(1)}%`), "budget drawer percentage matches the real stored budget");
    return { ...await record(ctx, { usage, meter, segments, budget, drawer }, { segments: segments.length, contextTokens: usage.contextTokens }), screenshot: await capture(ctx, app.page, "compaction-budget") };
  });
}
