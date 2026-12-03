/**
 * 职责：静态检查 #11（Card 2.5 #1 / GOV-044），拦截 `tests/` 与 Rust 测试代码中通过读取源码文本替代真实执行的伪测试。
 * 边界与依赖：依赖 `scripts/check-snapshot.mjs` 与 `node:path`，被 `scripts/check.mjs` 调用。
 * 核心不变量/约束：注释与字符串遮罩严格保留字符偏移与换行符，保证行号与语法匹配 100% 精确；Rust 与 JS 遮罩均在单趟内同时产出两份镜像以消除重复扫描。
 */

import path from "node:path";
import { createRepoSnapshot } from "./check-snapshot.mjs";

const TEST_EXTENSIONS = new Set([".js", ".mjs", ".cjs", ".ts", ".tsx"]);
const RS_EXT = new Set([".rs"]);
const NON_SOURCE_ASSET_EXT_RE =
  /\.(?:json|ya?ml|html|css|md|txt|png|icns|ico|svg|toml|lock)["'`]/i;
const SOURCE_FILE_EXT_RE = /\.(?:tsx?|rs)(?:["'`]|$|\b)/;
const FILE_READ_CALL_RE = /\b(?:readFileSync|readFile|createReadStream)\s*\(/g;

function blankNonNewlines(text) {
  return text.replace(/[^\n]/g, " ");
}

/**
 * Single-pass JS/TS masker producing both:
 * - `stripped`: comments blanked, string literals preserved;
 * - `codeOnly`: comments AND string literal contents blanked (quotes kept).
 * Exact character offsets and newlines are preserved.
 */
function maskJsDual(source) {
  const n = source.length;
  const strippedParts = [];
  const codeOnlyParts = [];
  let i = 0;
  let plainStart = 0;

  const flushPlain = (end) => {
    if (end > plainStart) {
      const seg = source.slice(plainStart, end);
      strippedParts.push(seg);
      codeOnlyParts.push(seg);
    }
  };

  while (i < n) {
    const ch = source[i];
    const next = source[i + 1];

    if (ch === "/" && next === "/") {
      flushPlain(i);
      const nl = source.indexOf("\n", i + 2);
      const stop = nl === -1 ? n : nl;
      const spaces = " ".repeat(stop - i);
      strippedParts.push(spaces);
      codeOnlyParts.push(spaces);
      i = stop;
      plainStart = i;
      continue;
    }

    if (ch === "/" && next === "*") {
      flushPlain(i);
      const end = source.indexOf("*/", i + 2);
      const stop = end === -1 ? n : end + 2;
      const blanked = blankNonNewlines(source.slice(i, stop));
      strippedParts.push(blanked);
      codeOnlyParts.push(blanked);
      i = stop;
      plainStart = i;
      continue;
    }

    if (ch === "'" || ch === '"' || ch === "`") {
      flushPlain(i);
      const quote = ch;
      let j = i + 1;
      while (j < n) {
        const c = source[j];
        if (c === "\\" && j + 1 < n) {
          j += 2;
          continue;
        }
        if (c === quote) {
          j += 1;
          break;
        }
        j += 1;
      }
      const rawLit = source.slice(i, j);
      strippedParts.push(rawLit);
      const closed = j > i + 1 && source[j - 1] === quote;
      if (closed) {
        codeOnlyParts.push(quote + blankNonNewlines(source.slice(i + 1, j - 1)) + quote);
      } else {
        codeOnlyParts.push(quote + blankNonNewlines(source.slice(i + 1, j)));
      }
      i = j;
      plainStart = i;
      continue;
    }

    i += 1;
  }

  flushPlain(n);
  return {
    stripped: strippedParts.join(""),
    codeOnly: codeOnlyParts.join(""),
  };
}

/**
 * Extract the argument slice inside balanced parentheses starting at the `(` index.
 */
function extractCallArgs(text, openParenIdx) {
  let depth = 0;
  let inSingle = false;
  let inDouble = false;
  let inTemplate = false;

  for (let i = openParenIdx; i < text.length; i += 1) {
    const ch = text[i];
    if (inSingle) {
      if (ch === "\\") {
        i += 1;
      } else if (ch === "'") {
        inSingle = false;
      }
      continue;
    }
    if (inDouble) {
      if (ch === "\\") {
        i += 1;
      } else if (ch === '"') {
        inDouble = false;
      }
      continue;
    }
    if (inTemplate) {
      if (ch === "\\") {
        i += 1;
      } else if (ch === "`") {
        inTemplate = false;
      }
      continue;
    }
    if (ch === "'") inSingle = true;
    else if (ch === '"') inDouble = true;
    else if (ch === "`") inTemplate = true;
    else if (ch === "(") depth += 1;
    else if (ch === ")") {
      depth -= 1;
      if (depth === 0) {
        return text.slice(openParenIdx + 1, i);
      }
    }
  }
  return text.slice(openParenIdx + 1, Math.min(text.length, openParenIdx + 300));
}

function lineNumberAt(text, index) {
  let line = 1;
  for (let i = 0; i < index; i += 1) {
    if (text[i] === "\n") line += 1;
  }
  return line;
}

/**
 * Check whether a file-read call argument targets a `.ts`, `.tsx`, or `.rs` source file
 * (either directly via a literal path, or indirectly via a variable in a file that enumerates
 * `.ts`/`.tsx`/`.rs` source paths).
 */
function classifyReadArgs(argsText, fileHasSourcePathRefs) {
  const compact = argsText.replace(/\s+/g, " ").trim();
  if (!compact) return null;

  if (SOURCE_FILE_EXT_RE.test(compact)) {
    return `reads source file content directly (${compact.slice(0, 96)})`;
  }

  if (NON_SOURCE_ASSET_EXT_RE.test(compact) || /crates\/desktop\/icons/.test(compact)) {
    return null;
  }

  if (fileHasSourcePathRefs) {
    return `reads source file content via variable path (${compact.slice(0, 96)})`;
  }

  return null;
}

// Rust test code (GOV-044). A string literal naming a code file: Rust, TS/TSX or JS/MJS/CJS.
const RUST_SOURCE_LITERAL_RE = /"[^"\n]*\.(?:rs|tsx?|m?js|cjs)"/;
const RUST_BARE_SOURCE_LITERAL_RE = /^&?\s*"[^"\n]*\.(?:rs|tsx?|m?js|cjs)"$/;
const RUST_CRATE_ANCHOR_RE = /\benv!\s*\(\s*"CARGO_MANIFEST_DIR"\s*\)|\bfile!\s*\(\s*\)/;
const RUST_INCLUDE_RE = /\binclude_(?:str|bytes)!\s*\(/g;
const RUST_READ_RE = /\b(?:read_to_string|read_to_end|read|open)\s*\(/g;

/**
 * Single-pass Rust masker producing both `code` (comments blanked, strings kept)
 * and `masked` (comments and string/char literal contents blanked).
 */
function maskRustDual(source) {
  const n = source.length;
  const codeParts = [];
  const maskedParts = [];
  let i = 0;
  let plainStart = 0;

  const flushPlain = (end) => {
    if (end > plainStart) {
      const seg = source.slice(plainStart, end);
      codeParts.push(seg);
      maskedParts.push(seg);
    }
  };

  while (i < n) {
    const ch = source[i];
    const next = source[i + 1];

    if (ch === "/" && next === "/") {
      flushPlain(i);
      const end = source.indexOf("\n", i + 2);
      const stop = end === -1 ? n : end;
      const spaces = " ".repeat(stop - i);
      codeParts.push(spaces);
      maskedParts.push(spaces);
      i = stop;
      plainStart = i;
      continue;
    }

    if (ch === "/" && next === "*") {
      flushPlain(i);
      const end = source.indexOf("*/", i + 2);
      const stop = end === -1 ? n : end + 2;
      const blanked = blankNonNewlines(source.slice(i, stop));
      codeParts.push(blanked);
      maskedParts.push(blanked);
      i = stop;
      plainStart = i;
      continue;
    }

    if (ch === "r" && (next === '"' || next === "#") && !/\w/.test(source[i - 1] ?? "")) {
      const raw = /^r(#*)"/.exec(source.slice(i, i + 64));
      if (raw) {
        flushPlain(i);
        const close = `"${raw[1]}`;
        const end = source.indexOf(close, i + raw[0].length);
        const stop = end === -1 ? n : end + close.length;
        const body = source.slice(i, stop);
        codeParts.push(body);
        maskedParts.push(
          raw[0] + blankNonNewlines(body.slice(raw[0].length, -close.length)) + close,
        );
        i = stop;
        plainStart = i;
        continue;
      }
    }

    if (ch === '"') {
      flushPlain(i);
      let j = i + 1;
      while (j < n && source[j] !== '"') j += source[j] === "\\" ? 2 : 1;
      const stop = Math.min(n, j + 1);
      const body = source.slice(i, stop);
      codeParts.push(body);
      maskedParts.push(`"${blankNonNewlines(body.slice(1, -1))}"`);
      i = stop;
      plainStart = i;
      continue;
    }

    if (ch === "'") {
      const charLit = /^'(?:\\u\{[0-9a-fA-F]+\}|\\.|[^\\'\n])'/.exec(source.slice(i, i + 16));
      if (charLit) {
        flushPlain(i);
        codeParts.push(charLit[0]);
        maskedParts.push(`'${blankNonNewlines(charLit[0].slice(1, -1))}'`);
        i += charLit[0].length;
        plainStart = i;
        continue;
      }
    }

    i += 1;
  }

  flushPlain(n);
  return {
    code: codeParts.join(""),
    masked: maskedParts.join(""),
  };
}

function matchingCloseIndex(masked, openIdx, open, close) {
  let depth = 0;
  for (let i = openIdx; i < masked.length; i += 1) {
    if (masked[i] === open) depth += 1;
    else if (masked[i] === close) {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return masked.length - 1;
}

/** An expression that builds a path to a code file inside the crate tree. */
function isCrateSourcePathExpr(text) {
  return RUST_CRATE_ANCHOR_RE.test(text) && RUST_SOURCE_LITERAL_RE.test(text);
}

/**
 * Names (`let` bindings and helper `fn`s) whose value is a crate-anchored path to a code
 * file, so `read_to_string(&src)` is caught when `src` was built that way.
 */
function crateSourcePathNames(code, masked) {
  const names = new Set();
  const letRe = /\blet\s+(?:mut\s+)?([A-Za-z_]\w*)\b[^=;]*=/g;
  let m;
  while ((m = letRe.exec(masked)) !== null) {
    const end = masked.indexOf(";", m.index);
    if (isCrateSourcePathExpr(code.slice(m.index, end === -1 ? code.length : end))) names.add(m[1]);
  }
  const fnRe = /\bfn\s+([A-Za-z_]\w*)/g;
  while ((m = fnRe.exec(masked)) !== null) {
    const open = masked.indexOf("{", m.index);
    if (open === -1) continue;
    const close = matchingCloseIndex(masked, open, "{", "}");
    if (isCrateSourcePathExpr(code.slice(open, close + 1))) names.add(m[1]);
  }
  return names;
}

function isRustTestFile(relPath) {
  return /(?:^|\/)tests\//.test(relPath) || /(?:^|_)tests?(?:_\w+)?\.rs$/.test(path.basename(relPath));
}

function checkRustTestSourceReads(snap, stripRustTestModules) {
  const findings = [];
  const files = snap.filesUnder("crates/", RS_EXT);
  for (const relPath of files) {
    const raw = snap.readText(relPath) ?? "";
    let isTestLine = () => true;
    if (!isRustTestFile(relPath)) {
      const prodLines = snap.rustStrippedLines(relPath, stripRustTestModules);
      const testLines = new Set();
      raw.split("\n").forEach((line, idx) => {
        if (line.trim() && prodLines[idx] === "") testLines.add(idx + 1);
      });
      if (testLines.size === 0) continue;
      isTestLine = (line) => testLines.has(line);
    }
    const { code, masked } = maskRustDual(raw);
    const taintedNames = [...crateSourcePathNames(code, masked)];
    const taintedRes = taintedNames.map((name) => new RegExp(`\\b${name}\\b`));
    const report = (index, message) => {
      const line = lineNumberAt(raw, index);
      if (!isTestLine(line)) return;
      findings.push({
        rule: "test-truthfulness",
        file: relPath,
        line,
        message: `${message}; tests must execute real code instead of inspecting .rs/.ts/.tsx/.mjs source text`,
      });
    };
    const argsAt = (match, text = code) => {
      const open = match.index + match[0].length - 1;
      return text.slice(open + 1, matchingCloseIndex(masked, open, "(", ")")).replace(/\s+/g, " ").trim();
    };

    let m;
    RUST_INCLUDE_RE.lastIndex = 0;
    while ((m = RUST_INCLUDE_RE.exec(masked)) !== null) {
      const args = argsAt(m);
      if (RUST_SOURCE_LITERAL_RE.test(args)) report(m.index, `embeds source file text (${args.slice(0, 96)})`);
    }
    RUST_READ_RE.lastIndex = 0;
    while ((m = RUST_READ_RE.exec(masked)) !== null) {
      const args = argsAt(m);
      const argIdents = argsAt(m, masked);
      const viaName = taintedRes.some((re) => re.test(argIdents));
      if (RUST_BARE_SOURCE_LITERAL_RE.test(args) || isCrateSourcePathExpr(args) || viaName) {
        report(m.index, `reads source file content (${args.slice(0, 96)})`);
      }
    }
  }
  return findings;
}

/**
 * 11. Test truthfulness check (Card 2.5 #1 / GOV-044 / AGENTS.md "测试里") [ENFORCED].
 *
 * Scans `tests/` for tests that read `.ts`, `.tsx`, or `.rs` source file contents
 * (to run regex matching or code-position checks instead of executing real code), and
 * Rust test code under `crates/` for the same thing (see `checkRustTestSourceReads`).
 */
export async function checkTestTruthfulness(rootDir, stripRustTestModules, snapshot) {
  const snap = snapshot ?? (await createRepoSnapshot(rootDir));
  const findings = checkRustTestSourceReads(snap, stripRustTestModules);
  if (!snap.hasDir("tests")) {
    return { status: "active", severity: "error", findings };
  }

  const files = snap.filesUnder("tests/", TEST_EXTENSIONS);
  for (const relPath of files) {
    const raw = snap.readText(relPath) ?? "";
    const { stripped, codeOnly } = maskJsDual(raw);

    const withoutBundlerCalls = stripped.replace(
      /\b(?:loadTsModule|importTsModule|buildAndImport|bundleAndImport|loadConfigFromFile|existsSync)\s*\([^)]*\)/g,
      "",
    );
    const fileHasSourcePathRefs =
      /["'`][^"'`]*\.(?:tsx?|rs)["'`]/.test(withoutBundlerCalls) ||
      /\\\.\(ts\|tsx\)|\\\.\(tsx\?\|rs\)|["'`]src["'`]\s*,\s*["'`]core["'`]\s*,\s*["'`]bindings["'`]/.test(
        withoutBundlerCalls,
      );

    let match;
    FILE_READ_CALL_RE.lastIndex = 0;
    while ((match = FILE_READ_CALL_RE.exec(codeOnly)) !== null) {
      const openParenIdx = match.index + match[0].length - 1;
      const argsText = extractCallArgs(stripped, openParenIdx);
      const reason = classifyReadArgs(argsText, fileHasSourcePathRefs);
      if (reason) {
        findings.push({
          rule: "test-truthfulness",
          file: relPath,
          line: lineNumberAt(stripped, match.index),
          message: `${reason}; tests must execute real code instead of inspecting .ts/.tsx/.rs source text`,
        });
      }
    }
  }

  return { status: "active", severity: "error", findings };
}
