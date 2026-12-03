// CREAO-10: on the LAN form, served over plain http and so not a secure context (no
// `crypto.randomUUID`), New Schedule opens the editor and a task file imports into a preview.
// Runs the built app in an isolated headless Chromium against a real `server` process (temporary
// data directory, real SQLite). The page is loaded as http://noexp-lan.test, a host Chromium
// resolves to loopback and the server accepts through NOEXP_ALLOWED_HOSTS, so the origin is not
// loopback and the browser treats it like a LAN address.
import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { build } from "vite";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, startTestChromium, until } from "./helpers/chromium.mjs";

const LAN_HOST = "noexp-lan.test";

test("[CREAO-10] New Schedule and task file import work on the plain-http LAN form", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-creao10-lan-"));
  let server, browser;
  t.after(() => cleanupResources([
    () => browser?.stop(),
    () => server?.stop(),
    // The browser and the server write into this folder until they stop (hooks run in order).
    () => rm(dir, { recursive: true, force: true }),
  ]));
  const distDir = path.join(dir, "dist");
  await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
  server = await startServer({
    binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), extraEnv: { NOEXP_ALLOWED_HOSTS: LAN_HOST },
  });
  browser = await startTestChromium(executable, path.join(dir, "chromium"), [
    `--host-resolver-rules=MAP ${LAN_HOST} 127.0.0.1`, "--no-proxy-server",
  ]);
  const page = await browser.open("about:blank");
  const errors = [];
  page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
  await page.call("Runtime.enable");
  await page.call("Page.enable");
  await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
  await page.call("Page.navigate", { url: `http://${LAN_HOST}:${server.port}/` });
  const js = (expression) => page.evaluate(expression);
  await until(() => js("document.readyState === 'complete'"), "The LAN page loads");
  assert.equal(await js("window.isSecureContext"), false, "The LAN origin is not a secure context");
  assert.equal(await js("typeof crypto.randomUUID"), "undefined");

  const DRAWER = '[role="dialog"]';
  const drawerText = () => js(`document.querySelector(${JSON.stringify(DRAWER)})?.textContent ?? ""`);
  await clickButton(page, "body", "Toggle Todos and Work Tasks");
  await clickButton(page, DRAWER, "Schedules");
  await until(async () => (await drawerText()).includes("New Schedule"), "The Schedules tab opens");

  await clickButton(page, DRAWER, "New Schedule");
  await until(() => js(`!!document.querySelector('${DRAWER} [role="switch"][aria-label="Run automatically on this schedule"]')`),
    "New Schedule opens the editor");
  await clickButton(page, DRAWER, "Cancel");

  const file = path.join(dir, "Nightly-notes.json");
  await writeFile(file, JSON.stringify({
    format: "noexp.schedule", version: 1,
    job: { name: "Nightly notes", prompt: "Review the release checklist.", skillId: null, roleId: null, model: null,
      timeoutSecs: null, trigger: { kind: "cron", expr: "0 9 * * 1-5" }, tags: ["release"] },
  }));
  const { root } = await page.call("DOM.getDocument", { depth: -1 });
  const { nodeId } = await page.call("DOM.querySelector", { nodeId: root.nodeId, selector: `${DRAWER} input[type="file"]` });
  assert.ok(nodeId, "The Schedules tab has a task file input");
  await page.call("DOM.setFileInputFiles", { nodeId, files: [file] });
  await until(async () => (await drawerText()).includes("Imported from a task file."), "The import opens as a preview");
  assert.ok(!(await drawerText()).includes("This is not a task file that can be imported"));
  assert.deepEqual(errors, []);
});
