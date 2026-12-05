/**
 * 职责：为浏览器端到端测试提供隔离 CDP 页面连接、单实例池化 BrowserContext 租约与独立 Chromium 启停工具。
 * 边界与依赖：位于 tests/helpers 夹具层，池化模式下对接 scripts/lib/chromium-pool.mjs 本地代理，直跑或特殊参数下回退独立 Chromium 进程。
 * 核心不变量：每个测试独占隔离 BrowserContext 或独立 user-data-dir；stop() 幂等并释放全部页面 WebSocket 与上下文/子进程树。
 */
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { readdir, readFile, rm } from "node:fs/promises";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { cleanupResources } from "./cleanup.mjs";
import { descendantProcesses, processStates } from "../../bench/lib/processes.mjs";
import { chromiumCredentialIsolation } from "../../scripts/lib/chromium-isolation.mjs";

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

async function connectCdpSocket(endpoint, sockets) {
  const socket = new WebSocket(endpoint);
  sockets.push(socket);
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => finish(new Error("Chromium connection timed out")), 10_000);
    const opened = () => finish();
    const failed = () => finish(new Error("Chromium connection did not open"));
    function finish(error) {
      clearTimeout(timer);
      socket.removeEventListener("open", opened);
      socket.removeEventListener("error", failed);
      socket.removeEventListener("close", failed);
      if (error) reject(error); else resolve();
    }
    socket.addEventListener("open", opened);
    socket.addEventListener("error", failed);
    socket.addEventListener("close", failed);
  });
  let next = 0;
  let closed = false;
  const pending = new Map();
  const listeners = new Map();

  function failAllPending(makeError) {
    const inflight = [...pending.values()];
    pending.clear();
    for (const entry of inflight) {
      clearTimeout(entry.timer);
      entry.reject(makeError(entry.method));
    }
  }

  function handleDisconnect() {
    if (closed) return;
    closed = true;
    failAllPending((method) => Object.assign(new Error(`Chromium ${method} connection closed`), { code: "CDP_CONNECTION_CLOSED" }));
  }

  socket.addEventListener("message", ({ data }) => {
    const message = JSON.parse(data);
    if (message.method === "Inspector.targetCrashed") {
      failAllPending((method) => Object.assign(new Error(`Chromium target crashed during ${method}`), { code: "CDP_TARGET_CRASHED" }));
    }
    if (message.method) {
      const handlers = listeners.get(message.method);
      if (handlers) {
        for (const handler of [...handlers]) handler(message.params);
      }
    }
    if (message.id !== undefined) {
      const entry = pending.get(message.id);
      if (!entry) return;
      pending.delete(message.id);
      clearTimeout(entry.timer);
      if (message.error) entry.reject(new Error(message.error.message));
      else entry.resolve(message.result);
    }
  });
  socket.addEventListener("close", handleDisconnect, { once: true });
  socket.addEventListener("error", handleDisconnect, { once: true });

  function call(method, params = {}) {
    if (closed || socket.readyState !== WebSocket.OPEN) {
      return Promise.reject(Object.assign(new Error(`Chromium ${method} connection closed`), { code: "CDP_CONNECTION_CLOSED" }));
    }
    const id = ++next;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        if (!pending.delete(id)) return;
        reject(new Error(`Chromium ${method} timed out`));
      }, 10_000);
      pending.set(id, { method, timer, resolve, reject });
      try { socket.send(JSON.stringify({ id, method, params })); }
      catch (error) {
        if (pending.delete(id)) {
          clearTimeout(timer);
          reject(error);
        }
      }
    });
  }
  async function evaluate(expression) {
    const result = await call("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (result.exceptionDetails) throw new Error(result.result.description ?? result.exceptionDetails.text);
    return result.result.value;
  }
  function on(method, handler) {
    let handlers = listeners.get(method);
    if (!handlers) {
      handlers = new Set();
      listeners.set(method, handlers);
    }
    handlers.add(handler);
    return () => {
      handlers.delete(handler);
      if (handlers.size === 0) listeners.delete(method);
    };
  }
  return { evaluate, call, on };
}

