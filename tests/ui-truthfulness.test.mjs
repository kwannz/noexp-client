import test from "node:test";
import assert from "node:assert/strict";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";

const rootDir = path.resolve(".");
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
    readFile(path.join(rootDir, "src/lib/i18n.ts"), "utf8"),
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
