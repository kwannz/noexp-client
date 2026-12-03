import test from "node:test";
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";
import { bundleHarness } from "./helpers/ssr.mjs";
import { chromiumExecutable, clickButton, startTestChromium, until } from "./helpers/chromium.mjs";

const outDir = path.resolve(".test-cache-compact-command");

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

async function load() {
  return bundleHarness(outDir, "compact-command", [
    'export { parseCompactCommand, compactInstructions, queuesForCompaction, useCompactionStore, isCancellableCompaction, manualCompactionErrorToast, automaticCompactionEndEffects, isCompactingByHand } from "@/core/compaction";',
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
  // CREAO-INT-02: only the draft's first non-blank line; the composer offers it nowhere else.
  assert.deepEqual(parseCompactCommand("\n  /compact focus on X"), { instructions: "focus on X" });
  assert.equal(parseCompactCommand("notes\n/compact focus on X"), null);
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

  useCompactionStore.getState().start({ conversationId: "c1", runId: null, reason: "manual", willRetry: false });
  let html = render(null);
  assert.match(html, /Compacting the conversation…/);
  assert.match(html, /Stop compacting/);

  const end = { conversationId: "c1", runId: null, reason: "manual", outcome: "cancelled",
    savedTokens: null, willRetry: false, errorCode: null, message: null };
  useCompactionStore.getState().end(end);
  assert.equal(render(null), "", "the banner goes with the end event");

  // Inside a running reply the reply's own stop ends it; after the run it stops on its own.
  const inRun = { conversationId: "c1", runId: "run-1", reason: "overflow", willRetry: true };
  useCompactionStore.getState().start(inRun);
  html = render("run-1");
  assert.match(html, /The request was larger than the context window/);
  assert.doesNotMatch(html, /Stop compacting/);
  assert.equal(isCancellableCompaction(inRun, "run-1"), false);
  assert.equal(isCancellableCompaction({ ...inRun, reason: "threshold" }, null), true);
  useCompactionStore.getState().end({ ...end, runId: "run-1", reason: "overflow", outcome: "compacted", willRetry: true });
  assert.equal(render("run-1"), "");
});

function renderIndicator(lib, activeRunId) {
  const { CompactionIndicator, I18nProvider } = lib;
  return renderToStaticMarkup(
    React.createElement(
      I18nProvider,
      null,
      React.createElement(CompactionIndicator, { conversationId: "c2", activeRunId, onStop: () => {} }),
    ),
  );
}

const endOf = (start, outcome, extra = {}) => ({
  ...start, outcome, savedTokens: null, errorCode: null, message: null, ...extra,
});

test("[CTX-UX-01] overlapping compactions each keep their banner and stop control until their own end", async () => {
  const lib = await load();
  const { useCompactionStore, isCompactingByHand } = lib;
  // The compaction after run A is still running when run B starts and compacts before its request.
  const afterA = { conversationId: "c2", runId: "run-a", reason: "threshold", willRetry: false };
  const inB = { conversationId: "c2", runId: "run-b", reason: "threshold", willRetry: false };
  useCompactionStore.getState().start(afterA);
  useCompactionStore.getState().start(inB);
  let html = renderIndicator(lib, "run-b");
  assert.match(html, /compacting earlier turns/);
  assert.match(html, /Stop compacting/, "A can still be stopped while B runs");

  useCompactionStore.getState().end(endOf(afterA, "compacted"));
  html = renderIndicator(lib, "run-b");
  assert.match(html, /compacting earlier turns/, "B is still compacting after A ended");
  assert.doesNotMatch(html, /Stop compacting/, "B stops with its reply");

  // An end with no matching start (another client's, or a repeat) leaves B alone.
  useCompactionStore.getState().end(endOf({ ...afterA, runId: "run-z" }, "compacted"));
  assert.match(renderIndicator(lib, "run-b"), /compacting earlier turns/);
  assert.equal(isCompactingByHand(useCompactionStore.getState(), "c2"), false);

  useCompactionStore.getState().end(endOf(inB, "compacted"));
  assert.equal(renderIndicator(lib, "run-b"), "");

  const manual = { conversationId: "c2", runId: null, reason: "manual", willRetry: false };
  useCompactionStore.getState().start(afterA);
  useCompactionStore.getState().start(manual);
  assert.equal(isCompactingByHand(useCompactionStore.getState(), "c2"), true);
  useCompactionStore.getState().end(endOf(afterA, "cancelled"));
  assert.equal(isCompactingByHand(useCompactionStore.getState(), "c2"), true, "the end of another compaction keeps it");
  useCompactionStore.getState().end(endOf(manual, "compacted"));
  assert.equal(isCompactingByHand(useCompactionStore.getState(), "c2"), false);
  assert.equal(renderIndicator(lib, null), "");
});

test("[CTX-UX-01] a compaction after a silent overflow promises no resend", async () => {
  const lib = await load();
  const { useCompactionStore, automaticCompactionEndEffects } = lib;
  const afterRun = { conversationId: "c2", runId: "run-c", reason: "overflow", willRetry: false };
  useCompactionStore.getState().start(afterRun);
  const html = renderIndicator(lib, null);
  assert.doesNotMatch(html, /again/, html);
  assert.match(html, /The last request passed the context window; compacting earlier turns/);
  useCompactionStore.getState().end(endOf(afterRun, "compacted", { savedTokens: 1200 }));
  assert.equal(renderIndicator(lib, null), "");

  assert.deepEqual(
    automaticCompactionEndEffects(endOf(afterRun, "compacted", { savedTokens: 1200 }), false),
    { toast: { key: "toast.compactionOverflowDone", params: { saved: (1200).toLocaleString() } }, resync: true },
  );
  assert.deepEqual(
    automaticCompactionEndEffects(endOf(afterRun, "compacted"), false).toast,
    { key: "toast.compactionOverflowDoneUnknown" },
  );
});

test("[CTX-UX-01] each compaction outcome maps to its notice and tree resync", async () => {
  const { manualCompactionErrorToast, automaticCompactionEndEffects } = await load();
  // By hand: the request's own error decides; stopped and empty are not errors.
  assert.equal(manualCompactionErrorToast("RUN-499"), "toast.compactionCancelled");
  assert.equal(manualCompactionErrorToast("CTX-026"), "toast.compactionNothing");
  assert.equal(manualCompactionErrorToast("CTX-024"), null, "a failure goes to the error toast");
  assert.equal(manualCompactionErrorToast("CTX-025"), null);

  const threshold = { conversationId: "c3", runId: "run-t", reason: "threshold", willRetry: false };
  const none = { toast: null, resync: false };
  // By hand reports where it was asked for, never here.
  for (const outcome of ["compacted", "cancelled", "nothing_to_compact", "failed"]) {
    assert.deepEqual(
      automaticCompactionEndEffects(endOf({ ...threshold, runId: null, reason: "manual" }, outcome, { savedTokens: 5 }), false),
      none,
      outcome,
    );
  }
  assert.deepEqual(automaticCompactionEndEffects(endOf(threshold, "compacted", { savedTokens: 900 }), false), {
    toast: { key: "toast.compactionAutoDone", params: { saved: (900).toLocaleString() } },
    resync: true,
  });
  assert.deepEqual(automaticCompactionEndEffects(endOf(threshold, "compacted"), false), {
    toast: { key: "toast.compactionAutoDoneUnknown" },
    resync: true,
  });
  // Inside a streaming reply: the reply refreshes the tree when it ends.
  assert.deepEqual(automaticCompactionEndEffects(endOf(threshold, "compacted", { savedTokens: 900 }), true).resync, false);
  // The in-run overflow recovery is an overflow too; it never claims the context was only near its limit.
  assert.equal(
    automaticCompactionEndEffects(endOf({ ...threshold, reason: "overflow", willRetry: true }, "compacted", { savedTokens: 9 }), true).toast.key,
    "toast.compactionOverflowDone",
  );
  // Stopping the one after a reply is reported here; stopping a streaming reply by the run.
  assert.deepEqual(automaticCompactionEndEffects(endOf(threshold, "cancelled"), false), {
    toast: { key: "toast.compactionCancelled" },
    resync: false,
  });
  assert.deepEqual(automaticCompactionEndEffects(endOf(threshold, "cancelled"), true), none);
  // Automatic failures and empty results already arrive as run notices.
  assert.deepEqual(automaticCompactionEndEffects(endOf(threshold, "failed"), false), none);
  assert.deepEqual(automaticCompactionEndEffects(endOf(threshold, "nothing_to_compact"), false), none);
});

test("[CTX-UX-01] a compaction whose reply would not stop and an empty one get their own explanation", async () => {
  const { describeAppError, en } = await load();
  const t = (key) => en[key] ?? key;
  for (const [code, key] of [
    ["CTX-025", "compactionNotStopped"],
    ["CTX-026", "nothingToCompact"],
    ["CTX-029", "replyWhileCompacting"],
  ]) {
    const view = describeAppError({ code, class: "user_fixable", message: `[${code}] words`, detail: "words", causes: [] }, t);
    assert.equal(view.summary, en[`error.${key}.summary`], code);
    assert.equal(view.nextStep, en[`error.${key}.next`], code);
  }
});

test("[LIFE-01] a delete refused because the reply would not stop gets its own explanation", async () => {
  const { describeAppError, en } = await load();
  const t = (key) => en[key] ?? key;
  const view = describeAppError({ code: "APP-016", class: "user_fixable", message: "[APP-016] words", detail: "words", causes: [] }, t);
  assert.equal(view.summary, en["error.deleteNotStopped.summary"]);
  assert.equal(view.nextStep, en["error.deleteNotStopped.next"]);
});

test("[CTX-UX-01] the compact button's instructions and /compact's are read the same way (pi)", async () => {
  const { compactInstructions, parseCompactCommand } = await load();
  assert.equal(compactInstructions("  keep the schema decisions \n"), "keep the schema decisions");
  assert.equal(compactInstructions("   "), null);
  assert.equal(compactInstructions(""), null);
  assert.deepEqual(parseCompactCommand("/compact  keep the schema decisions \n"), {
    instructions: compactInstructions("  keep the schema decisions \n"),
  });
});

test("[CTX-UX-01] a send while compacting by hand waits in the queue, as pi queues input during compaction", async () => {
  const { queuesForCompaction, useCompactionStore, isCompactingByHand } = await load();
  useCompactionStore.getState().start({ conversationId: "q1", runId: null, reason: "manual", willRetry: false });
  assert.equal(queuesForCompaction(isCompactingByHand(useCompactionStore.getState(), "q1")), true);
  // An automatic compaction does not hold a send back.
  useCompactionStore.getState().start({ conversationId: "q2", runId: "run-9", reason: "threshold", willRetry: false });
  assert.equal(queuesForCompaction(isCompactingByHand(useCompactionStore.getState(), "q2")), false);
  // The backend refused the send because a compaction by hand had just begun.
  assert.equal(queuesForCompaction(false, "CTX-029"), true);
  assert.equal(queuesForCompaction(false, "NET-018"), false);
  assert.equal(queuesForCompaction(false, null), false);
});

async function bundleDrawerHarness(dir) {
  // The entry lives inside the repo so react resolves from its node_modules.
  await mkdir(outDir, { recursive: true });
  const entry = path.join(outDir, "drawer-entry.tsx");
  await writeFile(entry, `
import React from "react";
import { createRoot } from "react-dom/client";
import { I18nProvider } from "@/core/i18n";
import { TokenBudgetDrawer } from "@/features/context/TokenBudgetDrawer";
import type { MessageNode } from "@/core/bindings";
const w = window as unknown as { compactions: (string | null)[] };
w.compactions = [];
const path: MessageNode[] = [{
  id: "m1", conversationId: "c1", parentId: null, childrenIds: [], activeChildId: null, role: "user", model: null,
  content: "Design the schema", reasoning: null, mutedFromContext: false, tokenCount: 4, attachments: [],
  tokenUsage: null, createdAt: "2026-12-03T00:00:00Z",
}];
createRoot(document.getElementById("root")!).render(
  <I18nProvider initialLocale="en">
    <TokenBudgetDrawer open onClose={() => {}} conversationId="c1" budget={null}
      activePath={path} onToggleMute={() => {}}
      onCompactHistory={async (instructions) => { w.compactions.push(instructions); return true; }} />
  </I18nProvider>,
);
`);
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    define: { "process.env.NODE_ENV": JSON.stringify("production") },
    build: {
      outDir: dir,
      emptyOutDir: false,
      minify: false,
      lib: { entry, formats: ["iife"], name: "DrawerHarness", fileName: () => "drawer.js" },
    },
  });
  const html = path.join(dir, "drawer.html");
  await writeFile(html, `<!doctype html><body><div id="root"></div><script src="drawer.js"></script></body>`);
  return pathToFileURL(html).href;
}

