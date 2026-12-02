// CREAO-17: the empty-chat home's "What noexp can do" cards. The built app is served by a real `server`
// process (temporary data directory, real SQLite) and driven in an isolated headless Chromium with real
// mouse events. No model is called, so no gateway is configured.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { build } from "vite";
import { connect } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";

test("[CREAO-17] the empty-chat home offers the video studio and its card opens this chat's studio in Preview", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-creao-home-"));
  // One cleanup, newest first: the browser and the server let go of the directory before it is removed.
  const cleanup = [() => rm(dir, { recursive: true, force: true })];
  t.after(async () => { for (const step of cleanup.reverse()) await step(); });
  const distDir = path.join(dir, "dist");
  await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
  const server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata") });
  cleanup.push(() => server.stop());
  const client = await connect(server, null);
  cleanup.push(() => client.close());
  await client.command("create_conversation", { title: "Holiday reel" });
  const browser = await startTestChromium(executable, path.join(dir, "chromium"));
  cleanup.push(() => browser.stop());

  const page = await browser.open("about:blank");
  const errors = [];
  page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
  await page.call("Runtime.enable");
  await page.call("Page.enable");
  await page.call("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
  await page.call("Page.navigate", { url: server.baseUrl });
  const js = (expression) => page.evaluate(expression);
  await selectHistoryItem(page, "Holiday reel");

  const home = `document.querySelector("main[data-workspace-home]")`;
  await until(() => js(`!!${home}?.querySelector("#home-can-do")`), "The empty chat opens on the home with its starting points");
  const cards = await js(`[...${home}.querySelectorAll("[data-home-start]")].map((card) => ({
    id: card.dataset.homeStart, title: card.querySelector("h3")?.textContent, action: card.querySelector("button")?.textContent.trim(),
  }))`);
  assert.deepEqual(cards.map((card) => card.id), ["video", "workflow", "skills", "browser"],
    "the home lists the video studio first, as CREAO does, then the existing starting points");
  assert.deepEqual(cards[0], { id: "video", title: "Video studio", action: "Open video studio" });

  await clickButton(page, `main[data-workspace-home] [data-home-start="video"]`, "Open video studio");
  await until(() => js(`[...document.querySelectorAll("button")].some((b) => b.textContent.trim() === "Add images" && b.checkVisibility())`),
    "The card opens the video studio in Preview");
  assert.ok(await js(`document.body.textContent.includes("Add images from this device to start a sequence.")`),
    "the studio starts empty for a chat that has no sequence yet");
  await until(() => js(`!${home}`), "With the tool area open the center column leaves the home for the chat view");
  assert.deepEqual(errors, [], "the app must not throw");
});