async function poolRequest(brokerUrl, token, route, body) {
  const res = await fetch(`${brokerUrl}${route}`, {
    method: "POST",
    headers: { "content-type": "application/json", "x-pool-token": token },
    body: JSON.stringify(body ?? {}),
  });
  const payload = await res.json().catch(() => ({}));
  if (!res.ok) {
    const err = new Error(payload.error ?? `Chromium pool ${route} failed with HTTP ${res.status}`);
    if (payload.code) err.code = payload.code;
    throw err;
  }
  return payload;
}

async function startPooledTestChromium(brokerUrl, token) {
  const lease = await poolRequest(brokerUrl, token, "/acquire");
  const sockets = [];
  let stopping;
  function stop() {
    if (stopping) return stopping;
    stopping = (async () => {
      for (const socket of sockets) {
        try { socket.close(); } catch { /* closing */ }
      }
      await poolRequest(brokerUrl, token, "/release", { leaseId: lease.leaseId });
      return { code: 0, signal: null };
    })();
    return stopping;
  }
  async function open(url) {
    const target = await poolRequest(brokerUrl, token, "/open", { leaseId: lease.leaseId, url });
    const page = await connectCdpSocket(target.webSocketDebuggerUrl, sockets);
    await page.call("Emulation.setFocusEmulationEnabled", { enabled: true });
    return page;
  }
  return { open, stop, browserContextId: lease.browserContextId, leaseId: lease.leaseId };
}

