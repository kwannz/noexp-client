/**
 * Static check #17 (NC-CL-01, ADR-016): a release is always the official build.
 *
 * The gray gateway is chosen at compile time by the cargo feature `gray-gateway` of `kernel`.
 * It may only be reached through the pass-through chain kernel `gray-gateway = []` <- app
 * `gray = ["kernel/gray-gateway"]` <- desktop/server `gray = ["app/gray"]`. This check fails when
 *   - any other Cargo.toml line mentions gray (a dependency enabling it, a `default` containing it),
 *   - the release workflow mentions gray at all,
 *   - the official Tauri config carries the gray identifier, or the gray Tauri overlay keeps the
 *     official identifier or would produce updater artifacts.
 * The release smoke test (scripts/smoke-server.mjs) then asserts the built binary is official.
 */

import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";

const OFFICIAL_IDENTIFIER = "ai.noexp.workspace";
const RELEASE_WORKFLOW = ".github/workflows/release.yml";
const OFFICIAL_TAURI = "crates/desktop/tauri.conf.json";
const GRAY_TAURI = "crates/desktop/tauri.gray.conf.json";
// The only Cargo.toml lines allowed to mention gray: the pass-through chain.
const PASS_THROUGH = new Map([
  ["crates/kernel/Cargo.toml", "gray-gateway = []"],
  ["crates/app/Cargo.toml", 'gray = ["kernel/gray-gateway"]'],
  ["crates/desktop/Cargo.toml", 'gray = ["app/gray"]'],
  ["crates/server/Cargo.toml", 'gray = ["app/gray"]'],
]);

async function exists(p) {
  try {
    await stat(p);
    return true;
  } catch {
    return false;
  }
}

async function cargoManifests(rootDir) {
  const out = [];
  if (await exists(path.join(rootDir, "Cargo.toml"))) out.push("Cargo.toml");
  const crates = path.join(rootDir, "crates");
  if (!(await exists(crates))) return out;
  for (const entry of await readdir(crates, { withFileTypes: true })) {
    if (entry.isDirectory() && (await exists(path.join(crates, entry.name, "Cargo.toml")))) {
      out.push(`crates/${entry.name}/Cargo.toml`);
    }
  }
  return out;
}

// A file that is absent (a partial tree such as a check fixture) has nothing to check; a file
// that exists but cannot be parsed is a finding.
async function readJson(rootDir, rel, findings) {
  if (!(await exists(path.join(rootDir, rel)))) return null;
  try {
    return JSON.parse(await readFile(path.join(rootDir, rel), "utf8"));
  } catch (error) {
    findings.push({ rule: "gray-build", file: rel, line: 1, message: `cannot read: ${error.message}` });
    return null;
  }
}

export async function checkGrayBuildIsolation(rootDir) {
  const findings = [];
  const add = (file, line, message) => findings.push({ rule: "gray-build", file, line, message });

  for (const rel of await cargoManifests(rootDir)) {
    const lines = (await readFile(path.join(rootDir, rel), "utf8")).split("\n");
    lines.forEach((raw, index) => {
      const code = raw.replace(/#.*$/, "").trim();
      if (!/gray/i.test(code)) return;
      if (PASS_THROUGH.get(rel) === code) return;
      add(rel, index + 1, `only the gray pass-through feature chain may mention gray (ADR-016): ${code}`);
    });
  }

  if (await exists(path.join(rootDir, RELEASE_WORKFLOW))) {
    const lines = (await readFile(path.join(rootDir, RELEASE_WORKFLOW), "utf8")).split("\n");
    lines.forEach((raw, index) => {
      if (/gray/i.test(raw)) add(RELEASE_WORKFLOW, index + 1, "the release workflow always builds the official gateway; it must not mention gray");
    });
  }

  const official = await readJson(rootDir, OFFICIAL_TAURI, findings);
  if (official && official.identifier !== OFFICIAL_IDENTIFIER) {
    add(OFFICIAL_TAURI, 1, `the official bundle identifier must be ${OFFICIAL_IDENTIFIER}, found ${official.identifier}`);
  }
  const gray = await readJson(rootDir, GRAY_TAURI, findings);
  if (gray) {
    if (!gray.identifier || gray.identifier === OFFICIAL_IDENTIFIER) {
      add(GRAY_TAURI, 1, "the gray bundle needs its own identifier so its data directory and instance lock stay separate");
    }
    if (gray.bundle?.createUpdaterArtifacts !== false) {
      add(GRAY_TAURI, 1, "the gray bundle must set bundle.createUpdaterArtifacts to false");
    }
  }

  return { status: "active", severity: "error", findings };
}
