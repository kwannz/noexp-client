import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { startServer } from "../bench/lib/server.mjs";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";

test("[HTTP shell] two local ports keep independent automatically issued sessions after logout", { timeout: 90_000 }, async (t) => {
  const chromium = chromiumExecutable();
  if (!chromium) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");

  const dir = await mkdtemp(path.join(tmpdir(), "noexp-session-ports-"));
  const servers = [];
  let browser;
  let bodyError;
  try {
    const distDir = path.join(dir, "dist");
    await mkdir(distDir);
    await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Browser session test</title>");
    const binary = serverBinary().path;
    for (const name of ["first", "second"]) {
      servers.push(await startServer({ binary, distDir, dataDir: path.join(dir, name) }));
    }

    browser = await startTestChromium(chromium, path.join(dir, "chromium"));
    const signIn = async (server) => {
      const { evaluate } = await browser.open(server.baseUrl);
      const readyBy = Date.now() + 5000;
      while (await evaluate("location.origin") !== server.baseUrl && Date.now() < readyBy) await delay(20);
      assert.equal(await evaluate("location.origin"), server.baseUrl);
      // ADR-011: the first session request issues the cookie; keep its CSRF token in the page.
      assert.equal(await evaluate("fetch('/api/auth/session').then(async (r) => { window.__csrf = (await r.json()).csrfToken; return r.status; })"), 200);
      return evaluate;
    };

    const command = `fetch('/api/command', { method: 'POST', headers: { 'content-type': 'application/json', 'x-noexp-csrf': window.__csrf },
      body: JSON.stringify({ cmd: 'list_conversations', args: { query: null } }) }).then(r => r.status)`;
    const a = await signIn(servers[0]);
    assert.equal(await a(command), 200);
    const b = await signIn(servers[1]);
    assert.equal(await b(command), 200);
    assert.equal(await a(command), 200, "Opening the second port must preserve the first browser session");
    const logout = `fetch('/api/auth/logout', { method:'POST', headers:{'x-noexp-csrf': window.__csrf} }).then(r => r.status)`;
    assert.equal(await a(logout), 200);
    assert.equal(await a(command), 401, "The logged-out session's cookie no longer authorizes commands");
    assert.equal(await b(command), 200, "Logging out of the first port must preserve the other browser session");
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      ...servers.map(server => () => server.stop()),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});
