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

/**
 * 11. Test truthfulness check (Card 2.5 #1 / AGENTS.md "测试里") [ENFORCED].
 *
 * Scans `tests/` for tests that read `.ts`, `.tsx`, or `.rs` source file contents
 * (to run regex matching or code-position checks instead of executing real code).
 */
export async function checkTestTruthfulness(rootDir) {
  const testsDir = path.join(rootDir, "tests");
  if (!(await pathExists(testsDir))) {
    return { status: "active", severity: "error", findings: [] };
  }

  const findings = [];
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
