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
        res.once("aborted", () => resolve(0));
        res.resume();
        res.on("end", () => resolve(res.statusCode));
      },
    );
    req.setTimeout(1000, () => req.destroy());
    req.on("error", () => resolve(0));
    req.end();
  });
}

/**
 * @param {{binary:string, dataDir:string, distDir:string, dbName?:string, gatewayPort?:number, extraEnv?:NodeJS.ProcessEnv, extraArgs?:string[]}} opts
 * `extraArgs` are appended to the server command line (for example `["--lan"]`).
 * The db file is never named `noexp_workspace.db`: that name triggers a legacy-data migration
 * that copies from the user's real application-support directory.
 */
export async function startServer(opts) {
  const dbName = opts.dbName ?? "bench.db";
  fs.mkdirSync(opts.dataDir, { recursive: true });
  const dbPath = path.join(opts.dataDir, dbName);
  const outPath = path.join(opts.dataDir, `server-output-${Date.now()}.log`);
  const outFd = fs.openSync(outPath, "a");
  const env = { ...process.env };
  delete env.EGO_BROWSER_BIN;
  delete env.NOEXP_TEST_GATEWAY_ADDR;
  delete env.NOEXP_TEST_GATEWAY_FIRST_BYTE_MS;
  Object.assign(env, opts.extraEnv, { NOEXP_TEST_MODE: "1", NOEXP_SECRET_BACKEND: "file" });

  if (opts.gatewayPort !== undefined) env.NOEXP_TEST_GATEWAY_ADDR = `127.0.0.1:${opts.gatewayPort}`;

  const tSpawn = performance.now();
  let child;
  try {
    child = spawn(opts.binary, ["--port", "0", "--db", dbPath, "--dist", opts.distDir, ...(opts.extraArgs ?? [])], {
      cwd: opts.dataDir, env, stdio: ["ignore", "pipe", "pipe"],
    });
  } catch (error) {
    fs.closeSync(outFd);
    throw error;
  }
  live.add(child);
  let stdout = "";
  let exited = null;
  child.stdout.on("data", (c) => {
    stdout += c.toString("utf8");
    fs.writeSync(outFd, c);
  });
  child.stderr.on("data", (c) => fs.writeSync(outFd, c));
  let spawnError;
  child.once("error", (error) => { spawnError = error; });
  const closed = new Promise((resolve) => {
    child.once("close", (code, signal) => {
      exited = { code, signal };
      live.delete(child);
      fs.closeSync(outFd);
      resolve(exited);
    });
  });

  const deadline = performance.now() + 30_000;
  let info = null;
  while (performance.now() < deadline && !exited) {
    const base = /listening at (http:\/\/127\.0\.0\.1:(\d+))/.exec(stdout);
    if (base) {
      info = { baseUrl: base[1], port: Number(base[2]) };
      break;
    }
    await new Promise((r) => setTimeout(r, 5));
  }
  const tBanner = performance.now();
  let status = 0;
  while (info && !exited && performance.now() < deadline && status !== 200) {
    status = await httpGetStatus(info.port, "/");
    if (status !== 200) await new Promise((r) => setTimeout(r, 5));
  }
  if (!info || status !== 200) {
    const exitedByItself = exited !== null;
    if (!exited) child.kill("SIGKILL");
    await closed;
    if (spawnError) throw spawnError;
    const waited = Math.round(performance.now() - tSpawn);
    const reason = info
      ? `readiness request returned ${status}`
      : exitedByItself
        ? `the process exited (code ${exited.code}, signal ${exited.signal}) after ${waited} ms without printing its address`
        : `no address was printed within ${waited} ms`;
    // Callers usually delete the data directory on failure, so the output travels with the error.
    const tail = fs.readFileSync(outPath, "utf8").trim().split("\n").slice(-20).join("\n");
    throw new Error(`Server startup failed: ${reason}; output: ${outPath}\n${tail}`);
  }
  const tReady = performance.now();

  let stopping;
  const handle = {
    ...info,
    pid: child.pid,
    testGatewayAddress: env.NOEXP_TEST_GATEWAY_ADDR,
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
    stop() {
      if (stopping) return stopping;
      if (exited) return closed;
      const t0 = performance.now();
      let forced = false;
      child.kill("SIGINT");
      const deadline = setTimeout(() => {
        forced = true;
        child.kill("SIGKILL");
      }, 5000);
      stopping = closed.then((result) => {
        clearTimeout(deadline);
        return { ...result, forced, stopMs: performance.now() - t0 };
      });
      return stopping;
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
