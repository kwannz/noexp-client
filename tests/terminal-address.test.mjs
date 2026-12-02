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
    // Each control says where it opens: a loopback dev server in the preview, anything else in ego lite.
    assert.match(rendered, /title="Open in preview" aria-label="Open in preview · http:\/\/127\.0\.0\.1:3200\/"/);
    assert.match(rendered, /title="Open in ego lite" aria-label="Open in ego lite · https:\/\/example\.org\/wiki\/A_\(B\)"/);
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

test("[GOV-046] a loopback terminal address opens the owning task's preview; any other address uses its browser space and the browser's answer", async () => {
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
      notify: (content, kind) => notices.push({ content, kind }),
      busyMessage: "busy",
    });
    const inFlight = new Set();

    // A link from a task that is not in front does nothing.
    assert.equal(await openTerminalAddress(inFlight, other.id, "https://example.org/", await browserFor(other.id)), "ignored");
    assert.deepEqual(await ownerSpaces(other.id), []);
    assert.deepEqual(shown, []);

    // A loopback dev server opens in the owner's preview; no browser space or command is involved.
    const previews = [];
    const commands = [];
    const tracked = async (conversationId) => {
      const browser = await browserFor(conversationId);
      const run = browser.runActions;
      browser.runActions = (...args) => { commands.push(args); return run(...args); };
      browser.allocateSpace = () => { commands.push(["allocate"]); return client.command("allocate_browser_space", { conversationId, profileId: null }); };
      return browser;
    };
    for (const [address, preview] of [
      ["http://127.0.0.1:3200/", "http://127.0.0.1:3200/"],
      ["http://localhost:5173/app?x=1", "http://localhost:5173/app?x=1"],
      ["http://[::1]:8080/", "http://localhost:8080/"],
    ]) {
      const browser = await tracked(owner.id);
      browser.openPreview = (url) => previews.push(url);
      assert.equal(await openTerminalAddress(inFlight, owner.id, address, browser), "previewed");
      assert.equal(previews.at(-1), preview);
    }
    assert.equal(previews.length, 3);
    assert.deepEqual(commands, []);
    assert.deepEqual(shown, []);
    assert.deepEqual(notices, []);
    assert.deepEqual(await ownerSpaces(owner.id), []);
    // A loopback link of a task that is not in front opens nothing either.
    const otherBrowser = await tracked(other.id);
    otherBrowser.openPreview = (url) => previews.push(url);
    assert.equal(await openTerminalAddress(inFlight, other.id, "http://127.0.0.1:3200/", otherBrowser), "ignored");
    assert.equal(previews.length, 3);

    // Any other address goes to the owner's browser space: one is allocated, selected, and the
    // browser's own navigation guard answers. A private LAN host is refused by that guard and the
    // refusal reaches the user instead of disappearing.
    const outcome = await openTerminalAddress(inFlight, owner.id, "http://192.168.1.20:3200/", await tracked(owner.id));
    assert.equal(outcome, "failed");
    const spaces = await ownerSpaces(owner.id);
    assert.equal(spaces.length, 1);
    assert.deepEqual(selected, [spaces[0].spaceId]);
    assert.deepEqual(shown, [owner.id]);
    assert.equal(notices.length, 1);
    assert.equal(notices[0].kind, "error");
    assert.match(notices[0].content.message, /192\.168\.1\.20|private/i, "the error toast gets the raw failure");
    assert.deepEqual(await ownerSpaces(other.id), []);
    assert.equal(commands.filter(([first]) => first !== "allocate").length, 1);

    // A public https address takes the same browser path in the reused idle space. The navigation
    // is recorded rather than sent so the test never drives a real browser to the internet.
    const publicBrowser = await browserFor(owner.id);
    const sent = [];
    publicBrowser.runActions = async (spaceId, actions) => { sent.push({ spaceId, actions }); return { ok: true }; };
    assert.equal(await openTerminalAddress(inFlight, owner.id, "https://example.org/docs", publicBrowser), "opened");
    assert.deepEqual(sent.map(({ spaceId, actions }) => [spaceId, actions[0]]),
      [[spaces[0].spaceId, { type: "navigate", url: "https://example.org/docs" }]]);
    assert.equal((await ownerSpaces(owner.id)).length, 1);
    assert.equal(previews.length, 3);

    // A busy owner space is not taken over; the user is told why.
    const busy = await browserFor(owner.id);
    busy.spaces = busy.spaces.map((space) => ({ ...space, status: "busy" }));
    notices.length = 0;
    assert.equal(await openTerminalAddress(inFlight, owner.id, "https://example.org/", busy), "busy");
    assert.deepEqual(notices, [{ content: "busy", kind: "info" }]);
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

