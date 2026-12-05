// 职责：统一构建并定位测试和基准使用的 server / noexp 可执行文件。
// 边界与依赖：调用 Cargo，使用其产物路径和独占锁内快照，不依赖固定 target 路径。
// 核心不变量：构建和快照不可交错，后续构建不能替换已经交给测试的二进制。
//
// Building always passes --locked and reads the executable path from cargo's own JSON output,
// so CARGO_TARGET_DIR, profiles and the Windows .exe suffix are cargo's business, not ours.
// NOEXP_SERVER_BIN is the single override: when set, that file is used and nothing is built.
//
// Cargo replaces its output file (target/<profile>/server) on every build, even when nothing was
// compiled: it removes the file and copies the artifact back. `node --test` runs the test files in
// parallel and each builds, so a process spawning that path could find it missing (FLAKY-LOAD-01),
// and a worktree sharing CARGO_TARGET_DIR could swap in a binary built from other sources. The path
// handed out is therefore a private snapshot of the build's output, taken under a lock that every
// caller of this helper holds across its build and snapshot; no later build touches it.
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const OVERRIDE_ENV = "NOEXP_SERVER_BIN";
const GRAY_OVERRIDE_ENV = "NOEXP_GRAY_SERVER_BIN";

// ADR-016: a gray server is built into its own `gray` subdirectory of cargo's target directory,
// so it never replaces the official `server` executable that other tests and scripts run.
const GRAY_FEATURE = "gray";
const GRAY_TARGET_SUBDIR = "gray";

function cargoBuildArgs({ profile, features, offline, targetDir, binary }) {
  if (!["server", "noexp"].includes(binary)) throw new Error(`unsupported application binary: ${binary}`);
  if (profile !== "debug" && profile !== "release") throw new Error(`server profile must be debug or release, got ${profile}`);
  const args = ["build", "--locked", "-p", "server", "--bin", binary];
  if (targetDir) args.push("--target-dir", targetDir);
  if (features.length > 0) args.push("--features", features.join(","));
  if (profile === "release") args.push("--release");
  if (offline) args.push("--offline");
  return args;
}

function cargo(args) {
  const res = spawnSync("cargo", args, { cwd: repo, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  if (res.error) throw new Error(`cargo ${args.join(" ")} could not start: ${res.error.message}`);
  if (res.status !== 0) {
    const tail = `${res.stdout ?? ""}${res.stderr ?? ""}`.trim().split("\n").slice(-12).join("\n");
    throw new Error(`cargo ${args.join(" ")} exited ${res.status}:\n${tail}`);
  }
  return res.stdout;
}

const SNAPSHOT_DIR = "noexp-server-snapshots";
const SNAPSHOT_UNUSED_MS = 24 * 60 * 60 * 1000;
const LOCK_WAIT_MS = 30 * 60 * 1000;
const pause = new Int32Array(new SharedArrayBuffer(4));

function processAlive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    if (error.code === "ESRCH") return false;
    if (error.code === "EPERM") return true;
    throw error;
  }
}

/** Runs `fn` holding the snapshot lock of `targetDir`; a lock left by a dead process is taken over. */
function withSnapshotLock(targetDir, fn) {
  const lock = path.join(targetDir, `${SNAPSHOT_DIR}.lock`);
  fs.mkdirSync(targetDir, { recursive: true });
  const deadline = Date.now() + LOCK_WAIT_MS;
  for (;;) {
    try {
      const fd = fs.openSync(lock, "wx");
      fs.writeSync(fd, String(process.pid));
      fs.closeSync(fd);
      break;
    } catch (error) {
      if (error.code !== "EEXIST") throw error;
    }
    let owner = "";
    try {
      owner = fs.readFileSync(lock, "utf8");
    } catch (error) {
      if (error.code !== "ENOENT") throw error;
      continue;
    }
    // An empty file is a lock whose owner has not written its pid yet.
    if (owner && !processAlive(Number(owner))) {
      process.stderr.write(`[server-binary] removing ${lock} left by exited process ${owner}\n`);
      try {
        if (fs.readFileSync(lock, "utf8") === owner) fs.rmSync(lock, { force: true });
      } catch (error) {
        if (error.code !== "ENOENT") throw error;
      }
      continue;
    }
    if (Date.now() > deadline) throw new Error(`${lock} is still held by process ${owner || "(starting)"} after ${LOCK_WAIT_MS / 60000} minutes`);
    Atomics.wait(pause, 0, 0, 50);
  }
  try {
    return fn();
  } finally {
    fs.rmSync(lock, { force: true });
  }
}

