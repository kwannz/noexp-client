import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import { readFile, rm } from "node:fs/promises";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";

const rootDir = path.resolve(".");
const outDir = path.join(rootDir, ".test-cache-models-catalog");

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

const makeModel = (id, name = id) => ({
  id,
  name,
  provider: "openai",
  tags: ["Gateway"],
  billingMultiplier: 1.0,
  contextWindow: 128_000,
  inputPricePer1k: 0.002,
  outputPricePer1k: 0.008,
  isEstimated: true,
});

test("[2.5.4f] Model catalog UI renders live gateway models, updates on change, and shows trilingual unconfigured/unavailable states without static defaults", async () => {
  try {
    const [modelsMod, i18nMod, paletteMod, topNavMod, settingsMod] = await Promise.all([
      loadTs("src/core/models.ts", "models.mjs"),
      loadTs("src/core/i18n/index.ts", "i18n.mjs"),
      loadTs("src/features/models/ModelCommandPalette.tsx", "palette.mjs"),
      loadTs("src/app/TopNav.tsx", "topNav.mjs"),
      loadTs("src/features/settings/SettingsDrawer.tsx", "settings.mjs"),
    ]);

    // 1. resolveActiveModel must NOT fabricate a fake model when gateway catalog is empty
    assert.equal(typeof modelsMod.resolveActiveModel, "function");
    assert.equal(modelsMod.resolveActiveModel([], "claude-sonnet-4", []), null);
    assert.equal(modelsMod.resolveActiveModel([], "", []), null);
    const liveA = makeModel("m-alpha", "Model Alpha");
    const liveB = makeModel("m-beta", "Model Beta");
    const liveG = makeModel("m-gamma", "Model Gamma");
    assert.equal(modelsMod.resolveActiveModel([liveA, liveB], "m-beta", [])?.id, "m-beta");
    assert.equal(modelsMod.resolveActiveModel([liveG], "m-alpha", [])?.id, "m-gamma");

    // 2. Trilingual i18n keys for unconfigured and unavailable states must exist in en / zh-CN / zh-TW
    for (const [loc, uncfgNeed, unavailNeed] of [
      ["en", "Gateway not configured", "Unable to fetch model list"],
      ["zh-CN", "未配置网关", "无法获取模型列表"],
      ["zh-TW", "尚未設定閘道", "無法取得模型清單"],
    ]) {
      const t = i18nMod.createTranslator(loc);
      assert.ok(t("models.unconfiguredTitle").includes(uncfgNeed), `${loc} unconfiguredTitle`);
      assert.ok(t("models.unavailableTitle").includes(unavailNeed), `${loc} unavailableTitle`);
      assert.ok(t("models.unconfiguredShort").trim().length > 0, `${loc} unconfiguredShort`);
      assert.ok(t("models.unavailableShort").trim().length > 0, `${loc} unavailableShort`);
    }

    // 3. ModelCommandPalette renders live gateway list and updates strictly when gateway list changes
    const renderPalette = (extraProps) =>
      renderToStaticMarkup(
        React.createElement(
          i18nMod.I18nProvider,
          null,
          React.createElement(paletteMod.ModelCommandPalette, {
            open: true,
            onClose: () => {},
            models: [],
            activeModelId: "",
            pinnedModelIds: [],
            customModelIds: [],
            gatewayBaseUrl: "http://127.0.0.1:4321/v1",
            isLiveSynced: false,
            onSelectModel: () => {},
            onTogglePinModel: () => {},
            onAddCustomModel: () => {},
            onRemoveCustomModel: () => {},
            onSyncModels: async () => {},
            isSyncingModels: false,
            ...extraProps,
          }),
        ),
      );

    const htmlLive1 = renderPalette({
      models: [liveA, liveB],
      activeModelId: "m-alpha",
      isLiveSynced: true,
      catalogStatus: "synced",
    });
    assert.ok(htmlLive1.includes("m-alpha"));
    assert.ok(htmlLive1.includes("m-beta"));
    assert.ok(!htmlLive1.includes("Claude Sonnet 4"));
    assert.ok(!htmlLive1.includes("DeepSeek R1"));

    const htmlLive2 = renderPalette({
      models: [liveG],
      activeModelId: "m-gamma",
      isLiveSynced: true,
      catalogStatus: "synced",
    });
    assert.ok(htmlLive2.includes("m-gamma"));
    assert.ok(!htmlLive2.includes("m-alpha"));
    assert.ok(!htmlLive2.includes("m-beta"));

    // 4. Unconfigured state shows clear gateway-not-configured message (zero static models)
    const htmlUncfg = renderPalette({
      models: [],
      gatewayBaseUrl: "",
      isLiveSynced: false,
      catalogStatus: "unconfigured",
      onOpenSettings: () => {},
    });
    assert.ok(htmlUncfg.includes("Gateway not configured") || htmlUncfg.includes("未配置网关"));
    assert.ok(!htmlUncfg.includes("Claude Sonnet 4"));
    assert.ok(!htmlUncfg.includes("GPT-4.1"));

    // 5. Unavailable/error state shows clear error message & detail (zero static models)
    const htmlErr = renderPalette({
      models: [],
      isLiveSynced: false,
      catalogStatus: "error",
      catalogError: "NET-011: Gateway /v1/models returned HTTP 500",
    });
    assert.ok(htmlErr.includes("Unable to fetch model list") || htmlErr.includes("无法获取模型列表"));
    assert.ok(htmlErr.includes("NET-011: Gateway /v1/models returned HTTP 500"));
    assert.ok(!htmlErr.includes("Claude Sonnet 4"));

    // 6. TopNav displays truthful unavailable/unconfigured label when activeModel is null
    const renderTopNav = (catalogStatus) =>
      renderToStaticMarkup(
        React.createElement(
          i18nMod.I18nProvider,
          null,
          React.createElement(topNavMod.TopNav, {
            sidebarOpen: true,
            onToggleSidebar: () => {},
            activeModel: null,
            modelCatalogStatus: catalogStatus,
            modelPaletteOpen: false,
            onToggleModelPalette: () => {},
            budget: null,
            budgetOpen: false,
            onToggleBudgetDrawer: () => {},
            activeSshProfile: null,
            sshOpen: false,
            onToggleSshDrawer: () => {},
            splitOpen: false,
            splitTab: "browser",
            hasReadyArtifact: false,
            onToggleSplit: () => {},
            config: null,
            settingsOpen: false,
            onToggleSettings: () => {},
            resolvedTheme: "dark",
            onToggleQuickTheme: () => {},
            pendingApprovalCount: 0,
            gatewayConnected: false,
          }),
        ),
      );
    const navUncfg = renderTopNav("unconfigured");
    assert.ok(navUncfg.includes("Gateway unconfigured") || navUncfg.includes("未配置网关"));
    assert.ok(!navUncfg.includes("claude-sonnet-4"));
    const navErr = renderTopNav("error");
    assert.ok(navErr.includes("Models unavailable") || navErr.includes("无法获取模型列表"));

    // 7. SettingsDrawer displays explicit unavailable notice when gateway model fetch fails
    const settingsHtml = renderToStaticMarkup(
      React.createElement(
        i18nMod.I18nProvider,
        null,
        React.createElement(settingsMod.SettingsDrawer, {
          open: true,
          onClose: () => {},
          config: {
            gatewayBaseUrl: "http://127.0.0.1:4321/v1",
            apiKey: "",
            hasApiKey: false,
            apiKeyHint: null,
            keychainDegraded: false,
            globalUserRules: "",
            balanceUsd: 0,
            defaultModel: "",
            maxSelfHealRetries: 2,
            defaultPermissionMode: "collaborate",
            commandAllowPrefixes: [],
            commandDenyPrefixes: [],
            strictGrounding: false,
          },
          models: [],
          modelCatalogStatus: "error",
          modelCatalogError: "NET-011: HTTP 500",
          theme: "dark",
          onThemeChange: () => {},
          onSaveConfig: async () => true,
          onSyncModels: async () => {},
          onTestConnection: async () => ({ ok: false, latencyMs: 1, modelCount: 0, models: [] }),
          isSyncingModels: false,
        }),
      ),
    );
    assert.ok(settingsHtml.includes("Unable to fetch model list") || settingsHtml.includes("无法获取模型列表"));
    assert.ok(settingsHtml.includes("NET-011: HTTP 500"));
  } finally {
    await rm(outDir, { recursive: true, force: true });
  }
});

