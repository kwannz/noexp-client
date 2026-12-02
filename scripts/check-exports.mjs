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

export function isRustTestFile(relPath) {
  return (
    relPath.includes("/tests/") ||
    /(?:^|\/)(?:tests|tests_[a-z0-9_]+|[a-z0-9_]+_tests)\.rs$/.test(relPath)
  );
}

/**
 * 10. Unused / test-only public exports & single-file-only TS exports check (Item 2.5 / M12 #5).
 *
 * Enforces:
 * - Rust `crates/*\/src`: every non-entrypoint, non-trait `pub fn` must have >=1 production caller,
 *   unless annotated with `// integration-test-hook:` and actually referenced by `crates/*\/tests/`.
 * - TypeScript `src/`: every exported value must have >=1 production caller (dead or test-only
 *   exports fail), and single-file-only exports with 0 external callers must drop `export`.
 */
export async function checkTestOnlyPublicExports(rootDir, stripRustTestModules) {
  const findings = [];

  // --- 1. Rust scan (`crates/*/src`) ---
  const cratesDir = path.join(rootDir, "crates");
  if (await pathExists(cratesDir)) {
    const rsFiles = (await walkFiles(cratesDir)).filter((f) => f.endsWith(".rs"));
    const prodRs = new Map();
    const integrationTestRs = new Map();

    for (const file of rsFiles) {
      const relPath = rel(rootDir, file);
      const raw = await readFile(file, "utf8");
      if (relPath.includes("/tests/")) {
        integrationTestRs.set(relPath, raw);
      } else if (!isRustTestFile(relPath)) {
        prodRs.set(relPath, stripRustTestModules(raw).join("\n"));
      }
    }

    const candidates = [];
    for (const [relPath, prodText] of prodRs) {
      const lines = prodText.split("\n");
      let inTrait = false;
      let inTraitImpl = false;
      let blockDepth = 0;
      let traitDepth = 0;
      let prevWasTauriCmd = false;

      for (let i = 0; i < lines.length; i += 1) {
        const line = lines[i];
        const trimmed = line.trim();
        if (trimmed.startsWith("//")) continue;
        if (trimmed.includes("#[tauri::command]")) {
          prevWasTauriCmd = true;
          continue;
        }
        if (/^(?:pub(?:\([^)]*\))?\s+)?trait\s+/.test(trimmed)) {
          inTrait = true;
          traitDepth = blockDepth;
        }
        if (/^impl(?:<[^>]*>)?\s+[A-Za-z0-9_:<>]+\s+for\s+/.test(trimmed)) {
          inTraitImpl = true;
          traitDepth = blockDepth;
        }

        const fnMatch =
          /^pub\s+(?:async\s+)?(?:unsafe\s+)?fn\s+([a-z_][a-z0-9_]*)\b/.exec(trimmed);
        if (fnMatch && !inTrait && !inTraitImpl && !prevWasTauriCmd) {
          const name = fnMatch[1];
          if (name !== "main" && name !== "run" && name !== "new" && name !== "default") {
            let hasHookMarker = false;
            for (let k = Math.max(0, i - 3); k < i; k += 1) {
              if (/\/\/\s*integration-test-hook:/.test(lines[k])) {
                hasHookMarker = true;
                break;
              }
            }
            candidates.push({ file: relPath, line: i + 1, name, hasHookMarker });
          }
        }

        if (!trimmed.startsWith("#[") && trimmed.length > 0) {
          prevWasTauriCmd = false;
        }
        for (const ch of line) {
          if (ch === "{") blockDepth += 1;
          else if (ch === "}") {
            blockDepth -= 1;
            if (inTrait && blockDepth <= traitDepth) inTrait = false;
            if (inTraitImpl && blockDepth <= traitDepth) inTraitImpl = false;
          }
        }
      }
    }

    for (const item of candidates) {
      const tokenRe = new RegExp(`\\b${item.name}\\b`);
      let prodCount = 0;
      for (const [relPath, prodText] of prodRs) {
        const lines = prodText.split("\n");
        // A `use` statement, private import or `pub use` re-export, names an item without
        // calling it (CORE-07, CORE-07b). It may span several lines (`use a::{\n  x,\n  y,\n};`),
        // so skip every line up to its `;`.
        let inUse = false;
        for (let i = 0; i < lines.length; i += 1) {
          if (relPath === item.file && i + 1 === item.line) continue;
          const trimmed = lines[i].trim();
          const code = lines[i].replace(/\/\/.*$/, "");
          if (inUse || /^(?:pub(?:\([^)]*\))?\s+)?use\b/.test(trimmed)) {
            inUse = !code.includes(";");
            continue;
          }
          if (!trimmed || trimmed.startsWith("//")) continue;
          if (tokenRe.test(code)) {
            prodCount += 1;
            break;
          }
        }
        if (prodCount > 0) break;
      }

      if (prodCount === 0) {
        if (item.hasHookMarker) {
          let intTestCount = 0;
          for (const text of integrationTestRs.values()) {
            if (tokenRe.test(text)) {
              intTestCount += 1;
              break;
            }
          }
          if (intTestCount === 0) {
            findings.push({
              rule: "test-only-exports",
              file: item.file,
              line: item.line,
              message: `documented integration-test-hook '${item.name}' is not called in crates/*/tests/`,
            });
          }
          continue;
        }
        findings.push({
          rule: "test-only-exports",
          file: item.file,
          line: item.line,
          message: `public Rust fn '${item.name}' has 0 production callers (dead or test-only; wire to prod, restrict to #[cfg(test)] pub(crate), or delete)`,
        });
      }
    }
  }

  // --- 2. TypeScript scan (`src/`) ---
  const srcDir = path.join(rootDir, "src");
  if (await pathExists(srcDir)) {
    const allSrcFiles = (await walkFiles(srcDir)).filter((f) => /\.(ts|tsx)$/.test(f));
    const tsContents = new Map();
    for (const file of allSrcFiles) {
      const relPath = rel(rootDir, file);
      if (relPath.startsWith("src/core/bindings/")) continue;
      tsContents.set(relPath, await readFile(file, "utf8"));
    }

    const externalTestTexts = [];
    for (const dirName of ["tests", "bench"]) {
      const dir = path.join(rootDir, dirName);
      if (!(await pathExists(dir))) continue;
      for (const file of await walkFiles(dir)) {
        const relPath = rel(rootDir, file);
        if (relPath.startsWith("bench/results/")) continue;
        if (!/\.(mjs|js|ts|tsx)$/.test(file)) continue;
        externalTestTexts.push(await readFile(file, "utf8"));
      }
    }

    const tsExports = [];
    for (const [relPath, text] of tsContents) {
      if (relPath === "src/main.tsx") continue;
      const lines = text.split("\n");
      for (let i = 0; i < lines.length; i += 1) {
        const trimmed = lines[i].trim();
        const match =
          /^export\s+(?:async\s+)?(?:function|const|let|class|enum)\s+([A-Za-z_$][A-Za-z0-9_$]*)\b/.exec(
            trimmed,
          );
        if (match) {
          tsExports.push({ file: relPath, line: i + 1, name: match[1] });
        }
      }
    }

    for (const item of tsExports) {
      const tokenRe = new RegExp(`\\b${item.name}\\b`);
      let sameFileProdRefs = 0;
      let otherProdRefs = 0;
      for (const [relPath, text] of tsContents) {
        const lines = text.split("\n");
        for (let i = 0; i < lines.length; i += 1) {
          if (relPath === item.file && i + 1 === item.line) continue;
          const trimmed = lines[i].trim();
          if (!trimmed || trimmed.startsWith("//") || trimmed.startsWith("*")) continue;
          const code = lines[i].replace(/\/\/.*$/, "");
          if (tokenRe.test(code)) {
            if (relPath === item.file) sameFileProdRefs += 1;
            else otherProdRefs += 1;
          }
        }
      }

      if (sameFileProdRefs === 0 && otherProdRefs === 0) {
        findings.push({
          rule: "test-only-exports",
          file: item.file,
          line: item.line,
          message: `exported TS symbol '${item.name}' has 0 production callers (dead or test-only; wire to prod or delete)`,
        });
        continue;
      }

      if (otherProdRefs === 0) {
        const usedInTests = externalTestTexts.some((t) => tokenRe.test(t));
        if (!usedInTests) {
          findings.push({
            rule: "test-only-exports",
            file: item.file,
            line: item.line,
            message: `exported TS symbol '${item.name}' is only used inside its own file (remove 'export', M12 #5)`,
          });
        }
      }
    }
  }

  return { status: "active", severity: "error", findings };
}
