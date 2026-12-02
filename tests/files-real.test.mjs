import test from "node:test";
import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";

test("[B-Files-2] real file drafts survive scope switches, save through HTTP and preserve conflicts", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-files-ui-"));
  await mkdir(path.resolve(".test-cache"), { recursive: true });
  const bundleDir = await mkdtemp(path.resolve(".test-cache/files-real-"));
  const originalFetch = globalThis.fetch;
  let server;
  try {
    const workspace = path.join(dir, "project");
    const distDir = path.join(dir, "dist");
    await mkdir(workspace); await mkdir(distDir);
    await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Files integration test</title>");
    await writeFile(path.join(workspace, "note.txt"), "one\ntwo\nthree\n");
    server = await startServer({ binary: serverBinary().path, dataDir: path.join(dir, "data"), distDir });
    const auth = await originalFetch(server.baseUrl + "/api/auth/exchange", {
      method: "POST", headers: { "content-type": "application/json", origin: server.baseUrl },
      body: JSON.stringify({ token: server.bootstrapToken }),
    });
    assert.equal(auth.status, 200);
    const cookie = auth.headers.get("set-cookie").split(";", 1)[0];
    // Node has no browser origin or cookie jar. Send all requests to the real temporary
    // Rust server without replacing any application transport or filesystem operation.
    globalThis.fetch = (input, init) => originalFetch(new URL(input, server.baseUrl), {
      ...init, headers: { ...init.headers, origin: server.baseUrl, cookie },
    });
    const { ipc, useFilesStore, formatFileReference, useWorkspaceStore, WorkspaceBar, FilesPane, FolderPicker } = await bundleHarness(bundleDir, "files", [
      'export { ipc } from "@/core/transport";',
      'export { useFilesStore } from "@/features/files/store";',
      'export { formatFileReference } from "@/features/files/fileReferences";',
      'export { useWorkspaceStore } from "@/features/workspace/store";',
      'export { WorkspaceBar } from "@/features/workspace/WorkspaceBar";',
      'export { FilesPane } from "@/features/files/FilesPane";',
      'export { FolderPicker } from "@/features/files/FolderPicker";',
    ], { liveZustand: true });
    const first = await ipc.createConversation({ title: "First files scope" });
    const picker = renderToStaticMarkup(React.createElement(FolderPicker, {
      open: true, initialPath: null, onClose() {}, onSelect: async () => true, onCreate: async () => true,
    }));
    assert.match(picker, /New workspace/, "The existing folder entry must also offer workspace creation");
    const second = await ipc.createConversation({ title: "Second files scope" });
    await ipc.bindWorkspace(first.id, workspace);
    await ipc.bindWorkspace(second.id, workspace);
    const other = path.join(dir, "other-project");
    await mkdir(other);
    await ipc.bindWorkspace(second.id, other);
    await useWorkspaceStore.getState().refreshStatus(second.id);
    await useWorkspaceStore.getState().refreshStatus(first.id);
    const secondBar = renderToStaticMarkup(React.createElement(WorkspaceBar, {
      conversationId: second.id, onOpenFolder() {},
    }));
    assert.ok(secondBar.includes(other), "One conversation must never display another conversation's folder");
    const workspaceStore = useWorkspaceStore.getState();
    const managedChat = await ipc.createConversation({ title: "Created folder notice" });
    const managed = await ipc.createWorkspace(managedChat.id, "Created folder notice");
    assert.equal(workspaceStore.recordCreation(managedChat.id, managed.rootPath), true);
    await workspaceStore.refreshStatus(managedChat.id);
    assert.deepEqual(useWorkspaceStore.getState().byConversation[managedChat.id].creation,
      { path: managed.rootPath, dismissed: false }, "Panel remounts must retain the actual created location in the workspace owner");
    workspaceStore.dismissCreation(managedChat.id);
    assert.equal(workspaceStore.recordCreation(managedChat.id, managed.rootPath), false,
      "An SSE replay or command response must not re-open the dismissed creation notice");
    assert.equal(useWorkspaceStore.getState().byConversation[managedChat.id].creation.dismissed, true);
    const statusRefresh = workspaceStore.refreshStatus(first.id);
    assert.equal(await workspaceStore.bindWorkspace(first.id, path.join(dir, "missing-folder")), false);
    await statusRefresh;
    assert.equal(useWorkspaceStore.getState().byConversation[first.id].loadingStatus, false,
      "A failed folder change must not leave an earlier status read loading forever");
    await ipc.bindWorkspace(second.id, workspace);
    const a = { key: JSON.stringify([first.id, workspace]), conversationId: first.id };
    const b = { key: JSON.stringify([second.id, workspace]), conversationId: second.id };
    const store = useFilesStore.getState();
    await store.loadDirectory(a, "");
    assert.equal(useFilesStore.getState().sessions[a.key].error, null);
    assert.ok(useFilesStore.getState().sessions[a.key].directories[""].some((entry) => entry.relPath === "note.txt"));
    await store.openFile(a, "note.txt");
    store.edit(a, "note.txt", "draft from A\n");
    const draftView = renderToStaticMarkup(React.createElement(FilesPane, {
      conversationId: first.id, cwd: workspace, isGitRepo: false, permissionMode: "collaborate",
      visible: true, onOpenFolder() {}, onReference() {},
    }));
    assert.match(draftView.match(/<button[^>]*aria-label="Reference in chat"[^>]*>/)?.[0] ?? "", /disabled=""/,
      "References must use saved line positions, so a dirty file asks to save first");
    assert.doesNotMatch(draftView, /Add to side chat draft/, "A closed side chat is not a file-reference target");
    const side = await ipc.forkConversation({ conversationId: first.id });
    const sideDraftView = renderToStaticMarkup(React.createElement(FilesPane, {
      conversationId: first.id, sideConversationId: side.id, cwd: workspace, isGitRepo: false,
      permissionMode: "collaborate", visible: true, onOpenFolder() {}, onReference() {},
    }));
    for (const name of ["Add to main draft", "Add to side chat draft"]) {
      const button = sideDraftView.match(new RegExp(`<button[^>]*aria-label="${name}"[^>]*>`))?.[0] ?? "";
      assert.match(button, /disabled=""/, `An open side chat must expose both destinations and block a dirty reference to ${name}`);
    }
    await store.openFile(b, "note.txt");
    assert.equal(useFilesStore.getState().sessions[b.key].documents["note.txt"].draft, "one\ntwo\nthree\n");
    await store.openFile(a, "note.txt");
    assert.equal(useFilesStore.getState().sessions[a.key].documents["note.txt"].draft, "draft from A\n");
    assert.equal(await store.save(a, "note.txt"), true);
    assert.equal(await readFile(path.join(workspace, "note.txt"), "utf8"), "draft from A\n");
    store.edit(a, "note.txt", "keep this draft\n");
    await writeFile(path.join(workspace, "note.txt"), "external edit\n");
    assert.equal(await store.save(a, "note.txt"), false);
    const conflict = useFilesStore.getState().sessions[a.key];
    assert.ok(conflict.error);
    const failedSaveView = renderToStaticMarkup(React.createElement(FilesPane, {
      conversationId: first.id, cwd: workspace, isGitRepo: false, permissionMode: "collaborate",
      visible: true, onOpenFolder() {},
    }));
    assert.ok(failedSaveView.includes("Your draft is kept. Reload the file before saving again."),
      "A save conflict must explain the preserved draft and recovery action");
    assert.equal(conflict.documents["note.txt"].draft, "keep this draft\n");
    assert.equal(await readFile(path.join(workspace, "note.txt"), "utf8"), "external edit\n");
    await store.openFile(a, "note.txt", true);
    assert.equal(useFilesStore.getState().sessions[a.key].documents["note.txt"].draft, "external edit\n");
    const reload = store.openFile(a, "note.txt", true);
    store.edit(a, "note.txt", "typed while reloading\n");
    await reload;
    assert.equal(useFilesStore.getState().sessions[a.key].documents["note.txt"].draft, "typed while reloading\n");
    assert.equal(formatFileReference('a "quoted".ts', "one\ntwo\nthree\n", 4, 8), '"a \\"quoted\\".ts":2');
    assert.equal(formatFileReference("file.ts", "one\ntwo\nthree\n", 4, 9), '"file.ts":2-3');
  } finally {
    globalThis.fetch = originalFetch;
    if (server?.isRunning()) await server.stop();
    await rm(dir, { recursive: true, force: true });
    await rm(bundleDir, { recursive: true, force: true });
  }
});
