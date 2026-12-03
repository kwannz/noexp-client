// CREAO-07: the Files tool adds the open file to the main draft as an attachment whose text the
// model reads, and copies UTF-8 text files from this device into the shown folder without ever
// replacing an existing entry. Runs against a real `server` process (temporary data directory, real
// SQLite, a real Git folder) and the local Responses-protocol test gateway. The first test drives the
// real modules in Node through the app's HTTP transport; the second drives the built app in an
// isolated headless Chromium with real mouse and file-input events.
import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { cleanupResources, deferCleanup } from "./helpers/cleanup.mjs";
import { build } from "vite";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { makeWorkspace } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, pressKey, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";

const FILES = {
  "notes.md": "# Release notes\nship on friday\n",
  "src/main.rs": "fn main() {}\n",
  "large.txt": "x".repeat(32 * 1024 + 1),
};

test("[CREAO-07] copying device files never replaces an entry, refuses non-text and Git metadata; the open file becomes a text attachment", { timeout: 120_000 }, async (t) => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-creao07-"));
  await mkdir(path.resolve(".test-cache"), { recursive: true });
  const bundleDir = await mkdtemp(path.resolve(".test-cache/creao07-"));
  const originalFetch = globalThis.fetch;
  let server;
  deferCleanup(t, async () => {
    globalThis.fetch = originalFetch;
    if (server?.isRunning()) await server.stop();
    await rm(dir, { recursive: true, force: true });
    await rm(bundleDir, { recursive: true, force: true });
  });
  const ws = makeWorkspace(dir, "repo", FILES);
  const distDir = path.join(dir, "dist");
  await mkdir(distDir);
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>CREAO-07</title>");
  server = await startServer({ binary: serverBinary().path, dataDir: path.join(dir, "data"), distDir });
  const auth = await originalFetch(server.baseUrl + "/api/auth/session", { headers: { origin: server.baseUrl } });
  assert.equal(auth.status, 200);
  const cookie = auth.headers.get("set-cookie").split(";", 1)[0];
  // Node has no browser origin or cookie jar: requests go to the real temporary server unchanged.
  globalThis.fetch = (input, init) => originalFetch(new URL(input, server.baseUrl), {
    ...init, headers: { ...init.headers, origin: server.baseUrl, cookie },
  });
  const { ipc, copyLocalTextFiles, readWorkspaceAttachment, createTranslator } = await bundleHarness(bundleDir, "creao07", [
    'export { ipc } from "@/core/transport";',
    'export { copyLocalTextFiles } from "@/features/files/copyLocalFiles";',
    'export { readWorkspaceAttachment } from "@/features/chat/attachments";',
    'export { createTranslator } from "@/core/i18n";',
  ]);
  const tr = createTranslator("en");
  const chat = await ipc.createConversation({ title: "Copy files" });
  await ipc.bindWorkspace(chat.id, ws);

  const copied = await copyLocalTextFiles(chat.id, "src", [
    new File(["hello 新\n"], "new.txt", { type: "text/plain" }),
    new File([new Uint8Array([0xff, 0xfe, 0x41])], "latin1.txt"),
    new File(["a\0b"], "nul.txt"),
  ], tr);
  assert.deepEqual(copied.copied, ["src/new.txt"]);
  assert.deepEqual(copied.failed.map((f) => f.name), ["latin1.txt", "nul.txt"]);
  assert.match(copied.failed[0].message, /latin1\.txt/);
  assert.equal(await readFile(path.join(ws, "src/new.txt"), "utf8"), "hello 新\n");
  await assert.rejects(stat(path.join(ws, "src/latin1.txt")), { code: "ENOENT" });
  await assert.rejects(stat(path.join(ws, "src/nul.txt")), { code: "ENOENT" });

  // An existing name is a conflict: the original stays as it was.
  const clash = await copyLocalTextFiles(chat.id, "", [new File(["replacement\n"], "notes.md")], tr);
  assert.deepEqual(clash.copied, []);
  assert.equal(clash.failed.length, 1);
  assert.match(clash.failed[0].message, /notes\.md/);
  assert.equal(await readFile(path.join(ws, "notes.md"), "utf8"), FILES["notes.md"]);
  // Git metadata and files the workspace protects are never written.
  const blocked = await copyLocalTextFiles(chat.id, ".git", [new File(["x"], "hooks-note")], tr);
  assert.equal(blocked.failed.length, 1);
  await assert.rejects(stat(path.join(ws, ".git/hooks-note")), { code: "ENOENT" });
  const secret = await copyLocalTextFiles(chat.id, "", [new File(["TOKEN=1\n"], ".env")], tr);
  assert.equal(secret.failed.length, 1);
  await assert.rejects(stat(path.join(ws, ".env")), { code: "ENOENT" });

  // The open file is read again when attached and carries its text, named by its path.
  await writeFile(path.join(ws, "notes.md"), "# Release notes\nship on monday\n");
  const attachment = await readWorkspaceAttachment(chat.id, "notes.md", tr);
  assert.equal(attachment.kind, "file");
  assert.equal(attachment.name, "notes.md");
  const body = Buffer.from(attachment.dataUrlOrPath.split(",")[1], "base64").toString("utf8");
  assert.equal(body, "# Release notes\nship on monday\n");
  await assert.rejects(readWorkspaceAttachment(chat.id, "large.txt", tr), /large\.txt was not attached/);
  await assert.rejects(readWorkspaceAttachment(chat.id, "missing.txt", tr), /missing\.txt/);
});

