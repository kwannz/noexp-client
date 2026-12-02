// Exercise the packaged native desktop with the unified application’s isolated profile.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtemp, open, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { setTimeout as delay } from "node:timers/promises";

const release = path.resolve(process.argv[2]);
const data = await mkdtemp(path.join(tmpdir(), "noexp-client-smoke-"));
const desktop = {
  darwin: "bundle/macos/noexp.app/Contents/MacOS/desktop",
  linux: "desktop",
  win32: "desktop.exe",
}[process.platform];

async function exercise(binary, args, check) {
  const ctl = new AbortController();
  const timer = setTimeout(() => ctl.abort(new Error(`${binary} startup timed out`)), 60_000);
  const child = spawn(path.join(release, binary), args, {
    stdio: ["ignore", "pipe", "inherit"],
    env: { ...process.env, NOEXP_TEST_MODE: "1", NOEXP_SECRET_BACKEND: "file",
      NOEXP_DATA_DIR: data, WEBVIEW2_USER_DATA_FOLDER: path.join(data, "webview") },
  });
  const stopped = new Promise((resolve, reject) => {
    child.once("error", reject);
    child.once("exit", (code, signal) => resolve(code ?? signal));
  });
  try {
    await Promise.race([
      check(child, ctl.signal),
      stopped.then(status => { throw new Error(`${binary} exited during startup (${status})`); }),
      new Promise((_, reject) => ctl.signal.addEventListener("abort", () => reject(ctl.signal.reason), { once: true })),
    ]);
  } finally {
    clearTimeout(timer);
    ctl.abort();
    child.kill();
    const forceStop = setTimeout(() => child.kill("SIGKILL"), 2000);
    try {
      await stopped;
    } finally {
      clearTimeout(forceStop);
    }
  }
}

try {
  await exercise(desktop, [], async (_child, signal) => {
    const db = path.join(data, "noexp_workspace.db");
    // A fresh SQLite file with a valid header confirms the native shell opened its backend.
    while (true) {
      let file;
      try {
        file = await open(db, "r");
        const { buffer } = await file.read(Buffer.alloc(16), 0, 16, 0);
        if (buffer.toString("ascii") === "SQLite format 3\0") break;
      } catch (error) {
        if (error.code !== "ENOENT") throw error;
      } finally {
        await file?.close();
      }
      await delay(200, undefined, { signal });
    }
    await delay(1000, undefined, { signal });
    // The running desktop seeds a fresh profile with the gateway compiled into it (ADR-016):
    // a release is always the official build, never the gray one.
    const sqlite = new DatabaseSync(db, { readOnly: true });
    try {
      const row = sqlite.prepare("SELECT gateway_base_url FROM global_config WHERE id = 1").get();
      assert.equal(row?.gateway_base_url, "https://ai.noexp.net/v1", "the release desktop talks to the official gateway");
    } finally {
      sqlite.close();
    }
  });
  process.stdout.write("Native desktop opened its isolated SQLite database with the official gateway.\n");
} finally {
  await rm(data, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}
