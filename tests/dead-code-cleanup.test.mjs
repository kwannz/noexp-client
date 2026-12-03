import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const outDir = scratchDir("dead-code-cleanup");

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

test("[A-06] dead transport wrappers checkBrowserHealth and ragFuseAndSelect are removed", async () => {
  const transportMod = await loadTsModule(
    "src/core/transport/index.ts",
    "transport.mjs",
  );
  assert.equal(
    "checkBrowserHealth" in transportMod.ipc,
    false,
    "transport ipc must not expose dead checkBrowserHealth",
  );
  assert.equal(
    "ragFuseAndSelect" in transportMod.ipc,
    false,
    "transport ipc must not expose dead ragFuseAndSelect",
  );
});

test("[A-06] dead frontend exports in i18n and utils are removed", async () => {
  const [i18nMod, utilsMod] = await Promise.all([
    loadTsModule("src/core/i18n/index.ts", "i18n.mjs"),
    loadTsModule("src/ui/utils.ts", "utils.mjs"),
  ]);

  assert.equal(
    "TRANSLATION_KEY_COUNT" in i18nMod,
    false,
    "i18n must not export unused TRANSLATION_KEY_COUNT",
  );
  assert.equal(
    "translateBrowserStatus" in i18nMod,
    false,
    "i18n must not export unused translateBrowserStatus",
  );
  assert.equal(
    "formatRelativeTime" in utilsMod,
    false,
    "utils.ts must not export unused formatRelativeTime",
  );
  assert.equal(
    "maskApiKey" in utilsMod,
    false,
    "utils.ts must not export unused maskApiKey",
  );
});
