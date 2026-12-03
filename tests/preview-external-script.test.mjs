import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { build } from "vite";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const outDir = scratchDir("preview-external-script");

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

// PREVIEW-CDN-01: an https library script is allowed by the real sandbox policy, and a script
// that fails to load is reported to the preview console instead of leaving a silent blank page.
test("[PREVIEW-CDN-01] the preview sandbox allows https scripts and reports one that fails to load", async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-preview-cdn-"));
  let server, browser;
  let bodyError;
  try {
    await build({
      configFile: false, logLevel: "silent", resolve: { alias: { "@": path.resolve("src") } },
      build: { outDir, emptyOutDir: true, ssr: true,
        rollupOptions: { input: path.resolve("src/core/markdown.ts"), output: { format: "es", entryFileNames: "markdown.mjs" } } },
    });
    const markdown = await import(`${path.join(outDir, "markdown.mjs")}?t=${Date.now()}`);
    // Port 9 (discard) on loopback is never served, so the browser reaches the network layer and fails.
    const missing = "https://127.0.0.1:9/noexp-missing-lib.js";
    const doc = markdown.buildArtifactSrcDoc("html",
      `<!doctype html><html><head><script src="${missing}"></script></head><body><canvas id="game"></canvas></body></html>`, "dark");

    const distDir = path.join(dir, "dist");
    await mkdir(distDir);
    await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>noexp</title>");
    server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata") });
    browser = await startTestChromium(executable, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");

    const messages = await page.evaluate(`(async () => {
      const received = [];
      const frame = document.createElement("iframe");
      frame.setAttribute("sandbox", "allow-scripts");
      const ready = new Promise((resolve) => window.addEventListener("message", (ev) => {
        if (ev.source !== frame.contentWindow) return;
        const data = ev.data || {};
        if (data.type === "noexp-preview-ready") resolve();
        if (data.__prismSandbox && data.type === "console") received.push(data.message);
      }));
      frame.src = ${JSON.stringify(`${server.baseUrl}/__preview_sandbox`)};
      document.body.appendChild(frame);
      await ready;
      frame.contentWindow.postMessage({ type: "noexp-preview-render", html: ${JSON.stringify(doc)} }, "*");
      const deadline = Date.now() + 5000;
      while (Date.now() < deadline && !received.some((m) => m.includes("noexp-missing-lib.js"))) {
        await new Promise((r) => setTimeout(r, 50));
      }
      return received;
    })()`);

    const aboutScript = messages.filter((m) => m.includes("noexp-missing-lib.js"));
    assert.ok(aboutScript.length > 0, `the preview console must name the script that failed; got ${JSON.stringify(messages)}`);
    assert.ok(aboutScript.every((m) => !/security policy/i.test(m)),
      `an https script must be allowed by the sandbox policy and fail only at load time; got ${JSON.stringify(aboutScript)}`);
    assert.ok(aboutScript.some((m) => /failed to load/i.test(m)), `expected a load failure report; got ${JSON.stringify(aboutScript)}`);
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
