import test from "node:test";
import assert from "node:assert/strict";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-stage3-chat-models");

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
  return import(`${path.join(outDir, outFileName)}?t=${Date.now()}-${Math.random()}`);
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("[U-17] dark mode --accent-rose-soft uses valid comma-separated rgba syntax", async () => {
  const css = await readFile(path.join(rootDir, "src/index.css"), "utf8");
  assert.doesNotMatch(
    css,
    /rgba\(\s*\d+\s*,\s*\d+\s+\d+/,
    "rgba() must not mix commas and space-separated RGB channels",
  );
  assert.match(
    css,
    /--accent-rose-soft:\s*rgba\(\s*244\s*,\s*120\s*,\s*124\s*,\s*0\.15\s*\);/,
    ".dark --accent-rose-soft must have valid rgba(244, 120, 124, 0.15)",
  );
});
