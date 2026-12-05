#!/usr/bin/env node
/**
 * 职责：仓库统一静态检查入口（`pnpm check`），单次构建只读 `RepoSnapshot` 并并发执行全部 23 项阻断规则与 Cargo 外部检查。
 * 边界与依赖：编排 `scripts/check-*.mjs` 与 `scripts/check-snapshot.mjs`，不修改仓库文件，对外保留全部导出函数签名兼容测试。
 * 核心不变量/约束：全部 23 项规则零放宽；所有检查共享只读快照且与 `cargo metadata`/`cargo fmt --all -- --check` 并行；输出键序与退出码语义保持完全一致。
 *
 * Stage 2/3 enforces blocking `error` gates for all 23 checks.
 * Pass `--strict` to also exit non-zero on warnings.
 * Pass `--json` to print machine-readable JSON output.
 */

import path from "node:path";
import { fileURLToPath } from "node:url";
import { createRepoSnapshot } from "./check-snapshot.mjs";
import { maskRustCode, maskTsNonCode } from "./check-mask.mjs";
import { checkGlossaryCodeTerms } from "./check-glossary.mjs";
import { checkTestOnlyPublicExports, isRustTestFile } from "./check-exports.mjs";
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
import { checkHardcodedSecrets } from "./check-secrets.mjs";
import { checkRepoHygiene } from "./check-repo-hygiene.mjs";
import {
  CORE_LAYER_ORDER,
  checkCoreLayerDirection as checkCoreLayerDirectionWithStrip,
  checkFrontendFeatureIsolation,
} from "./check-layers.mjs";

export {
  createRepoSnapshot,
  CORE_LAYER_ORDER,
  checkFrontendFeatureIsolation,
  checkGlossaryCodeTerms,
  checkTestOnlyPublicExports,
  checkTestTruthfulness,
  checkHotpathSleep,
  checkMotionTransitions,
  checkI18nCatalog,
  checkHardcodedSecrets,
  checkRepoHygiene,
};

export function checkCoreLayerDirection(rootDir, snapshot = null) {
  return checkCoreLayerDirectionWithStrip(rootDir, stripRustTestModules, snapshot);
}

const MAX_FILE_LINES = 1000;

const SOURCE_EXTENSIONS = new Set([".rs", ".ts", ".tsx", ".js", ".mjs", ".css"]);
const RS_EXT = new Set([".rs"]);
const TS_EXT = new Set([".ts", ".tsx"]);
const UI_EXT = new Set([".ts", ".tsx", ".html"]);

/** ADR-017: the single secret store's own 0600 fallback and the per-palace key files are the only secret files. */
const SECRET_FILE_WRITERS = ["crates/store/src/secrets.rs", "crates/store/src/memory/embedded.rs"];

/** AGENTS.md: the one file in `store` allowed to construct an OS keychain entry (at most 1 site). */
const KEYRING_BOUNDARY = "crates/store/src/secrets.rs";

/** INFRA-06: the one file in `drivers` that starts child processes (process group/job, tree kill, caps). */
const PROCESS_BOUNDARY = "crates/drivers/src/process.rs";

function countLines(text) {
  if (text.length === 0) return 0;
  const parts = text.split("\n").length;
  return text.endsWith("\n") ? parts - 1 : parts;
}

/**
 * Strip `#[cfg(test)]` items/modules from Rust source so test-only helpers
 * do not trigger production code warnings. Uses `maskRustCode` so braces inside
 * string/char literals or comments never corrupt depth tracking, and supports
 * multiple attributes between `#[cfg(test)]` and the item body.
 */
