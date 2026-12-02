import test from "node:test";
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";

test("[WS-01] a plain bound folder says turns get no checkpoints and initializes Git in one click", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-ws01-plain-"));
  await mkdir(path.resolve(".test-cache"), { recursive: true });
  const bundleDir = await mkdtemp(path.resolve(".test-cache/ws01-plain-"));
  const originalFetch = globalThis.fetch;
  let server;
  try {
    const plain = path.join(dir, "plain");
    const reviewed = path.join(dir, "reviewed");
    const distDir = path.join(dir, "dist");
    await mkdir(plain); await mkdir(reviewed); await mkdir(distDir);
    await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>WS-01 plain folder</title>");
    await writeFile(path.join(plain, "notes.txt"), "plain\n");
    await writeFile(path.join(reviewed, "notes.txt"), "plain\n");
    server = await startServer({ binary: serverBinary().path, dataDir: path.join(dir, "data"), distDir });
    const auth = await originalFetch(server.baseUrl + "/api/auth/exchange", {
      method: "POST", headers: { "content-type": "application/json", origin: server.baseUrl },
      body: JSON.stringify({ token: server.bootstrapToken }),
    });
    assert.equal(auth.status, 200);
    const cookie = auth.headers.get("set-cookie").split(";", 1)[0];
    // Node has no browser origin or cookie jar; every request still goes to the real server.
    globalThis.fetch = (input, init) => originalFetch(new URL(input, server.baseUrl), {
      ...init, headers: { ...init.headers, origin: server.baseUrl, cookie },
    });
    const mod = await bundleHarness(bundleDir, "ws01-plain", [
      'export { ipc } from "@/core/transport";',
      'export { useWorkspaceStore } from "@/features/workspace/store";',
      'export { WorkspaceBar } from "@/features/workspace/WorkspaceBar";',
      'export { useReviewStore } from "@/features/review/store";',
      'export { ReviewPane } from "@/features/review/ReviewPane";',
      'export { I18nProvider } from "@/core/i18n";',
    ], { liveZustand: true });
    const { ipc, useWorkspaceStore, WorkspaceBar, useReviewStore, ReviewPane, I18nProvider } = mod;
    const inLocale = (locale, element) =>
      renderToStaticMarkup(React.createElement(I18nProvider, { initialLocale: locale }, element));

    const conv = await ipc.createConversation({ title: "Plain folder" });
    await ipc.bindWorkspace(conv.id, plain);
    await useWorkspaceStore.getState().refreshStatus(conv.id);
    const bar = () => React.createElement(WorkspaceBar, { conversationId: conv.id, onOpenFolder() {} });
    const before = inLocale("zh-CN", bar());
    assert.ok(before.includes('data-testid="workspace-no-checkpoints"'), "the missing checkpoints are stated");
    assert.ok(before.includes("每轮不会建立存档点"), "in the user's language");
    assert.ok(before.includes('data-testid="workspace-init-git"'), "with the one-click Git action");

    assert.equal(await useWorkspaceStore.getState().initGit(conv.id), true);
    assert.ok((await stat(path.join(plain, ".git"))).isDirectory(), "Git really initialized the folder");
    assert.equal(useWorkspaceStore.getState().byConversation[conv.id].status.isGitRepo, true);
    const after = inLocale("en", bar());
    assert.ok(!after.includes('data-testid="workspace-no-checkpoints"'), "the notice goes away once Git exists");
    assert.ok(!after.includes('data-testid="workspace-init-git"'));

    const review = await ipc.createConversation({ title: "Plain folder review" });
    await ipc.bindWorkspace(review.id, reviewed);
    await useReviewStore.getState().refresh(review.id);
    const pane = () => React.createElement(ReviewPane, {
      visible: true, conversationId: review.id, workspaceCwd: reviewed, onSendAnnotations() {}, footerSlot: null,
    });
    assert.equal(useReviewStore.getState().diff.isGitRepo, false);
    assert.ok(inLocale("en", pane()).includes('data-testid="review-init-git"'), "review offers Git where it is unavailable");
    assert.equal(await useReviewStore.getState().initGit(review.id), true);
    assert.equal(useReviewStore.getState().diff.isGitRepo, true, "review reloads against the new repository");
    assert.ok(!inLocale("en", pane()).includes('data-testid="review-init-git"'));
  } finally {
    globalThis.fetch = originalFetch;
    if (server?.isRunning()) await server.stop();
    await rm(bundleDir, { recursive: true, force: true });
    await rm(dir, { recursive: true, force: true });
  }
});
