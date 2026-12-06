import test from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleAndImport, bundleHarness } from "./helpers/ssr.mjs";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-rules");

async function loadTsModule(entryRelPath, outFileName) {
  return bundleAndImport(outDir, entryRelPath, outFileName);
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("[6.10] RulesDrawer renders only ask/deny rule actions (never allow) and RolesDrawer renders cleanly", async () => {
  const [rulesMod, rolesMod] = await Promise.all([
    loadTsModule("src/features/rules/RulesDrawer.tsx", "RulesDrawer.mjs"),
    loadTsModule("src/features/roles/RolesDrawer.tsx", "RolesDrawer.mjs"),
  ]);

  const rulesHtml = renderToStaticMarkup(
    React.createElement(rulesMod.RulesDrawer, {
      open: true,
      onClose: () => {},
    }),
  );
  assert.ok(rulesHtml.includes('value="ask"'), "RulesDrawer must offer ask action");
  assert.ok(rulesHtml.includes('value="deny"'), "RulesDrawer must offer deny action");
  assert.equal(
    rulesHtml.includes('value="allow"'),
    false,
    "RulesDrawer must never offer an allow action",
  );

  const rolesHtml = renderToStaticMarkup(
    React.createElement(rolesMod.RolesDrawer, {
      open: true,
      onClose: () => {},
    }),
  );
  assert.ok(rolesHtml.length > 0, "RolesDrawer must render when open");
});

test("[M5] RulesDrawer does not render empty-rules state when snapshot is null (loading or error)", async () => {
  const harness = await bundleHarness(
    outDir,
    "rules-null-snapshot-harness",
    [
      'export { RulesDrawer } from "@/features/rules/RulesDrawer";',
      'export { useRulesStore } from "@/features/rules/store";',
      'export { createTranslator } from "@/core/i18n";',
    ],
    { liveZustand: true },
  );

  const prev = harness.useRulesStore.getState();
  const t = harness.createTranslator("en");
  const noUserRulesText = t("rules.noUserRules");
  const noExceptionsText = t("rules.noExceptions");
  const loadingText = t("common.loading");

  try {
    // 1. Loading with snapshot === null -> shows loading status, never empty-rules copy
    harness.useRulesStore.setState({ snapshot: null, loading: true, error: null });
    const loadingHtml = renderToStaticMarkup(
      React.createElement(harness.RulesDrawer, { open: true, onClose: () => {} }),
    );
    assert.ok(loadingHtml.includes(loadingText), "loading state must show loading indicator");
    assert.equal(
      loadingHtml.includes(noUserRulesText),
      false,
      "loading with null snapshot must not render empty user-rules text",
    );
    assert.equal(
      loadingHtml.includes(noExceptionsText),
      false,
      "loading with null snapshot must not render empty exceptions text",
    );

    // 2. Load error with snapshot === null -> shows error, never empty-rules copy
    harness.useRulesStore.setState({
      snapshot: null,
      loading: false,
      error: { code: "STO-001", message: "db unavailable" },
    });
    const errorHtml = renderToStaticMarkup(
      React.createElement(harness.RulesDrawer, { open: true, onClose: () => {} }),
    );
    assert.equal(
      errorHtml.includes(noUserRulesText),
      false,
      "error with null snapshot must not render empty user-rules text",
    );
    assert.equal(
      errorHtml.includes(noExceptionsText),
      false,
      "error with null snapshot must not render empty exceptions text",
    );

    // 3. Loaded empty snapshot -> renders genuine empty states
    harness.useRulesStore.setState({
      snapshot: { fixedRules: [], defaultRules: [], exceptions: [], userRules: [] },
      loading: false,
      error: null,
    });
    const emptyHtml = renderToStaticMarkup(
      React.createElement(harness.RulesDrawer, { open: true, onClose: () => {} }),
    );
    assert.ok(emptyHtml.includes(noUserRulesText), "loaded empty snapshot must show noUserRules");
    assert.ok(emptyHtml.includes(noExceptionsText), "loaded empty snapshot must show noExceptions");
  } finally {
    harness.useRulesStore.setState(prev);
  }
});

test("[2.6][7.6] Remote telemetry UI/bindings are removed and Diagnostics self-check remains wired", async () => {
  assert.equal(
    existsSync(path.join(rootDir, "src/features/settings/TelemetrySection.tsx")),
    false,
    "TelemetrySection.tsx must be deleted (Card 2 #6)",
  );
  for (const removed of ["TelemetryConfig.ts", "TelemetryMode.ts", "TelemetryPreview.ts"]) {
    assert.equal(
      existsSync(path.join(rootDir, "src/core/bindings", removed)),
      false,
      `${removed} must be deleted (Card 2 #6)`,
    );
  }

  const [transportMod, diagStoreMod] = await Promise.all([
    loadTsModule("src/core/transport/index.ts", "transport-rules.mjs"),
    loadTsModule("src/features/diagnostics/store.ts", "diag-store-rules.mjs"),
  ]);

  const telemetryIpcKeys = Object.keys(transportMod.ipc).filter((k) =>
    /telemetry/i.test(k),
  );
  assert.deepEqual(
    telemetryIpcKeys,
    [],
    "transport ipc must not expose removed remote telemetry commands",
  );
  assert.equal(typeof transportMod.ipc.runDiagnose, "function");
  assert.equal(
    typeof diagStoreMod.useDiagnosticsStore.getState().runDiagnose,
    "function",
  );
});

test("[6.10][2.6][7.6] Trilingual i18n parity, zero telemetry.* keys, and all ENFORCED gates pass", async () => {
  const [{ en }, { zhCN }, { zhTW }] = await Promise.all([
    loadTsModule("src/core/i18n/en.ts", "i18nEn7b.mjs"),
    loadTsModule("src/core/i18n/zh-CN.ts", "i18nZhCn7b.mjs"),
    loadTsModule("src/core/i18n/zh-TW.ts", "i18nZhTw7b.mjs"),
  ]);

  const enKeys = Object.keys(en).sort();
  assert.deepEqual(Object.keys(zhCN).sort(), enKeys);
  assert.deepEqual(Object.keys(zhTW).sort(), enKeys);
  assert.equal(
    enKeys.filter((k) => k.startsWith("telemetry.")).length,
    0,
    "All telemetry.* i18n keys must be removed (Card 2 #6)",
  );

  const ruleRoleDiagKeys = enKeys.filter(
    (k) =>
      k.startsWith("rules.") ||
      k.startsWith("roles.") ||
      k.startsWith("diagnose."),
  );
  assert.ok(ruleRoleDiagKeys.length >= 45, "Expected >= 45 rules/roles/diagnose i18n keys");

  const forbidden = /\b(harness|HITL|offload|Prism|dispatch|RAG)\b/i;
  for (const [locale, dict] of [
    ["en", en],
    ["zh-CN", zhCN],
    ["zh-TW", zhTW],
  ]) {
    for (const k of ruleRoleDiagKeys) {
      assert.doesNotMatch(
        dict[k],
        forbidden,
        `Forbidden internal term in ${locale}[${k}]: ${dict[k]}`,
      );
    }
  }

  const { runAllChecks } = await import("../scripts/check.mjs");
  const report = await runAllChecks(rootDir);
  assert.equal(report.totalErrors, 0);
  assert.equal(report.totalWarnings, 0);
});
