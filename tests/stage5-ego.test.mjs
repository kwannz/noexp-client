import test from "node:test";
import assert from "node:assert/strict";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";

const outDir = path.resolve(".test-cache-stage5-ego");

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

test("[U-16] browser action control switches to active Stop button while running or space is busy", async () => {
  const { resolveBrowserActionControl, cancelActiveBrowserSpace } =
    await loadTsModule("src/features/browser/browserLogic.ts", "browserLogic.mjs");

  // Idle without URL -> disabled Run
  assert.deepEqual(
    resolveBrowserActionControl({
      hasActiveSpace: true,
      runningBrowser: false,
      cancelling: false,
      spaceStatus: "idle",
      hasUrl: false,
    }),
    { mode: "run", disabled: true },
  );

  // Idle with URL -> enabled Run
  assert.deepEqual(
    resolveBrowserActionControl({
      hasActiveSpace: true,
      runningBrowser: false,
      cancelling: false,
      spaceStatus: "idle",
      hasUrl: true,
    }),
    { mode: "run", disabled: false },
  );

  // Local manual run in-flight -> active Stop button (NOT disabled!)
  assert.deepEqual(
    resolveBrowserActionControl({
      hasActiveSpace: true,
      runningBrowser: true,
      cancelling: false,
      spaceStatus: "busy",
      hasUrl: true,
    }),
    { mode: "stop", disabled: false },
  );

  // Agent-driven busy space even without local runningBrowser -> active Stop button
  assert.deepEqual(
    resolveBrowserActionControl({
      hasActiveSpace: true,
      runningBrowser: false,
      cancelling: false,
      spaceStatus: "busy",
      hasUrl: false,
    }),
    { mode: "stop", disabled: false },
  );

  // While cancel IPC is in-flight -> Stop button disabled to prevent duplicate clicks
  assert.deepEqual(
    resolveBrowserActionControl({
      hasActiveSpace: true,
      runningBrowser: true,
      cancelling: true,
      spaceStatus: "busy",
      hasUrl: true,
    }),
    { mode: "stop", disabled: true },
  );

  // Cancelling forwards trimmed spaceId to cancelBrowserExec
  const calls = [];
  const cancelled = await cancelActiveBrowserSpace(
    "  space-42  ",
    async (id) => {
      calls.push(id);
      return true;
    },
  );
  assert.equal(cancelled, true);
  assert.deepEqual(calls, ["space-42"]);
  assert.equal(
    await cancelActiveBrowserSpace("   ", async () => true),
    false,
  );
});

test("[U-16] ego lite unavailability detector, profile selector helpers, and site permission revocation", async () => {
  const {
    isEgoUnavailableError,
    formatProfileOptionLabel,
    pickDefaultProfileId,
    removeRevokedOrigin,
  } = await loadTsModule(
    "src/features/browser/browserLogic.ts",
    "browserLogic2.mjs",
  );

  assert.equal(
    isEgoUnavailableError(
      new Error("ego-browser binary not found (checked EGO_BROWSER_BIN)"),
    ),
    true,
  );
  assert.equal(
    isEgoUnavailableError("Configured ego-browser binary does not exist: /x"),
    true,
  );
  assert.equal(
    isEgoUnavailableError("ego-browser execution failed (daemon unavailable)"),
    true,
  );
  assert.equal(
    isEgoUnavailableError(new Error("Selector #submit not found")),
    false,
  );

  const profiles = [
    { id: "p-work", name: "Work", isDefault: false },
    { id: "p-clean", name: "Clean Automation", isDefault: true },
  ];
  assert.equal(pickDefaultProfileId(profiles, ""), "p-clean");
  assert.equal(pickDefaultProfileId(profiles, "p-work"), "p-work");
  assert.equal(pickDefaultProfileId(profiles, "missing-id"), "p-clean");
  assert.equal(
    formatProfileOptionLabel(profiles[1], (n) => `${n} (default)`),
    "Clean Automation (default)",
  );
  assert.equal(
    formatProfileOptionLabel(profiles[0], (n) => `${n} (default)`),
    "Work",
  );

  const remaining = removeRevokedOrigin(
    [
      {
        conversationId: "c1",
        origin: "https://a.example",
        grantedAt: "2026-01-01T00:00:00Z",
      },
      {
        conversationId: "c1",
        origin: "https://b.example",
        grantedAt: "2026-01-01T00:00:00Z",
      },
    ],
    "https://a.example",
  );
  assert.deepEqual(
    remaining.map((r) => r.origin),
    ["https://b.example"],
  );
});

test("[U-16] merged browser.ego.* trilingual dictionary has complete parity and zero deprecated internal terms", async () => {
  const { en } = await loadTsModule("src/core/i18n/en.ts", "i18n-en-ego.mjs");
  const { zhCN } = await loadTsModule(
    "src/core/i18n/zh-CN.ts",
    "i18n-zhcn-ego.mjs",
  );
  const { zhTW } = await loadTsModule(
    "src/core/i18n/zh-TW.ts",
    "i18n-zhtw-ego.mjs",
  );

  const egoKeys = Object.keys(en)
    .filter((k) => k.startsWith("browser.ego."))
    .sort();
  assert.ok(egoKeys.length >= 18);

  const forbidden = /\b(harness|hitl|offload|prism)\b/i;
  for (const [locale, dict] of [
    ["en", en],
    ["zh-CN", zhCN],
    ["zh-TW", zhTW],
  ]) {
    for (const key of egoKeys) {
      const value = dict[key];
      assert.equal(typeof value, "string", `${locale}.${key} must exist`);
      assert.ok(value.trim().length > 0, `${locale}.${key} must be non-empty`);
      assert.equal(
        forbidden.test(value),
        false,
        `${locale}.${key} must not contain deprecated internal terms: ${value}`,
      );
    }
  }

  assert.equal(
    zhCN["browser.ego.sitePermissionsTitle"].replace("{count}", "2"),
    "已允许访问的站点（2）",
  );
});

test("[U-16] BrowserPane wires cancelBrowserExec, listBrowserProfiles, site revocation, and ego lite install guide", async () => {
  const src = await readFile(
    path.resolve("src/features/browser/BrowserPane.tsx"),
    "utf8",
  );
  assert.ok(
    src.includes("ipc.cancelBrowserExec"),
    "BrowserPane must wire ipc.cancelBrowserExec for in-flight Stop button [U-16]",
  );
  assert.ok(
    src.includes("ipc.listBrowserProfiles"),
    "BrowserPane must probe ego lite profiles via ipc.listBrowserProfiles",
  );
  assert.ok(
    src.includes("ipc.revokeSitePermission"),
    "BrowserPane must allow revoking per-conversation site permissions",
  );
  assert.ok(
    src.includes("installTitle") && src.includes("egoUnavailable"),
    "BrowserPane must render an ego lite installation guide when binary is missing",
  );
  assert.ok(
    src.includes("onAllocateSpace: (profileId?: string | null) => Promise<void>"),
    "BrowserPaneProps.onAllocateSpace must accept optional profileId (backwards-compatible) [U-16]",
  );
  assert.ok(
    src.includes("onAllocateSpace(selectedProfileId || null)"),
    "BrowserPane New Space button must forward selectedProfileId instead of leaving profile selector dangling [U-16]",
  );
});
