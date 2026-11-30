import test from "node:test";
import assert from "node:assert/strict";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-stage5-memory");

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

test("[6.6] multi-read / single-write palace mount ordering, draft validation, and export/import JSON", async () => {
  const {
    createEmptyPalaceDraft,
    validatePalaceDraft,
    toggleMountPalace,
    setDefaultWritablePalace,
    buildPalaceExportJson,
    parsePalaceImportJson,
  } = await loadTsModule("src/features/memory/memoryLogic.ts", "memoryLogic.mjs");

  // Multi-read / single-write convention: palaceIds[0] is sole default write palace
  let mounts = toggleMountPalace([], "palace-work");
  mounts = toggleMountPalace(mounts, "palace-personal");
  assert.deepEqual(mounts, ["palace-work", "palace-personal"]);

  // Promoting palace-personal to index 0 makes it the default write palace while keeping palace-work mounted read-only
  mounts = setDefaultWritablePalace(mounts, "palace-personal");
  assert.deepEqual(mounts, ["palace-personal", "palace-work"]);

  // Unmounting removes only target palace
  mounts = toggleMountPalace(mounts, "palace-personal");
  assert.deepEqual(mounts, ["palace-work"]);

  // Draft validation enforces name and valid Qdrant URL
  const emptyDraft = createEmptyPalaceDraft();
  assert.ok(validatePalaceDraft(emptyDraft), "Empty palace name must be rejected");

  const badQdrant = {
    ...emptyDraft,
    name: "Remote",
    backend: "qdrant",
    externalUrl: "ftp://invalid",
  };
  assert.ok(validatePalaceDraft(badQdrant), "Non-HTTP Qdrant URL must be rejected");

  const validQdrant = {
    ...badQdrant,
    externalUrl: "http://127.0.0.1:6333",
  };
  assert.equal(validatePalaceDraft(validQdrant), null);

  // Export & import JSON roundtrip
  const exported = buildPalaceExportJson("Work", [
    {
      id: "mem-1",
      palaceId: "palace-work",
      room: "arch",
      content: "Workspace has 8 crates",
      source: "explicit_user",
      conversationId: "c1",
      messageId: "m1",
      createdAt: "2026-12-01T00:00:00Z",
    },
  ]);
  const imported = parsePalaceImportJson(exported, "palace-target");
  assert.equal(imported.length, 1);
  assert.equal(imported[0].palaceId, "palace-target");
  assert.equal(imported[0].content, "Workspace has 8 crates");
  assert.equal(parsePalaceImportJson("{not valid json", "p"), null);
});

test("[6.6] useMemoryStore tracks per-conversation mounted palaces with index-0 write target", async () => {
  const { useMemoryStore } = await loadTsModule(
    "src/features/memory/store.ts",
    "memoryStore.mjs",
  );

  const st = useMemoryStore.getState();
  st.setPalaces([
    {
      id: "p-a",
      name: "Palace A",
      backend: "embedded_sqlite",
      externalUrl: null,
      embeddingModel: "text-embedding-3-small",
      embeddingDim: 1536,
      chunkSize: 512,
      chunkOverlap: 64,
      keywordOnly: true,
      updatedAt: "2026-12-01T00:00:00Z",
    },
    {
      id: "p-b",
      name: "Palace B",
      backend: "qdrant",
      externalUrl: "http://127.0.0.1:6333",
      embeddingModel: "text-embedding-3-small",
      embeddingDim: 1536,
      chunkSize: 512,
      chunkOverlap: 64,
      keywordOnly: false,
      updatedAt: "2026-12-01T00:00:00Z",
    },
  ]);

  assert.equal(useMemoryStore.getState().activePalaceId, "p-a");
  useMemoryStore.getState().toggleMountForConversation("conv-1", "p-a");
  useMemoryStore.getState().toggleMountForConversation("conv-1", "p-b");
  assert.deepEqual(
    useMemoryStore.getState().mountedByConversation["conv-1"],
    ["p-a", "p-b"],
  );
  useMemoryStore.getState().setWritableForConversation("conv-1", "p-b");
  assert.deepEqual(
    useMemoryStore.getState().mountedByConversation["conv-1"],
    ["p-b", "p-a"],
  );
});

test("[6.6] ChatStream listens to memory:remembered with 1-click Undo delete, trilingual keys match, and 8/8 ENFORCED gates pass", async () => {
  const streamSrc = await readFile(
    path.join(rootDir, "src/features/chat/ChatStream.tsx"),
    "utf8",
  );
  assert.match(streamSrc, /ipc\s*\.listen\("memory:remembered"/);
  assert.match(streamSrc, /ipc\.deleteMemory\(/);
  assert.match(streamSrc, /memory\.undoRemember/);
  assert.doesNotMatch(
    streamSrc,
    /@\/features\/memory/,
    "Rule 4: features/chat must never import from sibling features/memory",
  );

  const { en } = await loadTsModule("src/core/i18n/en.ts", "i18n-en-mem.mjs");
  const { zhCN } = await loadTsModule(
    "src/core/i18n/zh-CN.ts",
    "i18n-zhcn-mem.mjs",
  );
  const { zhTW } = await loadTsModule(
    "src/core/i18n/zh-TW.ts",
    "i18n-zhtw-mem.mjs",
  );
  const memKeys = Object.keys(en)
    .filter((k) => k.startsWith("memory."))
    .sort();
  assert.ok(memKeys.length >= 35);
  for (const key of memKeys) {
    assert.ok(typeof zhCN[key] === "string" && zhCN[key].trim().length > 0);
    assert.ok(typeof zhTW[key] === "string" && zhTW[key].trim().length > 0);
  }
  assert.equal(zhCN["memory.undoRemember"], "撤销");

  const { runAllChecks } = await import("../scripts/check.mjs");
  const report = await runAllChecks(rootDir);
  assert.equal(report.totalErrors, 0, "All 8 ENFORCED gates must report 0 errors");
  assert.equal(report.totalWarnings, 0, "All 8 ENFORCED gates must report 0 warnings");
});
