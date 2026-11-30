import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import path from "node:path";

const rootDir = path.resolve(".");

test("[A-06] dead Tauri commands check_browser_health and rag_fuse_and_select are removed", async () => {
  const [bridgeRs, libRs, dispatchRs, transportTs] = await Promise.all([
    readFile(path.join(rootDir, "crates/desktop/src/bridge.rs"), "utf8"),
    readFile(path.join(rootDir, "crates/desktop/src/lib.rs"), "utf8"),
    readFile(path.join(rootDir, "crates/app/src/dispatch.rs"), "utf8"),
    readFile(path.join(rootDir, "src/core/transport/index.ts"), "utf8"),
  ]);

  assert.doesNotMatch(
    bridgeRs,
    /\bfn\s+check_browser_health\b/,
    "desktop bridge must not expose unused check_browser_health command",
  );
  assert.doesNotMatch(
    bridgeRs,
    /\bfn\s+rag_fuse_and_select\b/,
    "desktop bridge must not expose unused rag_fuse_and_select command",
  );
  assert.doesNotMatch(
    dispatchRs,
    /\bfn\s+(?:check_browser_health|rag_fuse_and_select)\b/,
    "app dispatch must not expose unused commands",
  );
  assert.doesNotMatch(
    libRs,
    /bridge::(?:check_browser_health|rag_fuse_and_select)/,
    "desktop invoke_handler must not register unused commands",
  );
  assert.doesNotMatch(
    transportTs,
    /\bragFuseAndSelect\b|rag_fuse_and_select|check_browser_health/,
    "transport layer must not expose dead IPC wrappers",
  );
});

test("[A-06] dead frontend exports in i18n and utils are removed", async () => {
  const [i18nIndex, utilsTs] = await Promise.all([
    readFile(path.join(rootDir, "src/core/i18n/index.ts"), "utf8"),
    readFile(path.join(rootDir, "src/ui/utils.ts"), "utf8"),
  ]);

  assert.doesNotMatch(
    i18nIndex,
    /\bTRANSLATION_KEY_COUNT\b/,
    "i18n must not export unused TRANSLATION_KEY_COUNT",
  );
  assert.doesNotMatch(
    i18nIndex,
    /\btranslateBrowserStatus\b/,
    "i18n must not export unused translateBrowserStatus",
  );
  assert.doesNotMatch(
    utilsTs,
    /\bformatRelativeTime\b/,
    "utils.ts must not export unused formatRelativeTime",
  );
  assert.doesNotMatch(
    utilsTs,
    /\bmaskApiKey\b/,
    "utils.ts must not export unused maskApiKey",
  );
});
