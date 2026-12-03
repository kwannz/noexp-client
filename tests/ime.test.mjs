import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const outDir = scratchDir("ime");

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
  return importBuiltFile(path.join(outDir, "ime.mjs"));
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
