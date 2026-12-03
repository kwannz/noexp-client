import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { build } from "vite";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const REPO = path.resolve(".");
let cachedRunStoreModule = null;

async function loadRunStore() {
  if (cachedRunStoreModule) return cachedRunStoreModule;
  const outDir = scratchDir("run-store");
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.join(REPO, "src") } },
    build: {
      outDir,
      emptyOutDir: true,
      ssr: true,
      rollupOptions: {
        input: path.join(REPO, "src/core/runStore.ts"),
        output: { format: "es", entryFileNames: "runStore.mjs" },
      },
    },
  });
  cachedRunStoreModule = await import(
    pathToFileURL(path.join(outDir, "runStore.mjs"))
  );
  return cachedRunStoreModule;
}

test("[Card 1.2] runStore is driven solely by sequenced backend events and never reverts terminal runs", async () => {
  const { useRunStore } = await loadRunStore();
  useRunStore.getState().resetAll();

  // Fast-fail race: terminal failure event arrives BEFORE send_message HTTP response
  const res1 = useRunStore.getState().onPhaseEvent({
    runId: "run-race",
    conversationId: "conv-1",
    messageId: "msg-1",
    phase: "compiling_prompt",
    detail: null,
    seq: 1,
    terminal: false,
  });
  assert.equal(res1.applied, true);
  assert.equal(useRunStore.getState().isConversationStreaming("conv-1"), true);

  const res2 = useRunStore.getState().onPhaseEvent({
    runId: "run-race",
    conversationId: "conv-1",
    messageId: "msg-1",
    phase: "failed",
    detail: "401 unauthorized",
    seq: 2,
    terminal: true,
  });
  assert.equal(res2.applied, true);
  assert.equal(useRunStore.getState().isConversationStreaming("conv-1"), false);

  // Late send_message response MUST NOT revert terminal run back to streaming
  useRunStore.getState().onSendResponse({
    runId: "run-race",
    conversationId: "conv-1",
    assistantMessageId: "msg-1",
  });
  assert.equal(useRunStore.getState().isConversationStreaming("conv-1"), false);
  assert.equal(useRunStore.getState().runs["run-race"].terminal, true);
  assert.equal(useRunStore.getState().runs["run-race"].phase, "failed");

  // Duplicate or out-of-order seq <= lastSeq is discarded
  const dup = useRunStore.getState().onPhaseEvent({
    runId: "run-race",
    conversationId: "conv-1",
    messageId: "msg-1",
    phase: "streaming",
    detail: null,
    seq: 1,
    terminal: false,
  });
  assert.equal(dup.applied, false);
  assert.equal(useRunStore.getState().runs["run-race"].phase, "failed");
});

test("[Card 1.2] runStore detects sequence gaps instead of ignoring them and supports unconfirmed stop", async () => {
  const { useRunStore } = await loadRunStore();
  useRunStore.getState().resetAll();

  useRunStore.getState().onSendResponse({
    runId: "run-gap",
    conversationId: "conv-2",
    assistantMessageId: "msg-2",
  });
  assert.equal(useRunStore.getState().isConversationStreaming("conv-2"), true);

  const first = useRunStore.getState().onPhaseEvent({
    runId: "run-gap",
    conversationId: "conv-2",
    messageId: "msg-2",
    phase: "streaming",
    detail: null,
    seq: 1,
    terminal: false,
  });
  assert.equal(first.applied, true);
  assert.equal(first.gap, null);

  // seq=4 arrives when lastSeq=1 -> MUST report gap instead of silently applying
  const gapped = useRunStore.getState().onStreamEvent({
    runId: "run-gap",
    conversationId: "conv-2",
    messageId: "msg-2",
    delta: "skipped chunks",
    seq: 4,
  });
  assert.equal(gapped.applied, false);
  assert.deepEqual(gapped.gap, {
    runId: "run-gap",
    expectedSeq: 2,
    receivedSeq: 4,
  });

  // Cancel IPC failure -> markUnconfirmedStop immediately unlocks send button
  useRunStore.getState().markUnconfirmedStop("run-gap");
  assert.equal(useRunStore.getState().isConversationStreaming("conv-2"), false);
  assert.equal(useRunStore.getState().runs["run-gap"].unconfirmedStop, true);
  assert.equal(useRunStore.getState().runs["run-gap"].phase, "cancelled");
});
