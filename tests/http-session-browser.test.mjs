import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { startServer } from "../bench/lib/server.mjs";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";

test("[HTTP shell] two local ports keep independent browser sessions after login and logout", { timeout: 90_000 }, async (t) => {
  const chromium = chromiumExecutable();
  if (!chromium) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");

  const dir = await mkdtemp(path.join(tmpdir(), "noexp-session-ports-"));
  const servers = [];
  let browser;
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
      const body = JSON.stringify({ token: server.bootstrapToken });
      assert.equal(await evaluate(`fetch('/api/auth/exchange', { method: 'POST', headers: {'content-type':'application/json'}, body: ${JSON.stringify(body)} }).then(r => r.status)`), 200);
      return evaluate;
    };

    const session = "fetch('/api/auth/session').then(r => r.status)";
    const a = await signIn(servers[0]);
    assert.equal(await a(session), 200);
    const b = await signIn(servers[1]);
    assert.equal(await b(session), 200);
    assert.equal(await a(session), 200, "Logging into the second port must preserve the first browser session");
    const logout = `(async () => {
      const { csrfToken } = await (await fetch('/api/auth/session')).json();
      return (await fetch('/api/auth/logout', { method:'POST', headers:{'x-noexp-csrf':csrfToken} })).status;
    })()`;
    assert.equal(await a(logout), 200);
    assert.equal(await a(session), 401);
    assert.equal(await b(session), 200, "Logging out of the first port must preserve the other browser session");
  } finally {
    await browser?.stop();
    await Promise.all(servers.map((server) => server.stop()));
    await rm(dir, { recursive: true, force: true });
  }
});
