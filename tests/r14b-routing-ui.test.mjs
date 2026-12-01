import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import { rm } from "node:fs/promises";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";

const rootDir = path.resolve(".");
const outDir = path.join(rootDir, ".test-cache-r14b-routing-ui");

async function loadTs(entryRelPath, outFileName) {
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.join(rootDir, "src") } },
    build: {
      outDir,
      emptyOutDir: false,
      ssr: true,
      rollupOptions: {
        input: path.join(rootDir, entryRelPath),
        output: { format: "es", entryFileNames: outFileName },
      },
    },
  });
  return import(`${path.join(outDir, outFileName)}?t=${Date.now()}-${Math.random()}`);
}

const baseConfig = () => ({
  gatewayBaseUrl: "https://api.openai.com/v1",
  apiKey: "",
  hasApiKey: true,
  apiKeyHint: "sk-...1234",
  keychainDegraded: false,
  globalUserRules: "",
  balanceUsd: 10,
  defaultModel: "claude-sonnet-4",
  maxSelfHealRetries: 2,
  defaultPermissionMode: "collaborate",
  commandAllowPrefixes: [],
  commandDenyPrefixes: [],
  strictGrounding: false,
  auxiliaryModel: null,
  commitModel: null,
  defaultReasoningEffort: "default",
  commitStyle: "repo_conventions",
});

test("[R14b] SettingsDrawer dirty detection, ModelRoutingSection, ReasoningEffortPill filtering, and trilingual i18n", async () => {
  try {
    const [modelsMod, i18nMod, settingsMod, routingMod, effortPillMod] = await Promise.all([
      loadTs("src/core/models.ts", "models.mjs"),
      loadTs("src/core/i18n/index.ts", "i18n.mjs"),
      loadTs("src/features/settings/SettingsDrawer.tsx", "settings.mjs"),
      loadTs("src/features/settings/ModelRoutingSection.tsx", "routing.mjs"),
      loadTs("src/features/chat/ReasoningEffortPill.tsx", "effortPill.mjs"),
    ]);

    // 1. isSettingsDraftDirty detects changes across all 4 new R14b config fields.
    const orig = baseConfig();
    assert.equal(settingsMod.isSettingsDraftDirty({ ...orig }, orig), false);
    assert.equal(
      settingsMod.isSettingsDraftDirty({ ...orig, auxiliaryModel: "gpt-4.1-mini" }, orig),
      true,
    );
    assert.equal(
      settingsMod.isSettingsDraftDirty({ ...orig, commitModel: "claude-3-5-haiku" }, orig),
      true,
    );
    assert.equal(
      settingsMod.isSettingsDraftDirty({ ...orig, defaultReasoningEffort: "high" }, orig),
      true,
    );
    assert.equal(
      settingsMod.isSettingsDraftDirty({ ...orig, commitStyle: "conventional_commits" }, orig),
      true,
    );

    // 2. getSupportedEfforts & clampReasoningEffort respect ModelSpec.supportedEfforts.
    const gpt41 = {
      id: "gpt-4.1",
      name: "GPT-4.1",
      provider: "openai",
      tags: ["Vision", "Tools"],
      billingMultiplier: 1,
      contextWindow: 128000,
      inputPricePer1k: 0.002,
      outputPricePer1k: 0.008,
      isEstimated: false,
      supportedEfforts: ["default"],
    };
    const o3Mini = {
      ...gpt41,
      id: "o3-mini",
      name: "o3-mini",
      tags: ["Reasoning"],
      supportedEfforts: ["default", "low", "medium", "high"],
    };
    const claude = {
      ...gpt41,
      id: "claude-sonnet-4",
      name: "Claude Sonnet 4",
      provider: "claude",
      tags: ["Reasoning"],
      supportedEfforts: ["default", "low", "medium", "high", "max"],
    };

    assert.deepEqual(modelsMod.getSupportedEfforts(gpt41), ["default"]);
    assert.deepEqual(modelsMod.getSupportedEfforts(o3Mini), ["default", "low", "medium", "high"]);
    assert.deepEqual(modelsMod.getSupportedEfforts(claude), ["default", "low", "medium", "high", "max"]);
    assert.equal(modelsMod.clampReasoningEffort("max", modelsMod.getSupportedEfforts(o3Mini)), "high");
    assert.equal(modelsMod.clampReasoningEffort("high", modelsMod.getSupportedEfforts(gpt41)), "default");

    // 3. ReasoningEffortPill hides for non-reasoning models and renders clamped label for reasoning models.
    const hiddenHtml = renderToStaticMarkup(
      React.createElement(
        i18nMod.I18nProvider,
        null,
        React.createElement(effortPillMod.ReasoningEffortPill, {
          activeModel: gpt41,
          effort: "high",
        }),
      ),
    );
    assert.equal(hiddenHtml, "");

    const o3Html = renderToStaticMarkup(
      React.createElement(
        i18nMod.I18nProvider,
        null,
        React.createElement(effortPillMod.ReasoningEffortPill, {
          activeModel: o3Mini,
          effort: "max",
        }),
      ),
    );
    assert.ok(o3Html.includes('data-reasoning-effort="high"'), o3Html);

    // 4. ModelRoutingSection renders auxiliary/commit selectors and default effort / commit style controls.
    const routingHtml = renderToStaticMarkup(
      React.createElement(
        i18nMod.I18nProvider,
        null,
        React.createElement(routingMod.ModelRoutingSection, {
          draft: { ...orig, auxiliaryModel: "gpt-4.1", commitStyle: "conventional_commits" },
          models: [gpt41, o3Mini, claude],
          onChange: () => {},
        }),
      ),
    );
    assert.ok(routingHtml.includes('data-testid="settings-auxiliary-model"'));
    assert.ok(routingHtml.includes('data-testid="settings-commit-model"'));
    assert.ok(routingHtml.includes("GPT-4.1"));

    // 5. All new keys exist in en / zh-CN / zh-TW with non-empty localized text.
    const keys = [
      "settings.routingTitle",
      "settings.auxiliaryModelLabel",
      "settings.followActiveModel",
      "settings.commitModelLabel",
      "settings.defaultEffortLabel",
      "settings.commitStyleLabel",
      "settings.commitStyle.repo_conventions",
      "settings.commitStyle.conventional_commits",
      "settings.commitStyle.custom",
      "effort.default",
      "effort.low",
      "effort.medium",
      "effort.high",
      "effort.max",
      "effort.selectorTitle",
    ];
    for (const loc of ["en", "zh-CN", "zh-TW"]) {
      const t = i18nMod.createTranslator(loc);
      for (const k of keys) {
        const val = t(k);
        assert.ok(val && val !== k, `${loc} missing key ${k}`);
      }
    }
  } finally {
    await rm(outDir, { recursive: true, force: true });
  }
});
