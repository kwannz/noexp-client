// CREAO-11: reloading the same tab brings back the open chat, its selected Preview item with Preview
// open, and says how many attached files must be attached again (their bytes stay in memory only).
// The draft text itself comes back from the database (SIDE-DRAFT-01), the one draft store.
// Runs the built app in an isolated headless Chromium against a real `server` process (temporary data
// directory, real SQLite) and the local Responses-protocol test gateway.
import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";

test("[CREAO-11] a reload of the same tab restores the chat, its chosen Preview version and reports files to attach again", { timeout: 180_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) { t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN"); return; }
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-tab-restore-"));
  const gateway = await createGateway();
  let server, client, browser;
  t.after(() => cleanupResources([
    () => client?.close(),
    () => browser?.stop(),
    () => server?.stop(),
    () => gateway.close(),
    () => rm(dir, { recursive: true, force: true }),
  ]));
  const distDir = await ensureTestDistDir(path.join(dir, "dist"));
  server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port });
  client = await connect(server, gateway.baseUrl);
  await client.command("create_conversation", { title: "Restore target", activeModel: BENCH_MODEL });
  const markdown = (...titles) => titles.map((title) => "```html\n<h1>" + title + "</h1><p>Body " + title + "</p>\n```").join("\n\n");
  gateway.on("restore-versions", { chunks: [markdown("Version one", "Version two")] });
  const note = path.join(dir, "note.txt");
  await writeFile(note, "remember me\n");

  browser = await startTestChromium(executable, path.join(dir, "chromium"));
  const page = await browser.open("about:blank");
  await page.call("Page.enable");
  await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
  // The open chat's transcript, without the history list.
  const transcript = (target = page) => target.evaluate(`(() => {
    const main = document.querySelector("main")?.cloneNode(true);
    main?.querySelectorAll("aside").forEach((el) => el.remove());
    return main?.textContent ?? "";
  })()`);
  const header = () => transcript();
  const versionSelect = 'select[aria-label="Select artifact version"]';
  const visiblePreview = () => page.evaluate('[...document.querySelectorAll("iframe[title]")].find((frame) => frame.checkVisibility({visibilityProperty:true}))?.title ?? null');
  const selectedVersion = () => page.evaluate(`document.querySelector(${JSON.stringify(versionSelect)})?.selectedOptions[0]?.textContent ?? null`);
  const toastText = () => page.evaluate('[...document.querySelectorAll("[role=status],[role=alert]")].map((el) => el.textContent).join(" | ")');
  const reattach = "Files attached before the reload are no longer attached: 1.";
  const composerReady = () => until(() => page.evaluate('document.querySelector(".workspace-composer-card textarea")?.checkVisibility()'), "The composer should load");

  await page.call("Page.navigate", { url: server.baseUrl });
  await composerReady();
  await selectHistoryItem(page, "Restore target");
  await until(() => page.evaluate('document.querySelector("main")?.getAttribute("aria-label") === "Restore target"'), "The older chat opens");
  await until(() => page.evaluate(`(() => {
    const input = document.querySelector(".workspace-composer-card textarea");
    if (!input?.checkVisibility()) return false;
    input.focus();
    return document.activeElement === input;
  })()`), "The chat's composer takes focus");
  await page.call("Input.insertText", { text: "[[restore-versions]]" });
  await clickButton(page, "main", "Send message");
  await until(async () => (await header()).includes("Version two"), "Both artifacts stream into the chat");
  // Created after the send, so a fresh start opens this chat and only the tab's memory can bring the other back.
  await client.command("create_conversation", { title: "Newest chat", activeModel: BENCH_MODEL });
  // The first card's Open Preview chooses the older version explicitly; left alone Preview shows the latest.
  await clickButton(page, "main", "Open Preview");
  await until(async () => await visiblePreview() === "Version one", "The chosen older version shows");
  assert.match(await selectedVersion(), /^v1 · Version one$/);
  // Attach one device file; its bytes stay in this page's memory.
  const { root } = await page.call("DOM.getDocument", { depth: -1 });
  const { nodeId } = await page.call("DOM.querySelector", { nodeId: root.nodeId, selector: '.workspace-composer-card input[type="file"]' });
  await page.call("DOM.setFileInputFiles", { nodeId, files: [note] });
  await until(async () => (await page.evaluate('document.querySelector(".workspace-composer-card")?.textContent ?? ""')).includes("note.txt"), "The file is attached");

  await t.test("the same chat, Preview and chosen version come back after a reload", async () => {
    await page.call("Page.reload");
    await composerReady();
    await until(async () => (await header()).includes("[[restore-versions]]"), "The reloaded tab reopens the chat it showed");
    await until(async () => await visiblePreview() === "Version one", "Preview reopens on the version chosen before the reload");
    assert.match(await selectedVersion(), /^v1 · Version one$/);
  });

  await t.test("the reloaded tab says how many files must be attached again", async () => {
    await until(async () => (await toastText()).includes(reattach), "The reload reports the file that is no longer attached");
    assert.equal(await page.evaluate('(document.querySelector(".workspace-composer-card")?.textContent ?? "").includes("note.txt")'), false);
  });

  await t.test("a second reload with nothing attached reports nothing", async () => {
    await page.call("Page.reload");
    await composerReady();
    await until(async () => await visiblePreview() === "Version one", "The chosen version survives another reload");
    await new Promise((resolve) => setTimeout(resolve, 1000));
    assert.equal((await toastText()).includes(reattach), false);
  });

  await t.test("a new tab starts from the newest chat with Preview closed", async () => {
    const fresh = await browser.open("about:blank");
    await fresh.call("Page.enable");
    await fresh.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    await fresh.call("Page.navigate", { url: server.baseUrl });
    await until(() => fresh.evaluate('document.querySelector(".workspace-composer-card textarea")?.checkVisibility()'), "The new tab loads");
    await new Promise((resolve) => setTimeout(resolve, 1000));
    assert.equal((await transcript(fresh)).includes("[[restore-versions]]"), false, "A new tab opens the newest chat, not the reloaded tab's");
    assert.equal(await fresh.evaluate('[...document.querySelectorAll("iframe[title]")].some((frame) => frame.checkVisibility({visibilityProperty:true}))'), false);
  });
});
