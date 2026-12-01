// Card 1.7 / M18 R5: Verify interrupted-run UI helpers, continuation prompt, and trilingual i18n keys.
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import os from "node:os";
import { pathToFileURL } from "node:url";
import { build } from "vite";

const repo = process.cwd();

async function loadInterruptedRunModule() {
  const outDir = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-run-recovery-ui-"));
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: {
      alias: {
        "@": path.join(repo, "src"),
      },
    },
    ssr: {
      noExternal: true,
    },
    build: {
      outDir,
      emptyOutDir: true,
      ssr: true,
      rollupOptions: {
        input: path.join(repo, "src/features/chat/interruptedRun.ts"),
        output: { format: "es", entryFileNames: "interruptedRun.mjs" },
      },
    },
  });
  return import(pathToFileURL(path.join(outDir, "interruptedRun.mjs")).href);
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
  const outDir = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-i18n-r5-"));
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: {
      alias: {
        "@": path.join(repo, "src"),
      },
    },
    ssr: {
      noExternal: true,
    },
    build: {
      outDir,
      emptyOutDir: true,
      ssr: true,
      rollupOptions: {
        input: path.join(repo, "src/core/i18n/index.ts"),
        output: { format: "es", entryFileNames: "i18n.mjs" },
      },
    },
  });
  const { createTranslator } = await import(pathToFileURL(path.join(outDir, "i18n.mjs")).href);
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
