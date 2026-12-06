import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdir, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";

test("[PORT-DESK-QUOTE] committed lines, changed diff lines and terminal output quote their real origin", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-quotes-"));
  await mkdir(path.resolve(".test-cache"), { recursive: true });
  const bundleDir = await mkdtemp(path.resolve(".test-cache/quotes-"));
  const originalFetch = globalThis.fetch;
  let server;
  try {
    const project = path.join(dir, "project");
    const distDir = path.join(dir, "dist");
    await mkdir(project); await mkdir(distDir);
    await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Quote integration test</title>");
    const git = (...args) => execFileSync("git", ["-c", "user.name=Test", "-c", "user.email=test@localhost",
      "-c", "commit.gpgSign=false", "-c", "core.autocrlf=false", ...args], { cwd: project, encoding: "utf8" }).trimEnd();
    const notes = "审阅 notes.txt";
    await writeFile(path.join(project, notes), "keep\n-- old text\nlast\n");
    await writeFile(path.join(project, "removed.txt"), "only old\n");
    git("init", "-q");
    git("add", ".");
    git("commit", "-qm", "baseline");
    const head = git("rev-parse", "HEAD");
    const oldNotes = git("rev-parse", `HEAD:${notes}`);
    const removed = git("rev-parse", "HEAD:removed.txt");
    await writeFile(path.join(project, notes), "keep\n++ new text\nextra\nlast\n");
    await writeFile(path.join(project, "created.txt"), "only new\n");
    git("add", "--", "created.txt");
    git("rm", "-q", "removed.txt");

    server = await startServer({ binary: serverBinary().path, dataDir: path.join(dir, "data"), distDir });
    const auth = await originalFetch(server.baseUrl + "/api/auth/session", { headers: { origin: server.baseUrl } });
    assert.equal(auth.status, 200);
    const cookie = auth.headers.get("set-cookie").split(";", 1)[0];
    // Node has no browser origin or cookie jar; every request still reaches the real Rust server.
    globalThis.fetch = (input, init) => originalFetch(new URL(input, server.baseUrl), {
      ...init, headers: { ...init.headers, origin: server.baseUrl, cookie },
    });
    const h = await bundleHarness(bundleDir, "quotes", [
      'export { ipc } from "@/core/transport";',
      'export { formatQuote } from "@/core/quote";',
      'export { useFilesStore } from "@/features/files/store";',
      'export { formatFileReference } from "@/features/files/fileReferences";',
      'export { FilesPane } from "@/features/files/FilesPane";',
      'export { parseWorkspaceDiff } from "@/core/diff";',
      'export { TerminalPane } from "@/features/terminal/TerminalPane";',
      'export { useTerminalStore } from "@/features/terminal/store";',
    ], { liveZustand: true });
    const chat = await h.ipc.createConversation({ title: "Quote sources" });
    await h.ipc.bindWorkspace(chat.id, project);

    // DESK-02: the last commit, read through the workspace Git driver, not the working tree.
    const scope = { key: JSON.stringify([chat.id, project, "committed"]), conversationId: chat.id, committed: true };
    const store = h.useFilesStore.getState();
    await store.loadDirectory(scope, "");
    const session = () => h.useFilesStore.getState().sessions[scope.key];
    assert.equal(session().error, null);
    assert.deepEqual(session().directories[""].map((entry) => entry.relPath), ["removed.txt", notes],
      "The snapshot lists committed files only: the staged new file is absent and the deleted one remains");
    await store.openFile(scope, notes);
    const committed = session().documents[notes].saved;
    assert.equal(committed.revision, head);
    assert.equal(committed.content, "keep\n-- old text\nlast\n");
    assert.equal(h.formatFileReference(notes, committed.content, 5, 16, committed.revision),
      `"${notes}":2 @ ${head}\n> -- old text`);
    assert.equal(h.formatFileReference(notes, committed.content, 5, 21, committed.revision),
      `"${notes}":2-3 @ ${head}\n> -- old text\n> last`);
    assert.equal(await store.save(scope, notes), false, "The committed snapshot never writes");
    assert.equal(await readFile(path.join(project, notes), "utf8"), "keep\n++ new text\nextra\nlast\n");
    await store.loadDirectory(scope, "../");
    assert.ok(session().error, "A path outside the bound folder is rejected by the workspace path guard");
    const pane = renderToStaticMarkup(React.createElement(h.FilesPane, {
      conversationId: chat.id, cwd: project, isGitRepo: true, permissionMode: "collaborate",
      visible: true, onOpenFolder() {}, onReference() {},
    }));
    assert.match(pane, /Last commit/, "A Git folder offers the committed snapshot next to the working files");

    // A-11: the review patch from the real driver carries full object IDs and line numbers.
    const { files, stats } = h.parseWorkspaceDiff(await h.ipc.getGitDiff(chat.id));
    assert.deepEqual(stats, { filesChanged: 3, additions: 3, deletions: 2 });
    const allLines = files.flatMap((file) => file.hunks.flatMap((hunk) => hunk.lines));
    const anchors = Object.fromEntries(
      allLines
        .filter((line) => line.anchor)
        .map((line) => [`${line.kind === "add" ? "+" : "-"}${line.text}`, line.anchor]),
    );
    assert.deepEqual(anchors["--- old text"], { path: notes, line: 2, revision: oldNotes });
    assert.deepEqual(anchors["+++ new text"], { path: notes, line: 2, revision: git("hash-object", notes) });
    assert.equal(anchors["+extra"].line, 3);
    assert.deepEqual(anchors["-only old"], { path: "removed.txt", line: 1, revision: removed });
    assert.deepEqual(anchors["+only new"], { path: "created.txt", line: 1, revision: git("hash-object", "created.txt") });
    assert.equal(Object.keys(anchors).length, 5, "Only added and removed lines can be quoted");

    // DESK-03: real terminal output is marked with its command and owning task for quoting.
    const execution = h.useTerminalStore.getState().runCommand({ conversationId: chat.id, cwd: project, command: "echo quoted-output", timeoutSecs: 10 });
    for (let tries = 0; tries < 100; tries++) {
      const ask = (await h.ipc.listPendingAsks()).find((item) => item.conversationId === chat.id);
      if (ask) {
        await h.ipc.resolveAsk({ requestId: ask.requestId, approved: true, decision: { decision: "approve_once" } });
        break;
      }
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    assert.equal((await execution)?.exitCode, 0, "The real command runs once the owning task approves it");
    const terminal = renderToStaticMarkup(React.createElement(h.TerminalPane, { conversationId: chat.id, cwd: project }));
    const output = terminal.match(/<pre[^>]*>quoted-output\s*<\/pre>/)?.[0] ?? "";
    assert.ok(output.includes(`data-quote-owner="${chat.id}"`), terminal);
    // The terminal reports the directory it actually ran in, so compare with the resolved path.
    assert.ok(output.includes(`data-quote-origin="$ echo quoted-output · ${await realpath(project)}"`), output);
    assert.equal(h.formatQuote(`$ echo quoted-output · ${project}`, "quoted-output\r\nsecond"),
      `$ echo quoted-output · ${project}\n> quoted-output\n> second`);
  } finally {
    globalThis.fetch = originalFetch;
    if (server?.isRunning()) await server.stop();
    await rm(dir, { recursive: true, force: true });
    await rm(bundleDir, { recursive: true, force: true });
  }
});
