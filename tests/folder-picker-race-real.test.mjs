import assert from "node:assert/strict";
import { mkdir, mkdtemp, realpath, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { build } from "vite";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, startTestChromium, until } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";

const DIALOG = "[role=dialog][aria-label=Workspace]";

/**
 * Holds the page's `browse_local_directories` command number `skip + 1` at the browser until `release()`;
 * every other command passes. Opening the environment popover browses once for its recent folders,
 * so the picker's first browse is the second one.
 */
async function holdBrowse(page, skip) {
  let held = null, networkId = null, finished = false, seen = 0;
  page.on("Network.loadingFinished", (event) => { if (event.requestId === networkId) finished = true; });
  await page.call("Network.enable");
  page.on("Fetch.requestPaused", (event) => {
    if (!held && event.request.postData?.includes('"browse_local_directories"') && seen++ === skip) {
      held = event.requestId;
      networkId = event.networkId;
      return;
    }
    page.call("Fetch.continueRequest", { requestId: event.requestId }).catch(() => {});
  });
  await page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Request" }] });
  return {
    held: () => held,
    /** Lets the held command through and waits until its answer has reached the page. */
    release: async () => {
      await page.call("Fetch.continueRequest", { requestId: held });
      await until(() => finished, "the held listing must reach the page");
      await page.evaluate("new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)))");
    },
  };
}

async function withPicker(t, prefix, body) {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), prefix));
  let server, browser;
  let bodyError;
  try {
    const target = path.join(dir, "typed target");
    await mkdir(path.join(target, "only-in-target"), { recursive: true });
    // The picker's first browse lists the server's home folder, so it must exist and answer successfully.
    await mkdir(path.join(dir, "home", "only-in-home"), { recursive: true });
    const distDir = path.join(dir, "dist");
    await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
    server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"),
      extraEnv: { HOME: path.join(dir, "home"), NOEXP_WORKSPACE_DOCUMENTS_DIR: path.join(dir, "Documents") } });
    browser = await startTestChromium(executable, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    const click = async (selector, text = null) => {
      const point = await until(() => page.evaluate(`(() => {
        const el = [...document.querySelectorAll(${JSON.stringify(selector)})].find((node) => node.checkVisibility() && !node.disabled
          && (${JSON.stringify(text)} === null || node.textContent.includes(${JSON.stringify(text ?? "")})));
        if (!el) return null;
        el.scrollIntoView({ block: "nearest" });
        const rect = el.getBoundingClientRect(), x = rect.left + rect.width / 2, y = rect.top + rect.height / 2;
        return el.contains(document.elementFromPoint(x, y)) ? { x, y } : null;
      })()`), `${selector} ${text ?? ""} must be visible and reachable`);
      for (const type of ["mousePressed", "mouseReleased"]) {
        await page.call("Input.dispatchMouseEvent", { type, button: "left", clickCount: 1, ...point });
      }
    };
    const field = () => page.evaluate(`document.querySelector(${JSON.stringify(DIALOG + " input[aria-label='Folder path']")})?.value ?? null`);
    const listingShows = (name) => page.evaluate(`[...document.querySelectorAll(${JSON.stringify(DIALOG + " button")})].some((b) => b.checkVisibility() && b.textContent.trim() === ${JSON.stringify(name)})`);
    const loading = () => page.evaluate(`!!document.querySelector(${JSON.stringify(DIALOG + " [role=status]")})`);
    await page.call("Page.navigate", { url: server.baseUrl });
    await until(() => page.evaluate('document.querySelector("main textarea")?.checkVisibility() ?? false'), "the conversation must load");
    const hold = await holdBrowse(page, 1);
    await click("[data-testid=environment-switcher]");
    await click("[data-testid=environment-popover] button", "Open folder");
    await until(() => hold.held(), "the picker's first browse must be on the wire");
    // The user types a path while the first listing is still on its way.
    await until(() => page.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(DIALOG + " input[aria-label='Folder path']")}); if (!el?.checkVisibility()) return false; el.focus(); el.select(); return true; })()`), "the path field must be focusable");
    await page.call("Input.insertText", { text: target });
    assert.equal(await field(), target);
    await body({ page, hold, click, field, listingShows, loading, target, canonical: await realpath(target) });
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => server?.stop(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
}

test("[PICKER-RACE-01] a late first listing does not overwrite the path the user typed", { timeout: 180_000 }, (t) =>
  withPicker(t, "noexp-picker-typed-", async ({ hold, click, field, listingShows, loading, target, canonical }) => {
    await hold.release();
    await until(async () => !(await loading()), "the first listing must arrive");
    assert.equal(await field(), target, "the late answer for the initial folder must not replace the typed path");
    await click(`${DIALOG} button[type=submit]`, "Browse");
    await until(async () => (await field()) === canonical && (await listingShows("only-in-target")), "Browse opens the typed folder");
  }));

test("[PICKER-RACE-01] browsing while the first listing is in flight: the latest request wins", { timeout: 180_000 }, (t) =>
  withPicker(t, "noexp-picker-latest-", async ({ hold, click, field, listingShows, canonical }) => {
    await click(`${DIALOG} button[type=submit]`, "Browse");
    await until(async () => (await field()) === canonical && (await listingShows("only-in-target")), "the typed folder is listed while the first answer is held");
    await hold.release();
    assert.equal(await field(), canonical, "the stale first answer must not replace the field");
    assert.equal(await listingShows("only-in-target"), true, "the stale first answer must not replace the listing");
  }));
