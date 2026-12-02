// The one rule for building and locating the `server` binary used by tests, bench and scripts.
//
// Building always passes --locked and reads the executable path from cargo's own JSON output,
// so CARGO_TARGET_DIR, profiles and the Windows .exe suffix are cargo's business, not ours.
// NOEXP_SERVER_BIN is the single override: when set, that file is used and nothing is built.
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const OVERRIDE_ENV = "NOEXP_SERVER_BIN";

// ADR-016: a gray server is built into its own `gray` subdirectory of cargo's target directory,
// so it never replaces the official `server` executable that other tests and scripts run.
const GRAY_FEATURE = "gray";
const GRAY_TARGET_SUBDIR = "gray";

function cargoBuildArgs({ profile, features, offline, targetDir }) {
  if (profile !== "debug" && profile !== "release") throw new Error(`server profile must be debug or release, got ${profile}`);
  const args = ["build", "--locked", "-p", "server", "--bin", "server"];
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

/**
 * Returns `{ path, command }`: the server executable and the cargo command that produced or
 * located it (null when NOEXP_SERVER_BIN supplied it). Throws with the cargo output on failure.
 * @param {{build?: boolean, profile?: "debug"|"release", features?: string[], offline?: boolean}} [opts]
 *   build=false locates the existing binary for that profile without compiling anything.
 */
export function serverBinary({ build = true, profile = "debug", features = ["test-gateway"], offline = false } = {}) {
  const override = process.env[OVERRIDE_ENV]?.trim();
  if (override) {
    const file = path.resolve(override);
    if (!fs.existsSync(file)) throw new Error(`${OVERRIDE_ENV} points at ${file}, which does not exist`);
    return { path: file, command: null };
  }
  const metaArgs = ["metadata", "--locked", "--no-deps", "--format-version", "1", ...(offline ? ["--offline"] : [])];
  const gray = features.includes(GRAY_FEATURE);
  const grayTargetDir = gray ? path.join(JSON.parse(cargo(metaArgs)).target_directory, GRAY_TARGET_SUBDIR) : undefined;
  const buildArgs = cargoBuildArgs({ profile, features, offline, targetDir: grayTargetDir });
  if (!build) {
    const targetDir = grayTargetDir ?? JSON.parse(cargo(metaArgs)).target_directory;
    const file = path.join(targetDir, profile, process.platform === "win32" ? "server.exe" : "server");
    if (!fs.existsSync(file)) {
      throw new Error(`Missing server binary at ${file}. Build it with \`cargo ${buildArgs.join(" ")}\` or set ${OVERRIDE_ENV}.`);
    }
    return { path: file, command: `cargo ${metaArgs.join(" ")}` };
  }
  const jsonArgs = [...buildArgs, "--message-format=json"];
  const executable = cargo(jsonArgs).trim().split("\n").map((line) => JSON.parse(line)).find((item) =>
    item.reason === "compiler-artifact" && item.target?.name === "server" && item.executable,
  )?.executable;
  if (!executable) throw new Error(`cargo ${jsonArgs.join(" ")} did not report a server executable`);
  return { path: executable, command: `cargo ${jsonArgs.join(" ")}` };
}