/**
 * Copies cargo's output to `<target>/noexp-server-snapshots/`, named by profile, modification time
 * and size (cargo keeps the artifact's modification time, which changes only when it relinks), and
 * returns the copy. Must run under the snapshot lock. Snapshots nobody asked for in a day are removed.
 */
function snapshot(targetDir, profile, executable) {
  const dir = path.join(targetDir, SNAPSHOT_DIR);
  fs.mkdirSync(dir, { recursive: true });
  const source = fs.statSync(executable);
  const ext = path.extname(executable);
  const file = path.join(dir, `${profile}-${path.basename(executable, ext)}-${Math.trunc(source.mtimeMs)}-${source.size}${ext}`);
  if (!fs.existsSync(file)) {
    const partial = `${file}.${process.pid}.partial`;
    fs.copyFileSync(executable, partial, fs.constants.COPYFILE_FICLONE);
    fs.chmodSync(partial, source.mode);
    fs.renameSync(partial, file);
  }
  const now = new Date();
  fs.utimesSync(file, now, now);
  for (const name of fs.readdirSync(dir)) {
    const other = path.join(dir, name);
    if (other !== file && now - fs.statSync(other).mtimeMs > SNAPSHOT_UNUSED_MS) fs.rmSync(other, { force: true });
  }
  return file;
}

function targetDirectory(offline) {
  const metaArgs = ["metadata", "--locked", "--no-deps", "--format-version", "1", ...(offline ? ["--offline"] : [])];
  return { targetDir: JSON.parse(cargo(metaArgs)).target_directory, metaCommand: `cargo ${metaArgs.join(" ")}` };
}

/**
 * Returns `{ path, command }`: the server executable and the cargo command that produced or
 * located it (null when NOEXP_SERVER_BIN / NOEXP_GRAY_SERVER_BIN supplied it). Throws with cargo output on failure.
 * @param {{build?: boolean, profile?: "debug"|"release", features?: string[], offline?: boolean, ignoreOverride?: boolean, binary?: "server"|"noexp"}} [opts]
 *   build=false locates the existing binary for that profile without compiling anything.
 */
export function serverBinary({ build = true, profile = "debug", features = ["test-gateway"], offline = false, ignoreOverride = false, binary = "server" } = {}) {
  const gray = features.includes(GRAY_FEATURE);
  const overrideEnv = gray ? GRAY_OVERRIDE_ENV : OVERRIDE_ENV;
  const override = ignoreOverride || binary !== "server" ? "" : process.env[overrideEnv]?.trim();
  if (override) {
    const file = path.resolve(override);
    if (!fs.existsSync(file)) throw new Error(`${overrideEnv} points at ${file}, which does not exist`);
    return { path: file, command: null };
  }
  const { targetDir: cargoTargetDir, metaCommand } = targetDirectory(offline);
  const targetDir = gray ? path.join(cargoTargetDir, GRAY_TARGET_SUBDIR) : cargoTargetDir;
  const buildArgs = cargoBuildArgs({ profile, features, offline, binary, targetDir: gray ? targetDir : undefined });
  if (!build) {
    const file = path.join(targetDir, profile, process.platform === "win32" ? `${binary}.exe` : binary);
    return withSnapshotLock(targetDir, () => {
      if (!fs.existsSync(file)) {
        throw new Error(`Missing server binary at ${file}. Build it with \`cargo ${buildArgs.join(" ")}\` or set ${OVERRIDE_ENV}.`);
      }
      return { path: snapshot(targetDir, profile, file), command: metaCommand };
    });
  }
  const jsonArgs = [...buildArgs, "--message-format=json"];
  return withSnapshotLock(targetDir, () => {
    const executable = cargo(jsonArgs).trim().split("\n").map((line) => JSON.parse(line)).find((item) =>
      item.reason === "compiler-artifact" && item.target?.name === binary && item.executable,
    )?.executable;
    if (!executable) throw new Error(`cargo ${jsonArgs.join(" ")} did not report a server executable`);
    return { path: snapshot(targetDir, profile, executable), command: `cargo ${jsonArgs.join(" ")}` };
  });
}