test("[GOV-046] the loopback preview rule accepts local web servers only", async () => {
  const outDir = await mkdtemp(path.resolve(".test-cache-loopback-preview-"));
  try {
    const { loopbackPreviewUrl } = await bundleAndImport(outDir, "src/core/loopbackPreview.ts", "loopback.mjs");
    for (const [address, expected] of [
      ["http://127.0.0.1:5173", "http://127.0.0.1:5173/"],
      ["http://127.0.0.1:5173/", "http://127.0.0.1:5173/"],
      ["https://127.0.0.1:8443/app/index.html?debug=1#top", "https://127.0.0.1:8443/app/index.html?debug=1#top"],
      ["http://localhost:3000/app", "http://localhost:3000/app"],
      ["HTTP://LocalHost:3000", "http://localhost:3000/"],
      ["http://[::1]:8080/x", "http://localhost:8080/x"],
      ["http://127.0.0.1:80/", "http://127.0.0.1:80/"],
      ["http://127.0.0.1:65535", "http://127.0.0.1:65535/"],
    ]) assert.equal(loopbackPreviewUrl(address), expected, address);
    for (const address of [
      "http://127.0.0.1", "http://localhost/", "http://127.0.0.1:0/", "http://127.0.0.1:65536/",
      "http://user:pass@127.0.0.1:3000/", "http://user@localhost:3000/", "ftp://127.0.0.1:21/",
      "file:///tmp/index.html", "javascript:alert(1)", "ws://127.0.0.1:3000/", "http://127.1:3000/",
      "http://0.0.0.0:3000/", "http://192.168.1.20:3000/", "https://example.org:443/",
      "http://localhost.example.org:3000/", "http://127.0.0.1.nip.io:3000/", "http://127.0.0.1:3000\\@evil.org/",
      "http://[::ffff:127.0.0.1]:3000/", "http://127.0.0.1:3000@evil.org/", " http://127.0.0.1:3000/", "",
    ]) assert.equal(loopbackPreviewUrl(address), null, address);
  } finally {
    await rm(outDir, { recursive: true, force: true });
  }
});

test("[GOV-046] the preview pane frames loopback servers with their path and refuses other hosts", async () => {
  const outDir = await mkdtemp(path.resolve(".test-cache-loopback-pane-"));
  try {
    const { LiveStudioPane } = await bundleAndImport(outDir, "src/features/preview/LiveStudioPane.tsx", "pane.mjs");
    const render = (localPreviewUrl) => renderToStaticMarkup(React.createElement(LiveStudioPane, {
      open: true, visible: true, widthPx: 600, isDragging: false, isMaximized: false, resolvedTheme: "light",
      artifact: null, artifacts: [], onErrorCountChange() {}, localPreviewUrl, onCloseLocalPreview() {},
    }));
    for (const [address, framed] of [
      ["http://127.0.0.1:4100", "http://127.0.0.1:4100/"],
      ["http://localhost:5173/app?x=1", "http://localhost:5173/app?x=1"],
    ]) {
      const markup = render(address);
      assert.match(markup, /data-testid="studio-local-preview"/);
      assert.ok(markup.includes(`src="${framed.replaceAll("&", "&amp;")}"`), markup);
    }
    for (const address of ["https://example.org:443/", "http://user@127.0.0.1:4100/"]) {
      assert.doesNotMatch(render(address), /studio-local-preview/);
    }
  } finally {
    await rm(outDir, { recursive: true, force: true });
  }
});
