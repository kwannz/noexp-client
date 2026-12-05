// 职责：为应用层验收建立真实服务、协议网关和独立浏览器。
// 边界与依赖：复用现有基准和 CDP 设施，全部数据位于独立临时目录。
// 核心不变量：被测应用保持生产构建；失败路径同样等待资源释放。
import assert from "node:assert/strict";
import { copyFile, mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { startGroup } from "../lib/group.mjs";
import { credentialFileState } from "../lib/credential-file.mjs";
import { serverBinary } from "../../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickElement, pressKey, startIsolatedTestChromium, until } from "../../tests/helpers/chromium.mjs";
import { cleanupResources } from "../../tests/helpers/cleanup.mjs";
import { waitForDocument } from "../../tests/helpers/navigation.mjs";

export { clickElement, pressKey, until, waitForDocument };
export const repo = path.resolve(import.meta.dirname, "../..");
export const output = path.join(repo, "bench/results/app-eval");
export const composer = ".workspace-composer textarea";
export const percentile = (values, p) => {
  assert.ok(values.length, "a percentile requires measured samples");
  return [...values].sort((a, b) => a - b)[Math.min(values.length - 1, Math.ceil(values.length * p) - 1)];
};

export async function withApp(name, run, options = {}) {
  await mkdir(output, { recursive: true });
  const executable = chromiumExecutable();
  assert.ok(executable, "Install an isolated Chromium executable to run application acceptance");
  const binary = serverBinary().path;
  const tmpRoot = await mkdtemp(path.join(os.tmpdir(), "noexp-app-eval-"));
  let group, browser, page, faults;
  const loading = new Map();
  const started = performance.now();
  let result, failure;
  try {
    group = await startGroup({ tmpRoot, binary, distDir: process.env.NOEXP_TEST_DIST_DIR ?? path.join(repo, "dist") }, name, options);
    const serverReadyMs = performance.now() - started;
    browser = await startIsolatedTestChromium(executable, path.join(tmpRoot, "chromium"));
    page = await browser.open("about:blank");
    await page.call("Runtime.enable");
    await page.call("Page.enable");
    await page.call("Network.enable");
    page.on("Network.requestWillBeSent", ({ requestId, request, type }) => loading.set(requestId, { path: new URL(request.url).pathname, type }));
    page.on("Network.loadingFinished", ({ requestId }) => loading.delete(requestId));
    page.on("Network.loadingFailed", ({ requestId }) => loading.delete(requestId));
    faults = { exceptions: [], console: [], staticResponses: [] };
    await page.call("Runtime.addBinding", { name: "appEvalWindowError" });
    page.on("Runtime.bindingCalled", ({ name, payload }) => { if (name === "appEvalWindowError") faults.exceptions.push(payload); });
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: `
      window.addEventListener('error', e => appEvalWindowError(e.message || 'window error'));
      window.addEventListener('unhandledrejection', e => appEvalWindowError(String(e.reason)));
    ` });
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => faults.exceptions.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
    page.on("Runtime.consoleAPICalled", (event) => {
      if (event.type === "error") faults.console.push(event.args.map((arg) => arg.value ?? arg.description).join(" "));
    });
    page.on("Network.responseReceived", ({ type, response }) => {
      if (["Script", "Stylesheet", "Font", "Image"].includes(type) && response.status >= 400) faults.staticResponses.push({ url: response.url, status: response.status });
    });
    const app = { ...group, page, browser, tmpRoot, serverReadyMs, faults };
    result = await run(app);
    assert.deepEqual(faults, { exceptions: [], console: [], staticResponses: [] }, "browser runtime and static resources must be clean");
    assert.deepEqual(credentialFileState(group.dataDir), { regularFile: true, mode: "0600" });
  } catch (error) {
    failure = error;
    await mkdir(output, { recursive: true });
    let documentState;
    try { documentState = await page?.evaluate("({url:location.pathname,ready:document.readyState,fonts:document.fonts.status,fontFaces:[...document.fonts].map(f=>({family:f.family,status:f.status})),text:document.body.innerText.slice(0,2000)})"); }
    catch (observationError) { documentState = { error: String(observationError) }; }
    await writeFile(path.join(output, `${name}-failure.json`), JSON.stringify({ message: String(error), faults, loading: [...loading.values()], documentState }, null, 2));
    if (group) await copyFile(group.server.outputLogPath, path.join(output, `${name}-server.log`));
  }
  await cleanupResources([
    () => browser?.stop(),
    () => group?.stop(),
    () => rm(tmpRoot, { recursive: true, force: true }),
  ], failure);
  return result;
}

export async function navigate(app, locale = "en", route = "/", viewport = { width: 1440, height: 900 }) {
  const { page } = app;
  process.stdout.write(`[app-eval navigate] ${locale} ${viewport.width} ${route} begin\n`);
  await page.call("Emulation.setDeviceMetricsOverride", { ...viewport, deviceScaleFactor: 1, mobile: false });
  const { identifier } = await page.call("Page.addScriptToEvaluateOnNewDocument", { source: `localStorage.setItem("noexp-locale", ${JSON.stringify(locale)})` });
  try { await waitForDocument(page, () => page.call("Page.navigate", { url: app.server.baseUrl + route })); }
  finally { await page.call("Page.removeScriptToEvaluateOnNewDocument", { identifier }); }
  const readySelector = route === "/" ? composer : '[data-testid=entity-view]';
  process.stdout.write(`[app-eval navigate] ${route} document loaded\n`);
  await until(() => page.evaluate(`!!document.querySelector(${JSON.stringify(readySelector)})`), `real ${route === "/" ? "composer" : "entity page"} ready`, 15000);
  process.stdout.write(`[app-eval navigate] ${route} view ready\n`);
  await page.evaluate("document.fonts.ready.then(() => true)");
}

export async function typeText(page, selector, text) {
  await page.evaluate(`document.querySelector(${JSON.stringify(selector)}).focus()`);
  await page.call("Input.insertText", { text });
}

export async function screenshot(page, name) {
  const dir = path.join(output, "screenshots");
  await mkdir(dir, { recursive: true });
  const { data } = await page.call("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  const file = path.join(dir, `${name}.png`);
  await writeFile(file, Buffer.from(data, "base64"));
  return path.relative(output, file);
}
