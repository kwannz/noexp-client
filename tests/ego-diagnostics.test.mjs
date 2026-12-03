import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const outDir = scratchDir("ego-diagnostics");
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