test("[CTX-UX-01] the compact button takes instructions too, through the same command as /compact", { timeout: 90_000 }, async (t) => {
  const chromium = chromiumExecutable();
  if (!chromium) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-compact-drawer-"));
  let browser;
  try {
    const url = await bundleDrawerHarness(dir);
    browser = await startTestChromium(chromium, path.join(dir, "chromium"));
    const page = await browser.open(url);
    const pageErrors = [];
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => {
      pageErrors.push(exceptionDetails.exception?.description ?? exceptionDetails.text);
    });
    await page.call("Runtime.enable");
    const field = `document.querySelector('input[aria-label="What the summary should focus on (optional)"]')`;
    await until(() => page.evaluate(`!!${field}`), "the drawer shows an instructions field beside the compact button");
    assert.deepEqual(pageErrors, []);
    await page.evaluate(`${field}.focus()`);
    await page.call("Input.insertText", { text: "  keep the foreign key decisions " });
    await clickButton(page, "body", "Compact History");
    await until(() => page.evaluate("window.compactions.length === 1"), "the button compacts");
    assert.deepEqual(await page.evaluate("window.compactions"), ["keep the foreign key decisions"]);
    await until(() => page.evaluate(`${field}.value === ""`), "the field clears once the compaction was handled");

    // Without instructions the button compacts as /compact alone does; Enter in the field also compacts.
    await clickButton(page, "body", "Compact History");
    await until(() => page.evaluate("window.compactions.length === 2"), "the button compacts again");
    await page.evaluate(`${field}.focus()`);
    await page.call("Input.insertText", { text: "tests only" });
    await page.call("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
    await page.call("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
    await until(() => page.evaluate("window.compactions.length === 3"), "Enter in the field compacts");
    assert.deepEqual(await page.evaluate("window.compactions"), ["keep the foreign key decisions", null, "tests only"]);
  } finally {
    await browser?.stop();
    await rm(dir, { recursive: true, force: true });
  }
});
