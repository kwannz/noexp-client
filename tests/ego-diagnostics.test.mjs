// 职责：验证浏览器与本地凭据诊断条目的实际界面呈现。
// 边界与依赖：加载生产诊断组件和语言目录，不直接探测用户浏览器或凭据。
// 核心不变量：状态和标签随输入报告变化，本地凭据不再声称存于系统钥匙串。
import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";

const outDir = path.resolve(".test-cache-ego-diagnostics");
test.after(() => rm(outDir, { recursive: true, force: true }));

test("[EGO-READY-01] real diagnostics drawer localizes runtime recovery and preserves supplied diagnostic detail", async () => {
  const { DiagnosticsDrawer, useDiagnosticsStore, I18nProvider, createTranslator } = await bundleHarness(outDir, "ego-diagnostics", [
    'export { DiagnosticsDrawer } from "@/features/diagnostics/DiagnosticsDrawer";',
    'export { useDiagnosticsStore } from "@/features/diagnostics/store";',
    'export { I18nProvider, createTranslator } from "@/core/i18n";',
  ], { liveZustand: true });
  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const t = createTranslator(locale);
    for (const [code, key] of [["BRW-051", "browserOnboarding"], ["BRW-052", "browserRuntime"]]) {
      const original = `[${code}] original runtime diagnostic detail`;
      useDiagnosticsStore.setState({ diagnoseReport: {
        checkedAt: "2026-12-03T00:00:00Z", overall: "error",
        items: [{ subsystem: "browser", status: "error", errorCode: code, message: original }],
      } });
      const html = renderToStaticMarkup(React.createElement(I18nProvider, { initialLocale: locale },
        React.createElement(DiagnosticsDrawer, { open: true, embedded: true, onClose() {} })));
      assert.ok(html.includes(t(`error.${key}.summary`)), `${locale}/${code}: localized summary`);
      assert.ok(html.includes(t(`error.${key}.next`)), `${locale}/${code}: recovery step`);
      assert.ok(html.includes(original), `${locale}/${code}: original detail retained`);
      assert.ok(html.includes(code), `${locale}/${code}: code retained`);
    }
  }
});

test("[STO-NO-KEYCHAIN-01] the legacy credential probe ID displays a localized file-storage label", async () => {
  const { DiagnosticsDrawer, useDiagnosticsStore, I18nProvider, createTranslator } = await bundleHarness(outDir, "credential-diagnostics", [
    'export { DiagnosticsDrawer } from "@/features/diagnostics/DiagnosticsDrawer";',
    'export { useDiagnosticsStore } from "@/features/diagnostics/store";',
    'export { I18nProvider, createTranslator } from "@/core/i18n";',
  ], { liveZustand: true });
  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    useDiagnosticsStore.setState({ diagnoseReport: {
      checkedAt: "2026-12-05T00:00:00Z", overall: "ok",
      items: [{ subsystem: "keychain", status: "ok", errorCode: null, message: "Last credential read succeeded (file_0600)" }],
    } });
    const html = renderToStaticMarkup(React.createElement(I18nProvider, { initialLocale: locale },
      React.createElement(DiagnosticsDrawer, { open: true, embedded: true, onClose() {} })));
    assert.ok(html.includes(createTranslator(locale)("diagnose.localCredentials")));
    assert.ok(html.includes("file_0600"));
    assert.doesNotMatch(html, />keychain</);
  }
});
