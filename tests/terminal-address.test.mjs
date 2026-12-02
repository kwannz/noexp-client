import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { connect } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";

test("[DESK-URL] terminal output turns task-owned web addresses into explicit controls and keeps the transcript", async () => {
  const outDir = await mkdtemp(path.resolve(".test-cache-terminal-address-"));
  try {
    const { TerminalOutput } = await bundleAndImport(outDir, "src/features/terminal/TerminalOutput.tsx", "output.mjs");
    const output = "Local: http://127.0.0.1:3200/\nSee (https://example.org/wiki/A_(B)). file:///tmp/test https://user:pass@example.org/ ftp://example.org/";
    const markup = (entryOwner, activeOwner) => renderToStaticMarkup(React.createElement(TerminalOutput, {
      text: output, entryOwner, activeOwner, onOpen() { assert.fail("rendering must not open an address"); },
    }));
    const rendered = markup("one", "one");
    assert.equal((rendered.match(/<button /g) || []).length, 2, rendered);
    assert.match(rendered, />http:\/\/127\.0\.0\.1:3200\/<\/button>/);
    assert.match(rendered, />https:\/\/example\.org\/wiki\/A_\(B\)<\/button>\)\./);
    assert.doesNotMatch(rendered, /href=/);
    assert.equal(rendered.replace(/<[^>]+>/g, "").replaceAll("&amp;", "&"), output);
    // Another task's output, or output with no owner, stays plain text.
    for (const pair of [["one", "two"], [null, "one"], [null, null]]) {
      assert.equal(markup(...pair), output.replaceAll("&", "&amp;"));
    }
  } finally {
    await rm(outDir, { recursive: true, force: true });
  }
});

test("[DESK-URL] opening a terminal address uses the owning task's browser space and reports the browser's answer", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-terminal-address-"));
  const moduleDir = await mkdtemp(path.resolve(".test-cache-terminal-address-open-"));
  let client;
  let server;
  try {
    const distDir = path.join(dir, "dist");
    await mkdir(distDir);
    await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Terminal address test</title>");
    server = await startServer({
      binary: serverBinary().path, dataDir: path.join(dir, "data"), distDir,
      extraEnv: { NOEXP_TEST_MODE: "1", NOEXP_SECRET_BACKEND: "file" },
    });
    client = await connect(server);
    const { defaultModel } = await client.command("get_config");
    const newChat = (title) => client.command("create_conversation", { title, activeModel: defaultModel, skillId: null });
    const [owner, other] = await Promise.all([newChat("Dev server"), newChat("Other task")]);
    const { openTerminalAddress } = await bundleAndImport(moduleDir, "src/app/terminalAddress.ts", "terminal-address.mjs");

    let active = owner.id;
    const notices = [];
    const selected = [];
    const shown = [];
    const ownerSpaces = async (conversationId) =>
      (await client.command("list_browser_spaces")).filter((space) => space.conversationId === conversationId);
    const browserFor = async (conversationId) => ({
      activeOwner: () => active,
      spaces: await ownerSpaces(conversationId),
      activeSpaceId: null,
      showBrowser: () => shown.push(conversationId),
      allocateSpace: () => client.command("allocate_browser_space", { conversationId, profileId: null }),
      selectSpace: (spaceId) => selected.push(spaceId),
      runActions: (spaceId, actions, taskDoneCleanup) =>
        client.command("execute_browser_script", { req: { conversationId, spaceId, actions, taskDoneCleanup } }),
      notify: (message, kind) => notices.push({ message, kind }),
      busyMessage: "busy",
    });
    const inFlight = new Set();

    // A link from a task that is not in front does nothing.
    assert.equal(await openTerminalAddress(inFlight, other.id, "http://127.0.0.1:3200/", await browserFor(other.id)), "ignored");
    assert.deepEqual(await ownerSpaces(other.id), []);
    assert.deepEqual(shown, []);

    // The owner has no space yet: one is allocated for it, selected, and the browser's own
    // navigation guard answers. A loopback dev server is refused by that guard and the
    // refusal reaches the user instead of disappearing.
    const outcome = await openTerminalAddress(inFlight, owner.id, "http://127.0.0.1:3200/", await browserFor(owner.id));
    assert.equal(outcome, "failed");
    const spaces = await ownerSpaces(owner.id);
    assert.equal(spaces.length, 1);
    assert.deepEqual(selected, [spaces[0].spaceId]);
    assert.deepEqual(shown, [owner.id]);
    assert.equal(notices.length, 1);
    assert.equal(notices[0].kind, "error");
    assert.match(notices[0].message, /127\.0\.0\.1|private|loopback/i);
    assert.deepEqual(await ownerSpaces(other.id), []);

    // The next click reuses the owner's idle space instead of allocating another.
    await openTerminalAddress(inFlight, owner.id, "http://127.0.0.1:3200/", await browserFor(owner.id));
    assert.equal((await ownerSpaces(owner.id)).length, 1);

    // A busy owner space is not taken over; the user is told why.
    const busy = await browserFor(owner.id);
    busy.spaces = busy.spaces.map((space) => ({ ...space, status: "busy" }));
    notices.length = 0;
    assert.equal(await openTerminalAddress(inFlight, owner.id, "https://example.org/", busy), "busy");
    assert.deepEqual(notices, [{ message: "busy", kind: "info" }]);
    assert.equal((await ownerSpaces(owner.id)).length, 1);

    // Switching tasks while the space is being allocated drops the navigation.
    const switching = await browserFor(owner.id);
    switching.spaces = [];
    const allocate = switching.allocateSpace;
    switching.allocateSpace = async () => { const space = await allocate(); active = other.id; return space; };
    selected.length = 0;
    assert.equal(await openTerminalAddress(inFlight, owner.id, "https://example.org/", switching), "ignored");
    assert.deepEqual(selected, []);
    assert.equal(inFlight.size, 0);
  } finally {
    client?.close();
    await server?.stop();
    await rm(moduleDir, { recursive: true, force: true });
    await rm(dir, { recursive: true, force: true });
  }
});
