#!/usr/bin/env node
/**
 * 职责：仓库统一静态检查入口（`pnpm check`），单次构建只读 `RepoSnapshot` 并并发执行全部 22 项阻断规则与 Cargo 外部检查。
 * 边界与依赖：编排 `scripts/check-*.mjs` 与 `scripts/check-snapshot.mjs`，不修改仓库文件，对外保留全部导出函数签名兼容测试。
 * 核心不变量/约束：全部 22 项规则零放宽；所有检查共享只读快照且与 `cargo metadata`/`cargo fmt --all -- --check` 并行；输出键序与退出码语义保持完全一致。
 *
 * Stage 2/3 enforces blocking `error` gates for all 22 checks.
 * Pass `--strict` to also exit non-zero on warnings.
 * Pass `--json` to print machine-readable JSON output.
 */

import path from "node:path";
import { fileURLToPath } from "node:url";
import { createRepoSnapshot } from "./check-snapshot.mjs";
import { checkGlossaryCodeTerms } from "./check-glossary.mjs";
import { checkTestOnlyPublicExports } from "./check-exports.mjs";
import { checkTestTruthfulness } from "./check-test-truthfulness.mjs";
import { checkHotpathSleep } from "./check-hotpath-sleep.mjs";
import { checkErrorCodeMeanings } from "./check-error-codes.mjs";
import { checkMotionTransitions } from "./check-motion.mjs";
import { checkI18nCatalog } from "./check-i18n.mjs";
import { findLiteralCatches } from "./check-catch-literal.mjs";
import { findErrorStringification } from "./check-error-stringify.mjs";
import { checkKernelFileLines, isKernelSourceFile, KERNEL_MAX_FILE_LINES } from "./check-kernel-files.mjs";
import { checkRustFormatting } from "./check-rustfmt.mjs";
import { checkCrateManifests } from "./check-crate-deps.mjs";
import { scanProcessCommandImports } from "./check-process-imports.mjs";
import { checkPortDefaults } from "./check-port-defaults.mjs";
import { checkGrayBuildIsolation } from "./check-gray.mjs";
import { checkEnvRegistry } from "./check-env-registry.mjs";
import { checkToolNameLiterals } from "./check-tool-names.mjs";
import { checkPiSidecar } from "./check-pi-sidecar.mjs";

export {
  createRepoSnapshot,
  checkGlossaryCodeTerms,
  checkTestOnlyPublicExports,
  checkTestTruthfulness,
  checkHotpathSleep,
  checkMotionTransitions,
  checkI18nCatalog,
};

const MAX_FILE_LINES = 1000;

const SOURCE_EXTENSIONS = new Set([".rs", ".ts", ".tsx", ".js", ".mjs", ".css"]);
const RS_EXT = new Set([".rs"]);
const TS_EXT = new Set([".ts", ".tsx"]);
const FEATURE_EXT = new Set([".ts", ".tsx", ".js", ".mjs"]);
const UI_EXT = new Set([".ts", ".tsx", ".html"]);

/** STO-NO-KEYCHAIN-01 / ADR-017: only the shared 0600 store and per-palace key files may write credentials. */
const SECRET_FILE_WRITERS = ["crates/store/src/secrets.rs", "crates/store/src/memory/embedded.rs"];

/** INFRA-06: the one file in `drivers` that starts child processes (process group/job, tree kill, caps). */
const PROCESS_BOUNDARY = "crates/drivers/src/process.rs";

/**
 * Rule 3: `crates/core/src/` downward-only module hierarchy.
 * A module may only import modules with strictly lower rank (or itself).
 */
export const CORE_LAYER_ORDER = {
  orchestrate: 3,
  run: 2,
  prompt: 1,
  tools: 1,
  guard: 0,
  context: 0,
};

/**
 * Strip `#[cfg(test)]` tail module from Rust source so test-only helpers
 * do not trigger production code warnings.
 */
export function stripRustTestModules(content) {
  const lines = content.split("\n");
  const kept = [];
  let inCfgTestAttr = false;
  let skippingDepth = null;

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    const trimmed = line.trim();

    if (skippingDepth !== null) {
      for (const ch of line) {
        if (ch === "{") skippingDepth += 1;
        else if (ch === "}") skippingDepth -= 1;
      }
      kept.push("");
      if (skippingDepth <= 0) {
        skippingDepth = null;
      }
      continue;
    }

    if (/^#\[cfg\(test\)\]/.test(trimmed)) {
      inCfgTestAttr = true;
      kept.push("");
      continue;
    }

    if (inCfgTestAttr) {
      inCfgTestAttr = false;
      if (trimmed.includes("{")) {
        let depth = 0;
        for (const ch of line) {
          if (ch === "{") depth += 1;
          else if (ch === "}") depth -= 1;
        }
        kept.push("");
        skippingDepth = depth > 0 ? depth : null;
        continue;
      }
      // Single-line item like `mod tests;`
      kept.push("");
      continue;
    }

    kept.push(line);
  }
  return kept;
}

