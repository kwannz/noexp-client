import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { build } from "vite";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";

async function until(check, description, timeout = 15000) {
  const deadline = Date.now() + timeout;
  do {
    const result = await check();
    if (result) return result;
    await delay(50);
  } while (Date.now() < deadline);
  assert.fail(description);
}

// A full-page reload runs neither the typing-pause timer nor React's unmount cleanup, so the
// composer must hand its unsent text to the server while the page is being hidden.
test("[SIDE-01] a full-page reload right after typing keeps the parent and side unsent text", async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-side-reload-"));
  const gateway = await createGateway();
  let server, client, browser;
  try {
    const distDir = path.join(dir, "dist");
    await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
    server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port });
    client = await connect(server, gateway.baseUrl);
    const parent = await client.command("create_conversation", { title: "Reload drafts", activeModel: BENCH_MODEL });
    browser = await startTestChromium(executable, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    const wide = "main", side = 'section[aria-label="Side chat"]';
    const textIn = (scope) => page.evaluate(`document.querySelector(${JSON.stringify(scope + " textarea")})?.value ?? null`);
    const clickButton = async (scope, label) => {
      const point = await until(() => page.evaluate(`(() => {
        const el = [...(document.querySelector(${JSON.stringify(scope)})?.querySelectorAll("button") ?? [])]
          .find((b) => b.checkVisibility() && !b.disabled && (b.textContent.trim() === ${JSON.stringify(label)} || b.getAttribute("aria-label") === ${JSON.stringify(label)}));
        if (!el) return null;
        const rect = el.getBoundingClientRect();
        return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
      })()`), `The ${label} action should be visible in ${scope}`);
      for (const type of ["mousePressed", "mouseReleased"]) {
        await page.call("Input.dispatchMouseEvent", { type, button: "left", clickCount: 1, ...point });
      }
    };
    const type = async (scope, content) => {
      await until(() => page.evaluate(`(() => {
        const input = document.querySelector(${JSON.stringify(scope + " textarea")});
        if (!input?.checkVisibility()) return false; input.focus(); input.select(); return true;
      })()`), "The target composer must be visible");
      await page.call("Input.insertText", { text: content });
      assert.equal(await textIn(scope), content);
    };
    const ready = () => until(() => page.evaluate('[...document.querySelectorAll("main button")].some((b) => b.textContent.trim() === "Open a side chat" && !b.disabled)'), "The parent should load");
    await page.call("Page.navigate", { url: server.baseUrl + "/#token=" + encodeURIComponent(server.accessCode) });
    await ready();
    await clickButton(wide, "Open a side chat");
    const child = await until(async () => (await client.command("list_conversations", { query: null }))
      .find((c) => c.parentConversationId === parent.id), "Opening the side chat should create its persisted child");
    await until(() => page.evaluate(`document.querySelector(${JSON.stringify(side + " textarea")})?.checkVisibility()`), "The side composer should be visible");
    const stored = async (id) => (await client.command("get_conversation_tree", { conversationId: id })).draft.text;

    await type(side, "Side text typed just before reload");
    await type(wide, "Parent text typed just before reload");
    const typedAt = Date.now();
    await page.call("Page.reload", {});
    assert.ok(Date.now() - typedAt < 100, "The reload must start inside the typing pause");

    // The server has both texts before the reloaded page has read anything back.
    await until(async () => await stored(parent.id) === "Parent text typed just before reload"
      && await stored(child.id) === "Side text typed just before reload",
    "The unloading page must deliver both unsent drafts to the server", 5000);
    await ready();
    await until(async () => await textIn(wide) === "Parent text typed just before reload", "The parent composer must show its unsent text after reload");
    await clickButton(wide, "Open a side chat");
    await until(async () => await textIn(side) === "Side text typed just before reload", "The side composer must show its unsent text after reload");
  } finally {
    client?.close();
    await browser?.stop();
    await server?.stop();
    await gateway.close();
    await rm(dir, { recursive: true, force: true });
  }
});
