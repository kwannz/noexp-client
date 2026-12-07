/**
 * 职责：`isGatewayConfigured` 真值表与 `draftMemory` 多供应商密钥零持久化不变量的 `fast-check` 属性测试。
 * 边界与依赖：位于 `tests/props/`，通过 `bundleHarness` 加载真实 `@/core/transport` 与 `@/features/settings/draftMemory`，使用内存 `sessionStorage` 桩件。
 * 核心不变量/约束：`isGatewayConfigured` 与 `NOEXP 就绪 ∨ ∃已启用且就绪的供应商` 严格等价；`draftMemory` 永不将任何供应商 `apiKey`、`hasApiKey` 或 `apiKeyHint` 写入 `sessionStorage`。
 */
import test from "node:test";
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import fc from "fast-check";
import { bundleHarness } from "../helpers/ssr.mjs";

const cacheRoot = path.resolve(".test-cache");
await mkdir(cacheRoot, { recursive: true });
const outDir = await mkdtemp(path.join(cacheRoot, "providers-m4-prop-"));
test.after(() => rm(outDir, { recursive: true, force: true }));

function installStorageStub() {
  const store = new Map();
  const storage = {
    get length() { return store.size; },
    clear() { store.clear(); },
    getItem(k) { return store.has(k) ? store.get(k) : null; },
    key(i) { return Array.from(store.keys())[i] ?? null; },
    removeItem(k) { store.delete(k); },
    setItem(k, v) { store.set(k, String(v)); },
  };
  globalThis.sessionStorage = storage;
  return storage;
}

const storage = installStorageStub();

const mod = await bundleHarness(outDir, "providers-m4", [
  'export { isGatewayConfigured } from "@/core/transport";',
  'export { rememberSettingsDraft, restoreSettingsDraft, sanitizeProvidersForDraft, clearSettingsDraft } from "@/features/settings/draftMemory";',
  'export { I18nProvider, createTranslator } from "@/core/i18n";',
  'export { ProvidersSection } from "@/features/settings/ProvidersSection";',
  'export { ModelCommandPalette } from "@/features/models/ModelCommandPalette";',
  'export { FanoutLauncherModal } from "@/features/fanout/FanoutLauncherModal";',
  'export { GroupRoomModal } from "@/features/chat/GroupRoomModal";',
], { liveZustand: true });

const secretArb = fc.string({ minLength: 4, maxLength: 32 }).map((s) => `sk-secret-${s.replace(/[^a-zA-Z0-9]/g, "x")}`);
const whitespaceOrEmptyArb = fc.constantFrom("", " ", "  \t\n ", "\n");
const apiKeyArb = fc.oneof(whitespaceOrEmptyArb, secretArb);

const providerArb = fc.record({
  id: fc.stringMatching(/^[a-z0-9][a-z0-9_-]{1,12}$/),
  name: fc.string({ minLength: 1, maxLength: 20 }),
  apiKind: fc.constantFrom("openai_completions", "noexp_responses"),
  baseUrl: fc.webUrl({ validSchemes: ["https"] }),
  apiKey: apiKeyArb,
  hasApiKey: fc.boolean(),
  apiKeyHint: fc.option(fc.string({ minLength: 1, maxLength: 8 }), { nil: null }),
  enabled: fc.boolean(),
});

function makeBaseConfig(overrides = {}) {
  return {
    gatewayBaseUrl: "https://ai.noexp.net",
    apiKey: "",
    hasApiKey: false,
    gatewayTransport: "websocket",
    gatewayMigrationNotice: false,
    apiKeyHint: null,
    keychainDegraded: false,
    globalUserRules: "",
    defaultModel: "gpt-6.1-terra",
    maxSelfHealRetries: 1,
    defaultPermissionMode: "yolo",
    commandAllowPrefixes: [],
    commandDenyPrefixes: [],
    strictGrounding: true,
    auxiliaryModel: null,
    commitModel: null,
    defaultReasoningEffort: "default",
    commitStyle: "repo_conventions",
    compaction: {
      enabled: true,
      reserve: { kind: "default" },
      keepRecentTokens: 8000,
      modelOverrides: [],
    },
    providers: [],
    ...overrides,
  };
}

