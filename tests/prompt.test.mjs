import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const rootDir = path.resolve(__dirname, "..");

function readRepoFile(relPath) {
  return fs.readFileSync(path.join(rootDir, relPath), "utf8");
}

test("Section 6.4: Composer removes manual Thinking toggle pill and renders before/after enhance preview", () => {
  const composer = readRepoFile("src/features/chat/Composer.tsx");

  assert.equal(
    composer.includes("toggleThinkingTooltip"),
    false,
    "Composer must not render the manual Thinking toggle pill",
  );
  assert.equal(
    composer.includes('"tool:thinking"'),
    false,
    "Composer @ mention menu must not include manual thinking toggle",
  );
  assert.ok(
    composer.includes('data-testid="enhance-compare-card"'),
    "Composer must render before/after prompt enhancement comparison card",
  );
  assert.ok(
    composer.includes("enhancedSnapshot.originalPrompt") &&
      composer.includes("enhancedSnapshot.enhancedPrompt"),
    "Composer must display both originalPrompt and enhancedPrompt for comparison",
  );
  assert.ok(
    composer.includes('t("chat.undoEnhance")') &&
      composer.includes('t("chat.enhanceKeep")'),
    "Composer must expose Undo and Keep actions for prompt enhancement",
  );
});

test("Section 6.4 i18n parity: en, zh-CN, zh-TW define all prompt comparison keys", () => {
  const requiredKeys = [
    "chat.enhanceCompareOriginal",
    "chat.enhanceCompareImproved",
    "chat.enhanceKeep",
    "chat.enhanceShowDiff",
    "chat.enhanceHideDiff",
  ];
  for (const localeFile of [
    "src/core/i18n/en.ts",
    "src/core/i18n/zh-CN.ts",
    "src/core/i18n/zh-TW.ts",
  ]) {
    const src = readRepoFile(localeFile);
    for (const key of requiredKeys) {
      assert.ok(
        src.includes(`"${key}"`),
        `${localeFile} missing i18n key ${key}`,
      );
    }
  }
});

test("T-08 & S-08: enhance_prompt_local removed, zero .ok()? swallowing in enhancer, versioned L1 template present", () => {
  const compiler = readRepoFile("crates/core/src/prompt/compiler.rs");
  const enhancer = readRepoFile("crates/net/src/enhancer.rs");
  const template = readRepoFile(
    "crates/core/src/prompt/templates/l1_protocol_v1.md",
  );

  assert.equal(
    compiler.includes("enhance_prompt_local"),
    false,
    "T-08: silent local template fallback enhance_prompt_local must be removed",
  );
  assert.equal(
    enhancer.includes(".ok()?"),
    false,
    "T-08: enhancer.rs must return explicit coded errors instead of .ok()?",
  );
  assert.ok(
    template.includes("ask one concise clarifying question"),
    "Section 6.4: versioned L1 template must include ambiguity clarification rule",
  );
  assert.ok(
    template.includes("<untrusted_summary>") &&
      template.includes("<untrusted_memory>") &&
      template.includes("<untrusted_tool_output>"),
    "S-08: versioned L1 template must declare untrusted data boundaries",
  );
});
