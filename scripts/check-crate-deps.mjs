// 职责：通过 Cargo 实际元数据检查 crate 分层与外部能力边界。
// 边界与依赖：只读工作区清单，识别依赖别名、构建依赖与平台条件。
// 核心不变量：系统钥匙串依赖一律禁止，数据库、网络和外壳仍受原 allowlist 约束。
/**
 * Static check #3, manifest half (CRATE-05): crate dependency policy on cargo's own data.
 *
 * Runs `cargo metadata --format-version 1 --no-deps --offline` in the repository root
 * and checks every dependency of every workspace member by its real package name
 * (`updater-http = { package = "reqwest" }` is `reqwest`), in every section cargo
 * reads: `[dependencies]`, `[dev-dependencies]`, `[build-dependencies]` and their
 * `[target.<cfg>.*]` forms.
 *
 * Policy (Rules 1 & 2, ADR-007):
 *   - a workspace member must be listed in CRATE_INTERNAL_ALLOWLIST;
 *   - a member may depend only on the internal crates its allowlist names
 *     (domain crates: `kernel` only; `app`, `desktop`, `server` are the assembly crates);
 *   - an external crate that carries a capability (database, keychain, network,
 *     Tauri shell) is allowed only in the crates CRATE_CAPABILITY_RULES names;
 *   - dev-dependencies follow the same rules except for the edges listed in
 *     CRATE_DEV_DEPENDENCY_EXCEPTIONS: integration tests that assemble the real
 *     store/net/drivers (AGENTS.md: use the real thing), never linked into a product build.
 *
 * When crate manifests exist but cargo cannot read them (cargo missing, no workspace
 * root, invalid manifest), that is a finding, so the gate fails instead of passing
 * without having looked.
 */

import { execFile } from "node:child_process";
import { readdir, readFile, realpath, stat } from "node:fs/promises";
import path from "node:path";

const RULE = "crate-deps";

/** Internal crate edges per workspace member (normal, build and target-specific dependencies). */
export const CRATE_INTERNAL_ALLOWLIST = {
  kernel: [],
  store: ["kernel"],
  net: ["kernel"],
  drivers: ["kernel"],
  core: ["kernel"],
  app: ["kernel", "store", "net", "drivers", "core"],
  desktop: ["kernel", "app"],
  server: ["kernel", "app"],
};

/** External crates that carry a capability, matched by real package name (exact or prefix). */
export const CRATE_CAPABILITY_RULES = [
  { capability: "database", crates: ["rusqlite", "sqlx", "diesel"], allowedIn: ["store"] },
  { capability: "OS credential storage", crates: ["keyring"], allowedIn: [] },
  {
    capability: "network",
    crates: ["reqwest", "hyper", "axum", "tonic", "tokio-tungstenite", "tungstenite"],
    allowedIn: ["net", "server"],
  },
  { capability: "tauri-shell", crates: ["tauri", "tauri-build"], prefixes: ["tauri-plugin-"], allowedIn: ["desktop"] },
];

/**
 * Dev-dependency edges the policy above would reject, allowed only for tests:
 * crate integration tests drive the real store, net and drivers, and app tests
 * open the real SQLite file to check what was written.
 */
const CRATE_DEV_DEPENDENCY_EXCEPTIONS = {
  core: ["drivers", "net", "store"],
  server: ["core", "drivers", "net", "store"],
  app: ["rusqlite"],
};

const KIND_SECTION = { normal: "dependencies", dev: "dev-dependencies", build: "build-dependencies" };

async function pathExists(p) {
  try {
    await stat(p);
    return true;
  } catch {
    return false;
  }
}

function runCargoMetadata(rootDir) {
  return new Promise((resolve) => {
    execFile(
      "cargo",
      ["metadata", "--format-version", "1", "--no-deps", "--offline"],
      { cwd: rootDir, maxBuffer: 64 * 1024 * 1024 },
      (error, stdout, stderr) => resolve({ error, stdout: String(stdout), stderr: String(stderr) }),
    );
  });
}

function toolFailure(file, message) {
  return {
    rule: RULE,
    file,
    line: 0,
    message: `cargo metadata could not read the crate manifests: ${message}. The crate dependency policy is checked on cargo's own data; this gate does not pass without checking`,
  };
}

function capabilityOf(packageName) {
  return CRATE_CAPABILITY_RULES.find(
    (cap) => cap.crates.includes(packageName) || (cap.prefixes ?? []).some((p) => packageName.startsWith(p)),
  );
}

