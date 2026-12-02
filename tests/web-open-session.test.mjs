import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { build } from "vite";
import { startServer } from "../bench/lib/server.mjs";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";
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
  try {
    const distDir = path.join(dir, "dist");
    await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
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
    assert.equal(await page.evaluate("fetch('/api/auth/session').then(r => r.status)"), 200);
    const sent = await page.evaluate(`(async () => {
      const { csrfToken } = await (await fetch('/api/auth/session')).json();
      const r = await fetch('/api/command', { method: 'POST', headers: { 'content-type': 'application/json', 'x-noexp-csrf': csrfToken }, body: JSON.stringify({ cmd: 'list_conversations', args: { query: null } }) });
      return r.status;
    })()`);
    assert.equal(sent, 200, "the automatically issued session can run commands");
    const cross = await page.evaluate("fetch('/api/command', { method: 'POST', headers: { 'content-type': 'application/json' }, body: '{\"cmd\":\"list_conversations\"}' }).then(r => r.status)");
    assert.equal(cross, 403, "a command without the CSRF header is still rejected");
  } finally {
    await browser?.stop();
    await server?.stop();
    await rm(dir, { recursive: true, force: true });
  }
});
