// Launches the real `server` binary on an ephemeral loopback port with a database inside a
// caller-provided temp directory, parses the bootstrap output, and guarantees teardown.
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { performance } from "node:perf_hooks";

const live = new Set();

export function killAllServers() {
  for (const child of live) {
    try {
      child.kill("SIGKILL");
    } catch {
      // already exited
    }
  }
  live.clear();
}

function httpGetStatus(port, urlPath) {
  return new Promise((resolve) => {
    const req = http.request(
      { host: "127.0.0.1", port, path: urlPath, method: "GET", headers: { host: `127.0.0.1:${port}` } },
      (res) => {
        res.resume();
        res.on("end", () => resolve(res.statusCode));
      },
    );
    req.on("error", () => resolve(0));
    req.end();
  });
}

/**
 * @param {{binary:string, dataDir:string, distDir:string, dbName?:string}} opts
 * The db file is never named `noexp_workspace.db`: that name triggers a legacy-data migration
 * that copies from the user's real application-support directory.
 */
export async function startServer(opts) {
  const dbName = opts.dbName ?? "bench.db";
  fs.mkdirSync(opts.dataDir, { recursive: true });
  const dbPath = path.join(opts.dataDir, dbName);
  const outPath = path.join(opts.dataDir, `server-output-${Date.now()}.log`);
  const outFd = fs.openSync(outPath, "a");
  // On the first message after start the server runs `<ego-browser> --version` against whatever
  // binary it finds under $HOME or $PATH. EGO_BROWSER_BIN is its documented override; pointing it
  // at a stub keeps the user's real ego-browser from being executed and records each call.
  // The stub answers like an installed binary (exit 0), so the server caches the result and
  // behaves as it does on a machine where ego-browser exists.
  const stubPath = path.join(opts.dataDir, "ego-browser-stub.sh");
  const stubLog = path.join(opts.dataDir, "external-program-calls.log");
  fs.writeFileSync(stubPath, `#!/bin/sh\necho "ego-browser $*" >> "${stubLog}"\necho "bench-stub 0.0.0"\nexit 0\n`, { mode: 0o755 });
  const tSpawn = performance.now();
  const child = spawn(opts.binary, ["--port", "0", "--db", dbPath, "--dist", opts.distDir], {
    cwd: opts.dataDir,
    env: {
      ...process.env,
      NOEXP_TEST_MODE: "1",
      NOEXP_SECRET_BACKEND: "file",
      EGO_BROWSER_BIN: stubPath,
      ...(opts.extraEnv ?? {}),
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  live.add(child);
  let stdout = "";
  let exited = null;
  child.stdout.on("data", (c) => {
    stdout += c.toString("utf8");
    fs.writeSync(outFd, c);
  });
  child.stderr.on("data", (c) => fs.writeSync(outFd, c));
  child.on("exit", (code, signal) => {
    exited = { code, signal };
    live.delete(child);
  });

  const deadline = performance.now() + 30_000;
  let info = null;
  while (performance.now() < deadline && !exited) {
    const base = /listening at (http:\/\/127\.0\.0\.1:(\d+))/.exec(stdout);
    const tok = /#token=([0-9a-f]+)/.exec(stdout);
    const code = /unlock code \(session\): (\S+)/.exec(stdout);
    if (base && tok && code) {
      info = { baseUrl: base[1], port: Number(base[2]), bootstrapToken: tok[1], accessCode: code[1] };
      break;
    }
    await new Promise((r) => setTimeout(r, 5));
  }
  if (!info) {
    try {
      child.kill("SIGKILL");
    } catch {
      // already exited
    }
    const tail = fs.existsSync(outPath) ? fs.readFileSync(outPath, "utf8").slice(-2000) : "";
    throw new Error(`server did not print its bootstrap banner (exit=${JSON.stringify(exited)}): ${tail}`);
  }
  const tBanner = performance.now();
  let status = 0;
  while (performance.now() < deadline && status !== 200) {
    status = await httpGetStatus(info.port, "/");
    if (status !== 200) await new Promise((r) => setTimeout(r, 5));
  }
  const tReady = performance.now();

  const handle = {
    ...info,
    pid: child.pid,
    dataDir: opts.dataDir,
    dbPath,
    outputLogPath: outPath,
    bannerMs: tBanner - tSpawn,
    readyMs: tReady - tSpawn,
    firstHttpStatus: status,
    isRunning: () => exited === null,
    rssKb() {
      try {
        return Number(execFileSync("ps", ["-o", "rss=", "-p", String(child.pid)]).toString().trim());
      } catch {
        return null;
      }
    },
    /** Returns the listening sockets of this process as lsof reports them. */
    listeners() {
      try {
        const out = execFileSync("lsof", ["-nP", "-a", "-p", String(child.pid), "-iTCP", "-sTCP:LISTEN"], {
          stdio: ["ignore", "pipe", "ignore"],
        }).toString();
        return out
          .split("\n")
          .slice(1)
          .filter(Boolean)
          .map((l) => l.trim().split(/\s+/).slice(-2).join(" "));
      } catch (err) {
        return { error: String(err.message ?? err).slice(0, 200) };
      }
    },
    /** Regular files this process holds open (evidence for "where does it write"). */
    openFiles() {
      try {
        const out = execFileSync("lsof", ["-nP", "-p", String(child.pid), "-Fftn"], {
          stdio: ["ignore", "pipe", "ignore"],
          maxBuffer: 16 * 1024 * 1024,
        }).toString();
        const files = [];
        let type = null;
        for (const line of out.split("\n")) {
          if (line.startsWith("t")) type = line.slice(1);
          else if (line.startsWith("n") && type === "REG") files.push(line.slice(1));
        }
        return [...new Set(files)];
      } catch (err) {
        return { error: String(err.message ?? err).slice(0, 200) };
      }
    },
    async stop() {
      if (exited) return exited;
      const t0 = performance.now();
      child.kill("SIGINT");
      while (!exited && performance.now() - t0 < 5000) await new Promise((r) => setTimeout(r, 10));
      let forced = false;
      if (!exited) {
        forced = true;
        child.kill("SIGKILL");
        while (!exited && performance.now() - t0 < 8000) await new Promise((r) => setTimeout(r, 10));
      }
      fs.closeSync(outFd);
      return { ...exited, forced, stopMs: performance.now() - t0 };
    },
  };
  return handle;
}

/** Recursively lists files under `dir` as `{path,size}` relative to `dir`. */
export function listFiles(dir) {
  const out = [];
  const walk = (d) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, e.name);
      if (e.isDirectory()) walk(p);
      else if (e.isFile()) out.push({ path: path.relative(dir, p), size: fs.statSync(p).size });
    }
  };
  if (fs.existsSync(dir)) walk(dir);
  return out.sort((a, b) => a.path.localeCompare(b.path));
}

/** Returns the relative paths of files under `dir` whose bytes contain `needle`. */
export function filesContaining(dir, needle) {
  const hits = [];
  const buf = Buffer.from(needle, "utf8");
  for (const f of listFiles(dir)) {
    const data = fs.readFileSync(path.join(dir, f.path));
    if (data.includes(buf)) hits.push(f.path);
  }
  return hits;
}
