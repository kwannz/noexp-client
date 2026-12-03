import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

// CTX-TRIG-01: the automatic compaction settings in the settings drawer.
const outDir = scratchDir("compaction-settings");
const ui = await bundleHarness(outDir, "compaction-settings", [
  'export { I18nProvider } from "@/core/i18n";',
  'export { isSettingsDraftDirty } from "@/features/settings/SettingsDrawer";',
  'export { CompactionSection } from "@/features/settings/CompactionSection";',
]);
test.after(() => rm(outDir, { recursive: true, force: true }));

const defaults = { enabled: true, reserve: { kind: "default" }, keepRecentTokens: 20000, modelOverrides: [] };
const models = [{ id: "gpt-6.1-terra" }, { id: "gpt-6-luna" }];

function render(compaction, modelList = models) {
  return renderToStaticMarkup(React.createElement(ui.I18nProvider, null,
    React.createElement(ui.CompactionSection, { draft: { compaction }, models: modelList, onChange: () => {} }),
  ));
}

test("the default settings show compaction on, the default reserve and every model to override", () => {
  const markup = render(defaults);
  assert.match(markup, /role="switch" aria-checked="true" aria-label="Compact automatically"/);
  assert.match(markup, /aria-pressed="true"[^>]*><span>Default<\/span>/);
  assert.match(markup, /Default: 15% of the window, at least 16,384 tokens\./);
  assert.match(markup, /value="20000"/);
  assert.doesNotMatch(markup, /Automatic compaction is off/);
  assert.equal([...markup.matchAll(/data-testid="compaction-override"/g)].length, 0);
  assert.ok(markup.includes('<option value="gpt-6.1-terra">') && markup.includes('<option value="gpt-6-luna">'));
});

test("turning compaction off says what that means, and an override shows its own reserve", () => {
  const markup = render({
    ...defaults,
    enabled: false,
    reserve: { kind: "percent", value: 30 },
    modelOverrides: [{ modelId: "gpt-6.1-terra", reserve: { kind: "tokens", value: 850000 } }],
  });
  assert.match(markup, /role="switch" aria-checked="false"/);
  assert.match(markup, /Automatic compaction is off/);
  assert.match(markup, /aria-label="Reserve"[^>]*value="30"/);
  assert.match(markup, /aria-label="Reserve for gpt-6.1-terra"[^>]*value="850000"/);
  assert.match(markup, /aria-label="Remove the reserve for gpt-6.1-terra"/);
  assert.ok(!markup.includes('<option value="gpt-6.1-terra">'), "an overridden model is not offered again");
});

test("without synced models the section says how to add a per-model reserve", () => {
  assert.match(render(defaults, []), /Sync models to set a reserve for one model\./);
});

test("changing any compaction setting enables saving", () => {
  const saved = { gatewayTransport: "http", commandAllowPrefixes: [], commandDenyPrefixes: [], compaction: defaults };
  assert.equal(ui.isSettingsDraftDirty({ ...saved, compaction: { ...defaults } }, saved), false);
  assert.equal(ui.isSettingsDraftDirty({ ...saved, compaction: { ...defaults, enabled: false } }, saved), true);
  assert.equal(
    ui.isSettingsDraftDirty({ ...saved, compaction: { ...defaults, reserve: { kind: "tokens", value: 850000 } } }, saved),
    true,
  );
});