test("[PROP-M4-01] isGatewayConfigured matches exact truth table across NOEXP and arbitrary provider lists", () => {
  fc.assert(
    fc.property(
      fc.option(
        fc.record({
          apiKey: apiKeyArb,
          hasApiKey: fc.boolean(),
          providers: fc.option(fc.array(providerArb, { maxLength: 6 }), { nil: undefined }),
        }),
        { nil: null },
      ),
      (cfg) => {
        const expected = cfg !== null && (
          cfg.hasApiKey ||
          cfg.apiKey.trim().length > 0 ||
          Boolean(cfg.providers?.some((p) => p.enabled && (p.hasApiKey || p.apiKey.trim().length > 0)))
        );
        assert.equal(mod.isGatewayConfigured(cfg), expected);
      },
    ),
    { numRuns: 300 },
  );
});

test("[PROP-M4-02] draftMemory never persists any provider or NOEXP apiKey/hasApiKey/apiKeyHint to sessionStorage", () => {
  fc.assert(
    fc.property(
      secretArb,
      fc.array(providerArb, { minLength: 1, maxLength: 5 }),
      fc.array(providerArb, { minLength: 1, maxLength: 5 }),
      (noexpSecret, baseProviders, draftProviders) => {
        storage.clear();
        const uniqueBase = Array.from(new Map(baseProviders.map((p) => [p.id, p])).values());
        const uniqueDraft = Array.from(new Map(draftProviders.map((p) => [p.id, { ...p, apiKey: `${noexpSecret}-${p.id}` }])).values());

        const config = makeBaseConfig({
          apiKey: noexpSecret,
          hasApiKey: true,
          providers: uniqueBase,
        });
        const draft = makeBaseConfig({
          apiKey: `${noexpSecret}-edited`,
          hasApiKey: true,
          defaultModel: "deepseek/deepseek-chat",
          providers: uniqueDraft,
        });

        const ok = mod.rememberSettingsDraft(config, draft);
        assert.equal(ok, true);

        const raw = storage.getItem("noexp-settings-draft-v1");
        if (raw !== null) {
          assert.equal(raw.includes(noexpSecret), false, "sessionStorage must never contain NOEXP or provider apiKey");
          for (const p of uniqueBase) {
            if (p.apiKey.trim()) assert.equal(raw.includes(p.apiKey.trim()), false);
          }
          const parsed = JSON.parse(raw);
          for (const side of [parsed.base, parsed.draft]) {
            assert.equal("apiKey" in side, false);
            assert.equal("hasApiKey" in side, false);
            for (const sp of side.providers ?? []) {
              assert.equal("apiKey" in sp, false);
              assert.equal("hasApiKey" in sp, false);
              assert.equal("apiKeyHint" in sp, false);
            }
          }
        }

        const restored = mod.restoreSettingsDraft(config);
        assert.equal(restored.failed, false);
        assert.equal(restored.draft.apiKey, config.apiKey);
        for (const baseP of uniqueBase) {
          const match = restored.draft.providers.find((p) => p.id === baseP.id);
          if (match) {
            assert.equal(match.apiKey, baseP.apiKey);
            assert.equal(match.hasApiKey, baseP.hasApiKey);
            assert.equal(match.apiKeyHint, baseP.apiKeyHint);
          }
        }
      },
    ),
    { numRuns: 150 },
  );
});

const multiProviderModels = [
  {
    id: "gpt-6.1-terra",
    name: "GPT 6.1 Terra",
    provider: "openai",
    providerId: "noexp",
    contextWindow: 200000,
    kind: "chat",
    isEstimated: false,
    supportedEfforts: ["default", "high"],
    defaultEffort: "default",
    unsupportedEfforts: [],
  },
  {
    id: "deepseek/deepseek-chat",
    name: "DeepSeek Chat",
    provider: "deepseek",
    providerId: "deepseek",
    contextWindow: 64000,
    kind: "chat",
    isEstimated: false,
    supportedEfforts: ["default"],
    defaultEffort: "default",
    unsupportedEfforts: [],
  },
  {
    id: "openrouter/claude-sonnet",
    name: "Claude Sonnet",
    provider: "openrouter",
    providerId: "openrouter",
    contextWindow: 200000,
    kind: "chat",
    isEstimated: false,
    supportedEfforts: ["default"],
    defaultEffort: "default",
    unsupportedEfforts: [],
  },
];

