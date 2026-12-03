import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const outDir = scratchDir("terra-routing");
const ui = await bundleHarness(outDir, "terra-routing", [
  'export { I18nProvider } from "@/core/i18n";',
  'export { isSettingsDraftDirty } from "@/features/settings/SettingsDrawer";',
  'export { ModelRoutingSection } from "@/features/settings/ModelRoutingSection";',
  'export { ReasoningEffortPill } from "@/features/chat/ReasoningEffortPill";',
]);
test.after(() => rm(outDir, { recursive: true, force: true }));

function render(component, props) {
  return renderToStaticMarkup(React.createElement(ui.I18nProvider, null,
    React.createElement(component, props),
  ));
}

test("routing selections preserve the configured transport and all five explicit Terra efforts", () => {
  const states = [
    ["http", undefined, "HTTP", "Default"],
    ["websocket", "xhigh", "WebSocket preferred", "Extra high"],
    ["http", "max", "HTTP", "Max"],
  ];
  for (const [gatewayTransport, defaultReasoningEffort, transportLabel, effortLabel] of states) {
    const markup = render(ui.ModelRoutingSection, { draft: { gatewayTransport, defaultReasoningEffort } });
    const buttons = [...markup.matchAll(/<button\b([^>]*)>([\s\S]*?)<\/button>/g)];
    const label = (match) => match[2].replace(/<[^>]+>/g, "");
    assert.deepEqual(buttons.map(label), ["WebSocket preferred", "HTTP", "Default", "Low", "Medium", "High", "Extra high", "Max"]);
    assert.deepEqual(buttons.filter((match) => match[1].includes('aria-pressed="true"')).map(label), [transportLabel, effortLabel]);
    const pill = render(ui.ReasoningEffortPill, { effort: defaultReasoningEffort ?? "default" });
    assert.ok(pill.includes('data-reasoning-effort="' + (defaultReasoningEffort ?? "default") + '"'));
    assert.ok(pill.includes(">" + effortLabel + "</span>"));
  }
});

test("changing the transport or reasoning effort enables settings save, including on older records without an explicit effort", () => {
  const saved = { gatewayTransport: "websocket", commandAllowPrefixes: [], commandDenyPrefixes: [] };
  assert.equal(ui.isSettingsDraftDirty({ ...saved, defaultReasoningEffort: "default" }, saved), false);
  assert.equal(ui.isSettingsDraftDirty({ ...saved, defaultReasoningEffort: "max" }, saved), true);
  assert.equal(ui.isSettingsDraftDirty({ ...saved, gatewayTransport: "http" }, saved), true);
  assert.equal(ui.isSettingsDraftDirty({ ...saved }, saved), false);
});
