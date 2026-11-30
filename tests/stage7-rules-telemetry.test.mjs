import test from "node:test";
import assert from "node:assert/strict";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-stage7-rules-telemetry");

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

test("[7.3][7.6] Telemetry defaults to off with explicit FullLogs confirmation, preview, and Diagnostics self-check", async () => {
  const [telemetrySrc, settingsSrc, diagSrc, diagStoreSrc] = await Promise.all([
    readFile(
      path.join(rootDir, "src/features/settings/TelemetrySection.tsx"),
      "utf8",
    ),
    readFile(
      path.join(rootDir, "src/features/settings/SettingsDrawer.tsx"),
      "utf8",
    ),
    readFile(
      path.join(rootDir, "src/features/diagnostics/DiagnosticsDrawer.tsx"),
      "utf8",
    ),
    readFile(
      path.join(rootDir, "src/features/diagnostics/store.ts"),
      "utf8",
    ),
  ]);

  assert.match(telemetrySrc, /mode:\s*"off"/);
  assert.match(telemetrySrc, /confirmFullLogs/);
  assert.match(telemetrySrc, /ipc\.previewTelemetryPayload/);
  assert.match(telemetrySrc, /ipc\.flushTelemetryNow/);
  assert.match(settingsSrc, /<TelemetrySection/);

  assert.match(diagStoreSrc, /ipc\.runDiagnose/);
  assert.match(diagSrc, /runDiagnose/);
  assert.match(diagSrc, /diagnoseReport/);
});

test("[6.10][7.3][7.6] Trilingual i18n parity and 8/8 ENFORCED gates pass with 0 errors and 0 warnings", async () => {
  const [{ en }, { zhCN }, { zhTW }] = await Promise.all([
    loadTsModule("src/core/i18n/en.ts", "i18nEn7b.mjs"),
    loadTsModule("src/core/i18n/zh-CN.ts", "i18nZhCn7b.mjs"),
    loadTsModule("src/core/i18n/zh-TW.ts", "i18nZhTw7b.mjs"),
  ]);

  const enKeys = Object.keys(en).sort();
  assert.deepEqual(Object.keys(zhCN).sort(), enKeys);
  assert.deepEqual(Object.keys(zhTW).sort(), enKeys);

  const stage7bKeys = enKeys.filter(
    (k) =>
      k.startsWith("rules.") ||
      k.startsWith("roles.") ||
      k.startsWith("telemetry.") ||
      k.startsWith("diagnose."),
  );
  assert.ok(stage7bKeys.length >= 60, "Expected >= 60 Stage 7B i18n keys");

  const forbidden = /\b(harness|HITL|offload|Prism|dispatch|RAG)\b/i;
  for (const [locale, dict] of [
    ["en", en],
    ["zh-CN", zhCN],
    ["zh-TW", zhTW],
  ]) {
    for (const k of stage7bKeys) {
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
