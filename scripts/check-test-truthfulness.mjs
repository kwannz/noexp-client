import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";

const SKIP_DIRS = new Set([
  "node_modules",
  "dist",
  "target",
  ".git",
  ".test-cache",
  ".claude",
  ".worktrees",
  "gen",
]);

const TEST_EXTENSIONS = new Set([".js", ".mjs", ".cjs", ".ts", ".tsx"]);
const NON_SOURCE_ASSET_EXT_RE =
  /\.(?:json|ya?ml|html|css|md|txt|png|icns|ico|svg|toml|lock)["'`]/i;
const SOURCE_FILE_EXT_RE = /\.(?:tsx?|rs)(?:["'`]|$|\b)/;
const FILE_READ_CALL_RE = /\b(?:readFileSync|readFile|createReadStream)\s*\(/g;

async function pathExists(p) {
  try {
    await stat(p);
    return true;
  } catch {
    return false;
  }
}

async function walkFiles(dir, results = []) {
  if (!(await pathExists(dir))) return results;
  const entries = await readdir(dir, { withFileTypes: true });
  for (const entry of entries) {
    if (SKIP_DIRS.has(entry.name)) continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      await walkFiles(full, results);
    } else if (entry.isFile()) {
      results.push(full);
    }
  }
  return results;
}

function rel(rootDir, filePath) {
  return path.relative(rootDir, filePath).split(path.sep).join("/");
}

/**
 * Strip `//` line comments and `/* ... *\/` block comments while preserving line count
 * and string literals so line numbers remain exact.
 */
function stripCommentsPreserveLines(source) {
  let out = "";
  let i = 0;
  let inSingle = false;
  let inDouble = false;
  let inTemplate = false;
  let inLineComment = false;
  let inBlockComment = false;

  while (i < source.length) {
    const ch = source[i];
    const next = source[i + 1];

    if (inLineComment) {
      if (ch === "\n") {
        inLineComment = false;
        out += "\n";
      } else {
        out += " ";
      }
      i += 1;
      continue;
    }

    if (inBlockComment) {
      if (ch === "*" && next === "/") {
        inBlockComment = false;
        out += "  ";
        i += 2;
      } else {
        out += ch === "\n" ? "\n" : " ";
        i += 1;
      }
      continue;
    }

    if (inSingle) {
      out += ch;
      if (ch === "\\" && i + 1 < source.length) {
        out += next;
        i += 2;
        continue;
      }
      if (ch === "'") inSingle = false;
      i += 1;
      continue;
    }

    if (inDouble) {
      out += ch;
      if (ch === "\\" && i + 1 < source.length) {
        out += next;
        i += 2;
        continue;
      }
      if (ch === '"') inDouble = false;
      i += 1;
      continue;
    }

    if (inTemplate) {
      out += ch;
      if (ch === "\\" && i + 1 < source.length) {
        out += next;
        i += 2;
        continue;
      }
      if (ch === "`") inTemplate = false;
      i += 1;
      continue;
    }

    if (ch === "/" && next === "/") {
      inLineComment = true;
      out += "  ";
      i += 2;
      continue;
    }
    if (ch === "/" && next === "*") {
      inBlockComment = true;
      out += "  ";
      i += 2;
      continue;
    }

    if (ch === "'") inSingle = true;
    else if (ch === '"') inDouble = true;
    else if (ch === "`") inTemplate = true;

    out += ch;
    i += 1;
  }

  return out;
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

  // Direct literal target pointing to a `.ts`, `.tsx`, or `.rs` source file
  if (SOURCE_FILE_EXT_RE.test(compact)) {
    return `reads source file content directly (${compact.slice(0, 96)})`;
  }

  // Explicitly reading a non-source config/doc/asset file (json, yml, html, css, md, icons)
  if (NON_SOURCE_ASSET_EXT_RE.test(compact) || /crates\/desktop\/icons/.test(compact)) {
    return null;
  }

  // Dynamic path variable (e.g. `readFile(path.join(rootDir, relPath))` or `readFileSync(full)`)
  // inside a test file that lists or filters `.ts` / `.tsx` / `.rs` source paths
  if (fileHasSourcePathRefs) {
    return `reads source file content via variable path (${compact.slice(0, 96)})`;
  }

  return null;
}

/**
 * Return code-only mirror where comments AND string literal contents are replaced with spaces
 * (preserving exact length and newlines), so regexes never match code snippets embedded inside
 * string literals (e.g. fixture strings written by `check-script.test.mjs`).
 */
function maskCommentsAndStrings(source) {
  let out = "";
  let i = 0;
  let inSingle = false;
  let inDouble = false;
  let inTemplate = false;
  let inLineComment = false;
  let inBlockComment = false;

  while (i < source.length) {
    const ch = source[i];
    const next = source[i + 1];

    if (inLineComment) {
      if (ch === "\n") {
        inLineComment = false;
        out += "\n";
      } else {
        out += " ";
      }
      i += 1;
      continue;
    }

    if (inBlockComment) {
      if (ch === "*" && next === "/") {
        inBlockComment = false;
        out += "  ";
        i += 2;
      } else {
        out += ch === "\n" ? "\n" : " ";
        i += 1;
      }
      continue;
    }

    if (inSingle) {
      if (ch === "\\" && i + 1 < source.length) {
        out += next === "\n" ? " \n" : "  ";
        i += 2;
        continue;
      }
      if (ch === "'") {
        inSingle = false;
        out += "'";
      } else {
        out += ch === "\n" ? "\n" : " ";
      }
      i += 1;
      continue;
    }

    if (inDouble) {
      if (ch === "\\" && i + 1 < source.length) {
        out += next === "\n" ? " \n" : "  ";
        i += 2;
        continue;
      }
      if (ch === '"') {
        inDouble = false;
        out += '"';
      } else {
        out += ch === "\n" ? "\n" : " ";
      }
      i += 1;
      continue;
    }

    if (inTemplate) {
      if (ch === "\\" && i + 1 < source.length) {
        out += next === "\n" ? " \n" : "  ";
        i += 2;
        continue;
      }
      if (ch === "`") {
        inTemplate = false;
        out += "`";
      } else {
        out += ch === "\n" ? "\n" : " ";
      }
      i += 1;
      continue;
    }

    if (ch === "/" && next === "/") {
      inLineComment = true;
      out += "  ";
      i += 2;
      continue;
    }
    if (ch === "/" && next === "*") {
      inBlockComment = true;
      out += "  ";
      i += 2;
      continue;
    }

    if (ch === "'") inSingle = true;
    else if (ch === '"') inDouble = true;
    else if (ch === "`") inTemplate = true;

    out += ch;
    i += 1;
  }

  return out;
}

// Rust test code (GOV-044). A string literal naming a code file: Rust, TS/TSX or JS/MJS/CJS.
const RUST_SOURCE_LITERAL_RE = /"[^"\n]*\.(?:rs|tsx?|m?js|cjs)"/;
const RUST_BARE_SOURCE_LITERAL_RE = /^&?\s*"[^"\n]*\.(?:rs|tsx?|m?js|cjs)"$/;
const RUST_CRATE_ANCHOR_RE = /\benv!\s*\(\s*"CARGO_MANIFEST_DIR"\s*\)|\bfile!\s*\(\s*\)/;
const RUST_INCLUDE_RE = /\binclude_(?:str|bytes)!\s*\(/g;
const RUST_READ_RE = /\b(?:read_to_string|read_to_end|read|open)\s*\(/g;

/**
 * Mask a Rust file: comments always become spaces; string/char literal contents become
 * spaces only when `keepStrings` is false. Length and newlines are preserved, so offsets
 * in both masks line up with the original text.
 */
function maskRust(source, keepStrings) {
  let out = "";
  let i = 0;
  const blank = (text) => text.replace(/[^\n]/g, " ");
  while (i < source.length) {
    const ch = source[i];
    const next = source[i + 1];
    if (ch === "/" && next === "/") {
      const end = source.indexOf("\n", i);
      const stop = end === -1 ? source.length : end;
      out += blank(source.slice(i, stop));
      i = stop;
      continue;
    }
    if (ch === "/" && next === "*") {
      const end = source.indexOf("*/", i + 2);
      const stop = end === -1 ? source.length : end + 2;
      out += blank(source.slice(i, stop));
      i = stop;
      continue;
    }
    const raw = /^r(#*)"/.exec(source.slice(i, i + 64));
    if (raw && !/\w/.test(source[i - 1] ?? "")) {
      const close = `"${raw[1]}`;
      const end = source.indexOf(close, i + raw[0].length);
      const stop = end === -1 ? source.length : end + close.length;
      const body = source.slice(i, stop);
      out += keepStrings ? body : raw[0] + blank(body.slice(raw[0].length, -close.length)) + close;
      i = stop;
      continue;
    }
    if (ch === '"') {
      let j = i + 1;
      while (j < source.length && source[j] !== '"') j += source[j] === "\\" ? 2 : 1;
      const body = source.slice(i, j + 1);
      out += keepStrings ? body : `"${blank(body.slice(1, -1))}"`;
      i = j + 1;
      continue;
    }
    if (ch === "'") {
      const charLit = /^'(?:\\u\{[0-9a-fA-F]+\}|\\.|[^\\'\n])'/.exec(source.slice(i, i + 16));
      if (charLit) {
        out += keepStrings ? charLit[0] : `'${blank(charLit[0].slice(1, -1))}'`;
        i += charLit[0].length;
        continue;
      }
    }
    out += ch;
    i += 1;
  }
  return out;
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

/**
 * Rust half of rule 11 (GOV-044). In Rust test code (files under a `tests/` directory,
 * `tests*.rs` / `*_tests.rs` files, and `#[cfg(test)]` modules) it rejects:
 *   - `include_str!` / `include_bytes!` of a `.rs`, `.ts`, `.tsx`, `.js`, `.mjs` or `.cjs` file;
 *   - a runtime read (`read_to_string`, `read`, `read_to_end`, `open`) whose argument is a bare
 *     literal code-file path, or a path anchored at `CARGO_MANIFEST_DIR` / `file!()` that names
 *     a code file, directly or through a `let` binding or helper `fn` built that way.
 * Allowed: data fixtures (`.json`, `.md`, `.html`, `.toml`, ...), files a test wrote into a
 * temp dir, the generated `src/core/bindings` compared with fresh ts-rs output in a directory
 * walk, and `.mjs` plugin servers that a test locates in order to run them as real processes.
 */
async function checkRustTestSourceReads(rootDir, stripRustTestModules) {
  const findings = [];
  const files = (await walkFiles(path.join(rootDir, "crates"))).filter((f) => f.endsWith(".rs")).sort();
  for (const file of files) {
    const relPath = rel(rootDir, file);
    const raw = await readFile(file, "utf8");
    let isTestLine = () => true;
    if (!isRustTestFile(relPath)) {
      const prodLines = stripRustTestModules(raw);
      const testLines = new Set();
      raw.split("\n").forEach((line, idx) => {
        if (line.trim() && prodLines[idx] === "") testLines.add(idx + 1);
      });
      if (testLines.size === 0) continue;
      isTestLine = (line) => testLines.has(line);
    }
    const code = maskRust(raw, true);
    const masked = maskRust(raw, false);
    const taintedNames = [...crateSourcePathNames(code, masked)];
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
      const viaName = taintedNames.some((name) => new RegExp(`\\b${name}\\b`).test(argIdents));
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
export async function checkTestTruthfulness(rootDir, stripRustTestModules) {
  const findings = await checkRustTestSourceReads(rootDir, stripRustTestModules);
  const testsDir = path.join(rootDir, "tests");
  if (!(await pathExists(testsDir))) {
    return { status: "active", severity: "error", findings };
  }

  const files = await walkFiles(testsDir);
  files.sort();

  for (const file of files) {
    if (!TEST_EXTENSIONS.has(path.extname(file))) continue;
    const raw = await readFile(file, "utf8");
    const stripped = stripCommentsPreserveLines(raw);
    const codeOnly = maskCommentsAndStrings(raw);
    const relPath = rel(rootDir, file);

    // Does this test file reference `.ts`, `.tsx`, or `.rs` source paths/patterns outside bundler/loader calls?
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
