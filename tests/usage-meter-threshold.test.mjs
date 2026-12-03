import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";

// CTX-TRIG-01: the composer's usage meter marks where this run compacts, not a fixed 60%/80%.
const outDir = path.resolve(".test-cache/usage-meter-threshold");
const ui = await bundleHarness(outDir, "usage-meter-threshold", [
  'export { I18nProvider } from "@/core/i18n";',
  'export { UsageMeter } from "@/features/chat/UsageMeter";',
]);
test.after(() => rm(outDir, { recursive: true, force: true }));

function render(compactionThreshold) {
  const usage = {
    runId: "r", conversationId: "c", messageId: "m", turn: 1,
    inputTokens: 400000, outputTokens: 500, contextTokens: 420000, contextWindow: 1050000,
    compactionThreshold, conversationInputTokens: 400000, conversationOutputTokens: 500, seq: 1,
  };
  return renderToStaticMarkup(React.createElement(ui.I18nProvider, null,
    React.createElement(ui.UsageMeter, { usage }),
  ));
}

const marks = (markup) => [...markup.matchAll(/data-testid="usage-meter-threshold-mark"[^>]*data-threshold-pct="([0-9.]+)"/g)].map((m) => Number(m[1]));

test("when no gateway usage has been reported yet, the meter renders nothing instead of an Unknown pill", () => {
  const emptyMarkup = renderToStaticMarkup(React.createElement(ui.I18nProvider, null,
    React.createElement(ui.UsageMeter, { usage: null }),
  ));
  assert.equal(emptyMarkup, "");
});

test("the meter draws one mark at the reported compaction threshold", () => {
  const markup = render(892500);
  assert.deepEqual(marks(markup), [85]);
  assert.doesNotMatch(markup, /data-threshold-pct="(60|80)"/);
  assert.match(markup, />40%</);
});

test("with automatic compaction off the meter draws no threshold mark", () => {
  assert.deepEqual(marks(render(null)), []);
});