/**
 * 1. File size check (>1000 lines, Rule 10) — enforced (blocking). `.rs` files under
 *    `crates/kernel/src` are governed by rule 15 (1,500 lines per file, ADR-012) instead,
 *    so every file has exactly one size rule.
 */
export async function checkFileLineLimits(rootDir, snapshot = null) {
  const snap = snapshot ?? (await createRepoSnapshot(rootDir));
  const roots = ["src/", "src-tauri/src/", "src-tauri/tests/", "crates/", "tests/", "scripts/"];
  const findings = [];

  for (const prefix of roots) {
    for (const relPath of snap.filesUnder(prefix, SOURCE_EXTENSIONS)) {
      if (isKernelSourceFile(relPath)) continue;
      const text = snap.readText(relPath) ?? "";
      const lineCount = text.length === 0 ? 0 : text.split("\n").length;
      if (lineCount > MAX_FILE_LINES) {
        findings.push({
          rule: "file-size",
          file: relPath,
          line: lineCount,
          message: `${lineCount} lines (limit ${MAX_FILE_LINES})`,
        });
      }
    }
  }

  findings.sort((a, b) => b.line - a.line);
  return { status: "active", severity: "error", findings };
}

/**
 * 2. Crate dependency allowlist & external capability isolation (Rules 1 & 2) — enforced from Stage 2.
 */
