import test from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const rootDir = path.resolve(".");
const outDir = scratchDir("rules");

async function loadTsModule(entryRelPath, outFileName) {
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    build: {
      outDir,
      emptyOutDir: false,
      ssr: true,
      rollupOptions: {
        input: path.resolve(entryRelPath),
        output: { format: "es", entryFileNames: outFileName },
      },
    },
  });
  return importBuiltFile(path.join(outDir, outFileName));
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
