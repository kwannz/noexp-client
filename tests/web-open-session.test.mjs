import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { build } from "vite";
import { startServer } from "../bench/lib/server.mjs";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";

async function until(read, message, ms = 10_000) {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    const value = await read();
    if (value) return value;
    await delay(50);
  }
  assert.fail(message);
}

// AUTH-OPEN-01 (ADR-011): opening the Web shell needs no link, code or unlock step.
test("[AUTH-OPEN-01] opening the Web shell address goes straight into the app without an unlock screen", { timeout: 120_000 }, async (t) => {
  const chromium = chromiumExecutable();
  if (!chromium) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-open-session-"));
  let server, browser;
  let bodyError;
  try {
    // Explicit real Vite production build smoke check (keeps vite.config.ts & buildIdentity verified).
    const distDir = path.join(dir, "dist");
    await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
    assert.ok(existsSync(path.join(distDir, "index.html")), "real Vite production build must emit index.html");
    assert.ok(existsSync(path.join(distDir, "build-id.txt")), "real Vite production build must emit build-id.txt");
    server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata") });
    browser = await startTestChromium(chromium, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    await page.call("Page.navigate", { url: server.baseUrl });

    const state = await until(() => page.evaluate(`(() => {
      if (document.querySelector('[data-testid=web-unlock-screen]')) return 'unlock-screen';
      const ready = [...document.querySelectorAll('button')].some((b) => /New Chat/i.test(b.textContent));
      return ready ? 'app' : null;
    })()`), "the shell must render either the app or an unlock screen");
    assert.equal(state, "app", "opening the address must not ask for an access code");
    assert.equal(await page.evaluate("document.querySelector('[data-testid=lan-mode-notice]') === null"), true,
      "a loopback-only server must not show the LAN notice");
    assert.equal(await page.evaluate("fetch('/api/auth/session').then(r => r.status)"), 200);
    const sent = await page.evaluate(`(async () => {
      const { csrfToken } = await (await fetch('/api/auth/session')).json();
      const r = await fetch('/api/command', { method: 'POST', headers: { 'content-type': 'application/json', 'x-noexp-csrf': csrfToken }, body: JSON.stringify({ cmd: 'list_conversations', args: { query: null } }) });
      return r.status;
    })()`);
    assert.equal(sent, 200, "the automatically issued session can run commands");
    const cross = await page.evaluate("fetch('/api/command', { method: 'POST', headers: { 'content-type': 'application/json' }, body: '{\"cmd\":\"list_conversations\"}' }).then(r => r.status)");
    assert.equal(cross, 403, "a command without the CSRF header is still rejected");
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => server?.stop(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});

// LAN-HARDEN-01: a shell started with --lan issues sessions to anyone on the network (ADR-011),
// so the app shows a standing notice, driven by the server's own report, that cannot be dismissed.
test("[LAN-HARDEN-01] a shell started with --lan shows a standing LAN notice in the app", { timeout: 120_000 }, async (t) => {
  const chromium = chromiumExecutable();
  if (!chromium) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-lan-notice-"));
  let server, browser;
  let bodyError;
  try {
    const distDir = await ensureTestDistDir(path.join(dir, "dist"));
    server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), extraArgs: ["--lan"] });
    browser = await startTestChromium(chromium, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","zh-CN")' });
    await page.call("Page.navigate", { url: server.baseUrl });
    const notice = await until(() => page.evaluate(`(() => {
      const el = document.querySelector('[data-testid=lan-mode-notice]');
      return el ? { text: el.textContent, buttons: el.querySelectorAll('button').length } : null;
    })()`), "a shell started with --lan must show the LAN notice");
    assert.match(notice.text, /局域网/, "the notice follows the selected language");
    assert.equal(notice.buttons, 0, "the notice has no control that dismisses it");
    await page.evaluate("window.__beforeReload = true");
    await page.call("Page.reload");
    await until(() => page.evaluate("!window.__beforeReload && document.querySelector('[data-testid=lan-mode-notice]') !== null"),
      "the notice is shown again after a reload");
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => server?.stop(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});