export async function checkCrateDependencies(rootDir, snapshot = null, manifestFindingsPromise = null) {
  const snap = snapshot ?? (await createRepoSnapshot(rootDir));
  if (!snap.hasDir("crates")) {
    return {
      status: "reserved",
      note: "crates/ workspace not created yet (activated in Stage 2)",
      findings: [],
    };
  }

  // Rules 1 & 2 on the manifests, read through `cargo metadata` (CRATE-05, scripts/check-crate-deps.mjs).
  const manifestPromise = manifestFindingsPromise ?? checkCrateManifests(rootDir, snap);
  const sourceFindings = [];
  const processSpawnRe =
    /\b(?:std|tokio)::process::Command\b|\buse\s+(?:std|tokio)::process(?:::\{[^}]*\bCommand\b|::Command\b|;)/;

  for (const crateName of snap.childDirs("crates")) {
    if (!snap.hasFile(`crates/${crateName}/Cargo.toml`)) continue;

    // Rule 2: process spawning (std::process::Command / tokio::process::Command) is allowed only in `drivers`.
    // Credentials stay in approved file writers; no production crate may use the OS keychain.
    const crateSrcPrefix = `crates/${crateName}/src/`;
    for (const relPath of snap.filesUnder(crateSrcPrefix, RS_EXT)) {
      if (relPath.includes("/tests/")) continue;
      const lines = snap.rustStrippedLines(relPath, stripRustTestModules);
      const commandImports = scanProcessCommandImports(lines).lines;
      for (let i = 0; i < lines.length; i += 1) {
        const line = lines[i];
        const trimmed = line.trim();
        if (!trimmed || trimmed.startsWith("//")) continue;
        const at = { rule: "crate-deps", file: relPath, line: i + 1 };
        if (crateName !== "drivers" && (processSpawnRe.test(line) || commandImports.has(i))) {
          sourceFindings.push({ ...at, message: `process spawning is only allowed in crate 'drivers', found in '${crateName}'` });
        }
        if (/\bfor_file_backend\s*\(/.test(line) && !SECRET_FILE_WRITERS.includes(at.file)) {
          sourceFindings.push({ ...at, message: `secret files may only be written by ${SECRET_FILE_WRITERS.join(" and ")} (ADR-017); use the shared local credential store` });
        }
        if (/\bkeyring\s*::/.test(line)) {
          sourceFindings.push({ ...at, message: "production keyring calls are forbidden; credentials use the shared 0600 file store (STO-NO-KEYCHAIN-01)" });
        }
      }
    }

    if (crateName === "drivers") {
      sourceFindings.push(...checkDriverProcessBoundary(snap, processSpawnRe));
    }
  }

  const manifestFindings = await manifestPromise;
  return { status: "active", severity: "error", findings: [...manifestFindings, ...sourceFindings] };
}

/**
 * INFRA-06: inside `drivers`, `Command::new` (std or tokio) and process `Command` imports appear
 * only in `crates/drivers/src/process.rs`.
 */
function checkDriverProcessBoundary(snap, processSpawnRe) {
  const findings = [];
  if (!snap.hasFile(PROCESS_BOUNDARY)) {
    findings.push({
      rule: "crate-deps",
      file: PROCESS_BOUNDARY,
      line: 1,
      message: `${PROCESS_BOUNDARY} is missing: drivers must start every child process there (INFRA-06), and the boundary scan cannot pass without it`,
    });
  }
  const confinedBoundaries = [
    {
      dir: "crates/drivers/src/terminal",
      file: "crates/drivers/src/terminal/sandbox.rs",
      site: "sandbox.rs::spawn_sandboxed",
      label: "terminal",
      re: /\bprocess::(?:spawn|run|output|run_blocking)\s*\(/,
      calls: [],
    },
    {
      dir: "crates/drivers/src/pi",
      file: "crates/drivers/src/pi/sandbox.rs",
      site: "sandbox.rs::spawn_confined",
      label: "pi",
      re: /\bprocess::spawn\s*\(/,
      calls: [],
    },
  ];
  for (const relPath of snap.filesUnder("crates/drivers/src/", RS_EXT)) {
    if (relPath === PROCESS_BOUNDARY) continue;
    if (relPath.includes("/tests/") || path.basename(relPath) === "tests.rs") continue;
    const lines = snap.rustStrippedLines(relPath, stripRustTestModules);
    const imports = scanProcessCommandImports(lines);
    const aliasNew = [...imports.names].map((name) => new RegExp(`\\b${name}::new\\s*\\(`));
    for (let i = 0; i < lines.length; i += 1) {
      const trimmed = lines[i].trim();
      if (!trimmed || trimmed.startsWith("//")) continue;
      if (
        /\b(?:Std|Tokio)?Command::new\s*\(/.test(trimmed) ||
        processSpawnRe.test(trimmed) ||
        imports.lines.has(i) ||
        aliasNew.some((re) => re.test(trimmed))
      ) {
        findings.push({
          rule: "crate-deps",
          file: relPath,
          line: i + 1,
          message: `child processes are started only in ${PROCESS_BOUNDARY} (INFRA-06): ${trimmed}`,
        });
      }
      for (const b of confinedBoundaries) {
        if (relPath.startsWith(`${b.dir}/`) && b.re.test(trimmed)) {
          b.calls.push({ file: relPath, line: i + 1, text: trimmed });
        }
      }
    }
  }
  for (const b of confinedBoundaries) {
    if (!snap.hasDir(b.dir)) continue;
    for (const s of b.calls.filter((c) => c.file !== b.file)) {
      findings.push({
        rule: "crate-deps",
        file: s.file,
        line: s.line,
        message: `${b.label} command spawn outside ${b.site} (${s.text})`,
      });
    }
    const sandboxSpawns = b.calls.filter((c) => c.file === b.file);
    if (sandboxSpawns.length !== 1) {
      findings.push({
        rule: "crate-deps",
        file: b.file,
        line: sandboxSpawns[0]?.line ?? 1,
        message: `expected exactly 1 ${b.label} process::spawn site in ${b.site}, found ${sandboxSpawns.length}`,
      });
    }
  }
  return findings;
}

/**
 * 2b. `crates/core/src/` downward-only module layer check (Rule 3) — enforced from Stage 2.
 */
export async function checkCoreLayerDirection(rootDir, snapshot = null) {
  const snap = snapshot ?? (await createRepoSnapshot(rootDir));
  if (!snap.hasDir("crates/core/src")) {
    return {
      status: "reserved",
      note: "crates/core/src/ not created yet",
      findings: [],
    };
  }

  const findings = [];
  const prefix = "crates/core/src/";
  const crateRefRe = /\bcrate::([a-z_][a-z0-9_]*)\b/g;

  for (const relPath of snap.filesUnder(prefix, RS_EXT)) {
    const relFromCoreSrc = relPath.slice(prefix.length);
    if (!relFromCoreSrc.includes("/")) continue; // lib.rs
    const [ownMod] = relFromCoreSrc.split("/");
    if (ownMod === "tests" || !Object.hasOwn(CORE_LAYER_ORDER, ownMod)) continue;

    const ownRank = CORE_LAYER_ORDER[ownMod];
    const lines = snap.rustStrippedLines(relPath, stripRustTestModules);

    for (let i = 0; i < lines.length; i += 1) {
      const line = lines[i];
      const trimmed = line.trim();
      if (!trimmed || trimmed.startsWith("//")) continue;
      let match;
      crateRefRe.lastIndex = 0;
      while ((match = crateRefRe.exec(line)) !== null) {
        const targetMod = match[1];
        if (targetMod === ownMod || !Object.hasOwn(CORE_LAYER_ORDER, targetMod)) continue;
        const targetRank = CORE_LAYER_ORDER[targetMod];
        if (targetRank >= ownRank) {
          findings.push({
            rule: "core-layers",
            file: relPath,
            line: i + 1,
            message: `core module '${ownMod}' (layer ${ownRank}) must not reference '${targetMod}' (layer ${targetRank}); Rule 3 allows strictly downward calls only`,
          });
        }
      }
    }
  }

  return { status: "active", severity: "error", findings };
}

/**
 * 2c. Hand-written IPC DTO contract guard (A-04) — enforced from Stage 2.
 */
export async function checkHandwrittenIpcTypes(rootDir, snapshot = null) {
  const snap = snapshot ?? (await createRepoSnapshot(rootDir));
  const findings = [];
  if (snap.hasFile("src/types/ipc.ts")) {
    findings.push({
      rule: "handwritten-ipc-types",
      file: "src/types/ipc.ts",
      line: 1,
      message: "hand-written src/types/ipc.ts must be replaced by generated src/core/bindings/ (A-04)",
    });
  }
  return { status: "active", severity: "error", findings };
}

/**
 * 3. Frontend `features/` cross-import check (Rule 4) — enforced from Stage 3A.
 */
export async function checkFrontendFeatureIsolation(rootDir, snapshot = null) {
  const snap = snapshot ?? (await createRepoSnapshot(rootDir));
  if (!snap.hasDir("src/features")) {
    return {
      status: "reserved",
      note: "src/features/ not created yet (activated in Stage 3)",
      findings: [],
    };
  }

  const featuresDir = path.join(snap.root, "src", "features");
  const findings = [];
  const importRe = /(?:from\s+["']([^"']+)["']|import\s*\(\s*["']([^"']+)["']\s*\))/g;

  for (const ownFeature of snap.childDirs("src/features")) {
    for (const relPath of snap.filesUnder(`src/features/${ownFeature}/`, FEATURE_EXT)) {
      const absFile = path.join(snap.root, relPath);
      const lines = (snap.readText(relPath) ?? "").split("\n");
      for (let i = 0; i < lines.length; i += 1) {
        let match;
        importRe.lastIndex = 0;
        while ((match = importRe.exec(lines[i])) !== null) {
          const specifier = match[1] ?? match[2];
          const targetFeature = resolveImportedFeature(absFile, specifier, featuresDir);
          if (targetFeature && targetFeature !== ownFeature) {
            findings.push({
              rule: "feature-isolation",
              file: relPath,
              line: i + 1,
              message: `feature '${ownFeature}' imports from sibling feature '${targetFeature}' (${specifier})`,
            });
          }
        }
      }
    }
  }

  return { status: "active", severity: "error", findings };
}

function resolveImportedFeature(fromFile, specifier, featuresDir) {
  const aliasMatch = /^@\/features\/([^/]+)/.exec(specifier);
  if (aliasMatch) return aliasMatch[1];

  if (specifier.startsWith(".")) {
    const resolved = path.resolve(path.dirname(fromFile), specifier);
    const relativeToFeatures = path.relative(featuresDir, resolved);
    if (!relativeToFeatures.startsWith("..") && !path.isAbsolute(relativeToFeatures)) {
      const [featureName] = relativeToFeatures.split(path.sep);
      return featureName || null;
    }
  }
  return null;
}

const REGEX_PRECEDING_CHARS = new Set([..."(,=:[!&|?{};+-*%<>~^"]);
const REGEX_PRECEDING_WORDS = /\b(?:return|typeof|case|do|else|in|of|void|yield|await|delete|throw|new)$/;

/**
 * Blanks out comments, string literals, the literal parts of template strings and
 * regex literals in TS/TSX source, keeping `${...}` expressions and every newline,
 * so line-based scans see only executable code.
 */
function maskTsNonCode(text) {
  const out = text.split("");
  const blank = (i) => {
    if (out[i] !== "\n") out[i] = " ";
  };
  const templateDepths = [];
  let mode = "code";
  let lastSignificant = "";
  let lastWordEnd = "";
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i];
    const next = text[i + 1];
    if (mode === "line-comment") {
      if (ch === "\n") mode = "code";
      else blank(i);
      continue;
    }
    if (mode === "block-comment") {
      if (ch === "*" && next === "/") {
        blank(i);
        blank(i + 1);
        i += 1;
        mode = "code";
      } else {
        blank(i);
      }
      continue;
    }
    if (mode === "'" || mode === '"') {
      if (ch === "\n") {
        mode = "code";
      } else if (ch === "\\") {
        blank(i);
        blank(i + 1);
        i += 1;
      } else if (ch === mode) {
        mode = "code";
        lastSignificant = ch;
        lastWordEnd = "";
      } else {
        blank(i);
      }
      continue;
    }
    if (mode === "regex" || mode === "regex-class") {
      if (ch === "\n") {
        mode = "code";
      } else if (ch === "\\") {
        blank(i);
        blank(i + 1);
        i += 1;
      } else if (mode === "regex" && ch === "/") {
        mode = "code";
        lastSignificant = ch;
        lastWordEnd = "";
      } else {
        if (ch === "[") mode = "regex-class";
        else if (ch === "]" && mode === "regex-class") mode = "regex";
        blank(i);
      }
      continue;
    }
    if (mode === "template") {
      if (ch === "\\") {
        blank(i);
        blank(i + 1);
        i += 1;
      } else if (ch === "`") {
        mode = "code";
        lastSignificant = ch;
        lastWordEnd = "";
      } else if (ch === "$" && next === "{") {
        templateDepths.push(0);
        i += 1;
        mode = "code";
        lastSignificant = "{";
        lastWordEnd = "";
      } else {
        blank(i);
      }
      continue;
    }
    if (ch === "/" && next === "/") {
      mode = "line-comment";
      blank(i);
      continue;
    }
    if (ch === "/" && next === "*") {
      mode = "block-comment";
      blank(i);
      continue;
    }
    if (ch === "'" || ch === '"') {
      mode = ch;
      continue;
    }
    if (ch === "`") {
      mode = "template";
      continue;
    }
    if (ch === "/") {
      const startsRegex =
        lastSignificant === "" ||
        REGEX_PRECEDING_CHARS.has(lastSignificant) ||
        REGEX_PRECEDING_WORDS.test(lastWordEnd);
      if (startsRegex) {
        mode = "regex";
        continue;
      }
    }
    if (templateDepths.length > 0) {
      if (ch === "{") {
        templateDepths[templateDepths.length - 1] += 1;
      } else if (ch === "}") {
        if (templateDepths[templateDepths.length - 1] === 0) {
          templateDepths.pop();
          mode = "template";
          continue;
        }
        templateDepths[templateDepths.length - 1] -= 1;
      }
    }
    if (!/\s/.test(ch)) {
      lastSignificant = ch;
      lastWordEnd = /[A-Za-z0-9_$]/.test(ch) ? lastWordEnd + ch : "";
    }
  }
  return out.join("");
}

/** The client log interface; the only frontend module allowed to use `console` directly. */
const CLIENT_LOG_DIR = "src/core/log/";

/**
 * 4. Error swallowing, placeholder implementations, mocks in prod, debug output (Rules 13, 14, 18).
 */
export async function checkErrorSwallowingAndPlaceholders(rootDir, snapshot = null) {
  const snap = snapshot ?? (await createRepoSnapshot(rootDir));
  const findings = [];

  // Scan Rust production code
  for (const rustPrefix of ["src-tauri/src/", "crates/"]) {
    for (const relPath of snap.filesUnder(rustPrefix, RS_EXT)) {
      if (relPath.includes("/tests/")) continue;
      const lines = snap.rustStrippedLines(relPath, stripRustTestModules);

      for (let i = 0; i < lines.length; i += 1) {
        const line = lines[i];
        const trimmed = line.trim();
        if (!trimmed || trimmed.startsWith("//")) continue;

        if (/\blet\s+_\s*=/.test(line)) {
          findings.push({
            rule: "swallow-or-placeholder",
            file: relPath,
            line: i + 1,
            message: `discarded return value ('let _ = ...')`,
          });
        }
        if (/\.unwrap_or_default\s*\(/.test(line)) {
          findings.push({
            rule: "swallow-or-placeholder",
            file: relPath,
            line: i + 1,
            message: `fallback default may swallow error ('.unwrap_or_default()')`,
          });
        }
        if (/\b(todo|unimplemented)!\s*\(/.test(line)) {
          findings.push({
            rule: "swallow-or-placeholder",
            file: relPath,
            line: i + 1,
            message: `placeholder macro ('todo!' / 'unimplemented!')`,
          });
        }
        if (/\b(println|eprintln|dbg)!\s*\(/.test(line)) {
          findings.push({
            rule: "swallow-or-placeholder",
            file: relPath,
            line: i + 1,
            message: `debug stdout/stderr macro in production code`,
          });
        }
      }
    }
  }

  // Scan TypeScript/TSX production code.
  if (!snap.hasDir("src")) {
    findings.push({
      rule: "swallow-or-placeholder",
      file: "src",
      line: 0,
      message: `src/ is missing, so rule 7's TypeScript scans (empty catch, console, literal .catch, caught errors turned into text) checked nothing; run the check from the repository root`,
    });
  }
  for (const relFile of snap.filesUnder("src/", TS_EXT)) {
    const text = snap.readText(relFile) ?? "";
    const lines = text.split("\n");

    // Multi-line empty catch detection
    const emptyCatchRe = /\bcatch\s*(?:\([^)]*\))?\s*\{\s*(?:\/\/[^\n]*\n\s*)*\}/g;
    let match;
    while ((match = emptyCatchRe.exec(text)) !== null) {
      const lineNum = text.slice(0, match.index).split("\n").length;
      findings.push({
        rule: "swallow-or-placeholder",
        file: relFile,
        line: lineNum,
        message: `empty catch block swallows error`,
      });
    }

    const inClientLog = relFile.startsWith(CLIENT_LOG_DIR);
    const maskedCode = maskTsNonCode(text);
    const codeLines = maskedCode.split("\n");
    for (let i = 0; i < codeLines.length; i += 1) {
      const code = codeLines[i];
      if (inClientLog ? /\bconsole\.(log|debug)\s*\(/.test(code) : /(?<![.\w$])console\b/.test(code)) {
        findings.push({
          rule: "swallow-or-placeholder",
          file: relFile,
          line: i + 1,
          message: inClientLog
            ? `debug console output ('console.log' / 'console.debug')`
            : `direct console use; log through logWarn/logError from ${CLIENT_LOG_DIR}`,
        });
      }
    }

    for (let i = 0; i < lines.length; i += 1) {
      const line = lines[i];
      const trimmed = line.trim();
      if (!trimmed || trimmed.startsWith("//") || trimmed.startsWith("*")) continue;

      if (/\bdebugger\b/.test(line)) {
        findings.push({
          rule: "swallow-or-placeholder",
          file: relFile,
          line: i + 1,
          message: `debugger statement`,
        });
      }
    }
    for (const line of findLiteralCatches(maskedCode)) {
      findings.push({
        rule: "swallow-or-placeholder",
        file: relFile,
        line,
        message: `promise '.catch' callback only yields a literal, hiding the rejection; log it and show the error`,
      });
    }
    for (const line of findErrorStringification(maskedCode)) {
      findings.push({
        rule: "swallow-or-placeholder",
        file: relFile,
        line,
        message: `caught error turned into text by hand (String(err), \`\${err}\`, err.toString()); keep the error and present it through describeAppError`,
      });
    }
  }

  return { status: "active", severity: "error", findings };
}

/**
 * 5. Production mock implementation scan (Rule 18 / A-05) — enforced (blocking) from Stage 1.
 */
export async function checkProdMocks(rootDir, snapshot = null) {
  const snap = snapshot ?? (await createRepoSnapshot(rootDir));
  const findings = [];

  for (const rustPrefix of ["src-tauri/src/", "crates/"]) {
    for (const relPath of snap.filesUnder(rustPrefix, RS_EXT)) {
      if (relPath.includes("/tests/")) continue;
      const raw = snap.readText(relPath) ?? "";
      if (!raw.includes("Mock")) continue;
      const lines = snap.rustStrippedLines(relPath, stripRustTestModules);

      for (let i = 0; i < lines.length; i += 1) {
        const line = lines[i];
        const trimmed = line.trim();
        if (!trimmed || trimmed.startsWith("//")) continue;

        if (/\bstruct\s+Mock[A-Z]\w*/.test(line)) {
          findings.push({
            rule: "prod-mocks",
            file: relPath,
            line: i + 1,
            message: `mock implementation compiled into production code (${trimmed})`,
          });
        }
      }
    }
  }

  return { status: "active", severity: "error", findings };
}

/**
 * 6. UI internal / deprecated terms scan (Section 3: harness, HITL, offload, Prism).
 */
export async function checkUiInternalTerms(rootDir, snapshot = null) {
  const snap = snapshot ?? (await createRepoSnapshot(rootDir));
  const findings = [];
  const uiFiles = [];

  for (const sub of [
    "src/components/",
    "src/features/",
    "src/app/",
    "src/ui/",
    "src/core/i18n/",
    "src/lib/i18n/",
  ]) {
    uiFiles.push(...snap.filesUnder(sub, UI_EXT));
  }
  for (const single of ["src/App.tsx", "src/lib/i18n.ts", "index.html"]) {
    if (snap.hasFile(single)) uiFiles.push(single);
  }

  const termPatterns = [
    { term: "harness", re: /\bharness\b/i },
    { term: "HITL", re: /\bHITL\b/i },
    { term: "offload", re: /\boffload(?:ed|ing|s)?\b/i },
    { term: "Prism", re: /\bPrism\b/ },
  ];
  const anyTermRe = /\b(?:harness|HITL|offload(?:ed|ing|s)?|Prism)\b/i;

  // Match string literals or JSX text nodes that contain internal jargon
  const stringOrTextRe = /(["'`])((?:\\.|(?!\1).)*)\1|>([^<>{}]+)</g;

  for (const relPath of uiFiles) {
    const ext = path.extname(relPath);
    if (!UI_EXT.has(ext)) continue;
    const text = snap.readText(relPath) ?? "";
    if (!anyTermRe.test(text)) continue;

    const isI18nDict =
      relPath === "src/lib/i18n.ts" ||
      relPath.startsWith("src/lib/i18n/") ||
      relPath.startsWith("src/core/i18n/");
    const lines = text.split("\n");

    for (let i = 0; i < lines.length; i += 1) {
      const line = lines[i];
      const trimmed = line.trim();
      if (!trimmed || trimmed.startsWith("//") || trimmed.startsWith("import ")) continue;

      // In i18n dictionaries, inspect only the translation value (after `:`), not the key.
      const scanLine =
        isI18nDict && /^\s*["'][^"']+["']\s*:/.test(line)
          ? line.slice(line.indexOf(":") + 1)
          : line;

      const snippets = [];
      let match;
      stringOrTextRe.lastIndex = 0;
      while ((match = stringOrTextRe.exec(scanLine)) !== null) {
        const snippet = (match[2] ?? match[3] ?? "").trim();
        if (snippet) snippets.push(snippet);
      }

      // Also catch standalone multiline JSX text lines (e.g. `  Test HITL`)
      if (
        ext === ".tsx" &&
        snippets.length === 0 &&
        !/^[/*<>{}()[\];.,]/.test(trimmed) &&
        !/[=<>{};()]/.test(trimmed)
      ) {
        snippets.push(trimmed);
      }

      if (snippets.length === 0) continue;

      const seenTermsOnLine = new Set();
      for (const snippet of snippets) {
        // Ignore pure CSS variable names or dotted i18n keys
        if (/^--[a-z0-9-]+$/i.test(snippet)) continue;
        if (/^[a-z0-9_-]+(?:\.[a-z0-9_-]+)+$/i.test(snippet)) continue;
        for (const { term, re } of termPatterns) {
          if (seenTermsOnLine.has(term)) continue;
          if (re.test(snippet)) {
            seenTermsOnLine.add(term);
            const preview = snippet.length > 60 ? `${snippet.slice(0, 57)}...` : snippet;
            findings.push({
              rule: "ui-internal-terms",
              file: relPath,
              line: i + 1,
              message: `UI text contains forbidden/deprecated term '${term}': "${preview}"`,
            });
          }
        }
      }
    }
  }

  return { status: "active", severity: "error", findings };
}

export async function runAllChecks(rootDir) {
  // Start external Cargo commands immediately in parallel with single-pass RepoSnapshot build.
  const rustfmtPromise = checkRustFormatting(rootDir);
  const manifestFindingsPromise = checkCrateManifests(rootDir);
  const snapshot = await createRepoSnapshot(rootDir);

  const [
    fileSize,
    prodMocks,
    crateDeps,
    coreLayers,
    handwrittenIpcTypes,
    featureIsolation,
    swallowOrPlaceholder,
    uiInternalTerms,
    glossaryTerms,
    testOnlyExports,
    testTruthfulness,
    hotpathSleep,
    errorCodeMeaning,
    motionTransitions,
    kernelFileSize,
    i18nCatalog,
    rustfmt,
    portDefaults,
    grayBuild,
    envRegistry,
    toolNameLiterals,
    piSidecar,
  ] = await Promise.all([
    checkFileLineLimits(rootDir, snapshot),
    checkProdMocks(rootDir, snapshot),
    checkCrateDependencies(rootDir, snapshot, manifestFindingsPromise),
    checkCoreLayerDirection(rootDir, snapshot),
    checkHandwrittenIpcTypes(rootDir, snapshot),
    checkFrontendFeatureIsolation(rootDir, snapshot),
    checkErrorSwallowingAndPlaceholders(rootDir, snapshot),
    checkUiInternalTerms(rootDir, snapshot),
    checkGlossaryCodeTerms(rootDir, snapshot),
    checkTestOnlyPublicExports(rootDir, stripRustTestModules, snapshot),
    checkTestTruthfulness(rootDir, stripRustTestModules, snapshot),
    checkHotpathSleep(rootDir, stripRustTestModules, snapshot),
    checkErrorCodeMeanings(rootDir, stripRustTestModules, undefined, undefined, snapshot),
    checkMotionTransitions(rootDir, snapshot),
    checkKernelFileLines(rootDir, KERNEL_MAX_FILE_LINES, snapshot),
    checkI18nCatalog(rootDir, snapshot),
    rustfmtPromise,
    checkPortDefaults(rootDir, snapshot),
    checkGrayBuildIsolation(rootDir, snapshot),
    checkEnvRegistry(rootDir, stripRustTestModules, snapshot),
    checkToolNameLiterals(rootDir, stripRustTestModules, snapshot),
    checkPiSidecar(rootDir),
  ]);

  const results = {
    "file-size": fileSize,
    "prod-mocks": prodMocks,
    "crate-deps": crateDeps,
    "core-layers": coreLayers,
    "handwritten-ipc-types": handwrittenIpcTypes,
    "feature-isolation": featureIsolation,
    "swallow-or-placeholder": swallowOrPlaceholder,
    "ui-internal-terms": uiInternalTerms,
    "glossary-terms": glossaryTerms,
    "test-only-exports": testOnlyExports,
    "test-truthfulness": testTruthfulness,
    "hotpath-sleep": hotpathSleep,
    "error-code-meaning": errorCodeMeaning,
    "motion-transitions": motionTransitions,
    "kernel-file-size": kernelFileSize,
    "i18n-catalog": i18nCatalog,
    rustfmt,
    "port-defaults": portDefaults,
    "gray-build": grayBuild,
    "env-registry": envRegistry,
    "tool-name-literals": toolNameLiterals,
    "pi-sidecar": piSidecar,
  };

  let totalErrors = 0;
  let totalWarnings = 0;
  for (const check of Object.values(results)) {
    if (check.status !== "active") continue;
    if (check.severity === "error") {
      totalErrors += check.findings.length;
    } else {
      totalWarnings += check.findings.length;
    }
  }

  return {
    stage: 3,
    mode: "stage3-enforced",
    totalErrors,
    totalWarnings,
    totalFindings: totalErrors + totalWarnings,
    checks: results,
  };
}

function printReport(report) {
  const labels = {
    "file-size": "1. File size limit (>1000 lines, Rule 10; crates/kernel/src files use rule 15) [ENFORCED]",
    "prod-mocks": "2. Production mock implementations (Rule 18 / A-05) [ENFORCED]",
    "crate-deps": "3. Crate dependency allowlist & capability isolation (Rules 1 & 2) [ENFORCED]",
    "core-layers": "4. Core internal downward-only module direction (Rule 3) [ENFORCED]",
    "handwritten-ipc-types": "5. No hand-written src/types/ipc.ts (Rule 5 / A-04) [ENFORCED]",
    "feature-isolation": "6. Frontend features/ cross-imports (Rule 4) [ENFORCED]",
    "swallow-or-placeholder": "7. Error swallowing, placeholders & debug output (Rules 13/14/18) [ENFORCED]",
    "ui-internal-terms": "8. UI internal / deprecated terms: harness, HITL, offload, Prism (Sec 3) [ENFORCED]",
    "glossary-terms": "9. Glossary code terminology alignment (M12 #2 / docs/glossary.md) [ENFORCED]",
    "test-only-exports": "10. Unused / test-only public exports (Item 2.5 / M12 #5) [ENFORCED]",
    "test-truthfulness": "11. Test truthfulness: no source-file reading in tests/ or Rust test code (Card 2.5 #1 / GOV-044) [ENFORCED]",
    "hotpath-sleep": "12. Zero sleep on Send -> gateway hot path (Card 3 / M13 #6) [ENFORCED]",
    "error-code-meaning": "13. One meaning per error code across production files (GOV-023) [ENFORCED]",
    "motion-transitions": "14. No transition-all in src/ and no inlined copy of PRESS_TRANSITION outside src/ui; animate only the properties that change (MOTION-01) [ENFORCED]",
    "kernel-file-size": `15. Each crates/kernel/src file within ${KERNEL_MAX_FILE_LINES.toLocaleString("en-US")} lines, subdirectories included, no total limit (AGENTS.md / ADR-012) [ENFORCED]`,
    "i18n-catalog": "16. Every UI text key in src/core/i18n/catalog has non-empty en, zhCN and zhTW text with the same placeholders, sits in its namespace's file, and is merged into the lookup (HOTSPOT-I18N-01) [ENFORCED]",
    rustfmt: "17. Rust workspace formatted with rustfmt: cargo fmt --all -- --check passes; cargo or rustfmt missing fails (LINT-FMT-01) [ENFORCED]",
    "port-defaults": "18. No kernel port trait method in any .rs file under crates/kernel/src (subdirectories included) has a default body that never uses self, or that returns a literal or literal-wrapped value (Ok(\"p1\".into()), format!(\"p1\"), vec![], false) in any return position (tail, any return, if/else and match arm tails); finding no trait at all fails; let-bound literals and argument-dropping delegation are not traced, review those by hand (INFRA-01, INFRA-01c) [ENFORCED]",
    "gray-build": "21. Release is always the official gateway: gray only through the kernel/app/desktop/server pass-through features, never in release.yml, the package.json scripts it runs or .cargo/config.toml, no --all-features in a release, gray bundle with its own identifier and no updater (NC-CL-01 / ADR-016) [ENFORCED]",
    "env-registry": "19. No \"NOEXP_ literal in production Rust under crates/*/src outside crates/kernel/src/env.rs (tests/, tests.rs and #[cfg(test)] modules exempt), every registry entry readable, and the README environment variable table equal to the one generated from the registry (XC-10) [ENFORCED]",
    "tool-name-literals": "20. Built-in tool-name string literals appear only in crates/core/src/tools/registry.rs; production Rust elsewhere uses the registry's constants or descriptors (tests and comments are not scanned; no file is exempt) (CORE-02) [ENFORCED]",
    "pi-sidecar": "22. The pinned pi sidecar manifest, checksums, license and any local install are complete and verify; no binary is committed (PI-CORE-01 / ADR-018) [ENFORCED]",
  };

  console.log(`=== noexp pnpm check (Stage ${report.stage}: ${report.mode}) ===\n`);
  for (const [key, result] of Object.entries(report.checks)) {
    const title = labels[key] ?? key;
    if (result.status === "reserved") {
      console.log(`[RESERVED] ${title}\n  -> ${result.note}\n`);
      continue;
    }
    const count = result.findings.length;
    const isError = result.severity === "error";
    const tag = count === 0 ? "OK" : `${isError ? "FAIL" : "WARN"} (${count})`;
    console.log(`[${tag}] ${title}`);
    for (const f of result.findings) {
      console.log(`  - ${f.file}:${f.line}  ${f.message}`);
    }
    console.log("");
  }

  console.log(
    `Summary: ${report.totalErrors} error(s), ${report.totalWarnings} warning(s) across ${Object.keys(report.checks).length} checks.`
  );
}

async function main() {
  const args = new Set(process.argv.slice(2));
  const rootDir = path.resolve(".");
  const report = await runAllChecks(rootDir);

  if (args.has("--json")) {
    console.log(JSON.stringify(report, null, 2));
  } else {
    printReport(report);
  }

  if (report.totalErrors > 0 || (args.has("--strict") && report.totalFindings > 0)) {
    process.exitCode = 1;
  }
}

const isCliEntry =
  process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isCliEntry) {
  main().catch((err) => {
    console.error("pnpm check failed unexpectedly:", err);
    process.exitCode = 1;
  });
}
