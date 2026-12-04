/**
 * 职责：验证空会话首屏真实渲染（一键登录 NOEXP 引导卡、本机四项能力就绪条、4 张核心差异化卡片与 `/video` 斜杠命令唤起视频工作台，`GTM-02` / `GTM-04`）。
 * 边界与依赖：归属 `tests/` 端到端回归测试，启动真实 `server` 进程与隔离 Chromium，零 Mock 后端或 SQLite。
 * 核心不变量/约束：首屏严格展示 `["files", "browser", "computer", "workflow"]` 四张引导卡，且视频工作台通过 `/video` 斜杠命令保持一等公民可达。
 */
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { connect } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";

test("[GTM-02/GTM-04] the empty-chat home renders account hero, readiness strip, 4 core differentiators, and /video opens Preview studio", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-creao-home-"));
  const cleanup = [() => rm(dir, { recursive: true, force: true })];
  t.after(async () => { for (const step of cleanup.reverse()) await step(); });
  const distDir = await ensureTestDistDir(path.join(dir, "dist"));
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
  assert.equal(await js(`!!${home}?.querySelector('[data-testid="home-account-hero"]')`), true, "home renders the GTM-02 account hero");
  assert.equal(await js(`!!${home}?.querySelector('[data-testid="home-readiness-strip"]')`), true, "home renders the GTM-02 readiness strip");
  await until(() => js(`${home}?.querySelectorAll("[data-capability-id]").length === 4`), "all 4 local capability badges render");

  const cards = await js(`[...${home}.querySelectorAll("[data-home-start]")].map((card) => ({
    id: card.dataset.homeStart, title: card.querySelector("h3")?.textContent, action: card.querySelector("button")?.textContent.trim(),
  }))`);
  assert.deepEqual(cards.map((card) => card.id), ["files", "browser", "computer", "workflow"],
    "home slims starter cards to the 4 core local differentiators");
  assert.deepEqual(cards[0], { id: "files", title: "Workspace Files & Git", action: "Choose a local folder" });

  await js(`document.querySelector('.workspace-composer textarea').focus()`);
  await page.call("Input.insertText", { text: "/video" });
  for (const type of ["rawKeyDown", "keyUp"]) {
    await page.call("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
  }
  await until(() => js(`[...document.querySelectorAll("button")].some((b) => b.textContent.trim() === "Add images" && b.checkVisibility())`),
    "/video slash command opens the video studio in Preview");
  assert.ok(await js(`document.body.textContent.includes("Add images from this device to start a sequence.")`),
    "the studio starts empty for a chat that has no sequence yet");
  await until(() => js(`!${home}`), "With the tool area open the center column leaves the home for the chat view");
  assert.deepEqual(errors, [], "the app must not throw");
});