test("[2.5.4g] README.md and UI i18n align strictly with verified code (no remote telemetry claims or hardcoded milestone copy)", async () => {
  try {
    const [readme, i18nMod] = await Promise.all([
      readFile(path.join(rootDir, "README.md"), "utf8"),
      loadTs("src/core/i18n/index.ts", "i18n-254g.mjs"),
    ]);

    assert.doesNotMatch(
      readme,
      /opt-in remote telemetry/i,
      "README.md must not claim deleted opt-in remote telemetry",
    );
    assert.doesNotMatch(
      readme,
      /Remote reporting.*disabled by default/i,
      "README.md must not claim deleted remote reporting tiers",
    );
    assert.doesNotMatch(
      readme,
      /Activity Monitor & Telemetry/i,
      "README.md heading must not advertise deleted Telemetry",
    );
    assert.match(
      readme,
      /12 enforced/,
      "README.md must accurately document all 12 enforced pnpm check gates",
    );
    assert.match(
      readme,
      /\/v1\/models/,
      "README.md must document dynamic gateway /v1/models discovery",
    );

    const tZhCn = i18nMod.createTranslator("zh-CN");
    assert.ok(
      !tZhCn("feedback.drawerTitle").includes("上报"),
      "zh-CN feedback.drawerTitle must not imply remote telemetry upload",
    );
  } finally {
    await rm(outDir, { recursive: true, force: true });
  }
});
