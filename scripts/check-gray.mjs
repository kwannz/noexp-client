/**
 * Static check #21 (NC-CL-01, ADR-016): a release is always the official build.
 *
 * The gray gateway is chosen at compile time by the cargo feature `gray-gateway` of `kernel`.
 * It may only be reached through the pass-through chain kernel `gray-gateway = []` <- app
 * `gray = ["kernel/gray-gateway"]` <- desktop/server `gray = ["app/gray"]`. This check fails when
 *   - any other Cargo.toml line mentions gray (a dependency enabling it, a `default` containing it),
 *   - the release workflow mentions gray or --all-features, or a package.json script it runs
 *     (`pnpm <script>`) does, or .cargo/config.toml mentions gray,
 *   - the official Tauri config carries the gray identifier, or the gray Tauri overlay keeps the
 *     official identifier or would produce updater artifacts.
 * The release smoke tests (scripts/smoke-server.mjs, scripts/smoke-client.mjs) then assert that
 * the built server and desktop binaries are official.
 */

import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";

const OFFICIAL_IDENTIFIER = "ai.noexp.workspace";
const RELEASE_WORKFLOW = ".github/workflows/release.yml";
const OFFICIAL_TAURI = "crates/desktop/tauri.conf.json";
const GRAY_TAURI = "crates/desktop/tauri.gray.conf.json";
const CARGO_CONFIG = ".cargo/config.toml";
// Turns the gray feature on in a release build without naming it.
const GRAY_OR_ALL_FEATURES = /gray|--all-features/i;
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

async function cargoManifests(rootDir, snapshot) {
  const out = [];
  if (snapshot) {
    if (snapshot.hasFile("Cargo.toml")) out.push("Cargo.toml");
    for (const name of snapshot.childDirs("crates")) {
      const rel = `crates/${name}/Cargo.toml`;
      if (snapshot.hasFile(rel)) out.push(rel);
    }
    return out;
  }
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
async function readJson(rootDir, rel, findings, snapshot) {
  let raw;
  if (snapshot) {
    if (!snapshot.hasFile(rel)) return null;
    raw = snapshot.readText(rel);
  } else {
    if (!(await exists(path.join(rootDir, rel)))) return null;
    raw = await readFile(path.join(rootDir, rel), "utf8");
  }
  try {
    return JSON.parse(raw);
  } catch (error) {
    findings.push({ rule: "gray-build", file: rel, line: 1, message: `cannot read: ${error.message}` });
    return null;
  }
}

async function readTextIfPresent(rootDir, rel, snapshot) {
  if (snapshot) {
    return snapshot.hasFile(rel) ? snapshot.readText(rel) : null;
  }
  const full = path.join(rootDir, rel);
  if (!(await exists(full))) return null;
  return readFile(full, "utf8");
}

export async function checkGrayBuildIsolation(rootDir, snapshot = null) {
  const findings = [];
  const add = (file, line, message) => findings.push({ rule: "gray-build", file, line, message });

  for (const rel of await cargoManifests(rootDir, snapshot)) {
    const text = snapshot ? (snapshot.readText(rel) ?? "") : await readFile(path.join(rootDir, rel), "utf8");
    const lines = text.split("\n");
    lines.forEach((raw, index) => {
      const code = raw.replace(/#.*$/, "").trim();
      if (!/gray/i.test(code)) return;
      if (PASS_THROUGH.get(rel) === code) return;
      add(rel, index + 1, `only the gray pass-through feature chain may mention gray (ADR-016): ${code}`);
    });
  }

  const releaseText = await readTextIfPresent(rootDir, RELEASE_WORKFLOW, snapshot);
  if (releaseText !== null) {
    const lines = releaseText.split("\n");
    const pkg = await readJson(rootDir, "package.json", findings, snapshot);
    lines.forEach((raw, index) => {
      if (GRAY_OR_ALL_FEATURES.test(raw)) {
        add(RELEASE_WORKFLOW, index + 1, "the release workflow always builds the official gateway; it must not mention gray or --all-features");
      }
      // The package.json scripts the release runs are part of the release build.
      for (const [, name] of raw.matchAll(/\bpnpm\s+(?:run\s+)?([\w:.-]+)/g)) {
        const script = pkg?.scripts?.[name];
        if (script && GRAY_OR_ALL_FEATURES.test(script)) {
          add("package.json", 1, `script "${name}" runs in the release workflow (line ${index + 1}); it must not mention gray or --all-features: ${script}`);
        }
      }
    });
  }

  const cargoConfigText = await readTextIfPresent(rootDir, CARGO_CONFIG, snapshot);
  if (cargoConfigText !== null) {
    const lines = cargoConfigText.split("\n");
    lines.forEach((raw, index) => {
      if (/gray/i.test(raw.replace(/#.*$/, ""))) add(CARGO_CONFIG, index + 1, "cargo configuration applies to every build; it must not mention gray");
    });
  }

  const official = await readJson(rootDir, OFFICIAL_TAURI, findings, snapshot);
  if (official && official.identifier !== OFFICIAL_IDENTIFIER) {
    add(OFFICIAL_TAURI, 1, `the official bundle identifier must be ${OFFICIAL_IDENTIFIER}, found ${official.identifier}`);
  }
  const gray = await readJson(rootDir, GRAY_TAURI, findings, snapshot);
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