export function stripRustTestModules(content) {
  const rawLines = content.split("\n");
  const maskedLines = maskRustCode(content).split("\n");
  const kept = [];
  let inCfgTestItem = false;
  let skippingDepth = null;

  for (let i = 0; i < rawLines.length; i += 1) {
    const raw = rawLines[i];
    const masked = maskedLines[i] ?? "";
    const trimmedMasked = masked.trim();

    if (skippingDepth !== null) {
      for (const ch of masked) {
        if (ch === "{") skippingDepth += 1;
        else if (ch === "}") skippingDepth -= 1;
      }
      kept.push("");
      if (skippingDepth <= 0) {
        skippingDepth = null;
      }
      continue;
    }

    if (/^#\[cfg\(test\)\]/.test(trimmedMasked)) {
      kept.push("");
      const rest = trimmedMasked.replace(/^#\[cfg\(test\)\]\s*/, "");
      if (!rest || rest.startsWith("#[")) {
        inCfgTestItem = true;
        continue;
      }
      if (rest.includes("{")) {
        let depth = 0;
        for (const ch of rest) {
          if (ch === "{") depth += 1;
          else if (ch === "}") depth -= 1;
        }
        skippingDepth = depth > 0 ? depth : null;
      } else if (!rest.includes(";")) {
        inCfgTestItem = true;
      }
      continue;
    }

    if (inCfgTestItem) {
      kept.push("");
      if (!trimmedMasked || trimmedMasked.startsWith("#[")) {
        continue;
      }
      if (masked.includes("{")) {
        let depth = 0;
        for (const ch of masked) {
          if (ch === "{") depth += 1;
          else if (ch === "}") depth -= 1;
        }
        inCfgTestItem = false;
        skippingDepth = depth > 0 ? depth : null;
        continue;
      }
      if (masked.includes(";")) {
        inCfgTestItem = false;
      }
      continue;
    }

    kept.push(raw);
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
  const roots = [
    "src/",
    "src-tauri/src/",
    "src-tauri/tests/",
    "crates/",
    "tests/",
    "scripts/",
    "bench/",
    "clients/",
  ];
  const findings = [];

  for (const prefix of roots) {
    for (const relPath of snap.filesUnder(prefix, SOURCE_EXTENSIONS)) {
      if (isKernelSourceFile(relPath)) continue;
      if (relPath.startsWith("bench/results/")) continue;
      const text = snap.readText(relPath) ?? "";
      const lineCount = countLines(text);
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
    /\b(?:std|tokio)::process::Command\b|\buse\s+(?:std|tokio)::process(?:::\{[^}]*\bCommand\b|::Command\b|\s+as\s+\w+\s*;|;)/;
  const keyringEntryRe = /\bkeyring::Entry::new\s*\(/;
  const keyringBoundarySites = [];

  for (const crateName of snap.childDirs("crates")) {
    if (!snap.hasFile(`crates/${crateName}/Cargo.toml`)) continue;

    // Rule 2: process spawning (std::process::Command / tokio::process::Command) is allowed only in `drivers`.
    // Keychain capability (ADR-017 / AGENTS.md): `for_file_backend` only in SECRET_FILE_WRITERS;
    // `keyring::Entry::new` only in KEYRING_BOUNDARY (at most 1 site).
    const crateSrcPrefix = `crates/${crateName}/src/`;
    for (const relPath of snap.filesUnder(crateSrcPrefix, RS_EXT)) {
      if (relPath.includes("/tests/") || isRustTestFile(relPath)) continue;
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
          sourceFindings.push({ ...at, message: `secret files may only be written by ${SECRET_FILE_WRITERS.join(" and ")} (ADR-017); store other keys in the single keychain entry` });
        }
        if (keyringEntryRe.test(line)) {
          if (relPath !== KEYRING_BOUNDARY) {
            sourceFindings.push({
              ...at,
              message: `OS keychain entry creation ('keyring::Entry::new') is only allowed in ${KEYRING_BOUNDARY} (AGENTS.md single keychain entry)`,
            });
          } else {
            keyringBoundarySites.push(i + 1);
          }
        }
      }
    }

    if (crateName === "drivers") {
      sourceFindings.push(...checkDriverProcessBoundary(snap, processSpawnRe));
    }
  }

  if (keyringBoundarySites.length > 1) {
    sourceFindings.push({
      rule: "crate-deps",
      file: KEYRING_BOUNDARY,
      line: keyringBoundarySites[1],
      message: `expected at most 1 'keyring::Entry::new' site in ${KEYRING_BOUNDARY}, found ${keyringBoundarySites.length} (lines ${keyringBoundarySites.join(", ")})`,
    });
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
  const sandboxFile = "crates/drivers/src/terminal/sandbox.rs";
  const terminalSpawns = [];
  for (const relPath of snap.filesUnder("crates/drivers/src/", RS_EXT)) {
    if (relPath === PROCESS_BOUNDARY) continue;
    if (relPath.includes("/tests/") || isRustTestFile(relPath)) continue;
    const lines = snap.rustStrippedLines(relPath, stripRustTestModules);
    const imports = scanProcessCommandImports(lines);
    const aliasNew = [...imports.names].map(
      (name) => new RegExp(`\\b${name.replace(/::/g, "\\s*::\\s*")}\\s*::\\s*new\\s*\\(`),
    );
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
      if (relPath.startsWith("crates/drivers/src/terminal/") && /\bprocess::(?:spawn|run|output|run_blocking)\s*\(/.test(trimmed)) {
        terminalSpawns.push({ file: relPath, line: i + 1, text: trimmed });
      }
    }
  }
  if (!snap.hasDir("crates/drivers/src/terminal")) return findings;
  for (const s of terminalSpawns.filter((s) => s.file !== sandboxFile)) {
    findings.push({
      rule: "crate-deps",
      file: s.file,
      line: s.line,
      message: `terminal command spawn outside sandbox.rs::spawn_sandboxed (${s.text})`,
    });
  }
  const sandboxSpawns = terminalSpawns.filter((s) => s.file === sandboxFile);
  if (sandboxSpawns.length !== 1) {
    findings.push({
      rule: "crate-deps",
      file: sandboxFile,
      line: sandboxSpawns[0]?.line ?? 1,
      message: `expected exactly 1 terminal process::spawn site in sandbox.rs::spawn_sandboxed, found ${sandboxSpawns.length}`,
    });
  }
  return findings;
}

/**
 * 2c. Hand-written IPC DTO contract guard & zero-bigint binding check (Rule 5 / A-04 / AGENTS.md).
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
  for (const relPath of snap.filesUnder("src/core/bindings/", TS_EXT)) {
    const raw = snap.readText(relPath) ?? "";
    if (!raw.includes("bigint")) continue;
    const maskedLines = maskTsNonCode(raw).split("\n");
    for (let i = 0; i < maskedLines.length; i += 1) {
      if (/\bbigint\b/.test(maskedLines[i])) {
        findings.push({
          rule: "handwritten-ipc-types",
          file: relPath,
          line: i + 1,
          message: `generated binding contains 'bigint'; annotate u64/usize fields in Rust with #[ts(type = "number")] (AGENTS.md)`,
        });
      }
    }
  }
  return { status: "active", severity: "error", findings };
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
    const inClientLog = relFile.startsWith(CLIENT_LOG_DIR);
    const maskedCode = maskTsNonCode(text);
    const codeLines = maskedCode.split("\n");

    // Multi-line empty catch detection on masked code (catches `catch (e) { /* comment */ }`).
    const emptyCatchRe = /\bcatch\s*(?:\([^)]*\))?\s*\{\s*\}/g;
    let match;
    while ((match = emptyCatchRe.exec(maskedCode)) !== null) {
      const lineNum = maskedCode.slice(0, match.index).split("\n").length;
      findings.push({
        rule: "swallow-or-placeholder",
        file: relFile,
        line: lineNum,
        message: `empty catch block swallows error`,
      });
    }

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
      if (/\bdebugger\b/.test(code)) {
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
 * 5. Production mock/stub/fake implementation scan (Rule 18 / A-05 / AGENTS.md) — enforced (blocking).
 */
export async function checkProdMocks(rootDir, snapshot = null) {
  const snap = snapshot ?? (await createRepoSnapshot(rootDir));
  const findings = [];
  const rustMockRe = /\b(?:struct|enum|trait|type)\s+(?:Mock|Stub|Fake)[A-Z]\w*/;
  const tsMockRe =
    /\b(?:class|interface|type|enum)\s+(?:Mock|Stub|Fake)[A-Z]\w*|\b(?:const|let|function)\s+(?:mock|stub|fake)[A-Z]\w*/;

  for (const rustPrefix of ["src-tauri/src/", "crates/"]) {
    for (const relPath of snap.filesUnder(rustPrefix, RS_EXT)) {
      if (relPath.includes("/tests/") || isRustTestFile(relPath)) continue;
      const raw = snap.readText(relPath) ?? "";
      if (!raw.includes("Mock") && !raw.includes("Stub") && !raw.includes("Fake")) continue;
      const prodLines = snap.rustStrippedLines(relPath, stripRustTestModules);
      const maskedLines = maskRustCode(prodLines.join("\n")).split("\n");

      for (let i = 0; i < maskedLines.length; i += 1) {
        const trimmed = maskedLines[i].trim();
        if (!trimmed) continue;
        if (rustMockRe.test(trimmed)) {
          findings.push({
            rule: "prod-mocks",
            file: relPath,
            line: i + 1,
            message: `mock/stub/fake implementation compiled into production code (${prodLines[i].trim()})`,
          });
        }
      }
    }
  }

  for (const relPath of snap.filesUnder("src/", TS_EXT)) {
    if (relPath.startsWith("src/core/bindings/")) continue;
    const raw = snap.readText(relPath) ?? "";
    if (!/(?:Mock|Stub|Fake|mock|stub|fake)[A-Z]/.test(raw)) continue;
    const rawLines = raw.split("\n");
    const maskedLines = maskTsNonCode(raw).split("\n");
    for (let i = 0; i < maskedLines.length; i += 1) {
      const trimmed = maskedLines[i].trim();
      if (!trimmed) continue;
      if (tsMockRe.test(trimmed)) {
        findings.push({
          rule: "prod-mocks",
          file: relPath,
          line: i + 1,
          message: `mock/stub/fake implementation in production frontend code (${rawLines[i].trim()})`,
        });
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
    { term: "rolling summary", re: /\brolling summar(?:y|ies)\b/i },
    { term: "滚动摘要", re: /滚动摘要/ },
    { term: "滾動摘要", re: /滾動摘要/ },
    { term: "Live Studio", re: /\bLive Studio\b/i },
  ];
  const anyTermRe =
    /\b(?:harness|HITL|offload(?:ed|ing|s)?|Prism|rolling summar(?:y|ies)|Live Studio)\b|滚动摘要|滾動摘要/i;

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
    envRegistry,
    toolNameLiterals,
    grayBuild,
    hardcodedSecrets,
    repoHygiene,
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
    checkEnvRegistry(rootDir, stripRustTestModules, snapshot),
    checkToolNameLiterals(rootDir, stripRustTestModules, snapshot),
    checkGrayBuildIsolation(rootDir, snapshot),
    checkHardcodedSecrets(rootDir, stripRustTestModules, snapshot),
    checkRepoHygiene(rootDir, snapshot),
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
    "env-registry": envRegistry,
    "tool-name-literals": toolNameLiterals,
    "gray-build": grayBuild,
    "hardcoded-secrets": hardcodedSecrets,
    "repo-hygiene": repoHygiene,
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
    "prod-mocks": "2. Production mock/stub/fake implementations (Rule 18 / A-05) [ENFORCED]",
    "crate-deps": "3. Crate dependency allowlist, capability, process & keychain isolation (Rules 1 & 2) [ENFORCED]",
    "core-layers": "4. Core internal downward-only module direction (Rule 3) [ENFORCED]",
    "handwritten-ipc-types": "5. No hand-written src/types/ipc.ts and zero bigint in src/core/bindings/ (Rule 5 / A-04) [ENFORCED]",
    "feature-isolation": "6. Frontend 4-layer DAG & features/ zero cross-imports (Rule 4) [ENFORCED]",
    "swallow-or-placeholder": "7. Error swallowing, placeholders & debug output (Rules 13/14/18) [ENFORCED]",
    "ui-internal-terms": "8. UI internal / deprecated terms: harness, HITL, offload, Prism, rolling summary, Live Studio (Sec 3) [ENFORCED]",
    "glossary-terms": "9. Glossary code terminology alignment (M12 #2 / docs/glossary.md) [ENFORCED]",
    "test-only-exports": "10. Unused / test-only public exports (Item 2.5 / M12 #5) [ENFORCED]",
    "test-truthfulness": "11. Test truthfulness: no source-file reading in tests/ or Rust test code (Card 2.5 #1 / GOV-044) [ENFORCED]",
    "hotpath-sleep": "12. Zero sleep on Send -> gateway hot path (Card 3 / M13 #6) [ENFORCED]",
    "error-code-meaning": "13. One meaning per error code & canonical prefix allowlist across production files (GOV-023) [ENFORCED]",
    "motion-transitions": "14. No transition-all in src/ and no inlined copy of PRESS_TRANSITION outside src/ui; animate only the properties that change (MOTION-01) [ENFORCED]",
    "kernel-file-size": `15. Each crates/kernel/src file within ${KERNEL_MAX_FILE_LINES.toLocaleString("en-US")} lines, subdirectories included, no total limit (AGENTS.md / ADR-012) [ENFORCED]`,
    "i18n-catalog": "16. Every UI text key in src/core/i18n/catalog has non-empty en, zhCN and zhTW text with the same placeholders, sits in its namespace's file, and is merged into the lookup (HOTSPOT-I18N-01) [ENFORCED]",
    rustfmt: "17. Rust workspace formatted with rustfmt: cargo fmt --all -- --check passes; cargo or rustfmt missing fails (LINT-FMT-01) [ENFORCED]",
    "port-defaults": "18. No kernel port trait method in any .rs file under crates/kernel/src (subdirectories included) has a default body that never uses self, or that returns a literal or literal-wrapped value (Ok(\"p1\".into()), format!(\"p1\"), vec![], false) in any return position (tail, any return, if/else and match arm tails); finding no trait at all fails; let-bound literals and argument-dropping delegation are not traced, review those by hand (INFRA-01, INFRA-01c) [ENFORCED]",
    "env-registry": "19. No \"NOEXP_ literal in production Rust under crates/*/src outside crates/kernel/src/env.rs (tests/, tests.rs and #[cfg(test)] modules exempt), every registry entry readable, and the README environment variable table equal to the one generated from the registry (XC-10) [ENFORCED]",
    "tool-name-literals": "20. Built-in tool-name string literals appear only in crates/core/src/tools/registry.rs; production Rust elsewhere uses the registry's constants or descriptors (tests and comments are not scanned; no file is exempt) (CORE-02) [ENFORCED]",
    "gray-build": "21. Release is always the official gateway: gray only through the kernel/app/desktop/server pass-through features, never in release.yml, the package.json scripts it runs or .cargo/config.toml, no --all-features in a release, gray bundle with its own identifier and no updater (NC-CL-01 / ADR-016) [ENFORCED]",
    "hardcoded-secrets": "22. Zero hardcoded API keys, cloud tokens or PEM private keys in code, config or docs (AGENTS.md) [ENFORCED]",
    "repo-hygiene": "23. Application version locked to 0.1.0 across manifests, zero stage/round-named production files, and AGENTS.md root-prose budget (<= 30 lines && <= 3500 bytes) [ENFORCED]",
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
