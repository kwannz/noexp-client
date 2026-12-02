import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import { rm } from "node:fs/promises";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";

const outDir = path.resolve(".test-cache-review-ws01");

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

async function loadReview() {
  return bundleHarness(
    outDir,
    "review-ws01-harness",
    [
      `export { ReviewPane } from "@/features/review/ReviewPane";`,
      `export { useReviewStore } from "@/features/review/store";`,
      `export { I18nProvider } from "@/core/i18n";`,
    ],
    { liveZustand: true },
  );
}

/** The error body the server sends when a chat with a run in progress asks to roll back. */
const RUN_ACTIVE = {
  code: "WKS-060",
  class: "user_fixable",
  message: "This conversation is still running. Wait for it to finish or stop it, then roll back, revert or commit.",
  detail: "This conversation is still running. Wait for it to finish or stop it, then roll back, revert or commit.",
  causes: [],
};

function render(mod, locale, props = {}) {
  return renderToStaticMarkup(
    React.createElement(
      mod.I18nProvider,
      { initialLocale: locale },
      React.createElement(mod.ReviewPane, {
        visible: true,
        conversationId: "conv-a",
        workspaceCwd: "/work/a",
        onSendAnnotations: () => {},
        footerSlot: null,
        ...props,
      }),
    ),
  );
}

test("[WS-01] a rollback refused during a run shows the localized explanation in all three languages", async () => {
  const mod = await loadReview();
  mod.useReviewStore.setState({ error: RUN_ACTIVE, loading: false });
  const expected = {
    en: "This conversation is still running, so its files can&#x27;t be rolled back, reverted or committed yet.",
    "zh-CN": "这个对话仍在运行，暂时不能退回、退回文件或提交。",
    "zh-TW": "這個對話仍在執行，暫時不能退回、退回檔案或提交。",
  };
  for (const [locale, summary] of Object.entries(expected)) {
    const html = render(mod, locale);
    assert.ok(html.includes('data-testid="review-error"'), `${locale}: error banner`);
    assert.ok(html.includes(summary), `${locale}: localized summary missing in ${html}`);
  }
  assert.ok(!render(mod, "zh-CN").includes(RUN_ACTIVE.message), "the English backend text is not shown in Chinese");
  mod.useReviewStore.setState({ error: null });
});