test("[M4-UI-01] ProvidersSection renders DeepSeek built-in card, custom provider card with delete, and add button", () => {
  const html = renderToStaticMarkup(
    React.createElement(
      mod.I18nProvider,
      { initialLocale: "zh-CN" },
      React.createElement(mod.ProvidersSection, {
        providers: [
          {
            id: "deepseek",
            name: "DeepSeek",
            apiKind: "openai_completions",
            baseUrl: "https://api.deepseek.com/v1",
            apiKey: "",
            hasApiKey: true,
            enabled: true,
          },
          {
            id: "openrouter",
            name: "OpenRouter",
            apiKind: "openai_completions",
            baseUrl: "https://openrouter.ai/api/v1",
            apiKey: "",
            hasApiKey: false,
            enabled: false,
          },
        ],
        onChange: () => {},
        onTestProvider: async () => ({ ok: true, latencyMs: 12, modelCount: 2, models: [] }),
      }),
    ),
  );
  assert.ok(html.includes('data-testid="provider-card-deepseek"'));
  assert.ok(html.includes('data-testid="provider-card-openrouter"'));
  assert.ok(!html.includes('data-testid="provider-delete-deepseek"'), "built-in deepseek must not have delete button");
  assert.ok(html.includes('data-testid="provider-delete-openrouter"'), "custom provider must have delete button");
  assert.ok(html.includes('data-testid="provider-add-button"'));

  const emptyHtml = renderToStaticMarkup(
    React.createElement(
      mod.I18nProvider,
      { initialLocale: "en" },
      React.createElement(mod.ProvidersSection, {
        providers: [],
        onChange: () => {},
        onTestProvider: async () => ({ ok: true, latencyMs: 10, modelCount: 1, models: [] }),
      }),
    ),
  );
  assert.ok(emptyHtml.includes('data-testid="provider-card-deepseek"'), "empty providers list must still render built-in DeepSeek card");
  assert.ok(!emptyHtml.includes('data-testid="provider-delete-deepseek"'));
});

test("[M4-UI-02] ModelCommandPalette, GroupRoomModal, and FanoutLauncherModal group models by providerId", () => {
  const paletteHtml = renderToStaticMarkup(
    React.createElement(
      mod.I18nProvider,
      { initialLocale: "en" },
      React.createElement(mod.ModelCommandPalette, {
        open: true,
        onClose: () => {},
        models: multiProviderModels,
        activeModelId: "gpt-6.1-terra",
        canChoose: true,
        onSelect: () => {},
        catalogStatus: "synced",
        catalogError: null,
        onOpenSettings: () => {},
        onSyncModels: async () => {},
      }),
    ),
  );
  assert.ok(paletteHtml.includes('data-testid="model-group-noexp"'));
  assert.ok(paletteHtml.includes('data-testid="model-group-deepseek"'));
  assert.ok(paletteHtml.includes('data-testid="model-group-openrouter"'));

  const fanoutHtml = renderToStaticMarkup(
    React.createElement(
      mod.I18nProvider,
      { initialLocale: "en" },
      React.createElement(mod.FanoutLauncherModal, {
        open: true,
        conversationId: "conv-1",
        hasGitWorkspace: true,
        models: multiProviderModels,
        conversationModelId: "gpt-6.1-terra",
        onClose: () => {},
      }),
    ),
  );
  assert.ok(fanoutHtml.includes('<optgroup label="NOEXP">'));
  assert.ok(fanoutHtml.includes('<optgroup label="DeepSeek">'));
  assert.ok(fanoutHtml.includes('<optgroup label="openrouter">'));

  const groupHtml = renderToStaticMarkup(
    React.createElement(
      mod.I18nProvider,
      { initialLocale: "en" },
      React.createElement(mod.GroupRoomModal, {
        open: true,
        mode: "create",
        models: multiProviderModels,
        defaultModelId: "gpt-6.1-terra",
        onClose: () => {},
      }),
    ),
  );
  assert.ok(groupHtml.includes('<optgroup label="NOEXP">'));
  assert.ok(groupHtml.includes('<optgroup label="DeepSeek">'));
  assert.ok(groupHtml.includes('<optgroup label="openrouter">'));
});
