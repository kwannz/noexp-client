// CREAO-02: the composer attaches files from this device and text files from the chat's bound folder,
// and the model receives their contents. Runs against a real `server` process (temporary data
// directory, real SQLite, a real Git folder) and the local Responses-protocol test gateway. The first
// test drives the real attachment module in Node; the second drives the built app in an isolated
// headless Chromium through the + menu with real mouse, key and file-input events.
import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { build } from "vite";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { makeWorkspace } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, clickElement, pressKey, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const OUT_DIR = scratchDir("creao-composer-files");
const INPUT_RS = "正文\nfn run() {}\n";
const FILES = {
  "src/input.rs": INPUT_RS,
  "notes.md": "# Release notes\nship on friday\n",
  ".env": "SECRET_MARKER=1\n",
  "large.txt": "x".repeat(32 * 1024 + 1),
};

test.after(async () => {
  await rm(OUT_DIR, { recursive: true, force: true });
});

async function startStack(t, dir, distDir) {
  const gateway = await createGateway();
  let server, client;
  deferCleanup(t, async () => {
    client?.close();
    await server?.stop();
    await gateway.close();
  });
  server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port });
  client = await connect(server, gateway.baseUrl);
  return { gateway, server, client };
}

function workspace(dir) {
  const ws = makeWorkspace(dir, "repo", FILES);
  return writeFile(path.join(ws, "data.bin"), Buffer.from([0xff, 0x01, 0x02])).then(() => ws);
}

/** Replies to the request tagged `tag` and resolves with the text of its last user message. */
function captureTurn(gateway, tag) {
  const seen = Promise.withResolvers();
  gateway.on(tag, (rec) => {
    seen.resolve(rec.lastUserText);
    return { chunks: ["Read them."] };
  });
  return seen.promise;
}

const sendReq = (conversationId, content, attachments) => ({ req: {
  conversationId, parentId: null, content, model: null, skillId: null, attachments, enableThinking: false, enableBrowser: false,
} });

test("[CREAO-02] workspace and device text files reach the model; binary, oversized, protected and path attachments are refused", { timeout: 120_000 }, async (t) => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-composer-files-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  const [{ workspaceFileAttachment, readFileAsAttachment }, i18n] = await Promise.all([
    bundleAndImport(OUT_DIR, "src/features/chat/attachments.ts", "attachments.mjs"),
    bundleAndImport(OUT_DIR, "src/core/i18n/index.ts", "i18n.mjs"),
  ]);
  const tr = i18n.createTranslator("en");
  await writeFile(path.join(dir, "index.html"), "<!doctype html><title>Composer files</title>");
  const { gateway, client } = await startStack(t, dir, dir);
  const chat = await client.command("create_conversation", { title: "Files chat", activeModel: BENCH_MODEL });
  await client.command("bind_workspace", { conversationId: chat.id, workspaceRoot: await workspace(dir) });

  // The picker lists the folder through the Files tool's command; protected files are not offered.
  const top = await client.command("list_workspace_entries", { conversationId: chat.id, relDir: null });
  const names = top.map((entry) => entry.name);
  assert.ok(top.some((entry) => entry.name === "src" && entry.isDir), names.join());
  assert.ok(names.includes("notes.md") && !names.includes(".env"), names.join());
  const read = (relPath) => client.command("read_workspace_file", { conversationId: chat.id, relPath });
  await assert.rejects(read(".env"));

  const fromWorkspace = workspaceFileAttachment(await read("src/input.rs"), tr);
  assert.equal(fromWorkspace.name, "src/input.rs");
  assert.equal(fromWorkspace.kind, "file");
  for (const refused of ["data.bin", "large.txt"]) {
    const file = await read(refused);
    assert.throws(() => workspaceFileAttachment(file, tr), new RegExp(`${refused.replace(".", "\\.")} was not attached`));
  }

  const fromDevice = await readFileAsAttachment(new File(["# Plan\nship it\n"], "plan.md", { type: "text/markdown" }), tr);
  assert.equal(fromDevice.kind, "file");
  await assert.rejects(readFileAsAttachment(new File([new Uint8Array([0, 1, 2])], "blob.dat"), tr), /blob\.dat was not attached/);
  const image = await readFileAsAttachment(new File([new Uint8Array([0x89, 0x50])], "a.png", { type: "image/png" }), tr);
  assert.equal(image.kind, "image");

  const seen = captureTurn(gateway, "creao02-node");
  const sent = await client.commandRaw("send_message", sendReq(chat.id, "[[@creao02-node]] Read both files.", [fromWorkspace, fromDevice]));
  assert.equal(sent.status, 200, JSON.stringify(sent.json));
  const text = await seen;
  assert.equal(text.match(/<untrusted_attachment>/g)?.length, 2, text);
  assert.ok(text.includes("src/input.rs") && text.includes("fn run() {}") && text.includes("正文"), text);
  assert.ok(text.includes("plan.md") && text.includes("ship it"), text);
  assert.ok((await client.waitTerminal(sent.json.runId, 30_000)), "the run ends");

  // A file attachment that carries a path instead of its text is refused when sent or queued.
  const pathOnly = { ...fromDevice, id: "p", dataUrlOrPath: path.join(dir, "repo", "notes.md") };
  const refusedSend = await client.commandRaw("send_message", sendReq(chat.id, "Read this.", [pathOnly]));
  assert.ok(refusedSend.status >= 400 && JSON.stringify(refusedSend.json).includes("plan.md"), JSON.stringify(refusedSend.json));
  const refusedQueue = await client.commandRaw("enqueue_message", { conversationId: chat.id, content: "Later.", attachments: [pathOnly] });
  assert.ok(refusedQueue.status >= 400, JSON.stringify(refusedQueue.json));
  const tooMany = await client.commandRaw("send_message", sendReq(chat.id, "Many.", Array.from({ length: 11 }, (_, i) => ({ ...fromDevice, id: `m${i}` }))));
  assert.ok(tooMany.status >= 400, JSON.stringify(tooMany.json));
});

