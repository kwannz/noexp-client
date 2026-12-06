/**
 * 职责：验证真实审阅组件的逐块按钮与三语提示。
 * 边界与依赖：SSR 执行生产组件；实际 Git 操作由 review_hunks.rs 验证。
 * 核心不变量：无操作入口时不显示按钮，每个文本块都有明确的接受和拒绝操作。
 */
import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import { rm } from "node:fs/promises";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";

const outDir = path.resolve(".test-cache-review-hunks");
test.after(() => rm(outDir, { recursive: true, force: true }));

test("P9-UNDO hunk actions render per block in all languages and disappear without a bound task", async () => {
  const { ReviewPane, useReviewStore, I18nProvider } = await bundleHarness(outDir, "hunks", [
    'export { ReviewPane } from "@/features/review/ReviewPane";',
    'export { useReviewStore } from "@/features/review/store";',
    'export { I18nProvider } from "@/core/i18n";',
  ], { liveZustand: true });
  const file = { path: "a.txt", status: "modified", additions: 1, deletions: 1, hunks: [
      { header: "@@ -1 +1 @@", lines: [{ kind: "del", oldLine: 1, newLine: null, text: "before" }, { kind: "add", oldLine: null, newLine: 1, text: "after" }] },
    ] };
  useReviewStore.setState({ owner: "review-hunks", scope: "this_turn", diff: { scope: "this_turn", isGitRepo: true, baseRef: null, headRef: null, notice: null, files: [file] }, hooks: [], loading: false, mutating: false, checkpoints: [], feedback: {}, error: null });
  const render = (locale, bound) => renderToStaticMarkup(React.createElement(I18nProvider, { initialLocale: locale }, React.createElement(ReviewPane, { visible: true, conversationId: bound ? "review-hunks" : null, workspaceCwd: bound ? "/repo" : null, onSendAnnotations() {}, onInitGit: async () => {}, footerSlot: null })));
  for (const [locale, accept, reject, hint] of [
    ["en", "Accept", "Reject", "Stage this hunk for commit"],
    ["zh-CN", "接受", "拒绝", "暂存这一块以供提交"],
    ["zh-TW", "接受", "拒絕", "暫存這一塊以供提交"],
  ]) {
    const html = render(locale, true);
    assert.ok(html.includes('data-testid="review-accept-hunk-0"'));
    assert.ok(html.includes('data-testid="review-reject-hunk-0"'));
    assert.ok(html.includes(accept) && html.includes(reject) && html.includes(hint));
    assert.ok(!render(locale).includes('data-testid="review-accept-hunk-0"'));
  }
});
