import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { build } from "vite";
import { startServer } from "../bench/lib/server.mjs";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";
import { buildServer } from "./helpers/server.mjs";

async function until(read, message, ms = 10_000) {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    const value = await read();
    if (value) return value;
    await delay(50);
  }
  assert.fail(message);
}

// UX-UNLOCK-01: the whole "Open (single-use token)" link printed by the server unlocks the page.
test("[UX-UNLOCK-01] pasting the printed one-time link into the unlock screen opens a session", { timeout: 120_000 }, async (t) => {
  const chromium = chromiumExecutable();
  if (!chromium) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-unlock-link-"));
  let server, browser;
  try {
    const distDir = path.join(dir, "dist");
    await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
    server = await startServer({ binary: await buildServer(), distDir, dataDir: path.join(dir, "appdata") });
    browser = await startTestChromium(chromium, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    await page.call("Page.navigate", { url: server.baseUrl });

    await until(() => page.evaluate("!!document.querySelector('[data-testid=web-unlock-screen]')"),
      "opening the shell without a token must show the unlock screen");
    await page.evaluate("document.getElementById('web-unlock-code-input').focus()");
    await page.call("Input.insertText", { text: `${server.baseUrl}/#token=${server.bootstrapToken}` });
    await page.evaluate(`[...document.querySelectorAll('[data-testid=web-unlock-screen] button')]
      .find((b) => b.textContent.trim() === 'Unlock session').click()`);

    const outcome = await until(() => page.evaluate(`(async () => {
      if (document.querySelector('[data-testid=web-unlock-screen]')) {
        const alert = document.querySelector('[data-testid=web-unlock-screen] [role=alert]');
        return alert ? 'error: ' + alert.textContent.trim() : null;
      }
      return 'unlocked';
    })()`), "the unlock screen must either close or report an error");
    assert.equal(outcome, "unlocked");
    assert.equal(await page.evaluate("fetch('/api/auth/session').then(r => r.status)"), 200);
    assert.ok(!(await page.evaluate("location.href")).includes(server.bootstrapToken), "the token must not stay in the address bar");
  } finally {
    await browser?.stop();
    await server?.stop();
    await rm(dir, { recursive: true, force: true });
  }
});