test("[CREAO-07] the Files tool attaches the open file to the main draft and copies device files into the shown folder", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-creao07-ui-"));
  const gateway = await createGateway();
  let server, client, browser;
  deferCleanup(t, () => cleanupResources([
    () => browser?.stop(),
    () => client?.close(),
    () => server?.stop(),
    () => gateway.close(),
    // The browser and the server write into this folder until they stop (hooks run in order).
    () => rm(dir, { recursive: true, force: true }),
  ]));
  const distDir = path.join(dir, "dist");
  await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
  server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port });
  client = await connect(server, gateway.baseUrl);
  const chat = await client.command("create_conversation", { title: "Files chat", activeModel: BENCH_MODEL });
  const ws = makeWorkspace(dir, "repo", FILES);
  await client.command("bind_workspace", { conversationId: chat.id, workspaceRoot: ws });
  const deviceText = path.join(dir, "device-plan.txt");
  const deviceClash = path.join(dir, "upload", "notes.md");
  const deviceBinary = path.join(dir, "device.bin");
  await mkdir(path.dirname(deviceClash));
  await writeFile(deviceText, "device plan: write the changelog\n");
  await writeFile(deviceClash, "must not replace the workspace notes\n");
  await writeFile(deviceBinary, Buffer.from([0, 159, 146, 150]));

  browser = await startTestChromium(executable, path.join(dir, "chromium"));
  const page = await browser.open("about:blank");
  const errors = [];
  page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
  await page.call("Runtime.enable");
  await page.call("Page.enable");
  await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
  await page.call("Page.navigate", { url: server.baseUrl });
  const js = (expression) => page.evaluate(expression);
  const TOOLS = '[data-workspace-region="tools"]';
  const PANE = '[data-testid="files-pane"]';
  const paneText = () => js(`document.querySelector(${JSON.stringify(PANE)})?.textContent ?? ""`);
  const chips = () => js(`[...document.querySelectorAll('.workspace-composer-card button[aria-label="Remove attachment"]')]
    .map((b) => b.parentElement.querySelector('.truncate')?.textContent)`);

  await selectHistoryItem(page, "Files chat");
  await until(() => js(`document.querySelector("main")?.textContent.includes("Files chat")`), "The files chat opens");
  if (!(await js(`!!document.querySelector(${JSON.stringify(TOOLS)})?.checkVisibility()`))) await clickButton(page, "body", "Toggle right workspace");
  await clickButton(page, TOOLS, "Files");
  await until(async () => (await paneText()).includes("notes.md"), "The Files tool lists the bound folder");

  // Attach the open file: it becomes a chip in the main composer, not a path reference in the text.
  await clickButton(page, PANE, "notes.md");
  await until(() => js(`document.querySelector('[data-testid="files-editor"]')?.value.includes("ship on friday")`), "notes.md opens");
  await clickButton(page, PANE, "Attach to chat");
  await until(async () => (await chips()).includes("notes.md"), "The open file is attached to the main draft");
  await until(async () => (await paneText()).includes("Attached notes.md to the chat draft."), "The pane confirms the attachment");
  assert.equal(await js(`document.querySelector('.workspace-composer textarea').value`), "", "Attaching does not write into the text");
  // A file over the 32 KiB text limit is refused with its name and is not attached.
  await clickButton(page, PANE, "large.txt");
  await until(() => js(`document.querySelector('[data-testid="files-editor"]')?.value.length > 32768`), "large.txt opens");
  await clickButton(page, PANE, "Attach to chat");
  await until(() => js(`document.querySelector('${PANE} [role="alert"]')?.textContent.includes("large.txt was not attached")`), "The oversized file is refused");
  assert.deepEqual(await chips(), ["notes.md"]);

  // Copy device files into src: the text file lands there, the binary is refused by name.
  await clickButton(page, PANE, "src");
  await until(async () => (await paneText()).includes("main.rs"), "src opens");
  const { root } = await page.call("DOM.getDocument", { depth: -1 });
  const { nodeId } = await page.call("DOM.querySelector", { nodeId: root.nodeId, selector: `${PANE} input[type="file"]` });
  assert.ok(nodeId, "The Files tool has a device file input");
  await page.call("DOM.setFileInputFiles", { nodeId, files: [deviceText, deviceBinary] });
  await until(() => js(`document.querySelector('${PANE} [role="alert"]')?.textContent.includes("device.bin")`), "The binary file is refused with its name");
  await until(async () => (await paneText()).includes("Copied 1 file to src."), "The copy is confirmed with its folder");
  await until(async () => (await paneText()).includes("device-plan.txt"), "The copied file appears in the tree");
  assert.equal(await readFile(path.join(ws, "src/device-plan.txt"), "utf8"), "device plan: write the changelog\n");
  await assert.rejects(stat(path.join(ws, "src/device.bin")), { code: "ENOENT" });

  // Copying onto an existing name at the top level is a conflict that leaves the original alone.
  await clickButton(page, PANE, "notes.md");
  const second = await page.call("DOM.querySelector", { nodeId: (await page.call("DOM.getDocument", { depth: -1 })).root.nodeId, selector: `${PANE} input[type="file"]` });
  await page.call("DOM.setFileInputFiles", { nodeId: second.nodeId, files: [deviceClash] });
  await until(() => js(`document.querySelector('${PANE} [role="alert"]')?.textContent.includes("notes.md")`), "The name conflict is reported");
  assert.equal(await readFile(path.join(ws, "notes.md"), "utf8"), FILES["notes.md"]);

  // Sending carries the attached file's text to the model.
  const seen = Promise.withResolvers();
  gateway.on("creao07-ui", (rec) => { seen.resolve(rec.lastUserText); return { chunks: ["Read it."] }; });
  await js(`document.querySelector('.workspace-composer textarea').focus()`);
  await page.call("Input.insertText", { text: "[[@creao07-ui]] Summarize the attached notes." });
  await pressKey(page, "Enter", "Enter");
  const text = await seen.promise;
  assert.equal(text.match(/<untrusted_attachment>/g)?.length, 1, text);
  assert.ok(text.includes("notes.md") && text.includes("ship on friday"), text);
  await until(async () => (await chips()).length === 0, "Sending clears the attachment");
  assert.deepEqual(errors, []);
});