export async function startIsolatedTestChromium(binary, profile, extraArgs = []) {
  // The profile belongs to this caller. A previous clean exit leaves its old endpoint behind.
  await rm(path.join(profile, "DevToolsActivePort"), { force: true });
  const child = spawn(binary, [
    "--headless=new", "--remote-debugging-port=0", "--remote-debugging-address=127.0.0.1", "--window-size=1440,940",
    `--user-data-dir=${profile}`, "--disable-background-networking", "--disable-component-update", "--disable-updater-scheduler",
    "--disable-extensions", "--disable-sync", "--no-first-run", "--no-default-browser-check",
    ...chromiumCredentialIsolation, ...extraArgs, "about:blank",
  ], { stdio: "ignore" });
  const closed = new Promise((resolve) => child.once("close", (code, signal) => resolve({ code, signal })));
  const sockets = [];
  let spawnError;
  child.once("error", (err) => { spawnError = err; });
  let control, stopping;
  function stop() {
    if (stopping) return stopping;
    stopping = (async () => {
      let shutdownError = null, closeRequested = false;
      const owned = new Map();
      const forced = [];
      const killErrors = [];
      function runningOwned() {
        const pids = [...owned.keys()].filter((pid) => pid !== child.pid);
        if (child.pid && child.exitCode === null && child.signalCode === null) pids.push(child.pid);
        if (process.platform === "win32") {
          // Windows has no POSIX zombies; retain its existing OS liveness check.
          return pids.filter((pid) => {
            try { process.kill(pid, 0); return true; }
            catch (error) { if (error.code === "ESRCH") return false; throw error; }
          }).map((pid) => ({ pid, state: "running" }));
        }
        return processStates(pids).filter((p) => !p.state.startsWith("Z") &&
          // Node owns/reaps the main child. Other PIDs can be reused after their process exits;
          // compare start identity, not parent PID (live children may have been reparented).
          (p.pid === child.pid || owned.get(p.pid)?.startedAt === p.startedAt));
      }
      function force(p) {
        let sent = true;
        if (p.pid === child.pid) sent = child.kill("SIGKILL");
        else process.kill(p.pid, "SIGKILL");
        if (sent) forced.push({ pid: p.pid, type: owned.get(p.pid)?.type ?? "browser", state: p.state });
      }
      const kill = setTimeout(() => {
        try {
          // A delayed JS exit callback is not proof that an OS process is still running.
          for (const p of runningOwned()) {
            try { force(p); }
            catch (error) { if (error.code !== "ESRCH") killErrors.push(error); }
          }
        } catch (error) {
          killErrors.push(error);
          // A process-table failure is a cleanup failure, never evidence of graceful exit.
          // The unreaped main child is still ours; do not signal unverified descendant PIDs.
          if (child.pid && child.exitCode === null && child.signalCode === null) {
            try { force({ pid: child.pid, state: "unknown" }); }
            catch (killError) { killErrors.push(killError); }
          }
        }
      }, 5000);
      try {
        if (child.pid && child.exitCode === null && child.signalCode === null) {
          try {
            if (process.platform !== "win32") {
              // Read our actual process tree even if Chromium's CDP thread is unresponsive.
              owned.set(child.pid, { type: "browser" });
              for (const p of descendantProcesses(child.pid)) {
                // Chrome's execution subprocesses carry --type. Installation-wide helpers such
                // as GoogleUpdater can also descend from Chrome; they do not belong to this profile.
                const type = p.command.match(/(?:^|\s)--type=(\S+)/)?.[1];
                if (type) owned.set(p.pid, { type });
              }
              for (const p of processStates([...owned.keys()])) owned.get(p.pid).startedAt = p.startedAt;
            } else if (control) {
              const info = (await control.call("SystemInfo.getProcessInfo")).processInfo;
              for (const { id, type } of info) owned.set(id, { type });
            }
            if (control) {
              // Chrome coordinates renderer/network/cache shutdown before its main process exits.
              closeRequested = true;
              await control.call("Browser.close");
            } else child.kill("SIGTERM");
          } catch (error) {
            shutdownError = error;
            // Browser.close may close its socket before its reply reaches us. The process
            // exit below is authoritative; a rejected command still remains an error.
            if (error.code !== "CDP_CONNECTION_CLOSED") child.kill("SIGTERM");
          }
        }
        // Release our debugger connections after requesting browser shutdown; Chrome may
        // still be finishing those sessions while its subprocesses are exiting.
        for (const socket of sockets) socket.close();
        const result = await closed;
        const deadline = Date.now() + 5000;
        while (runningOwned().length) {
          assert.ok(Date.now() < deadline, "Chromium child processes must stop before the isolated profile is removed");
          await delay(20);
        }
        if (killErrors.length) throw new AggregateError(killErrors, "Chromium child processes could not be stopped");
        assert.equal(forced.length, 0, `Chromium required a forced shutdown: ${JSON.stringify({ processes: forced, exit: result })}`);
        assert.ok(result.code === 0 && result.signal === null, `Chromium exited abnormally: ${JSON.stringify(result)}`);
        if (shutdownError && !(closeRequested && shutdownError.code === "CDP_CONNECTION_CLOSED")) throw new Error("Chromium rejected graceful shutdown", { cause: shutdownError });
        return result;
      } finally {
        clearTimeout(kill);
        for (const socket of sockets) socket.close();
      }
    })();
    return stopping;
  }
  try {
    const file = path.join(profile, "DevToolsActivePort"), deadline = Date.now() + 10_000;
    let port, browserPath;
    while (!spawnError && child.exitCode === null && child.signalCode === null && Date.now() < deadline) {
      let content;
      try { content = await readFile(file, "utf8"); }
      catch (error) { if (error.code !== "ENOENT") throw error; }
      // File creation is not publication: Chrome can still be writing the two endpoint lines.
      const lines = content?.trim().split(/\r?\n/) ?? [];
      const candidatePort = Number(lines[0]);
      if (lines.length === 2 && /^\d+$/.test(lines[0]) && Number.isInteger(candidatePort) &&
        candidatePort > 0 && candidatePort <= 65535 &&
        /^\/devtools\/browser\/[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(lines[1])) {
        port = candidatePort;
        browserPath = lines[1];
        break;
      }
      await delay(30);
    }
    if (spawnError) throw spawnError;
    assert.ok(child.exitCode === null && child.signalCode === null,
      `The isolated Chromium exited before its debugging endpoint was ready: ${JSON.stringify({ code: child.exitCode, signal: child.signalCode })}`);
    assert.ok(port && browserPath, "The isolated Chromium must publish a valid debugging port and browser path within 10 seconds");
    control = await connectCdpSocket(`ws://127.0.0.1:${port}${browserPath}`, sockets);
    async function open(url) {
      const target = await (await fetch(`http://127.0.0.1:${port}/json/new?${encodeURIComponent(url)}`, { method: "PUT" })).json();
      return connectCdpSocket(target.webSocketDebuggerUrl, sockets);
    }
    return { open, stop };
  } catch (err) {
    await cleanupResources([stop], err);
  }
}

export async function startTestChromium(binary, profile, extraArgs = [], options = {}) {
  const brokerUrl = process.env.NOEXP_TEST_CHROMIUM_BROKER?.trim();
  const token = process.env.NOEXP_TEST_CHROMIUM_TOKEN?.trim();
  const poolBinary = process.env.NOEXP_TEST_CHROMIUM_POOL_BIN?.trim();
  if (!options.isolated && extraArgs.length === 0 && brokerUrl && token && poolBinary === binary) {
    return startPooledTestChromium(brokerUrl, token);
  }
  return startIsolatedTestChromium(binary, profile, extraArgs);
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
    const flowExiting = [...document.querySelectorAll('.ease-apple-in[inert]')].some((n) =>
      n.parentElement?.contains(el) && !!(n.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING));
    if (flowExiting) return null;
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
 * Owns Fetch callbacks through their real protocol completion and reports every callback failure.
 * Call stop() before reusing the page; all callers share the same completed cleanup.
 */
export async function interceptFetch(page, patterns, handle) {
  const pending = new Set();
  const failures = [];
  let stopping;
  const check = () => {
    if (failures.length) throw new AggregateError(failures, "Chromium Fetch callbacks failed");
  };
  const off = page.on("Fetch.requestPaused", (event) => {
    const task = Promise.resolve().then(() => handle(event));
    pending.add(task);
    void task.then(() => pending.delete(task), (error) => {
      pending.delete(task);
      failures.push(error);
    });
  });
  try {
    await page.call("Fetch.enable", { patterns });
  } catch (error) {
    off();
    await cleanupResources([() => Promise.allSettled([...pending]), check], error);
  }
  function stop() {
    if (stopping) return stopping;
    off();
    stopping = (async () => {
      await Promise.allSettled([...pending]);
      await cleanupResources([() => page.call("Fetch.disable"), check]);
    })();
    return stopping;
  }
  return { check, stop };
}

/**
 * Holds the page's next `/api/command` request for `cmd` in Chromium's network stack. The real server
 * answers it only after `release()`, which resolves once that real response has reached the page.
 */
export async function holdCommand(page, cmd) {
  let held = null;
  await page.call("Network.enable");
  const interception = await interceptFetch(page, [{ urlPattern: "*/api/command", requestStage: "Request" }], async ({ requestId, networkId, request }) => {
    if (!held && request.postData && JSON.parse(request.postData).cmd === cmd) {
      held = { requestId, networkId };
      return;
    }
    await page.call("Fetch.continueRequest", { requestId });
  });
  return {
    sent: () => until(() => { interception.check(); return held; }, `The ${cmd} command should be sent`),
    async release() {
      const arrived = new Promise((resolve) => {
        const stop = page.on("Network.loadingFinished", ({ requestId }) => {
          if (requestId === held.networkId) { stop(); resolve(); }
        });
      });
      await page.call("Fetch.continueRequest", { requestId: held.requestId });
      await interception.stop();
      await arrived;
      // Let the page parse the response and commit the render it causes.
      await page.evaluate("new Promise((r) => setTimeout(() => requestAnimationFrame(() => requestAnimationFrame(r)), 50))");
    },
  };
}
