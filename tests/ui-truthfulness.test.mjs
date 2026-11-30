import test from "node:test";
import assert from "node:assert/strict";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";

const rootDir = path.resolve(".");

async function readAllI18nSources() {
  const parts = await Promise.all([
    readFile(path.join(rootDir, "src/lib/i18n/index.ts"), "utf8"),
    readFile(path.join(rootDir, "src/lib/i18n/en.ts"), "utf8"),
    readFile(path.join(rootDir, "src/lib/i18n/zh-CN.ts"), "utf8"),
    readFile(path.join(rootDir, "src/lib/i18n/zh-TW.ts"), "utf8"),
  ]);
  return parts.join("\n");
}
const outDir = path.resolve(".test-cache-ui-truthfulness");

async function loadTauriModule() {
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    build: {
      outDir,
      emptyOutDir: true,
      ssr: true,
      rollupOptions: {
        input: path.resolve("src/lib/tauri.ts"),
        output: { format: "es", entryFileNames: "tauri.mjs" },
      },
    },
  });
  return import(`${path.join(outDir, "tauri.mjs")}?t=${Date.now()}`);
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("[T-01] default config does not fabricate $15 balance and UI removes fake balance/low-balance warning", async () => {
  const tauri = await loadTauriModule();
  const cfg = await tauri.ipc.getConfig();
  assert.equal(
    cfg.balanceUsd,
    0,
    "fresh web config must not fabricate a $15 balance",
  );

  const [settingsSrc, topNavSrc, i18nSrc] = await Promise.all([
    readFile(path.join(rootDir, "src/components/SettingsDrawer.tsx"), "utf8"),
    readFile(path.join(rootDir, "src/components/TopNav.tsx"), "utf8"),
    readAllI18nSources(),
  ]);

  assert.doesNotMatch(
    settingsSrc,
    /Gateway Balance/,
    "SettingsDrawer must not render fabricated Gateway Balance header",
  );
  assert.doesNotMatch(
    settingsSrc,
    /formatUsd\(\s*liveBalanceUsd/,
    "SettingsDrawer must not render fabricated balance amount",
  );
  assert.doesNotMatch(
    topNavSrc,
    /\blowBalance\b|nav\.lowBalance/,
    "TopNav must not warn about low balance from fabricated default",
  );
  assert.doesNotMatch(
    topNavSrc,
    /formatUsd\(\s*balanceUsd/,
    "TopNav must not render fabricated balance amount",
  );
  assert.doesNotMatch(
    i18nSrc,
    /"nav\.lowBalance"|"settings\.gatewayBalance"/,
    "i18n must not keep fabricated balance warning keys",
  );
});

test("[T-02] fresh workspace does not seed any fake SSH host profiles", async () => {
  const tauri = await loadTauriModule();
  const profiles = await tauri.ipc.listSshProfiles();
  assert.deepEqual(
    profiles,
    [],
    "fresh workspace must start with zero SSH host profiles",
  );
});

test("[T-03] new SSH host form does not pre-fill fake host, username, label, or identity file", async () => {
  const sshSrc = await readFile(
    path.join(rootDir, "src/components/SshDrawer.tsx"),
    "utf8",
  );

  assert.doesNotMatch(
    sshSrc,
    /staging-01|10\.0\.14\.25/,
    "SshDrawer must not hardcode fake staging-01 / 10.0.14.25 defaults",
  );
  assert.doesNotMatch(
    sshSrc,
    /username:\s*"ops"/,
    "SshDrawer must not pre-fill fake username 'ops'",
  );
  assert.doesNotMatch(
    sshSrc,
    /identityFile:\s*"~\/\.ssh\/id_ed25519"/,
    "SshDrawer must not pre-fill fake identityFile path",
  );

  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    build: {
      outDir,
      emptyOutDir: false,
      ssr: true,
      rollupOptions: {
        input: path.resolve("src/components/SshDrawer.tsx"),
        output: { format: "es", entryFileNames: "SshDrawer.mjs" },
      },
    },
  });
  const mod = await import(`${path.join(outDir, "SshDrawer.mjs")}?t=${Date.now()}`);
  assert.equal(
    typeof mod.createEmptySshProfileDraft,
    "function",
    "SshDrawer must export createEmptySshProfileDraft",
  );
  const draft = mod.createEmptySshProfileDraft("2026-01-01T00:00:00.000Z");
  assert.equal(draft.id, "");
  assert.equal(draft.label, "");
  assert.equal(draft.host, "");
  assert.equal(draft.username, "");
  assert.equal(draft.identityFile, null);
  assert.equal(draft.port, 22);
  assert.equal(draft.readOnlyMode, true);
});

test("[T-04] browser panel removes user-facing Test HITL debug button and i18n keys", async () => {
  const [splitSrc, browserPaneSrc, i18nSrc] = await Promise.all([
    readFile(path.join(rootDir, "src/components/SplitWorkspace.tsx"), "utf8"),
    readFile(
      path.join(rootDir, "src/components/workspace/BrowserPane.tsx"),
      "utf8",
    ),
    readAllI18nSources(),
  ]);
  const combinedBrowserSrc = `${splitSrc}\n${browserPaneSrc}`;

  assert.doesNotMatch(
    combinedBrowserSrc,
    /Test HITL|handleTriggerRiskyDemo|cs_test_demo/,
    "SplitWorkspace/BrowserPane must not expose the debug Test HITL button or demo payment handler",
  );
  assert.doesNotMatch(
    i18nSrc,
    /"browser\.testHitl"|测试审批|測試核准|Test HITL/,
    "i18n must remove browser.testHitl across all three locales",
  );
});

