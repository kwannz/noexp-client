// CREAO-13: an SVG artifact in Preview exports to a PNG made on this device, and `/image` asks the model
// for one. The command lookup runs as the real module in Node; the real Preview pane runs in an isolated
// headless Chromium with the real stylesheet, its export button is clicked with real mouse events, the
// browser saves the PNG into a temporary folder, and the saved file is decoded again to read its pixels.
import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { pathToFileURL } from "node:url";
import postcss from "postcss";
import tailwindcss from "tailwindcss";
import { build } from "vite";
import { chromiumExecutable, clickButton, downloadedFile, startTestChromium, until } from "./helpers/chromium.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const OUT_DIR = scratchDir("creao-svg-png");

test.after(async () => {
  await rm(OUT_DIR, { recursive: true, force: true });
});

test("[CREAO-13] /image on the caret's line runs the image draft command, and is unavailable without it", async () => {
  const { composerCommands, findDraftCommand } = await bundleAndImport(
    OUT_DIR, "src/features/chat/composerCommands.ts", "commands.mjs");
  let drafted = 0;
  const found = findDraftCommand("A red fox at dusk\n/image ", composerCommands({ onDraftImage: () => { drafted += 1; } }));
  assert.equal(found.command.name, "/image");
  assert.equal(found.command.description, "composer.commandImage");
  assert.equal(found.remainingDraft, "A red fox at dusk\n");
  found.command.run();
  assert.equal(drafted, 1);
  assert.equal(findDraftCommand("/image", composerCommands({})).command.run, undefined);
});

const ARTIFACTS = [
  // 320 × 180: the left half is opaque red, the right half is left transparent.
  { id: "half", title: "Red half", language: "svg",
    code: '<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180"><title>Red half</title><rect width="160" height="180" fill="#ff0000"/></svg>' },
  // No width or height: the viewBox gives the size, which is scaled down to 4096 on its longer side.
  { id: "wide", title: "Wide band", language: "svg",
    code: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16000 8000"><rect width="16000" height="8000" fill="#0000ff"/></svg>' },
  { id: "broken", title: "Not an SVG", language: "svg", code: "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect></svg>" },
  { id: "page", title: "A page", language: "html", code: "<p>Page</p>" },
];

const HARNESS = `
import React, { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { I18nProvider } from "@/core/i18n";
import { LiveStudioPane } from "@/features/preview/LiveStudioPane";

const artifacts = ${JSON.stringify(ARTIFACTS)};
function Harness() {
  const [shown, setShown] = useState(0);
  useEffect(() => { Object.assign(window, { show: setShown }); });
  return (
    <div id="pane" style={{ position: "relative", width: 900, height: 700 }}>
      <LiveStudioPane open visible widthPx={900} isDragging={false} isMaximized={false} resolvedTheme="light"
        artifact={artifacts[shown]} artifacts={artifacts} onErrorCountChange={() => {}} />
    </div>
  );
}
createRoot(document.getElementById("root")!).render(<I18nProvider><Harness /></I18nProvider>);
`;

async function buildPage(dir) {
  await mkdir(OUT_DIR, { recursive: true });
  const entry = path.join(OUT_DIR, "png-entry.tsx");
  await writeFile(entry, HARNESS);
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    define: { "process.env.NODE_ENV": JSON.stringify("production") },
    build: {
      outDir: dir,
      emptyOutDir: false,
      minify: false,
      lib: { entry, formats: ["iife"], name: "PngHarness", fileName: () => "png.js" },
      rollupOptions: { output: { inlineDynamicImports: true } },
    },
  });
  const source = await readFile(path.resolve("src/index.css"), "utf8");
  const css = await postcss([tailwindcss(path.resolve("tailwind.config.ts"))]).process(source, {
    from: path.resolve("src/index.css"),
  });
  await writeFile(path.join(dir, "png.css"), css.css);
  const html = path.join(dir, "png.html");
  await writeFile(
    html,
    `<!doctype html><html class="light" data-theme-preset="paper"><head><meta charset="utf-8"><link rel="stylesheet" href="png.css"></head>` +
      `<body><div id="root"></div><script src="png.js"></script></body></html>`,
  );
  return pathToFileURL(html).href;
}

/** Decodes the saved PNG in the page and returns its size and the RGBA at each of `points`. */
function decodePng(page, bytes, points) {
  return page.evaluate(`(async () => {
    const blob = await (await fetch("data:image/png;base64,${bytes.toString("base64")}")).blob();
    const bitmap = await createImageBitmap(blob);
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
    const ctx = canvas.getContext("2d");
    ctx.drawImage(bitmap, 0, 0);
    const pixels = ${JSON.stringify(points)}.map(([x, y]) => [...ctx.getImageData(x, y, 1, 1).data]);
    return { width: bitmap.width, height: bitmap.height, pixels };
  })()`);
}

const ALERTS = `[...document.querySelectorAll('#pane [role=alert]')].map((el) => el.textContent).join(' | ')`;
const HAS_EXPORT = `[...document.querySelectorAll('#pane button')].some((b) => b.getAttribute('aria-label') === 'Export PNG')`;

test("[CREAO-13] an SVG artifact exports a real PNG that keeps its transparency, is scaled to 4096 pixels per side, and an invalid SVG is refused", { timeout: 180_000 }, async (t) => {
  const chromium = chromiumExecutable();
  if (!chromium) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-svg-png-"));
  const downloads = path.join(dir, "downloads");
  await mkdir(downloads);
  let browser;
  let bodyError;
  try {
    const url = await buildPage(dir);
    browser = await startTestChromium(chromium, path.join(dir, "chromium"));
    const page = await browser.open(url);
    const errors = [];
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => {
      errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text);
    });
    await page.call("Runtime.enable");
    await page.call("Page.setDownloadBehavior", { behavior: "allow", downloadPath: downloads });
    await until(() => page.evaluate(HAS_EXPORT), "an SVG artifact offers Export PNG");

    await clickButton(page, "#pane", "Export PNG");
    const half = await decodePng(page, await downloadedFile(downloads, "Red-half.png"), [[40, 90], [280, 90]]);
    assert.equal(half.width, 320);
    assert.equal(half.height, 180);
    assert.deepEqual(half.pixels[0], [255, 0, 0, 255], "the drawn half is opaque red");
    assert.equal(half.pixels[1][3], 0, "the undrawn half stays transparent");
    assert.equal(await page.evaluate(ALERTS), "", "a successful export reports no error");

    await page.evaluate("window.show(1)");
    await clickButton(page, "#pane", "Export PNG");
    const wide = await decodePng(page, await downloadedFile(downloads, "Wide-band.png"), [[2048, 1024]]);
    assert.deepEqual([wide.width, wide.height], [4096, 2048], "the longer side is scaled to 4096 and the aspect kept");
    assert.deepEqual(wide.pixels[0], [0, 0, 255, 255]);

    await page.evaluate("window.show(2)");
    await clickButton(page, "#pane", "Export PNG");
    await until(async () => (await page.evaluate(ALERTS)).includes("PNG export failed"), "an invalid SVG is refused");
    assert.match(await page.evaluate(ALERTS), /not a valid SVG document/);
    // The refusal belongs to that artifact: another one starts clean.
    await page.evaluate("window.show(0)");
    await until(async () => (await page.evaluate(ALERTS)) === "", "the error is cleared for another artifact");

    await page.evaluate("window.show(3)");
    await until(async () => !(await page.evaluate(HAS_EXPORT)), "an HTML artifact has no PNG export");
    assert.deepEqual(errors, []);
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});
