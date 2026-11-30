import test from "node:test";
import assert from "node:assert/strict";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-ime");

async function loadImeModule() {
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    build: {
      outDir,
      emptyOutDir: true,
      ssr: true,
      rollupOptions: {
        input: path.resolve("src/ui/ime.ts"),
        output: { format: "es", entryFileNames: "ime.mjs" },
      },
    },
  });
  return import(`${path.join(outDir, "ime.mjs")}?t=${Date.now()}`);
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("[D-01] isImeComposing detects nativeEvent.isComposing, keyCode 229 (WKWebView), and Process key", async () => {
  const { isImeComposing } = await loadImeModule();

  assert.equal(isImeComposing({ key: "Enter", isComposing: true }), true);
  assert.equal(
    isImeComposing({
      key: "Enter",
      isComposing: false,
      nativeEvent: { isComposing: true, keyCode: 13 },
    }),
    true,
  );
  // macOS WKWebView emits keyCode 229 on candidate-confirm Enter even when isComposing is false
  assert.equal(
    isImeComposing({
      key: "Enter",
      isComposing: false,
      nativeEvent: { isComposing: false, keyCode: 229 },
    }),
    true,
  );
  assert.equal(isImeComposing({ key: "Enter", keyCode: 229 }), true);
  assert.equal(
    isImeComposing({ key: "Enter", nativeEvent: { which: 229 } }),
    true,
  );
  assert.equal(isImeComposing({ key: "Process" }), true);
  assert.equal(
    isImeComposing({ key: "Enter", nativeEvent: { key: "Process" } }),
    true,
  );

  // Normal Enter / Arrow keys must NOT be blocked
  assert.equal(
    isImeComposing({
      key: "Enter",
      isComposing: false,
      keyCode: 13,
      nativeEvent: { isComposing: false, keyCode: 13, which: 13, key: "Enter" },
    }),
    false,
  );
  assert.equal(isImeComposing({ key: "ArrowDown", keyCode: 40 }), false);
});

test("[D-01] all six Enter-submitting inputs (plus sidebar rename) reuse shared isImeComposing helper", async () => {
  const componentFiles = [
    "src/features/chat/Composer.tsx", // covers both @ mention menu and main composer textarea
    "src/features/chat/RetryModelPopover.tsx", // retry popover filter input
    "src/features/browser/BrowserPane.tsx", // browser URL bar
    "src/features/ssh/SshDrawer.tsx", // SSH command input
    "src/features/models/ModelCommandPalette.tsx", // model palette search input
    "src/features/sidebar/Sidebar.tsx", // conversation rename input
  ];

  for (const relPath of componentFiles) {
    const src = await readFile(path.join(rootDir, relPath), "utf8");
    assert.match(
      src,
      /import\s*\{[^}]*\bisImeComposing\b[^}]*\}\s*from\s*"@\/ui\/ime"/,
      `${relPath} must import shared isImeComposing from @/lib/ime (Rule 5)`,
    );
    assert.match(
      src,
      /isImeComposing\s*\(/,
      `${relPath} must guard keydown handler with isImeComposing(...)`,
    );
    assert.doesNotMatch(
      src,
      /keyCode\s*===\s*229/,
      `${relPath} must not duplicate raw keyCode === 229 check (Rule 5)`,
    );
  }
});
