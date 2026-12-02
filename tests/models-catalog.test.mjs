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
  'export { defaultCatalogModel } from "@/core/models";',
]);
test.after(() => rm(outDir, { recursive: true, force: true }));

function renderCatalog(state) {
  return renderToStaticMarkup(React.createElement(ui.I18nProvider, null,
    React.createElement(ui.ModelCommandPalette, { open: true, model: null, ...state }),
  ));
}

test("Terra catalog displays the reported metadata, including zero prices, and omits unknown fields", () => {
  const model = {
    id: "gpt-6.1-terra", name: "gpt-6.1-terra", provider: "Gateway catalog", tags: [],
    contextWindow: 128000, inputPricePer1k: 0, outputPricePer1k: null,
    billingMultiplier: null, isEstimated: false, supportedEfforts: [],
  };
  const catalog = renderCatalog({ model, catalogStatus: "synced" });
  assert.match(catalog, />gpt-6\.1-terra<\/h2>/);
  assert.match(catalog, />Gateway catalog</);
  assert.match(catalog, /128k ctx/);
  assert.match(catalog, /Input · \$0 \/ 1,000 tokens/);
  assert.doesNotMatch(catalog, /Output ·/);
  const unknown = renderCatalog({ model: { ...model, contextWindow: null, inputPricePer1k: null }, catalogStatus: "synced" });
  assert.doesNotMatch(unknown, /[0-9]k? ctx|Input ·|Output ·/);
});

test("Terra catalog identifies the model before verification and reports loading, configuration, and gateway errors", () => {
  const pending = renderCatalog({ catalogStatus: "loading" });
  assert.match(pending, />gpt-6\.1-terra<\/h2>/);
  assert.match(pending, /<button[^>]*\sdisabled=""[^>]*>Syncing…<\/button>/);
  const empty = renderCatalog({ catalogStatus: "unconfigured" });
  assert.match(empty, /Add your NOEXP API key in Settings/);
  assert.match(empty, /<button[^>]*\sdisabled=""[^>]*>Sync Models<\/button>/);
  const failed = renderCatalog({ catalogStatus: "error", catalogError: "Gateway returned HTTP 503" });
  assert.match(failed, /role="alert"[^>]*>Gateway returned HTTP 503</);
  const refresh = failed.match(/<button[^>]*>Sync Models<\/button>/)?.[0];
  assert.ok(refresh);
  assert.doesNotMatch(refresh, /\sdisabled=""/);
});

test("the default model is picked by ID from a directory that lists several models", () => {
  const spec = (id) => ({ id, name: id, provider: "", tags: [], contextWindow: null, inputPricePer1k: null,
    outputPricePer1k: null, billingMultiplier: null, isEstimated: true, supportedEfforts: [] });
  assert.equal(ui.defaultCatalogModel([spec("gpt-6-luna"), spec("gpt-6.1-terra")])?.id, "gpt-6.1-terra");
  assert.equal(ui.defaultCatalogModel([spec("gpt-6-luna")]), null);
  assert.equal(ui.defaultCatalogModel([]), null);
});