test("[T-05] browser panel removes hardcoded default URL and blocks running with empty URL", async () => {
  const [splitSrc, browserPaneSrc, tauriSrc] = await Promise.all([
    readFile(path.join(rootDir, "src/components/SplitWorkspace.tsx"), "utf8"),
    readFile(
      path.join(rootDir, "src/components/workspace/BrowserPane.tsx"),
      "utf8",
    ),
    readFile(path.join(rootDir, "src/lib/tauri.ts"), "utf8"),
  ]);
  const combinedBrowserSrc = `${splitSrc}\n${browserPaneSrc}`;

  assert.doesNotMatch(
    combinedBrowserSrc,
    /docs\.tauri\.app/,
    "SplitWorkspace/BrowserPane must not hardcode docs.tauri.app as default URL",
  );
  assert.doesNotMatch(
    tauriSrc,
    /docs\.tauri\.app/,
    "tauri.ts web fallback must not seed docs.tauri.app as default Space URL",
  );

  const tauri = await loadTauriModule();
  const spaces = await tauri.ipc.listBrowserSpaces();
  for (const sp of spaces) {
    assert.equal(
      sp.url,
      "",
      "fresh browser space must not pre-populate a hardcoded external URL",
    );
  }

  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    build: {
      outDir,
      emptyOutDir: false,
      ssr: true,
      rollupOptions: {
        input: path.resolve("src/components/SplitWorkspace.tsx"),
        output: { format: "es", entryFileNames: "SplitWorkspace.mjs" },
      },
    },
  });
  const mod = await import(
    `${path.join(outDir, "SplitWorkspace.mjs")}?t=${Date.now()}`
  );
  assert.equal(mod.normalizeBrowserUrlInput(undefined), "");
  assert.equal(mod.normalizeBrowserUrlInput("about:blank"), "");
  assert.equal(
    mod.normalizeBrowserUrlInput("  https://example.org/docs  "),
    "https://example.org/docs",
  );
  assert.equal(mod.buildManualBrowserActions("", ""), null);
  assert.equal(mod.buildManualBrowserActions("   ", "#submit"), null);
  assert.deepEqual(
    mod.buildManualBrowserActions("https://example.org", ""),
    [
      { type: "navigate", url: "https://example.org" },
      { type: "snapshot", max_chars: 2400 },
    ],
  );
});

test("[D-10] SSH command input blocks repeated/concurrent Enter executions until in-flight run finishes", async () => {
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    build: {
      outDir,
      emptyOutDir: false,
      ssr: true,
      rollupOptions: {
        input: path.resolve("src/components/SshDrawer.tsx"),
        output: { format: "es", entryFileNames: "SshDrawerD10.mjs" },
      },
    },
  });
  const mod = await import(
    `${path.join(outDir, "SshDrawerD10.mjs")}?t=${Date.now()}`
  );

  assert.equal(
    typeof mod.shouldTriggerSshCommandOnKeyDown,
    "function",
    "SshDrawer must export shouldTriggerSshCommandOnKeyDown",
  );
  assert.equal(
    typeof mod.executeWithInFlightLock,
    "function",
    "SshDrawer must export executeWithInFlightLock",
  );

  // Keydown guard: allows single non-IME Enter when idle, blocks repeat/busy/IME
  assert.equal(
    mod.shouldTriggerSshCommandOnKeyDown(
      { key: "Enter", repeat: false, isComposing: false, keyCode: 13 },
      false,
    ),
    true,
  );
  assert.equal(
    mod.shouldTriggerSshCommandOnKeyDown(
      { key: "Enter", repeat: true, isComposing: false, keyCode: 13 },
      false,
    ),
    false,
  );
  assert.equal(
    mod.shouldTriggerSshCommandOnKeyDown(
      { key: "Enter", repeat: false, isComposing: false, keyCode: 13 },
      true,
    ),
    false,
  );
  assert.equal(
    mod.shouldTriggerSshCommandOnKeyDown(
      { key: "Enter", repeat: false, nativeEvent: { isComposing: false, keyCode: 229 } },
      false,
    ),
    false,
  );

  // Synchronous in-flight lock: rapid same-tick double/triple triggers only run once
  const lockRef = { current: false };
  let execCount = 0;
  let releaseFirst;
  const firstPromise = new Promise((resolve) => {
    releaseFirst = resolve;
  });

  const p1 = mod.executeWithInFlightLock(lockRef, async () => {
    execCount += 1;
    await firstPromise;
    return "ok-1";
  });
  const p2 = mod.executeWithInFlightLock(lockRef, async () => {
    execCount += 1;
    return "ok-2";
  });
  const p3 = mod.executeWithInFlightLock(lockRef, async () => {
    execCount += 1;
    return "ok-3";
  });

  assert.equal(execCount, 1, "concurrent triggers must not invoke remote command twice");
  assert.deepEqual(await p2, { skipped: true });
  assert.deepEqual(await p3, { skipped: true });

  releaseFirst();
  assert.deepEqual(await p1, { skipped: false, value: "ok-1" });
  assert.equal(lockRef.current, false, "lock must release after completion");

  // Lock must also release when the remote command rejects
  await assert.rejects(
    () =>
      mod.executeWithInFlightLock(lockRef, async () => {
        throw new Error("ssh failed");
      }),
    /ssh failed/,
  );
  assert.equal(lockRef.current, false, "lock must release after failure");

  const nextRun = await mod.executeWithInFlightLock(lockRef, async () => {
    execCount += 1;
    return "ok-after-error";
  });
  assert.deepEqual(nextRun, { skipped: false, value: "ok-after-error" });
  assert.equal(execCount, 2);
});
