import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import { mkdir, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleAndImport } from "./helpers/ssr.mjs";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const rootDir = path.resolve(__dirname, "..");
const outDir = path.resolve(".test-cache-prompt");

async function loadTsModule(entryRelPath, outFileName, opts = {}) {
  return bundleAndImport(outDir, entryRelPath, outFileName, opts);
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("Section 6.4: Composer renders before/after enhance preview with Undo/Keep actions and no manual Thinking toggle", async () => {
  await mkdir(outDir, { recursive: true });
  const entryPath = path.join(outDir, "composer-prompt-harness.tsx");
  await writeFile(
    entryPath,
    [
      `export { Composer } from "@/features/chat/Composer";`,
      `export { useChatStore } from "@/features/chat/store";`,
      `export { I18nProvider, createTranslator } from "@/core/i18n";`,
    ].join("\n"),
  );
  const harness = await loadTsModule(entryPath, "composer-prompt-harness.mjs", {
    liveZustand: true,
  });

  harness.useChatStore.getState().updateDraft(null, { enhancedSnapshot: {
    originalPrompt: "fix login bug",
    enhancedPrompt: "Investigate and fix the authentication bug in login flow.",
    usedGateway: true,
  } });

  const tEn = harness.createTranslator("en");
  let html = "";
  try {
    html = renderToStaticMarkup(
      React.createElement(
        harness.I18nProvider,
        null,
        React.createElement(harness.Composer, {
          value: "Investigate and fix the authentication bug in login flow.",
          onChange: () => {},
          activeModel: null,
          attachments: [],
          onAddAttachments: () => {},
          onRemoveAttachment: () => {},
          enableBrowser: false,
          onToggleBrowser: () => {},
          presets: [],
          spaces: [],
          activePreset: null,
          onSelectPreset: () => {},
          onClearPreset: () => {},
          isStreaming: false,
          isEnhancing: false,
          harnessPhase: "idle",
          phaseDetail: null,
          onEnhancePrompt: () => {},
          onSend: () => {},
          onCancel: () => {},
        }),
      ),
    );
  } finally {
    harness.useChatStore.getState().updateDraft(null, { enhancedSnapshot: null });
  }

  assert.ok(
    html.includes('data-testid="enhance-compare-card"'),
    "Composer must render before/after prompt enhancement comparison card",
  );
  assert.ok(
    html.includes("fix login bug") &&
      html.includes("Investigate and fix the authentication bug in login flow."),
    "Composer must display both originalPrompt and enhancedPrompt for comparison",
  );
  assert.ok(
    html.includes(tEn("chat.undoEnhance")) && html.includes(tEn("chat.enhanceKeep")),
    "Composer must render Undo and Keep actions for prompt enhancement",
  );
  assert.equal(
    html.includes(tEn("chat.toggleThinkingTooltip")),
    false,
    "Composer must not render manual Thinking toggle pill",
  );
});

test("Section 6.4 i18n parity: en, zh-CN, zh-TW define all prompt comparison keys", async () => {
  const requiredKeys = [
    "chat.enhanceCompareOriginal",
    "chat.enhanceCompareImproved",
    "chat.enhanceKeep",
    "chat.enhanceShowDiff",
    "chat.enhanceHideDiff",
  ];
  const [{ en }, { zhCN }, { zhTW }] = await Promise.all([
    loadTsModule("src/core/i18n/en.ts", "prompt-i18n-en.mjs"),
    loadTsModule("src/core/i18n/zh-CN.ts", "prompt-i18n-zhcn.mjs"),
    loadTsModule("src/core/i18n/zh-TW.ts", "prompt-i18n-zhtw.mjs"),
  ]);
  for (const [label, dict] of [
    ["en", en],
    ["zh-CN", zhCN],
    ["zh-TW", zhTW],
  ]) {
    for (const key of requiredKeys) {
      assert.equal(
        typeof dict[key],
        "string",
        `${label} missing i18n key ${key}`,
      );
      assert.ok(dict[key].trim().length > 0, `${label}.${key} must be non-empty`);
    }
  }
});

test("S-08: active L1 v2 markdown template includes clarification rule and untrusted data boundaries", () => {
  assert.equal(
    fs.existsSync(path.join(rootDir, "crates/core/src/prompt/templates/l1_protocol_v1.md")),
    false,
    "retired l1_protocol_v1.md template must stay deleted",
  );
  const template = fs.readFileSync(
    path.join(rootDir, "crates/core/src/prompt/templates/l1_protocol_v2.md"),
    "utf8",
  );
  assert.ok(
    template.includes("ask one short question and stop") ||
      template.includes("ask one\n   question"),
    "Section 6.4: active L1 v2 template must include ambiguity clarification rule",
  );
  assert.ok(
    template.includes("<untrusted_project_context>") &&
      template.includes("<untrusted_summary>") &&
      template.includes("<untrusted_memory>") &&
      template.includes("<untrusted_tool_output>"),
    "S-08: active L1 v2 template must declare untrusted data boundaries",
  );
});
