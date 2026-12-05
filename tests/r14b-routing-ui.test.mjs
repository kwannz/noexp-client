// 职责：验证设置传输和推理选项的真实渲染与草稿比较。
// 边界与依赖：加载生产组件与比较逻辑，不替换被测返回值。
// 核心不变量：旧配置的缺省值与显式默认等价，真实编辑仍启用保存。
import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";

const outDir = path.resolve(".test-cache/terra-routing");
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
    const model = { supportedEfforts: ["default", "low", "medium", "high", "xhigh", "max"], defaultEffort: null, unsupportedEfforts: [] };
    const markup = render(ui.ModelRoutingSection, { model, draft: { gatewayTransport, defaultReasoningEffort } });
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
  assert.equal(ui.isSettingsDraftDirty({ ...saved, commitStyle: "repo_conventions" }, saved), false);
  assert.equal(ui.isSettingsDraftDirty({ ...saved, commitStyle: "custom style" }, saved), true);
});

test("SUB2API-ADAPT-SYNC-02 routing choices follow model metadata and disclose excluded workflows", () => {
  const model = { id: "alias", name: "alias", supportedEfforts: ["default", "low", "xhigh", "max"], defaultEffort: "xhigh", unsupportedEfforts: ["ultra"] };
  const markup = render(ui.ModelRoutingSection, { model, draft: { gatewayTransport: "http", defaultReasoningEffort: "default" } });
  const labels = [...markup.matchAll(/<button\b[^>]*>([\s\S]*?)<\/button>/g)].map(m => m[1].replace(/<[^>]+>/g, ""));
  assert.deepEqual(labels, ["WebSocket preferred", "HTTP", "Default", "Low", "Extra high", "Max"]);
  assert.match(markup, /Model default: Extra high/);
  assert.match(markup, /Unavailable reasoning modes: ultra/);
  const unknown = render(ui.ModelRoutingSection, { draft: { gatewayTransport: "http" } });
  assert.doesNotMatch(unknown, />Low</);
});
