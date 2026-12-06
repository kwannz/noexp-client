import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";

const outDir = path.resolve(".test-cache/terra-model-catalog");
const ui = await bundleHarness(outDir, "terra-model-catalog", [
  'export { ModelCommandPalette } from "@/features/models/ModelCommandPalette";',
  'export { I18nProvider } from "@/core/i18n";',
]);
test.after(() => rm(outDir, { recursive: true, force: true }));

function renderCatalog(state) {
  return renderToStaticMarkup(React.createElement(ui.I18nProvider, null,
    React.createElement(ui.ModelCommandPalette, {
      open: true, models: [], activeModelId: null, canChoose: true, onSelect: () => {}, ...state,
    }),
  ));
}

const spec = (id, name = id, contextWindow = 1050000) => ({
  id, name, provider: "noexp", contextWindow, isEstimated: contextWindow === null,
  supportedEfforts: ["default", "low", "medium", "high", "xhigh", "max"],
});

test("[GW-MODELS] the palette lists every synced chat model, marks the chat's current one and shows prices as unavailable", () => {
  const models = [spec("gpt-6-luna", "GPT-6 Luna"), spec("gpt-6.1-terra"), spec("gpt-6.2-astra", "Astra", null)];
  const catalog = renderCatalog({ models, activeModelId: "gpt-6.1-terra", catalogStatus: "synced" });
  assert.match(catalog, />Model for this chat<\/h2>/);
  for (const id of ["gpt-6-luna", "gpt-6.1-terra", "gpt-6.2-astra"]) assert.match(catalog, new RegExp(`data-testid="model-option-${id.replace(/\./g, "\\.")}"`));
  assert.match(catalog, />GPT-6 Luna</);
  assert.match(catalog, /1\.1M ctx|1050k ctx|1\.05M ctx/);
  assert.match(catalog, /Context window not published/);
  assert.equal(catalog.match(/Price not provided by the NOEXP model list/g)?.length, 3);
  const current = catalog.match(/<button[^>]*data-testid="model-option-gpt-6\.1-terra"[^>]*>/)?.[0];
  assert.match(current, /aria-pressed="true"/);
  assert.match(current, /\sdisabled=""/);
  const other = catalog.match(/<button[^>]*data-testid="model-option-gpt-6-luna"[^>]*>/)?.[0];
  assert.doesNotMatch(other, /\sdisabled=""/);
  assert.doesNotMatch(catalog, /model-palette-unverified/);
});

test("[GW-MODELS] a model the synced list does not vouch for is shown as unverified, and no chat means no choice", () => {
  const unverified = renderCatalog({ models: [spec("gpt-6-luna")], activeModelId: "gpt-6.1-terra", catalogStatus: "synced" });
  assert.match(unverified, /data-testid="model-palette-unverified"[^>]*><span[^>]*>gpt-6\.1-terra<\/span> · Not verified — sync models to check/);
  const noChat = renderCatalog({ models: [spec("gpt-6-luna")], activeModelId: "gpt-6-luna", canChoose: false, catalogStatus: "synced" });
  assert.match(noChat, /Open a chat to choose its model\./);
  const option = noChat.match(/<button[^>]*data-testid="model-option-gpt-6-luna"[^>]*>/)?.[0];
  assert.match(option, /\sdisabled=""/);
  const unsynced = renderCatalog({ activeModelId: "gpt-6.1-terra", catalogStatus: "idle" });
  assert.match(unsynced, /Sync models to choose another model\./);
});

test("the catalog reports loading, configuration, and gateway errors", () => {
  const pending = renderCatalog({ catalogStatus: "loading" });
  assert.match(pending, /<button[^>]*\sdisabled=""[^>]*>Syncing…<\/button>/);
  const empty = renderCatalog({ catalogStatus: "unconfigured" });
  assert.match(empty, /Add your NOEXP API key in Settings/);
  assert.match(empty, /<button[^>]*\sdisabled=""[^>]*>Sync Models<\/button>/);
  // FE-STATE-05 & UI-ERG-09: the catalog keeps the raw sync failure and shows its coded, localized explanation inside InlineNotice.
  const failed = renderCatalog({ catalogStatus: "error", catalogError: {
    code: "NET-503", class: "transient", message: "Gateway returned HTTP 503", detail: "Gateway returned HTTP 503", causes: [],
  } });
  assert.match(failed, /role="alert"[\s\S]*?The model gateway could not complete this request\./);
  const refresh = failed.match(/<button[^>]*>Sync Models<\/button>/)?.[0];
  assert.ok(refresh);
  assert.doesNotMatch(refresh, /\sdisabled=""/);
});

test("[UI-ERG-09] the upgraded palette exposes Dialog aria-label, search combobox, scrollable listbox, and injected quick actions", () => {
  const html = renderCatalog({
    models: [spec("gpt-6-luna", "GPT-6 Luna"), spec("gpt-6.1-terra")],
    activeModelId: "gpt-6-luna",
    catalogStatus: "synced",
    quickActions: [
      { id: "review", label: "Review", keywords: ["review", "diff"], onRun: () => {} },
      { id: "settings", label: "Settings", keywords: ["settings"], shortcut: "⌘,", onRun: () => {} },
    ],
  });
  assert.match(html, /role="dialog"[^>]*aria-label="Model for this chat"/);
  assert.match(html, /role="combobox"[^>]*placeholder="Filter models or jump to a tool…"/);
  assert.match(html, /role="listbox"[^>]*max-h-\[55dvh\][^>]*overflow-y-auto/);
  assert.match(html, /data-testid="command-action-review"/);
  assert.match(html, /data-testid="command-action-settings"[\s\S]*?>⌘,</);
  // Active option skips disabled current model (gpt-6-luna) and highlights gpt-6.1-terra.
  const currentOpt = html.match(/<button[^>]*data-testid="model-option-gpt-6-luna"[^>]*>/)?.[0];
  const nextOpt = html.match(/<button[^>]*data-testid="model-option-gpt-6\.1-terra"[^>]*>/)?.[0];
  assert.match(currentOpt, /aria-selected="false"/);
  assert.match(nextOpt, /aria-selected="true"/);
});
