/**
 * 职责：静态检查 #4（`crates/core/src/` 单向向下分层）与 #6（前端 4 层 DAG 与 `features/` 零横向引用）。
 * 边界与依赖：依赖 `scripts/check-snapshot.mjs`、`scripts/check-mask.mjs`、`scripts/check-exports.mjs` 与 `node:path`，由 `scripts/check.mjs` 编排并重导出。
 * 核心不变量/约束：同时支持目录模块与单文件模块、深度感知 `super::` 链与前端副作用导入；检查前先剥离注释，保持零放宽与零误报。
 */

import path from "node:path";
import { createRepoSnapshot } from "./check-snapshot.mjs";
import { maskRustCode } from "./check-mask.mjs";
import { isRustTestFile } from "./check-exports.mjs";

const RS_EXT = new Set([".rs"]);
const FEATURE_EXT = new Set([".ts", ".tsx", ".js", ".mjs"]);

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
 * 4. `crates/core/src/` downward-only module layer check (Rule 3).
 * Supports both directory modules (`guard/mod.rs`, `guard/rules.rs`) and single-file top-level
 * modules (`guard.rs`), and catches both `crate::` and depth-aware `super::` chains.
 */
export async function checkCoreLayerDirection(rootDir, stripRustTestModules, snapshot = null) {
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

  for (const relPath of snap.filesUnder(prefix, RS_EXT)) {
    const relFromCoreSrc = relPath.slice(prefix.length);
    if (relFromCoreSrc === "lib.rs" || relFromCoreSrc === "main.rs") continue;
    const segs = relFromCoreSrc.split("/");
    const ownMod = segs.length === 1 ? segs[0].replace(/\.rs$/, "") : segs[0];
    if (ownMod === "tests" || !Object.hasOwn(CORE_LAYER_ORDER, ownMod)) continue;
    if (segs.slice(1).includes("tests") || isRustTestFile(relPath)) continue;

    // Depth from this file's module up to the crate root (where sibling top-level modules live).
    const crateSuperDepth = segs[segs.length - 1] === "mod.rs" ? segs.length - 1 : segs.length;
    const superChain = "super::".repeat(crateSuperDepth);
    const refRe = new RegExp(`\\b(?:crate::|${superChain})(?:([a-z_][a-z0-9_]*)|\\{([^}]+)\\})`, "g");

    const ownRank = CORE_LAYER_ORDER[ownMod];
    const prodLines = snap.rustStrippedLines(relPath, stripRustTestModules);
    const maskedLines = maskRustCode(prodLines.join("\n")).split("\n");

    for (let i = 0; i < maskedLines.length; i += 1) {
      const line = maskedLines[i];
      if (!line.trim()) continue;
      let match;
      refRe.lastIndex = 0;
      while ((match = refRe.exec(line)) !== null) {
        const targets = match[1]
          ? [match[1]]
          : match[2]
              .split(",")
              .map((part) => /^\s*([a-z_][a-z0-9_]*)/.exec(part)?.[1])
              .filter(Boolean);
        for (const targetMod of targets) {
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
  }

  return { status: "active", severity: "error", findings };
}

/** Blanks JS/TS line and block comments while keeping string literals and newlines intact. */
function stripJsCommentsPreserveStrings(text) {
  const out = text.split("");
  const blank = (idx) => {
    if (out[idx] !== "\n") out[idx] = " ";
  };
  let mode = "code";
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i];
    const next = text[i + 1];
    if (mode === "line") {
      if (ch === "\n") mode = "code";
      else blank(i);
    } else if (mode === "block") {
      if (ch === "*" && next === "/") {
        blank(i);
        blank(i + 1);
        i += 1;
        mode = "code";
      } else {
        blank(i);
      }
    } else if (mode === "'" || mode === '"' || mode === "`") {
      if (ch === "\\") i += 1;
      else if (ch === mode) mode = "code";
    } else if (ch === "/" && next === "/") {
      mode = "line";
      blank(i);
    } else if (ch === "/" && next === "*") {
      mode = "block";
      blank(i);
    } else if (ch === "'" || ch === '"' || ch === "`") {
      mode = ch;
    }
  }
  return out.join("");
}

function resolveSrcLayerTarget(fromFile, specifier, srcDir) {
  const aliasMatch = /^@\/(features|app|core|ui)(?:\/([^/]+))?/.exec(specifier);
  if (aliasMatch) {
    return {
      layer: aliasMatch[1],
      feature: aliasMatch[1] === "features" ? (aliasMatch[2] ?? null) : null,
    };
  }

  if (specifier.startsWith(".")) {
    const resolved = path.resolve(path.dirname(fromFile), specifier);
    const relToSrc = path.relative(srcDir, resolved);
    if (!relToSrc.startsWith("..") && !path.isAbsolute(relToSrc)) {
      const parts = relToSrc.split(path.sep);
      const layer = parts[0];
      if (layer === "features" || layer === "app" || layer === "core" || layer === "ui") {
        return {
          layer,
          feature: layer === "features" ? (parts[1] ?? null) : null,
        };
      }
    }
  }
  return null;
}

/**
 * 6. Frontend 4-layer DAG & `features/` cross-import check (Rule 4).
 *    Enforces: `features/<A>` !-> `features/<B>`, `features/` !-> `app/`,
 *    `ui/` !-> `features/`|`app/`, `core/` !-> `features/`|`app/`.
 */
export async function checkFrontendFeatureIsolation(rootDir, snapshot = null) {
  const snap = snapshot ?? (await createRepoSnapshot(rootDir));
  const hasAnyLayer = snap.hasDir("src/features") || snap.hasDir("src/ui") || snap.hasDir("src/core");
  if (!hasAnyLayer) {
    return {
      status: "reserved",
      note: "src/features/ not created yet (activated in Stage 3)",
      findings: [],
    };
  }

  const srcDir = path.join(snap.root, "src");
  const findings = [];
  const importRe =
    /(?:from\s+["']([^"']+)["']|import\s*\(\s*["']([^"']+)["']\s*\)|(?:^|[;\n])\s*import\s+["']([^"']+)["'])/g;

  const scanFileImports = (relPath, onTarget) => {
    const absFile = path.join(snap.root, relPath);
    const stripped = stripJsCommentsPreserveStrings(snap.readText(relPath) ?? "");
    const lines = stripped.split("\n");
    for (let i = 0; i < lines.length; i += 1) {
      let match;
      importRe.lastIndex = 0;
      while ((match = importRe.exec(lines[i])) !== null) {
        const specifier = match[1] ?? match[2] ?? match[3];
        const target = resolveSrcLayerTarget(absFile, specifier, srcDir);
        if (target) onTarget(target, specifier, i + 1);
      }
    }
  };

  for (const ownFeature of snap.childDirs("src/features")) {
    for (const relPath of snap.filesUnder(`src/features/${ownFeature}/`, FEATURE_EXT)) {
      scanFileImports(relPath, (target, specifier, line) => {
        if (target.layer === "features" && target.feature && target.feature !== ownFeature) {
          findings.push({
            rule: "feature-isolation",
            file: relPath,
            line,
            message: `feature '${ownFeature}' imports from sibling feature '${target.feature}' (${specifier})`,
          });
        } else if (target.layer === "app") {
          findings.push({
            rule: "feature-isolation",
            file: relPath,
            line,
            message: `feature '${ownFeature}' must not import from upper layer 'app' (${specifier})`,
          });
        }
      });
    }
  }

  for (const lowerLayer of ["ui", "core"]) {
    for (const relPath of snap.filesUnder(`src/${lowerLayer}/`, FEATURE_EXT)) {
      scanFileImports(relPath, (target, specifier, line) => {
        if (target.layer === "features" || target.layer === "app") {
          findings.push({
            rule: "feature-isolation",
            file: relPath,
            line,
            message: `lower layer '${lowerLayer}' must not import from upper layer '${target.layer}' (${specifier})`,
          });
        }
      });
    }
  }

  return { status: "active", severity: "error", findings };
}