/** Section header (`[target.'cfg(unix)'.dev-dependencies]`) -> `${kind}|${target}`. */
function sectionKey(header) {
  const inner = header.slice(1, header.lastIndexOf("]")).trim();
  const target = /^target\.(.+)\.((?:dev-|build-)?dependencies)(?:\.(.+))?$/.exec(inner);
  const plain = /^((?:dev-|build-)?dependencies)(?:\.(.+))?$/.exec(inner);
  const match = target ? { section: target[2], target: target[1], table: target[3] } : plain && { section: plain[1], target: "", table: plain[2] };
  if (!match) return null;
  const kind = Object.keys(KIND_SECTION).find((k) => KIND_SECTION[k] === match.section);
  const cfg = match.target.replace(/^(['"])(.*)\1$/, "$2");
  return { key: `${kind}|${cfg}`, table: match.table?.replace(/^(['"])(.*)\1$/, "$2") };
}

/** 1-based line of a dependency's key in its section, or 1 when it cannot be located. */
function locate(manifestLines, dep) {
  const want = `${dep.kind ?? "normal"}|${dep.target ?? ""}`;
  const key = dep.rename ?? dep.name;
  let current = null;
  for (let i = 0; i < manifestLines.length; i += 1) {
    const trimmed = manifestLines[i].trim();
    if (trimmed.startsWith("[")) {
      const sec = sectionKey(trimmed);
      current = sec?.key === want ? sec : null;
      if (current?.table === key) return i + 1;
      continue;
    }
    if (current && !current.table && new RegExp(`^["']?${key.replace(/[-.]/g, "\\$&")}["']?\\s*(?:=|\\.)`).test(trimmed)) {
      return i + 1;
    }
  }
  return 1;
}

function describe(dep) {
  const kind = dep.kind ?? "normal";
  const section = dep.target ? `[target.'${dep.target}'.${KIND_SECTION[kind]}]` : `[${KIND_SECTION[kind]}]`;
  const alias = dep.rename ? ` (as '${dep.rename}')` : "";
  return { section, alias };
}

/** Findings for every workspace member's dependencies, read through `cargo metadata`. */
export async function checkCrateManifests(rootDir, snapshot = null) {
  const cratesDir = path.join(rootDir, "crates");
  const manifests = [];
  if (snapshot) {
    for (const name of snapshot.childDirs("crates")) {
      const rel = `crates/${name}/Cargo.toml`;
      if (snapshot.hasFile(rel)) manifests.push(rel);
    }
  } else if (await pathExists(cratesDir)) {
    for (const entry of await readdir(cratesDir, { withFileTypes: true })) {
      const manifest = path.join(cratesDir, entry.name, "Cargo.toml");
      if (entry.isDirectory() && (await pathExists(manifest))) manifests.push(`crates/${entry.name}/Cargo.toml`);
    }
  }
  if (manifests.length === 0) return [];
  const hasRootManifest = snapshot
    ? snapshot.hasFile("Cargo.toml")
    : await pathExists(path.join(rootDir, "Cargo.toml"));
  if (!hasRootManifest) {
    return [toolFailure(manifests[0], "the repository root has no workspace Cargo.toml")];
  }

  const { error, stdout, stderr } = await runCargoMetadata(rootDir);
  if (error) {
    const detail =
      error.code === "ENOENT"
        ? "`cargo` was not found on PATH"
        : (stderr.trim() || error.message).split("\n").slice(0, 4).join(" | ");
    return [toolFailure("Cargo.toml", detail)];
  }

  const metadata = JSON.parse(stdout);
  // cargo reports canonical paths (e.g. /private/tmp for /tmp on macOS).
  const canonicalRoot = await realpath(rootDir);
  const members = new Set(metadata.workspace_members);
  const packages = metadata.packages.filter((p) => members.has(p.id));
  const memberNames = new Set(packages.map((p) => p.name));
  const findings = [];

  for (const pkg of packages) {
    const file = path.relative(canonicalRoot, pkg.manifest_path).split(path.sep).join("/");
    const manifestText = snapshot?.hasFile(file)
      ? snapshot.readText(file)
      : await readFile(pkg.manifest_path, "utf8");
    const lines = manifestText.split("\n");
    const allowedInternal = CRATE_INTERNAL_ALLOWLIST[pkg.name];
    if (!allowedInternal) {
      findings.push({
        rule: RULE,
        file,
        line: 1,
        message: `workspace crate '${pkg.name}' is not in the crate dependency allowlist; register it in scripts/check-crate-deps.mjs (Rules 1 & 2)`,
      });
      continue;
    }
    const devExceptions = CRATE_DEV_DEPENDENCY_EXCEPTIONS[pkg.name] ?? [];

    for (const dep of pkg.dependencies) {
      if (dep.kind === "dev" && devExceptions.includes(dep.name)) continue;
      const { section, alias } = describe(dep);
      const at = { rule: RULE, file, line: locate(lines, dep) };
      if (memberNames.has(dep.name) && !allowedInternal.includes(dep.name)) {
        findings.push({
          ...at,
          message: `crate '${pkg.name}' is not allowed to depend on internal crate '${dep.name}'${alias} in ${section}`,
        });
      }
      const cap = capabilityOf(dep.name);
      if (cap && !cap.allowedIn.includes(pkg.name)) {
        const restriction = cap.allowedIn.length > 0
          ? `is only allowed in [${cap.allowedIn.join(", ")}]`
          : "is forbidden in this workspace";
        findings.push({
          ...at,
          message: `capability '${cap.capability}' ('${dep.name}'${alias}, ${section}) ${restriction}, found in '${pkg.name}'`,
        });
      }
    }
  }
  return findings;
}