test("[CREAO-02] the + menu attaches workspace and device files in the running app, and the model reads them", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-composer-files-ui-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  const distDir = path.join(dir, "dist");
  await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
  const { gateway, server, client } = await startStack(t, dir, distDir);
  await client.command("create_conversation", { title: "Plain chat", activeModel: BENCH_MODEL });
  const chat = await client.command("create_conversation", { title: "Files chat", activeModel: BENCH_MODEL });
  await client.command("bind_workspace", { conversationId: chat.id, workspaceRoot: await workspace(dir) });
  const deviceText = path.join(dir, "device-notes.txt");
  const deviceBinary = path.join(dir, "device.bin");
  await writeFile(deviceText, "device notes: keep the changelog short\n");
  await writeFile(deviceBinary, Buffer.from([0, 159, 146, 150]));

  const browser = await startTestChromium(executable, path.join(dir, "chromium"));
  deferCleanup(t, () => browser.stop());
  const page = await browser.open("about:blank");
  const errors = [];
  page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
  await page.call("Runtime.enable");
  await page.call("Page.enable");
  await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
  await page.call("Page.navigate", { url: server.baseUrl });
  const js = (expression) => page.evaluate(expression);
  const DIALOG = 'section[role="dialog"][aria-label="Files from the workspace"]';
  const dialogText = () => js(`document.querySelector(${JSON.stringify(DIALOG)})?.textContent ?? null`);
  const openPicker = async () => {
    await clickElement(page, 'button[aria-label="Attach files"]');
    await clickButton(page, '[role="menu"]', "Files from the workspace");
    await until(() => dialogText(), "The workspace picker opens");
  };
  const chips = () => js(`[...document.querySelectorAll('.workspace-composer-card button[aria-label="Remove attachment"]')]
    .map((b) => b.parentElement.querySelector('.truncate')?.textContent)`);

  // A chat with no folder says so instead of offering files.
  await selectHistoryItem(page, "Plain chat");
  await until(() => js(`document.querySelector("main")?.textContent.includes("Plain chat")`), "The plain chat opens");
  await openPicker();
  await until(async () => (await dialogText()).includes("has no workspace yet"), "An unbound chat explains why there are no files");
  await pressKey(page, "Escape", "Escape");
  await until(async () => (await dialogText()) === null, "Escape closes the picker");

  await selectHistoryItem(page, "Files chat");
  await until(() => js(`document.querySelector("main")?.textContent.includes("Files chat")`), "The files chat opens");
  await openPicker();
  await until(async () => (await dialogText()).includes("notes.md"), "The bound folder is listed");
  assert.ok(!(await dialogText()).includes(".env"), "protected files are not offered");
  assert.equal(await js(`[...document.querySelectorAll(${JSON.stringify(DIALOG)} + ' label')].find((l) => l.textContent.includes("large.txt"))?.querySelector("input").disabled`), true,
    "a file over 32 KiB cannot be chosen");
  await clickButton(page, DIALOG, "src");
  await until(async () => (await dialogText()).includes("input.rs"), "The src folder opens");
  await clickElement(page, `${DIALOG} label input[type="checkbox"]`);
  // A typed path that does not exist is refused and stays chosen; notes.md is typed too.
  for (const typed of ["missing.txt", "notes.md"]) {
    await js(`document.querySelector(${JSON.stringify(DIALOG)} + ' input[aria-label^="Path in the workspace"]').focus()`);
    await page.call("Input.insertText", { text: typed });
    await clickButton(page, DIALOG, "Add this path");
  }
  await clickButton(page, DIALOG, "Attach 3");
  await until(async () => (await dialogText())?.includes("Could not read missing.txt"), "The missing path is reported");
  assert.deepEqual((await chips()).sort(), ["notes.md", "src/input.rs"]);
  // Removing the last refused path leaves focus on the page; Escape still closes the picker.
  await clickButton(page, DIALOG, "Remove missing.txt");
  await pressKey(page, "Escape", "Escape");
  await until(async () => (await dialogText()) === null, "The picker closes");

  // Files from this device go through the same path: a binary file is refused, a text file attached.
  const { root } = await page.call("DOM.getDocument", { depth: -1 });
  const { nodeId } = await page.call("DOM.querySelector", { nodeId: root.nodeId, selector: '.workspace-composer-card input[type="file"]' });
  await page.call("DOM.setFileInputFiles", { nodeId, files: [deviceBinary, deviceText] });
  await until(() => js(`document.querySelector('.workspace-composer [role="alert"]')?.textContent.includes("device.bin was not attached")`),
    "The binary device file is refused with its name");
  await until(async () => (await chips()).includes("device-notes.txt"), "The device text file is attached");

  const seen = captureTurn(gateway, "creao02-ui");
  await js(`document.querySelector('.workspace-composer textarea').focus()`);
  await page.call("Input.insertText", { text: "[[@creao02-ui]] Summarize the attached files." });
  await pressKey(page, "Enter", "Enter");
  const text = await seen;
  assert.equal(text.match(/<untrusted_attachment>/g)?.length, 3, text);
  for (const expected of ["src/input.rs", "fn run() {}", "notes.md", "ship on friday", "device-notes.txt", "keep the changelog short"]) {
    assert.ok(text.includes(expected), `${expected}: ${text}`);
  }
  await until(async () => (await chips()).length === 0, "Sending clears the attachments");
  assert.deepEqual(errors, []);
});
