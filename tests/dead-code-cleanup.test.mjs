import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import path from "node:path";

const rootDir = path.resolve(".");

test("[A-06] dead Tauri commands check_browser_health and rag_fuse_and_select are removed", async () => {
  const [commandsRs, libRs, tauriTs] = await Promise.all([
    readFile(path.join(rootDir, "src-tauri/src/commands.rs"), "utf8"),
    readFile(path.join(rootDir, "src-tauri/src/lib.rs"), "utf8"),
    readFile(path.join(rootDir, "src/lib/tauri.ts"), "utf8"),
  ]);

  assert.doesNotMatch(
    commandsRs,
    /\bfn\s+check_browser_health\b/,
    "commands.rs must not expose unused check_browser_health command",
  );
  assert.doesNotMatch(
    commandsRs,
    /\bfn\s+rag_fuse_and_select\b/,
    "commands.rs must not expose unused rag_fuse_and_select command",
  );
  assert.doesNotMatch(
    libRs,
    /commands::(?:check_browser_health|rag_fuse_and_select)/,
    "lib.rs invoke_handler must not register unused commands",
  );
  assert.doesNotMatch(
    tauriTs,
    /\bragFuseAndSelect\b|rag_fuse_and_select|check_browser_health/,
    "tauri.ts must not expose dead IPC wrappers",
  );
});

test("[A-06] dead frontend exports in i18n and utils are removed", async () => {
  const [i18nIndex, utilsTs] = await Promise.all([
    readFile(path.join(rootDir, "src/lib/i18n/index.ts"), "utf8"),
    readFile(path.join(rootDir, "src/lib/utils.ts"), "utf8"),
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
