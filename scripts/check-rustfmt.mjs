/**
 * Static check #17 (LINT-FMT-01): the Rust workspace is formatted with rustfmt.
 *
 * Runs `cargo fmt --all -- --check` in the repository root, using the root
 * `rustfmt.toml`. Every file rustfmt would rewrite is one finding. A root without
 * a `Cargo.toml` has no Rust workspace and nothing to format. When the root has a
 * workspace but cargo or rustfmt cannot run (not installed, not on PATH, the
 * rustfmt component missing), that is reported as a finding too, so the gate
 * fails instead of passing without having looked.
 */

import { execFile } from "node:child_process";
import { realpath, stat } from "node:fs/promises";
import path from "node:path";

const RULE = "rustfmt";
const FIX_HINT = "run `cargo fmt --all` and commit the result";
const DIFF_LINE = /^Diff in (.+?):(\d+):/;

function runCargoFmtCheck(rootDir) {
  return new Promise((resolve) => {
    execFile(
      "cargo",
      ["fmt", "--all", "--", "--check"],
      { cwd: rootDir, maxBuffer: 64 * 1024 * 1024 },
      (error, stdout, stderr) => resolve({ error, stdout: String(stdout), stderr: String(stderr) }),
    );
  });
}

function toolFailure(message) {
  return {
    rule: RULE,
    file: "Cargo.toml",
    line: 0,
    message: `cargo fmt could not run: ${message}. Install the Rust toolchain with the rustfmt component (rustup component add rustfmt); this gate does not pass without checking`,
  };
}

export async function checkRustFormatting(rootDir) {
  try {
    await stat(path.join(rootDir, "Cargo.toml"));
  } catch {
    return { status: "active", severity: "error", findings: [] };
  }

  const { error, stdout, stderr } = await runCargoFmtCheck(rootDir);
  if (!error) return { status: "active", severity: "error", findings: [] };
  if (error.code === "ENOENT") {
    return { status: "active", severity: "error", findings: [toolFailure("`cargo` was not found on PATH")] };
  }

  // rustfmt prints canonical paths (e.g. /private/tmp for /tmp on macOS).
  const canonicalRoot = await realpath(rootDir);
  const firstLineByFile = new Map();
  for (const line of stdout.split("\n")) {
    const match = DIFF_LINE.exec(line);
    if (!match) continue;
    const rel = path.relative(canonicalRoot, match[1]).split(path.sep).join("/");
    if (!firstLineByFile.has(rel)) firstLineByFile.set(rel, Number(match[2]));
  }
  if (firstLineByFile.size === 0) {
    const detail = (stderr.trim() || stdout.trim() || error.message).split("\n").slice(0, 3).join(" | ");
    return { status: "active", severity: "error", findings: [toolFailure(detail)] };
  }

  const findings = [...firstLineByFile].map(([file, line]) => ({
    rule: RULE,
    file,
    line,
    message: `not formatted with rustfmt; ${FIX_HINT}`,
  }));
  findings.sort((a, b) => a.file.localeCompare(b.file));
  return { status: "active", severity: "error", findings };
}
