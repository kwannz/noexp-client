/**
 * 职责：管理测试套件共享的单实例 Chromium 池与本地环回 CDP 租约代理（Broker），按测试分配隔离的 BrowserContext。
 * 边界与依赖：位于 scripts/lib 测试基础设施层，仅供 scripts/test-ts.mjs 与测试夹具调用，不进入产品代码。
 * 核心不变量：每个租约独占独立 BrowserContext；检测 Chromium 崩溃或假死并自动重启恢复；stop() 严格清理整棵子进程树确保退出后零孤儿 Chromium。
 */
import crypto from "node:crypto";
import http from "node:http";
import { spawn } from "node:child_process";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { descendantProcesses, processStates } from "../../bench/lib/processes.mjs";
import { chromiumCredentialIsolation } from "./chromium-isolation.mjs";

const DEFAULT_WIDTH = 1440;
const DEFAULT_HEIGHT = 940;
const STARTUP_TIMEOUT_MS = 15_000;
const CDP_CALL_TIMEOUT_MS = 10_000;
const SHUTDOWN_WATCHDOG_MS = 5_000;

async function openCdpSocket(endpoint, onClose) {
  const socket = new WebSocket(endpoint);
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => finish(new Error("Pooled Chromium WebSocket connection timed out")), CDP_CALL_TIMEOUT_MS);
    const opened = () => finish();
    const failed = () => finish(new Error("Pooled Chromium WebSocket connection failed"));
    function finish(err) {
      clearTimeout(timer);
      socket.removeEventListener("open", opened);
      socket.removeEventListener("error", failed);
      socket.removeEventListener("close", failed);
      if (err) reject(err); else resolve();
    }
    socket.addEventListener("open", opened);
    socket.addEventListener("error", failed);
    socket.addEventListener("close", failed);
  });
  let nextId = 0;
  let closed = false;
  const pending = new Map();

  function failAllPending() {
    if (closed) return;
    closed = true;
    const inflight = [...pending.values()];
    pending.clear();
    for (const entry of inflight) {
      clearTimeout(entry.timer);
      entry.reject(Object.assign(new Error(`Pooled Chromium ${entry.method} connection closed`), { code: "CDP_CONNECTION_CLOSED" }));
    }
    if (onClose) onClose();
  }

  socket.addEventListener("message", ({ data }) => {
    const msg = JSON.parse(data);
    if (msg.id === undefined) return;
    const entry = pending.get(msg.id);
    if (!entry) return;
    pending.delete(msg.id);
    clearTimeout(entry.timer);
    if (msg.error) entry.reject(new Error(msg.error.message));
    else entry.resolve(msg.result);
  });
  socket.addEventListener("close", failAllPending, { once: true });
  socket.addEventListener("error", failAllPending, { once: true });

  function call(method, params = {}, timeoutMs = CDP_CALL_TIMEOUT_MS) {
    if (closed || socket.readyState !== WebSocket.OPEN) {
      return Promise.reject(Object.assign(new Error(`Pooled Chromium ${method} connection closed`), { code: "CDP_CONNECTION_CLOSED" }));
    }
    const id = ++nextId;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        if (!pending.delete(id)) return;
        reject(new Error(`Pooled Chromium ${method} timed out`));
      }, timeoutMs);
      pending.set(id, { method, timer, resolve, reject });
      try {
        socket.send(JSON.stringify({ id, method, params }));
      } catch (err) {
        if (pending.delete(id)) {
          clearTimeout(timer);
          reject(err);
        }
      }
    });
  }
  return { socket, call, close: () => { try { socket.close(); } catch { /* closing */ } } };
}

function collectOwnedProcesses(child) {
  const owned = new Map();
  if (!child.pid) return owned;
  owned.set(child.pid, { type: "browser" });
  if (process.platform !== "win32") {
    for (const p of descendantProcesses(child.pid)) {
      const type = p.command.match(/(?:^|\s)--type=(\S+)/)?.[1];
      if (type) owned.set(p.pid, { type });
    }
    for (const p of processStates([...owned.keys()])) {
      if (owned.has(p.pid)) owned.get(p.pid).startedAt = p.startedAt;
    }
  }
  return owned;
}

