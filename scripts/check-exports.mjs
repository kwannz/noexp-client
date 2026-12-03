/**
 * 职责：静态检查 #10（Item 2.5 / M12 #5），检测 Rust 死/仅测试公开函数与 TypeScript 无生产调用或仅本文件使用的导出符号。
 * 边界与依赖：依赖 `scripts/check-snapshot.mjs`（未传快照时自动构建），被 `scripts/check.mjs` 调用。
 * 核心不变量/约束：通过单趟词法倒排索引替代 O(N*M) 全仓库重复扫描，与原正则语义严格等价（含 `$` 的 TS 导出名保留精确回退路径）。
 */

import { createRepoSnapshot } from "./check-snapshot.mjs";

const RS_EXT = new Set([".rs"]);
const TS_EXT = new Set([".ts", ".tsx"]);
const EXT_TEST_EXTS = new Set([".mjs", ".js", ".ts", ".tsx"]);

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
export async function checkTestOnlyPublicExports(rootDir, stripRustTestModules, snapshot) {
  const snap = snapshot ?? (await createRepoSnapshot(rootDir));
  const findings = [];

  // --- 1. Rust scan (`crates/*/src`) ---
  if (snap.hasDir("crates")) {
    const rsFiles = snap.filesUnder("crates/", RS_EXT);
    const prodRsLines = new Map();
    const integrationTestRs = [];

    for (const relPath of rsFiles) {
      if (relPath.includes("/tests/")) {
        integrationTestRs.push(snap.readText(relPath) ?? "");
      } else if (!isRustTestFile(relPath)) {
        prodRsLines.set(relPath, snap.rustStrippedLines(relPath, stripRustTestModules));
      }
    }

    const candidates = [];
    // Inverted index: identifier -> { file, line, multi } for non-use, non-comment production lines.
    const rustRefSites = new Map();
    const wordRe = /\w+/g;

    for (const [relPath, lines] of prodRsLines) {
      let inTrait = false;
      let inTraitImpl = false;
      let blockDepth = 0;
      let traitDepth = 0;
      let prevWasTauriCmd = false;
      let inUse = false;

      for (let i = 0; i < lines.length; i += 1) {
        const line = lines[i];
        const trimmed = line.trim();
        const lineNum = i + 1;

        // Track candidates (exact same state machine as before).
        if (!trimmed.startsWith("//")) {
          if (trimmed.includes("#[tauri::command]")) {
            prevWasTauriCmd = true;
          } else {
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
                candidates.push({ file: relPath, line: lineNum, name, hasHookMarker });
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

        // Index production references (skip `use` statements, blank and comment lines).
        const code = line.replace(/\/\/.*$/, "");
        if (inUse || /^(?:pub(?:\([^)]*\))?\s+)?use\b/.test(trimmed)) {
          inUse = !code.includes(";");
          continue;
        }
        if (!trimmed || trimmed.startsWith("//")) continue;

        wordRe.lastIndex = 0;
        let m;
        while ((m = wordRe.exec(code)) !== null) {
          const tok = m[0];
          const entry = rustRefSites.get(tok);
          if (!entry) {
            rustRefSites.set(tok, { file: relPath, line: lineNum, multi: false });
          } else if (!entry.multi && (entry.file !== relPath || entry.line !== lineNum)) {
            entry.multi = true;
          }
        }
      }
    }

    let integrationTestTokens = null;
    for (const item of candidates) {
      const entry = rustRefSites.get(item.name);
      const hasProdCaller = Boolean(
        entry && (entry.multi || entry.file !== item.file || entry.line !== item.line),
      );

      if (!hasProdCaller) {
        if (item.hasHookMarker) {
          if (integrationTestTokens === null) {
            integrationTestTokens = new Set();
            for (const text of integrationTestRs) {
              wordRe.lastIndex = 0;
              let m;
              while ((m = wordRe.exec(text)) !== null) integrationTestTokens.add(m[0]);
            }
          }
          if (!integrationTestTokens.has(item.name)) {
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
  if (snap.hasDir("src")) {
    const allSrcFiles = snap.filesUnder("src/", TS_EXT);
    const tsContents = new Map();
    for (const relPath of allSrcFiles) {
      if (relPath.startsWith("src/core/bindings/")) continue;
      tsContents.set(relPath, snap.readText(relPath) ?? "");
    }

    const externalTestTexts = [];
    for (const prefix of ["tests/", "bench/"]) {
      for (const relPath of snap.filesUnder(prefix, EXT_TEST_EXTS)) {
        if (relPath.startsWith("bench/results/")) continue;
        externalTestTexts.push(snap.readText(relPath) ?? "");
      }
    }

    const tsExports = [];
    const tsRefSites = new Map();
    const wordRe = /\w+/g;

    for (const [relPath, text] of tsContents) {
      const lines = text.split("\n");
      const collectExports = relPath !== "src/main.tsx";
      for (let i = 0; i < lines.length; i += 1) {
        const line = lines[i];
        const trimmed = line.trim();
        const lineNum = i + 1;
        if (collectExports) {
          const match =
            /^export\s+(?:async\s+)?(?:function|const|let|class|enum)\s+([A-Za-z_$][A-Za-z0-9_$]*)\b/.exec(
              trimmed,
            );
          if (match) {
            tsExports.push({ file: relPath, line: lineNum, name: match[1] });
          }
        }
        if (!trimmed || trimmed.startsWith("//") || trimmed.startsWith("*")) continue;
        const code = line.replace(/\/\/.*$/, "");
        wordRe.lastIndex = 0;
        let m;
        while ((m = wordRe.exec(code)) !== null) {
          const tok = m[0];
          const entry = tsRefSites.get(tok);
          if (!entry) {
            tsRefSites.set(tok, {
              file1: relPath,
              line1: lineNum,
              multiInFile1: false,
              hasSecondFile: false,
            });
          } else if (relPath === entry.file1) {
            if (!entry.multiInFile1 && lineNum !== entry.line1) {
              entry.multiInFile1 = true;
            }
          } else if (!entry.hasSecondFile) {
            entry.hasSecondFile = true;
          }
        }
      }
    }

    let externalTestTokens = null;
    for (const item of tsExports) {
      let hasSameFileProdRef = false;
      let hasOtherProdRef = false;

      if (item.name.includes("$")) {
        // Preserve exact regex fallback for identifiers containing `$` (non-\w character).
        const tokenRe = new RegExp(`\\b${item.name}\\b`);
        for (const [relPath, text] of tsContents) {
          const lines = text.split("\n");
          for (let i = 0; i < lines.length; i += 1) {
            if (relPath === item.file && i + 1 === item.line) continue;
            const trimmed = lines[i].trim();
            if (!trimmed || trimmed.startsWith("//") || trimmed.startsWith("*")) continue;
            const code = lines[i].replace(/\/\/.*$/, "");
            if (tokenRe.test(code)) {
              if (relPath === item.file) hasSameFileProdRef = true;
              else hasOtherProdRef = true;
            }
          }
        }
      } else {
        const entry = tsRefSites.get(item.name);
        if (entry) {
          if (entry.hasSecondFile || entry.file1 !== item.file) {
            hasOtherProdRef = true;
          } else {
            hasSameFileProdRef = entry.multiInFile1 || entry.line1 !== item.line;
          }
        }
      }

      if (!hasSameFileProdRef && !hasOtherProdRef) {
        findings.push({
          rule: "test-only-exports",
          file: item.file,
          line: item.line,
          message: `exported TS symbol '${item.name}' has 0 production callers (dead or test-only; wire to prod or delete)`,
        });
        continue;
      }

      if (!hasOtherProdRef) {
        let usedInTests;
        if (item.name.includes("$")) {
          const tokenRe = new RegExp(`\\b${item.name}\\b`);
          usedInTests = externalTestTexts.some((t) => tokenRe.test(t));
        } else {
          if (externalTestTokens === null) {
            externalTestTokens = new Set();
            for (const t of externalTestTexts) {
              wordRe.lastIndex = 0;
              let m;
              while ((m = wordRe.exec(t)) !== null) externalTestTokens.add(m[0]);
            }
          }
          usedInTests = externalTestTokens.has(item.name);
        }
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
