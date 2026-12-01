import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { existsSync } from "node:fs";
import { readFile } from "node:fs/promises";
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

export async function startTestChromium(binary, profile) {
  const process = spawn(binary, [
    "--headless=new", "--remote-debugging-port=0", "--remote-debugging-address=127.0.0.1", "--window-size=1440,940",
    `--user-data-dir=${profile}`, "--disable-background-networking", "--disable-component-update",
    "--disable-extensions", "--disable-sync", "--no-first-run", "--no-default-browser-check", "about:blank",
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