function runningOwnedProcesses(child, owned) {
  const pids = [...owned.keys()].filter((pid) => pid !== child.pid);
  if (child.pid && child.exitCode === null && child.signalCode === null) pids.push(child.pid);
  if (!pids.length) return [];
  if (process.platform === "win32") {
    return pids.filter((pid) => {
      try { process.kill(pid, 0); return true; }
      catch (err) { if (err.code === "ESRCH") return false; throw err; }
    }).map((pid) => ({ pid, state: "running" }));
  }
  return processStates(pids).filter((p) => !p.state.startsWith("Z") &&
    (p.pid === child.pid || owned.get(p.pid)?.startedAt === p.startedAt));
}

async function launchBrowserInstance(binary, epoch) {
  const profile = await mkdtemp(path.join(tmpdir(), "noexp-chromium-pool-"));
  const child = spawn(binary, [
    "--headless=new", "--remote-debugging-port=0", "--remote-debugging-address=127.0.0.1",
    `--window-size=${DEFAULT_WIDTH},${DEFAULT_HEIGHT}`, `--user-data-dir=${profile}`,
    "--disable-background-networking", "--disable-component-update", "--disable-updater-scheduler",
    "--disable-background-timer-throttling", "--disable-backgrounding-occluded-windows",
    "--disable-renderer-backgrounding", "--disable-ipc-flooding-protection",
    "--disable-extensions", "--disable-sync", "--no-first-run", "--no-default-browser-check",
    ...chromiumCredentialIsolation, "about:blank",
  ], { stdio: "ignore" });
  const closed = new Promise((resolve) => child.once("close", (code, signal) => resolve({ code, signal })));
  let spawnError = null;
  child.once("error", (err) => { spawnError = err; });

  const instance = {
    epoch,
    binary,
    profile,
    child,
    port: 0,
    control: null,
    alive: false,
    stopping: null,
    ownedSnapshot: new Map(),
  };

  const markDead = () => { instance.alive = false; };
  child.once("exit", markDead);
  child.once("close", markDead);

  instance.stop = function stopInstance({ force = false } = {}) {
    if (instance.stopping) return instance.stopping;
    instance.alive = false;
    instance.stopping = (async () => {
      const owned = collectOwnedProcesses(child);
      for (const [pid, meta] of instance.ownedSnapshot.entries()) {
        if (!owned.has(pid)) owned.set(pid, meta);
      }
      const killWatchdog = setTimeout(() => {
        for (const p of runningOwnedProcesses(child, owned)) {
          try {
            if (p.pid === child.pid) child.kill("SIGKILL");
            else process.kill(p.pid, "SIGKILL");
          } catch (err) {
            if (err.code !== "ESRCH") process.stderr.write(`[chromium-pool] SIGKILL ${p.pid} failed: ${err.message}\n`);
          }
        }
      }, force ? 200 : SHUTDOWN_WATCHDOG_MS);
      killWatchdog.unref();
      try {
        if (child.pid && child.exitCode === null && child.signalCode === null) {
          if (!force && instance.control) {
            try { await instance.control.call("Browser.close", {}, 3000); }
            catch {
              try { child.kill("SIGTERM"); } catch { /* already exited */ }
            }
          } else {
            try { child.kill(force ? "SIGKILL" : "SIGTERM"); } catch { /* already exited */ }
          }
        }
        instance.control?.close();
        await Promise.race([closed, delay(SHUTDOWN_WATCHDOG_MS + 1500)]);
        // Final sweep to ensure zero orphan renderer/utility/GPU children survive.
        const deadline = Date.now() + 3000;
        while (Date.now() < deadline) {
          const remaining = runningOwnedProcesses(child, owned);
          if (remaining.length === 0) break;
          for (const p of remaining) {
            try {
              if (p.pid === child.pid) child.kill("SIGKILL");
              else process.kill(p.pid, "SIGKILL");
            } catch { /* ESRCH */ }
          }
          await delay(30);
        }
      } finally {
        clearTimeout(killWatchdog);
        instance.control?.close();
        await rm(profile, { recursive: true, force: true }).catch(() => {});
      }
    })();
    return instance.stopping;
  };

  try {
    const portFile = path.join(profile, "DevToolsActivePort");
    const deadline = Date.now() + STARTUP_TIMEOUT_MS;
    let port = 0;
    let browserPath = "";
    while (!spawnError && child.exitCode === null && child.signalCode === null && Date.now() < deadline) {
      let content = "";
      try { content = await readFile(portFile, "utf8"); }
      catch (err) { if (err.code !== "ENOENT") throw err; }
      const lines = content.trim().split(/\r?\n/);
      const candidatePort = Number(lines[0]);
      if (lines.length === 2 && /^\d+$/.test(lines[0]) && Number.isInteger(candidatePort) &&
        candidatePort > 0 && candidatePort <= 65535 &&
        /^\/devtools\/browser\/[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(lines[1])) {
        port = candidatePort;
        browserPath = lines[1];
        break;
      }
      await delay(25);
    }
    if (spawnError) throw spawnError;
    if (!port || !browserPath) {
      throw new Error(`Pooled Chromium failed to publish DevToolsActivePort within ${STARTUP_TIMEOUT_MS}ms`);
    }
    instance.port = port;
    instance.control = await openCdpSocket(`ws://127.0.0.1:${port}${browserPath}`, markDead);
    instance.alive = true;
    instance.ownedSnapshot = collectOwnedProcesses(child);
    return instance;
  } catch (err) {
    await instance.stop({ force: true });
    throw err;
  }
}

async function readJsonBody(req) {
  const chunks = [];
  for await (const chunk of req) chunks.push(chunk);
  if (!chunks.length) return {};
  return JSON.parse(Buffer.concat(chunks).toString("utf8"));
}

function sendJson(res, status, payload) {
  const body = JSON.stringify(payload);
  res.writeHead(status, { "content-type": "application/json", "content-length": Buffer.byteLength(body) });
  res.end(body);
}

/**
 * Starts a local loopback Chromium pool broker serving isolated CDP `BrowserContext` leases.
 * Automatically detects Chromium crashes and restarts a clean browser instance so sibling tests are never poisoned.
 */
export async function startChromiumPool(binary, { eager = true } = {}) {
  const token = crypto.randomBytes(16).toString("hex");
  let current = null;
  let launching = null;
  let shuttingDown = false;
  let epoch = 0;
  let restartCount = 0;
  const leases = new Map();

  async function ensureBrowser(forceRestart = false) {
    if (shuttingDown) throw new Error("Chromium pool is shutting down");
    if (!forceRestart && current?.alive && current.child.exitCode === null && current.child.signalCode === null) {
      return current;
    }
    if (launching) return launching;
    launching = (async () => {
      const previous = current;
      if (previous) {
        current = null;
        restartCount += 1;
        await previous.stop({ force: true });
      }
      if (shuttingDown) throw new Error("Chromium pool is shutting down");
      const next = await launchBrowserInstance(binary, ++epoch);
      current = next;
      return next;
    })();
    try {
      return await launching;
    } finally {
      launching = null;
    }
  }

  async function acquireLease() {
    for (let attempt = 0; attempt < 2; attempt += 1) {
      const inst = await ensureBrowser(attempt > 0);
      try {
        const { browserContextId } = await inst.control.call("Target.createBrowserContext", { disposeOnDetach: false });
        const leaseId = crypto.randomUUID();
        leases.set(leaseId, { browserContextId, epoch: inst.epoch });
        return { leaseId, browserContextId, epoch: inst.epoch, port: inst.port };
      } catch (err) {
        inst.alive = false;
        if (attempt === 1) throw err;
      }
    }
  }

  async function openTarget(leaseId, url) {
    const lease = leases.get(leaseId);
    if (!lease) throw new Error(`Unknown or released Chromium lease: ${leaseId}`);
    const inst = current;
    if (!inst || !inst.alive || inst.epoch !== lease.epoch) {
      throw Object.assign(new Error("Pooled Chromium crashed during this lease"), { code: "CHROMIUM_POOL_CRASHED" });
    }
    const { targetId } = await inst.control.call("Target.createTarget", {
      url,
      browserContextId: lease.browserContextId,
      width: DEFAULT_WIDTH,
      height: DEFAULT_HEIGHT,
      newWindow: true,
    });
    return { targetId, webSocketDebuggerUrl: `ws://127.0.0.1:${inst.port}/devtools/page/${targetId}` };
  }

  async function releaseLease(leaseId) {
    const lease = leases.get(leaseId);
    if (!lease) return { released: false };
    leases.delete(leaseId);
    const inst = current;
    if (inst && inst.alive && inst.epoch === lease.epoch) {
      try {
        await inst.control.call("Target.disposeBrowserContext", { browserContextId: lease.browserContextId }, 5000);
      } catch {
        // If Chromium crashed concurrently, ensureBrowser() will replace it on the next acquire.
        if (inst.child.exitCode !== null || inst.child.signalCode !== null) inst.alive = false;
      }
    }
    return { released: true };
  }

  const server = http.createServer(async (req, res) => {
    try {
      if (req.headers["x-pool-token"] !== token) {
        sendJson(res, 403, { error: "Forbidden" });
        return;
      }
      if (req.method === "GET" && req.url === "/health") {
        sendJson(res, 200, {
          alive: Boolean(current?.alive),
          epoch: current?.epoch ?? 0,
          pid: current?.child?.pid ?? null,
          restarts: restartCount,
          activeLeases: leases.size,
        });
        return;
      }
      if (req.method === "POST" && req.url === "/acquire") {
        sendJson(res, 200, await acquireLease());
        return;
      }
      if (req.method === "POST" && req.url === "/open") {
        const body = await readJsonBody(req);
        sendJson(res, 200, await openTarget(body.leaseId, body.url ?? "about:blank"));
        return;
      }
      if (req.method === "POST" && req.url === "/release") {
        const body = await readJsonBody(req);
        sendJson(res, 200, await releaseLease(body.leaseId));
        return;
      }
      sendJson(res, 404, { error: "Not found" });
    } catch (err) {
      sendJson(res, 500, { error: err.message, code: err.code ?? "POOL_ERROR" });
    }
  });

  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const port = server.address().port;
  const brokerUrl = `http://127.0.0.1:${port}`;

  if (eager) {
    try {
      await ensureBrowser();
    } catch (err) {
      server.closeAllConnections();
      server.close();
      throw err;
    }
  }

  let stoppingPool = null;
  async function stop() {
    if (stoppingPool) return stoppingPool;
    shuttingDown = true;
    stoppingPool = (async () => {
      try {
        if (launching) await launching.catch(() => {});
        const inst = current;
        current = null;
        if (inst) {
          for (const [, lease] of leases) {
            if (inst.alive && lease.epoch === inst.epoch) {
              await inst.control.call("Target.disposeBrowserContext", { browserContextId: lease.browserContextId }, 2000).catch(() => {});
            }
          }
          leases.clear();
          await inst.stop();
        }
      } finally {
        await new Promise((resolve) => {
          server.closeAllConnections();
          server.close(() => resolve());
        });
      }
    })();
    return stoppingPool;
  }

  return {
    brokerUrl,
    token,
    binary,
    get pid() { return current?.child?.pid ?? null; },
    get epoch() { return current?.epoch ?? 0; },
    get restarts() { return restartCount; },
    stop,
  };
}
