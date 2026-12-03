import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

async function waitFor(condition, description) {
  const deadline = Date.now() + 10000;
  while (!condition()) {
    assert.ok(Date.now() < deadline, description);
    await delay(15);
  }
}

test("[STALE-PAGE-01] a page whose build differs from the server's build shows the reload banner and stops its event stream", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-stale-page-"));
  const distDir = path.join(dir, "dist");
  const bundleDir = scratchDir("stale-page");
  let server;
  const stops = [];
  try {
    await mkdir(distDir);
    await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>noexp</title>");
    // The file `vite build` writes next to the bundle it produced.
    await writeFile(path.join(distDir, "build-id.txt"), "build-new\n");
    server = await startServer({
      binary: serverBinary().path, distDir, dataDir: path.join(dir, "data"),
      extraEnv: { NOEXP_TEST_MODE: "1", NOEXP_SECRET_BACKEND: "file" },
    });
    const mod = await bundleHarness(bundleDir, "stale-page", [
      `export { I18nProvider } from "@/core/i18n";`,
      `export { StaleBuildBanner } from "@/app/StaleBuildBanner";`,
      `export { createHttpShellClient, getStaleBuild } from "@/core/transport/httpShell";`,
    ]);
    const renderBanner = () => renderToStaticMarkup(
      React.createElement(mod.I18nProvider, null, React.createElement(mod.StaleBuildBanner)),
    );

    function connect(pageBuild) {
      let cookie = "";
      const streams = [];
      const client = mod.createHttpShellClient({
        baseUrl: server.baseUrl,
        useGlobalBus: true,
        pageBuild,
        async fetchImpl(input, init) {
          const headers = new Headers(init.headers);
          headers.set("origin", server.baseUrl);
          if (cookie) headers.set("cookie", cookie);
          const response = await fetch(input, { ...init, headers });
          const next = response.headers.get("set-cookie");
          if (next) cookie = next.split(";", 1)[0];
          if (response.ok && new URL(input).pathname === "/api/events") {
            streams.push(response.headers.get("x-noexp-build"));
          }
          return response;
        },
      });
      return { client, streams };
    }

    // A page from the build the server serves keeps its stream and shows no banner.
    const current = connect("build-new");
    stops.push(await current.client.listen("memory:remembered", () => {}));
    await waitFor(() => current.streams.length === 1, "The current page should open the event stream");
    assert.deepEqual(current.streams, ["build-new"], "The server reports the build of the bundle it serves");
    await delay(300);
    assert.equal(mod.getStaleBuild(), null);
    assert.equal(renderBanner(), "");

    // A page left open from the previous build learns of the upgrade when its stream connects.
    const stale = connect("build-old");
    stops.push(await stale.client.listen("memory:remembered", () => {}));
    await waitFor(() => mod.getStaleBuild() !== null, "A different server build should mark the page stale");
    assert.deepEqual(mod.getStaleBuild(), { pageBuild: "build-old", serverBuild: "build-new" });
    const html = renderBanner();
    assert.match(html, /role="alert"/);
    assert.match(html, /noexp was updated/);
    assert.match(html, /<button[^>]*>Reload<\/button>/);

    // The stale page does not keep reconnecting with an incompatible bundle.
    await delay(1000);
    assert.equal(stale.streams.length, 1);
  } finally {
    for (const stop of stops) stop();
    if (server?.isRunning()) await server.stop();
    await rm(dir, { recursive: true, force: true });
    await rm(bundleDir, { recursive: true, force: true });
  }
});
