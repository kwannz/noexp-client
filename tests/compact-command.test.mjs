import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";

const outDir = path.resolve(".test-cache-compact-command");

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

async function load() {
  return bundleHarness(outDir, "compact-command", [
    'export { parseCompactCommand, useCompactionStore, isCancellableCompaction } from "@/core/compaction";',
    'export { CompactionIndicator } from "@/features/context/CompactionIndicator";',
    'export { I18nProvider } from "@/core/i18n";',
    'export { describeAppError } from "@/core/errors";',
    'export { en } from "@/core/i18n/en";',
  ], { liveZustand: true });
}

test("[CTX-UX-01] /compact takes optional instructions; other text is a normal message (pi)", async () => {
  const { parseCompactCommand } = await load();
  assert.deepEqual(parseCompactCommand("/compact"), { instructions: null });
  assert.deepEqual(parseCompactCommand("  /compact   "), { instructions: null });
  assert.deepEqual(parseCompactCommand("/compact keep the schema decisions "), {
    instructions: "keep the schema decisions",
  });
  assert.deepEqual(parseCompactCommand("/compact\nfocus on\nthe tests"), { instructions: "focus on\nthe tests" });
  assert.equal(parseCompactCommand("/compaction please"), null);
  assert.equal(parseCompactCommand("please /compact"), null);
  assert.equal(parseCompactCommand("/compactly"), null);
});

test("[CTX-UX-01] the banner follows compaction:start and compaction:end and offers stop only where it works", async () => {
  const { useCompactionStore, isCancellableCompaction, CompactionIndicator, I18nProvider } = await load();
  const render = (activeRunId) =>
    renderToStaticMarkup(
      React.createElement(
        I18nProvider,
        null,
        React.createElement(CompactionIndicator, { conversationId: "c1", activeRunId, onStop: () => {} }),
      ),
    );
  assert.equal(render(null), "", "nothing while no compaction runs");

  useCompactionStore.getState().start({ conversationId: "c1", runId: null, reason: "manual" });
  let html = render(null);
  assert.match(html, /Compacting the conversation…/);
  assert.match(html, /Stop compacting/);

  const end = { conversationId: "c1", runId: null, reason: "manual", outcome: "cancelled",
    savedTokens: null, willRetry: false, errorCode: null, message: null };
  useCompactionStore.getState().end(end);
  assert.equal(render(null), "", "the banner goes with the end event");

  // Inside a running reply the reply's own stop ends it; after the run it stops on its own.
  const inRun = { conversationId: "c1", runId: "run-1", reason: "overflow" };
  useCompactionStore.getState().start(inRun);
  html = render("run-1");
  assert.match(html, /The request was larger than the context window/);
  assert.doesNotMatch(html, /Stop compacting/);
  assert.equal(isCancellableCompaction(inRun, "run-1"), false);
  assert.equal(isCancellableCompaction({ ...inRun, reason: "threshold" }, null), true);
  useCompactionStore.getState().end({ ...end, runId: "run-1", reason: "overflow", outcome: "compacted" });
  assert.equal(render("run-1"), "");
});

test("[CTX-UX-01] a busy conversation and an empty one get their own explanation", async () => {
  const { describeAppError, en } = await load();
  const t = (key) => en[key] ?? key;
  for (const [code, key] of [["CTX-025", "compactionBusy"], ["CTX-026", "nothingToCompact"]]) {
    const view = describeAppError({ code, class: "user_fixable", message: `[${code}] words`, detail: "words", causes: [] }, t);
    assert.equal(view.summary, en[`error.${key}.summary`], code);
    assert.equal(view.nextStep, en[`error.${key}.next`], code);
  }
});
