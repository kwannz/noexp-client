import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { existsSync } from "node:fs";
import { readdir, readFile } from "node:fs/promises";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";

export function chromiumExecutable() {
  const explicit = process.env.NOEXP_TEST_CHROMIUM_BIN;
  if (explicit) {
    assert.ok(path.isAbsolute(explicit) && existsSync(explicit), "NOEXP_TEST_CHROMIUM_BIN must be a Chromium executable");
    return explicit;
  }
  const windows = [process.env.ProgramFiles, process.env["ProgramFiles(x86)"]].filter(Boolean);
  return [
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/usr/bin/chromium", "/usr/bin/chromium-browser", "/usr/bin/google-chrome",
    ...windows.map((dir) => path.join(dir, "Google", "Chrome", "Application", "chrome.exe")),
  ].find(existsSync);
}

export async function startTestChromium(binary, profile, extraArgs = []) {
  const process = spawn(binary, [
    "--headless=new", "--remote-debugging-port=0", "--remote-debugging-address=127.0.0.1", "--window-size=1440,940",
    `--user-data-dir=${profile}`, "--disable-background-networking", "--disable-component-update",
    "--disable-extensions", "--disable-sync", "--no-first-run", "--no-default-browser-check", ...extraArgs, "about:blank",
  ], { stdio: "ignore" });
  const closed = new Promise((resolve) => process.once("close", resolve));
  const sockets = [];
  let spawnError;
  process.once("error", (err) => { spawnError = err; });
  async function stop() {
    for (const socket of sockets) socket.close();
    if (process.exitCode === null && process.signalCode === null) process.kill("SIGTERM");
    const kill = setTimeout(() => process.kill("SIGKILL"), 2500);
    await closed;
    clearTimeout(kill);
  }
  try {
    const file = path.join(profile, "DevToolsActivePort"), deadline = Date.now() + 10_000;
    while (!existsSync(file) && !spawnError && process.exitCode === null && Date.now() < deadline) await delay(30);
    if (spawnError) throw spawnError;
    assert.ok(existsSync(file), "The isolated Chromium debugging endpoint must start");
    const port = Number((await readFile(file, "utf8")).split("\n")[0]);
    async function open(url) {
      const target = await (await fetch(`http://127.0.0.1:${port}/json/new?${encodeURIComponent(url)}`, { method: "PUT" })).json();
      const socket = new WebSocket(target.webSocketDebuggerUrl);
      sockets.push(socket);
      await once(socket, "open");
      let next = 0;
      function call(method, params = {}) {
        const id = ++next;
        return new Promise((resolve, reject) => {
          const timer = setTimeout(() => {
            socket.removeEventListener("message", receive);
            reject(new Error(`Chromium ${method} timed out`));
          }, 10_000);
          function receive({ data }) {
            const message = JSON.parse(data);
            if (message.id !== id) return;
            clearTimeout(timer);
            socket.removeEventListener("message", receive);
            if (message.error) reject(new Error(message.error.message));
            else resolve(message.result);
          }
          socket.addEventListener("message", receive);
          socket.send(JSON.stringify({ id, method, params }));
        });
      }
      async function evaluate(expression) {
        const result = await call("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
        if (result.exceptionDetails) throw new Error(result.result.description ?? result.exceptionDetails.text);
        return result.result.value;
      }
      function on(method, handler) {
        const receive = ({ data }) => {
          const message = JSON.parse(data);
          if (message.method === method) handler(message.params);
        };
        socket.addEventListener("message", receive);
        return () => socket.removeEventListener("message", receive);
      }
      return { evaluate, call, on };
    }
    return { open, stop };
  } catch (err) {
    await stop();
    throw err;
  }
}

/** Waits for the browser to finish writing download `name` into `dir` and returns its bytes. */
export async function downloadedFile(dir, name) {
  const target = path.join(dir, name);
  await until(async () => existsSync(target) && !(await readdir(dir)).some((f) => f.endsWith(".crdownload")),
    `${name} should be downloaded`);
  return readFile(target);
}

/** Polls `check` until it returns a truthy value, failing with `description` after `timeout` ms. */
export async function until(check, description, timeout = 15000) {
  const deadline = Date.now() + timeout;
  do {
    const result = await check();
    if (result) return result;
    await delay(50);
  } while (Date.now() < deadline);
  assert.fail(description);
}

// Resolves `find` (an expression yielding an element or null) to a stable, uncovered point and clicks it.
async function clickFound(page, find, description) {
  const point = await until(() => page.evaluate(`(async () => {
    const el = ${find};
    if (!el) return null;
    el.scrollIntoView({ block: "nearest" });
    const first = el.getBoundingClientRect();
    await new Promise(requestAnimationFrame);
    await new Promise(requestAnimationFrame);
    if (!el.isConnected) return null;
    const rect = el.getBoundingClientRect(), x = rect.left + rect.width / 2, y = rect.top + rect.height / 2;
    if (Math.abs(rect.x - first.x) + Math.abs(rect.y - first.y) > 0.2) return null;
    return el.contains(document.elementFromPoint(x, y)) ? { x, y } : null;
  })()`), description);
  await page.call("Input.dispatchMouseEvent", { type: "mouseMoved", ...point });
  await page.call("Input.dispatchMouseEvent", { type: "mousePressed", button: "left", clickCount: 1, ...point });
  await page.call("Input.dispatchMouseEvent", { type: "mouseReleased", button: "left", clickCount: 1, ...point });
}

/**
 * Clicks the visible, enabled button in `scope` whose text, first child text or aria-label is `label`,
 * with real mouse events at a point that is not covered and no longer moving.
 */
export function clickButton(page, scope, label) {
  return clickFound(page, `[...(document.querySelector(${JSON.stringify(scope)})?.querySelectorAll('button') ?? [])]
      .find((b) => b.checkVisibility({ opacityProperty: true, visibilityProperty: true }) && !b.disabled &&
        (b.textContent.trim() === ${JSON.stringify(label)} || b.firstElementChild?.textContent.trim() === ${JSON.stringify(label)} || b.getAttribute("aria-label") === ${JSON.stringify(label)}))`,
  `The ${label} action should be visible and reachable in ${scope}`);
}

/** Clicks the first visible element matching `selector` with real mouse events. */
export function clickElement(page, selector) {
  return clickFound(page, `[...document.querySelectorAll(${JSON.stringify(selector)})].find((el) => el.checkVisibility())`,
    `${selector} should be visible and reachable`);
}

/** Presses and releases one key through the real input pipeline. */
export async function pressKey(page, key, code, modifiers = 0) {
  for (const type of ["keyDown", "keyUp"]) {
    await page.call("Input.dispatchKeyEvent", { type, key, code, modifiers });
  }
}

/** The centre of the visible history entry titled `title`, or null while it is not shown. */
export function historyItemPoint(page, title) {
  return page.evaluate(`(async () => {
    const el = [...document.querySelectorAll('aside span')].find((s) => !s.childElementCount && s.textContent.trim() === ${JSON.stringify(title)} && s.checkVisibility());
    if (!el) return null;
    const first = el.getBoundingClientRect();
    await new Promise(requestAnimationFrame);
    await new Promise(requestAnimationFrame);
    const rect = el.getBoundingClientRect(), x = rect.left + rect.width / 2, y = rect.top + rect.height / 2;
    // A sidebar that is still sliding in would move the row away from the click.
    if (Math.abs(rect.x - first.x) + Math.abs(rect.y - first.y) > 0.2) return null;
    return el.contains(document.elementFromPoint(x, y)) ? { x, y } : null;
  })()`);
}

/** Selects a conversation from the history list with a real mouse click. */
export async function selectHistoryItem(page, title) {
  const point = await until(() => historyItemPoint(page, title), "The chat must be selectable in history: " + title);
  await page.call("Input.dispatchMouseEvent", { type: "mouseMoved", ...point });
  for (const type of ["mousePressed", "mouseReleased"]) {
    await page.call("Input.dispatchMouseEvent", { type, button: "left", clickCount: 1, ...point });
  }
}

/**
 * Holds the page's next `/api/command` request for `cmd` in Chromium's network stack. The real server
 * answers it only after `release()`, which resolves once that real response has reached the page.
 */
export async function holdCommand(page, cmd) {
  let held = null, failure = null;
  const off = page.on("Fetch.requestPaused", ({ requestId, networkId, request }) => {
    if (!held && request.postData && JSON.parse(request.postData).cmd === cmd) {
      held = { requestId, networkId };
      return;
    }
    page.call("Fetch.continueRequest", { requestId }).catch((err) => { failure ??= err; });
  });
  await page.call("Network.enable");
  await page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Request" }] });
  return {
    sent: () => until(() => { if (failure) throw failure; return held; }, `The ${cmd} command should be sent`),
    async release() {
      const arrived = new Promise((resolve) => {
        const stop = page.on("Network.loadingFinished", ({ requestId }) => {
          if (requestId === held.networkId) { stop(); resolve(); }
        });
      });
      await page.call("Fetch.continueRequest", { requestId: held.requestId });
      await page.call("Fetch.disable");
      off();
      if (failure) throw failure;
      await arrived;
      // Let the page parse the response and commit the render it causes.
      await page.evaluate("new Promise((r) => setTimeout(() => requestAnimationFrame(() => requestAnimationFrame(r)), 50))");
    },
  };
}
