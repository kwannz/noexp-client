// 职责：验证只读压缩偏好保留原配置展示与序列化语义。
// 边界与依赖：执行真实组件渲染和设置草稿比较，不替代产品逻辑。
// 核心不变量：不可用状态明确展示，旧偏好与实际编辑判断不丢失。
import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";

// CTX-TRIG-01: stored automatic compaction preferences remain visible read-only.
const outDir = path.resolve(".test-cache/compaction-settings");
const ui = await bundleHarness(outDir, "compaction-settings", [
  'export { I18nProvider } from "@/core/i18n";',
  'export { isSettingsDraftDirty } from "@/features/settings/SettingsDrawer";',
  'export { CompactionSection } from "@/features/settings/CompactionSection";',
]);
test.after(() => rm(outDir, { recursive: true, force: true }));

const defaults = { enabled: true, reserve: { kind: "default" }, keepRecentTokens: 20000, modelOverrides: [] };

test("[PURGE-LEGACY-ENGINE-01-C] saved preferences offer no retired editing actions or runtime claims", () => {
  const markup = render({ ...defaults, enabled: false });
  assert.doesNotMatch(markup, /<(button|select)\b/);
  assert.doesNotMatch(markup, /Automatic compaction is off|Compaction starts once|stay word for word/);
});

function render(compaction) {
  return renderToStaticMarkup(React.createElement(ui.I18nProvider, null,
    React.createElement(ui.CompactionSection, { settings: compaction }),
  ));
}

test("saved defaults retain the enabled preference and default reserve inside a disabled fieldset", () => {
  const markup = render(defaults);
  assert.match(markup, /<fieldset disabled=""/);
  assert.match(markup, /Automatic compaction is unavailable/);
  assert.match(markup, /type="checkbox"[^>]*aria-label="Compact automatically"[^>]*checked=""/);
  assert.match(markup, />Default<\/span>/);
  assert.match(markup, /value="20000"/);
  assert.doesNotMatch(markup, /Automatic compaction is off/);
  assert.equal([...markup.matchAll(/data-testid="compaction-override"/g)].length, 0);
});

test("a saved disabled preference and per-model reserves remain inspectable", () => {
  const markup = render({
    ...defaults,
    enabled: false,
    reserve: { kind: "percent", value: 30 },
    modelOverrides: [{ modelId: "gpt-6.1-terra", reserve: { kind: "tokens", value: 850000 } }],
  });
  assert.doesNotMatch(markup, /checked=""/);
  assert.match(markup, /Saved preferences below do not take effect/);
  assert.match(markup, /aria-label="Reserve"[^>]*value="30"/);
  assert.match(markup, /aria-label="Reserve for gpt-6.1-terra"[^>]*value="850000"/);
});

test("empty saved overrides display an honest empty state", () => {
  assert.match(render(defaults), />NONE<\/p>/);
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
