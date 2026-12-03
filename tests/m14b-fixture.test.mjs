// M14B-FIXTURE-01: real sockets; no browser, tunnel or user profile is started by these tests.
import assert from "node:assert/strict";
import test from "node:test";
import { startBrowserFixture } from "../bench/lib/browser-fixture.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";

test("M14b fixture serves only fixed GET pages and records three overlapping requests", async () => {
  const release = Promise.withResolvers();
  const fixture = await startBrowserFixture({ publicOrigin: "https://fixture.invalid", port: 0, release: release.promise });
  let bodyError;
  try {
    const request = (route, options = {}) => fetch(fixture.localOrigin + route, {
      redirect: "error", signal: AbortSignal.timeout(3000), ...options,
    });
    assert.equal(await (await request("/__health")).text(), fixture.readyToken);
    assert.ok(fixture.sites.every((site) => site.hits.length === 0), "health must not count as a browser visit");
    for (const route of ["/etc/passwd", "/api/v1/command", "/page-S1?path=/etc/passwd"]) {
      assert.equal((await request(route)).status, 404);
    }
    assert.equal((await request("/page-S1", { method: "POST" })).status, 405);
    const responses = fixture.sites.map((site) => request(new URL(site.url).pathname));
    await Promise.all(fixture.sites.map((site) => site.arrival));
    release.resolve();
    const pages = await Promise.all(responses.map(async (response) => (await response).text()));
    for (const [index, site] of fixture.sites.entries()) {
      assert.equal(new URL(site.url).origin, "https://fixture.invalid");
      assert.match(pages[index], new RegExp("SITE_" + site.label + "_OK"));
      assert.equal(site.hits.length, 1);
    }
    const hits = fixture.sites.flatMap((site) => site.hits);
    assert.ok(Math.max(...hits.map((hit) => hit.tStart)) < Math.min(...hits.map((hit) => hit.tEnd)));
  } catch (error) { bodyError = error; }
  finally {
    release.resolve();
    await cleanupResources([() => fixture.close()], bodyError);
  }
  await assert.rejects(fetch(fixture.localOrigin, { signal: AbortSignal.timeout(1000) }));
});

test("M14b fixture closes a held request and can be closed twice", async () => {
  const release = Promise.withResolvers();
  const fixture = await startBrowserFixture({ publicOrigin: "https://fixture.invalid", port: 0, release: release.promise });
  try {
    const pending = assert.rejects(fetch(fixture.localOrigin + "/page-S1", { signal: AbortSignal.timeout(3000) }));
    await fixture.sites[0].arrival;
    await fixture.close();
    await fixture.close();
    await pending;
  } finally { release.resolve(); await fixture.close(); }
});

test("M14b fixture rejects non-HTTPS, credential-bearing and non-origin navigation configuration", async () => {
  for (const publicOrigin of ["http://fixture.invalid", "https://user:password@fixture.invalid", "https://fixture.invalid/path", "https://fixture.invalid/?query=yes"]) {
    await assert.rejects(startBrowserFixture({ publicOrigin, port: 0, release: Promise.resolve() }), /HTTPS fixture origin/);
  }
});
