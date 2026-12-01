import test from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-rules");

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
  return import(
    `${path.join(outDir, outFileName)}?t=${Date.now()}-${Math.random()}`
  );
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("[6.10] UserRuleAction binding has only ask|deny and Rules/Roles drawers obey Rule 4 isolation", async () => {
  const [actionBinding, rulesSrc, rolesSrc, appDrawersSrc, appSrc] =
    await Promise.all([
      readFile(
        path.join(rootDir, "src/core/bindings/UserRuleAction.ts"),
        "utf8",
      ),
      readFile(
        path.join(rootDir, "src/features/rules/RulesDrawer.tsx"),
        "utf8",
      ),
      readFile(
        path.join(rootDir, "src/features/roles/RolesDrawer.tsx"),
        "utf8",
      ),
      readFile(path.join(rootDir, "src/app/AppDrawers.tsx"), "utf8"),
      readFile(path.join(rootDir, "src/App.tsx"), "utf8"),
    ]);

  assert.match(actionBinding, /"ask"\s*\|\s*"deny"/);
  assert.doesNotMatch(actionBinding, /"allow"/i);

  assert.match(rulesSrc, /value="ask"/);
  assert.match(rulesSrc, /value="deny"/);
  assert.doesNotMatch(rulesSrc, /value="allow"/);
  assert.match(rulesSrc, /resetAll/);
  assert.doesNotMatch(rulesSrc, /@\/features\/(?!rules\/)/);

  assert.match(rolesSrc, /handleCopyFromRole/);
  assert.match(rolesSrc, /saveCustomRole/);
  assert.doesNotMatch(rolesSrc, /@\/features\/(?!roles\/)/);

  assert.match(appDrawersSrc, /<RulesDrawer/);
  assert.match(appDrawersSrc, /<RolesDrawer/);
  assert.ok(
    appSrc.split("\n").length < 960,
    `src/App.tsx should stay comfortably under 1000 lines after AppDrawers extraction (got ${appSrc.split("\n").length})`,
  );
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

  const [settingsSrc, transportSrc, diagSrc, diagStoreSrc] = await Promise.all([
    readFile(
      path.join(rootDir, "src/features/settings/SettingsDrawer.tsx"),
      "utf8",
    ),
    readFile(path.join(rootDir, "src/core/transport/index.ts"), "utf8"),
    readFile(
      path.join(rootDir, "src/features/diagnostics/DiagnosticsDrawer.tsx"),
      "utf8",
    ),
    readFile(
      path.join(rootDir, "src/features/diagnostics/store.ts"),
      "utf8",
    ),
  ]);

  assert.doesNotMatch(settingsSrc, /TelemetrySection/);
  assert.doesNotMatch(transportSrc, /telemetry/i);
  assert.match(diagStoreSrc, /ipc\.runDiagnose/);
  assert.match(diagSrc, /runDiagnose/);
  assert.match(diagSrc, /diagnoseReport/);
});

test("[6.10][2.6][7.6] Trilingual i18n parity, zero telemetry.* keys, and 8/8 ENFORCED gates pass", async () => {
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
