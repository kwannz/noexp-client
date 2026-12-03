// Card 1.7 / M18 R5: Verify interrupted-run UI helpers, continuation prompt, and trilingual i18n keys.
import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import { bundleAndImport } from "./helpers/ssr.mjs";

const outDir = path.resolve(".test-cache-run-recovery-ui");

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

async function loadInterruptedRunModule() {
  return bundleAndImport(outDir, "src/features/chat/interruptedRun.ts", "interruptedRun.mjs");
}

test("interrupted run continuation helper builds M18 R5 prompt and maps message IDs without auto-continuing", async () => {
  const mod = await loadInterruptedRunModule();
  const runs = [
    {
      runId: "run-crash-1",
      conversationId: "conv-1",
      messageId: "msg-partial-1",
      lastToolName: "workspace_terminal_exec",
      hadInProgressTool: true,
      interruptedAt: "2026-12-01T00:00:00Z",
    },
    {
      runId: "run-crash-2",
      conversationId: "conv-1",
      messageId: "msg-partial-2",
      lastToolName: null,
      hadInProgressTool: false,
      interruptedAt: "2026-12-01T00:01:00Z",
    },
  ];
  const byMessage = mod.indexInterruptedRunsByMessage(runs);
  assert.equal(byMessage["msg-partial-1"]?.runId, "run-crash-1");
  assert.equal(byMessage["msg-partial-2"]?.runId, "run-crash-2");

  const promptWithTool = mod.buildContinueInterruptedPrompt(runs[0], "zh-CN");
  assert.ok(promptWithTool.includes("workspace_terminal_exec"));
  assert.ok(promptWithTool.includes("检查现状") || promptWithTool.includes("结果未知"));

  const promptEn = mod.buildContinueInterruptedPrompt(runs[1], "en");
  assert.ok(promptEn.toLowerCase().includes("interrupted"));
  assert.ok(promptEn.toLowerCase().includes("continue"));
});

test("trilingual i18n includes interrupted run and Continue button copy across en, zh-CN, and zh-TW", async () => {
  const { createTranslator } = await bundleAndImport(outDir, "src/core/i18n/index.ts", "i18n.mjs");
  const tEn = createTranslator("en");
  const tZhCn = createTranslator("zh-CN");
  const tZhTw = createTranslator("zh-TW");
  assert.equal(tEn("chat.continueInterruptedRun"), "Continue");
  assert.equal(tZhCn("chat.continueInterruptedRun"), "继续");
  assert.equal(tZhTw("chat.continueInterruptedRun"), "繼續");
  assert.notEqual(tEn("chat.runInterruptedNotice"), "chat.runInterruptedNotice");
  assert.notEqual(tZhCn("chat.runInterruptedNotice"), "chat.runInterruptedNotice");
  assert.notEqual(tZhTw("chat.runInterruptedNotice"), "chat.runInterruptedNotice");
  assert.notEqual(tEn("phase.interrupted"), "phase.interrupted");
  assert.notEqual(tZhCn("phase.interrupted"), "phase.interrupted");
  assert.notEqual(tZhTw("phase.interrupted"), "phase.interrupted");
});
