/**
 * Static check #13 (GOV-023): one meaning per error code.
 *
 * Every quoted error-code literal (`"NET-011"`) in production Rust under
 * `crates/<crate>/src` must be owned by one file. A code may appear in more
 * than one production file only when it is listed below: either as a shared
 * code (the same meaning raised, logged or matched in several places) or as a
 * known collision whose split is waiting on a change outside this check's
 * owner. An entry whose code is left in a single file is reported as stale so the
 * lists never outgrow the tree.
 */

import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";

/** Codes intentionally used by several production files with one meaning. */
export const SHARED_ERROR_CODES = new Map([
  ["BRW-001", "browser driver failure (kernel Browser variant; ego-browser binary missing or invalid)"],
  ["BRW-010", "best-effort ego space cleanup failed"],
  ["BRW-012", "listing browser spaces failed"],
  ["BRW-021", "blocked internal/private browser destination"],
  ["BRW-034", "persisting the conversation browser space state failed"],
  ["BRW-042", "closing a browser page failed"],
  ["BRW-050", "ego browser binary unavailable"],
  ["CMP-040", "desktop access blocked by window privacy"],
  ["CMP-044", "requested capability unavailable in this shell"],
  ["CMP-052", "computer use driver unavailable"],
  ["CTX-012", "side chat reference does not fit the context window"],
  ["GIT-007", "git diff failed"],
  ["GIT-022", "post-commit verification failed"],
  ["GRD-005", "invalid regex in a guardrail rule"],
  ["GRD-012", "action denied by a user guard rule"],
  ["GRD-030", "path outside the bound workspace"],
  ["GRD-031", "fixed sensitive path baseline"],
  ["GRD-032", "configured deny prefix rule"],
  ["GRD-033", "fixed command safety rule"],
  ["GRD-034", "terminal working directory rejected"],
  ["GRD-042", "recording an edited file in the grounding ledger failed"],
  ["NET-001", "gateway request failed (kernel Gateway variant)"],
  ["NET-040", "outbound URL rejected by site policy"],
  ["NET-041", "outbound request to internal/private destination"],
  ["PLG-002", "plugin could not be started"],
  ["PLG-003", "plugin not enabled or not running"],
  ["PLG-004", "plugin process crashed or stopped"],
  ["PLG-005", "plugin emitted an invalid protocol payload"],
  ["PLG-007", "plugin call timed out"],
  ["PLG-010", "plugin files changed since registration"],
  ["PLG-011", "plugin disabled after a protocol defect"],
  ["PRM-020", "YOLO mode preconditions unmet (raised by the permission switch, logged when plan approval falls back to Collaborate)"],
  ["RUN-027", "the conversation could not be read while scheduling a turn's tool calls (logged by the batch, raised by desktop control)"],
  ["RUN-056", "run interrupted by process restart"],
  ["RUN-499", "run cancelled (kernel Cancelled variant)"],
  ["RUN-901", "isolated task panicked"],
  ["SSH-011", "reading SSH host state failed"],
  ["STO-010", "secret store fell back to the local file"],
  ["STO-012", "reading the local secret file failed"],
  ["STO-013", "writing the local secret file failed"],
  ["STO-014", "removing the local secret file failed"],
  ["STO-017", "keychain read more than once"],
  ["STO-025", "saved key entry written by a newer noexp, left unchanged"],
  ["STO-026", "saved key entry unreadable, left unchanged"],
  ["STO-031", "persisting terminal history failed"],
  ["TRC-002", "recording a run trace failed"],
  ["TRM-006", "terminal command exited non-zero"],
  ["TRM-020", "OS sandbox unavailable"],
  ["WKS-010", "workspace host driver not attached"],
  ["WKS-033", "bound workspace folder changed or unavailable"],
  ["WKS-035", "managed workspace reservation receipt problem"],
  ["WKS-040", "orphaned sub-run worktree cleanup at startup"],
]);

/**
 * Known collisions (two meanings, one code) whose split needs an edit in
 * `crates/drivers` or `crates/kernel/src/error.rs`, both outside GOV-023's
 * edit scope. Remove an entry once that side takes a fresh code.
 */
export const PENDING_ERROR_CODE_SPLITS = new Map([]);

const CODE_LITERAL = /"([A-Z]{2,4}-[0-9]{3})"/g;
const NOT_ERROR_CODES = new Set(["SHA-256"]);
const TEST_FILE = /^(tests|tests?_.*|.*_tests?)\.rs$/;

/**
 * Canonical error code module prefixes across all crates and docs/glossary.md.
 * Every production Rust error code literal must use a registered prefix so ad-hoc
 * prefixes cannot drift silently.
 */
export const CANONICAL_ERROR_PREFIXES = new Set([
  "ACC",
  "APP",
  "BRW",
  "CAP",
  "CFG",
  "CMP",
  "CTX",
  "GIT",
  "GRD",
  "HOK",
  "IPC",
  "MDL",
  "MEM",
  "MON",
  "NET",
  "PLG",
  "PRC",
  "PRM",
  "RUN",
  "SCH",
  "SPK",
  "SRV",
  "SSH",
  "STO",
  "STT",
  "TRC",
  "TRM",
  "TSK",
  "UI",
  "UPD",
  "VER",
  "VID",
  "WFL",
  "WKS",
]);

async function isDir(p) {
  try {
    return (await stat(p)).isDirectory();
  } catch (err) {
    // A missing tree is simply absent; any other I/O failure must fail the check, not skip code.
    if (err?.code === "ENOENT") return false;
    throw err;
  }
}

async function productionRustFiles(dir, out) {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name !== "tests") await productionRustFiles(full, out);
    } else if (entry.name.endsWith(".rs") && !TEST_FILE.test(entry.name)) {
      out.push(full);
    }
  }
  return out;
}

export async function checkErrorCodeMeanings(
  rootDir,
  stripRustTestModules,
  shared = SHARED_ERROR_CODES,
  pending = PENDING_ERROR_CODE_SPLITS,
  snapshot = null,
  prefixes = CANONICAL_ERROR_PREFIXES,
) {
  const findings = [];
  const sites = new Map();
  const scanLines = (relPath, lines) => {
    lines.forEach((line, index) => {
      if (line.trim().startsWith("//")) return;
      for (const match of line.matchAll(CODE_LITERAL)) {
        const code = match[1];
        if (NOT_ERROR_CODES.has(code)) continue;
        const prefix = code.slice(0, code.indexOf("-"));
        if (!prefixes.has(prefix)) {
          findings.push({
            rule: "error-code-meaning",
            file: relPath,
            line: index + 1,
            message: `unregistered error code prefix '${prefix}' in '${code}'; use a canonical prefix or register it in scripts/check-error-codes.mjs`,
          });
        }
        if (!sites.has(code)) sites.set(code, new Map());
        const files = sites.get(code);
        if (!files.has(relPath)) files.set(relPath, index + 1);
      }
    });
  };
  if (snapshot) {
    if (snapshot.hasDir("crates")) {
      const rsFiles = snapshot.filesUnder("crates/", new Set([".rs"]));
      for (const relPath of rsFiles) {
        const parts = relPath.split("/");
        if (parts.length < 4 || parts[2] !== "src") continue;
        const innerParts = parts.slice(3);
        if (innerParts.includes("tests") || TEST_FILE.test(parts[parts.length - 1])) continue;
        scanLines(relPath, snapshot.rustStrippedLines(relPath, stripRustTestModules));
      }
    }
  } else {
    const cratesDir = path.join(rootDir, "crates");
    const crates = (await isDir(cratesDir)) ? await readdir(cratesDir) : [];
    for (const crate of crates.sort()) {
      const srcDir = path.join(cratesDir, crate, "src");
      if (!(await isDir(srcDir))) continue;
      for (const file of (await productionRustFiles(srcDir, [])).sort()) {
        const relPath = path.relative(rootDir, file).split(path.sep).join("/");
        scanLines(relPath, stripRustTestModules(await readFile(file, "utf8")));
      }
    }
  }

  for (const [code, files] of [...sites].sort(([a], [b]) => a.localeCompare(b))) {
    if (files.size < 2 || shared.has(code) || pending.has(code)) continue;
    const where = [...files].map(([file, line]) => `${file}:${line}`).join(", ");
    for (const [file, line] of files) {
      findings.push({
        rule: "error-code-meaning",
        file,
        line,
        message: `error code '${code}' is defined in ${files.size} production files (${where}); give each meaning its own code or list it in scripts/check-error-codes.mjs (GOV-023)`,
      });
    }
  }
  for (const [code] of [...shared, ...pending]) {
    if (sites.get(code)?.size === 1) {
      findings.push({
        rule: "error-code-meaning",
        file: "scripts/check-error-codes.mjs",
        line: 1,
        message: `allowlisted error code '${code}' is now used by one production file only; remove its entry (GOV-023)`,
      });
    }
  }
  return { status: "active", severity: "error", findings };
}
