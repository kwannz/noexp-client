#!/usr/bin/env node
/**
 * 职责：工作区诚实代码量（LOC）、共享模块复用度与完备性指标统计 CLI（`node scripts/metrics.mjs`）。
 * 边界与依赖：仅依赖 Node 标准库与 `scripts/check-kernel-files.mjs`，只读扫描 `crates/`、`src/`、`sidecar/pi-extension/`、`tests/` 与 `docs/fix-ledger.md`。
 * 核心不变量/约束：诚实产品代码口径（`prodLoc`）同时计入全部 Rust 产品 `.rs`、`src/` 下 `.ts/.tsx/.css`、紧凑三语 `.json` 与 `sidecar/pi-extension/**`，杜绝通过切换后缀或挪目录隐瞒代码量。
 */
import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { isKernelSourceFile, KERNEL_MAX_FILE_LINES } from "./check-kernel-files.mjs";

const SKIP_DIRS = new Set([
  "target",
  "node_modules",
  "dist",
  ".git",
  ".worktrees",
  "src-tauri",
  ".vscode",
  ".idea",
]);

const SHARED_TARGETS = [
  {
    modulePath: "crates/kernel",
    relPrefix: "crates/kernel/src",
    patterns: ["use kernel::", "kernel::"],
    lang: "rs",
  },
  {
    modulePath: "crates/store",
    relPrefix: "crates/store/src",
    patterns: ["use store::", "store::"],
    lang: "rs",
  },
  {
    modulePath: "crates/net",
    relPrefix: "crates/net/src",
    patterns: ["use net::", "net::"],
    lang: "rs",
  },
  {
    modulePath: "crates/drivers",
    relPrefix: "crates/drivers/src",
    patterns: ["use drivers::", "drivers::"],
    lang: "rs",
  },
  {
    modulePath: "crates/core/src/guard",
    relPrefix: "crates/core/src/guard",
    patterns: ["crate::guard", "core::guard"],
    lang: "rs",
  },
  {
    modulePath: "crates/core/src/tools",
    relPrefix: "crates/core/src/tools",
    patterns: ["crate::tools", "core::tools"],
    lang: "rs",
  },
  {
    modulePath: "crates/core/src/prompt",
    relPrefix: "crates/core/src/prompt",
    patterns: ["crate::prompt", "core::prompt"],
    lang: "rs",
  },
  {
    modulePath: "crates/core/src/orchestrate",
    relPrefix: "crates/core/src/orchestrate",
    patterns: ["crate::orchestrate", "core::orchestrate"],
    lang: "rs",
  },
  {
    modulePath: "@/core/i18n",
    relPrefix: "src/core/i18n",
    patterns: ["@/core/i18n"],
    lang: "ts",
  },
  {
    modulePath: "@/core/transport",
    relPrefix: "src/core/transport",
    patterns: ["@/core/transport"],
    lang: "ts",
  },
  {
    modulePath: "@/core/bindings",
    relPrefix: "src/core/bindings",
    patterns: ["@/core/bindings"],
    lang: "ts",
  },
  {
    modulePath: "@/core/errors",
    relPrefix: "src/core/errors",
    patterns: ["@/core/errors"],
    lang: "ts",
  },
  {
    modulePath: "@/ui/primitives",
    relPrefix: "src/ui/primitives.tsx",
    patterns: ["@/ui/primitives"],
    lang: "ts",
  },
  {
    modulePath: "@/ui/utils",
    relPrefix: "src/ui/utils.ts",
    patterns: ["@/ui/utils"],
    lang: "ts",
  },
  {
    modulePath: "@/ui/ime",
    relPrefix: "src/ui/ime.ts",
    patterns: ["@/ui/ime"],
    lang: "ts",
  },
  {
    modulePath: "@/ui/phase",
    relPrefix: "src/ui/phase.ts",
    patterns: ["@/ui/phase"],
    lang: "ts",
  },
];

async function isFile(p) {
  try {
    return (await stat(p)).isFile();
  } catch {
    return false;
  }
}

async function isDir(p) {
  try {
    return (await stat(p)).isDirectory();
  } catch {
    return false;
  }
}

async function walk(dir, exts, out = []) {
  if (!(await isDir(dir))) return out;
  const entries = await readdir(dir, { withFileTypes: true });
  for (const entry of entries) {
    if (entry.isSymbolicLink()) continue;
    if (entry.isDirectory()) {
      if (SKIP_DIRS.has(entry.name) || entry.name.startsWith(".test-cache")) {
        continue;
      }
      await walk(path.join(dir, entry.name), exts, out);
    } else if (entry.isFile()) {
      const ext = path.extname(entry.name).slice(1);
      if (exts.has(ext)) {
        out.push(path.join(dir, entry.name));
      }
    }
  }
  return out;
}

function relSlash(rootDir, filePath) {
  return path.relative(rootDir, filePath).split(path.sep).join("/");
}

function countLines(text) {
  if (!text) return 0;
  return text.split(/\r?\n/).length - (text.endsWith("\n") ? 1 : 0);
}

/**
 * Counts compact JSON honestly: if a multi-entry JSON file is minified onto a single line to game
 * physical line counts, count its top-level/nested entries (>= 1 line per key); formatted JSON uses
 * physical line count.
 */
function countJsonLinesHonest(text) {
  const physical = countLines(text);
  if (physical > 2 || !text.trim()) return physical;
  try {
    const parsed = JSON.parse(text);
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      const keys = Object.keys(parsed);
      if (keys.length > physical) {
        return keys.length + 2;
      }
    }
  } catch {
    // Keep physical line count on invalid JSON.
  }
  return physical;
}

function splitRustProdAndTest(relPath, text) {
  const lines = text.split(/\r?\n/);
  const total = lines.length - (text.endsWith("\n") ? 1 : 0);
  if (
    relPath.includes("/tests/") ||
    relPath.endsWith("/tests.rs") ||
    relPath.endsWith("_tests.rs") ||
    relPath.includes("tests_stage")
  ) {
    return { prod: 0, test: total };
  }
  for (let i = 0; i < lines.length; i += 1) {
    if (lines[i].trim() === "#[cfg(test)]") {
      const next = (lines[i + 1] ?? "").trim();
      if (next.startsWith("mod ") || next.startsWith("pub mod ")) {
        return { prod: i, test: Math.max(0, total - i) };
      }
    }
  }
  return { prod: total, test: 0 };
}

function classifyArea(relPath) {
  const parts = relPath.split("/");
  if (parts[0] === "crates" && parts.length >= 2) {
    return `crates/${parts[1]}`;
  }
  if (parts[0] === "sidecar" && parts.length >= 2) {
    return `sidecar/${parts[1]}`;
  }
  if (parts[0] === "src" && parts[1] === "features" && parts.length >= 3) {
    return `src/features/${parts[2]}`;
  }
  if (parts[0] === "src" && parts.length >= 2) {
    return `src/${parts[1]}`;
  }
  if (parts[0] === "tests") return "tests";
  return "other";
}

async function parseFixLedger(rootDir) {
  const ledgerPath = path.join(rootDir, "docs", "fix-ledger.md");
  if (!(await isFile(ledgerPath))) {
    return { closed: 0, total: 0 };
  }
  const raw = await readFile(ledgerPath, "utf8");
  let total = 0;
  let closed = 0;
  for (const line of raw.split(/\r?\n/)) {
    const m = /^\|\s*([A-Z]-\d{2})\s*\|\s*(.+?)\s*\|/.exec(line.trim());
    if (!m) continue;
    total += 1;
    if (m[2].includes("已修")) closed += 1;
  }
  return { closed, total };
}

export async function collectMetrics(rootDir = path.resolve(".")) {
  const rustFiles = (await walk(path.join(rootDir, "crates"), new Set(["rs"]))).sort();
  const srcFiles = (
    await walk(path.join(rootDir, "src"), new Set(["ts", "tsx", "css", "json"]))
  ).sort();
  const sidecarFiles = (
    await walk(path.join(rootDir, "sidecar", "pi-extension"), new Set(["ts", "tsx", "js", "mjs"]))
  ).sort();
  const testJsFiles = (await walk(path.join(rootDir, "tests"), new Set(["mjs", "ts"]))).sort();

  let totalFiles = 0;
  let rustLoc = 0;
  let srcTsLoc = 0;
  let cssLoc = 0;
  let localeJsonLoc = 0;
  let sidecarLoc = 0;
  let testLoc = 0;
  let kernelLoc = 0;
  let kernelMaxFileLoc = 0;
  let kernelMaxFilePath = "";
  let maxFileLoc = 0;
  let maxFilePath = "";

  const areas = new Map();
  const reuseCounts = new Map();
  const targetLines = new Map();

  function addArea(area, prod, test, fileTotal, relPath) {
    const cur = areas.get(area) ?? {
      area,
      files: 0,
      prodLoc: 0,
      testLoc: 0,
      maxFileLoc: 0,
      maxFilePath: "",
    };
    cur.files += 1;
    cur.prodLoc += prod;
    cur.testLoc += test;
    if (fileTotal > cur.maxFileLoc) {
      cur.maxFileLoc = fileTotal;
      cur.maxFilePath = relPath;
    }
    areas.set(area, cur);
  }

  for (const file of rustFiles) {
    const text = await readFile(file, "utf8");
    const relPath = relSlash(rootDir, file);
    const total = countLines(text);
    const { prod, test } = splitRustProdAndTest(relPath, text);
    totalFiles += 1;
    rustLoc += prod;
    testLoc += test;
    if (isKernelSourceFile(relPath)) {
      // Kernel files are capped per file by check rule 15, not by Rule 10.
      kernelLoc += total;
      if (total > kernelMaxFileLoc) {
        kernelMaxFileLoc = total;
        kernelMaxFilePath = relPath;
      }
    } else if (total > maxFileLoc) {
      maxFileLoc = total;
      maxFilePath = relPath;
    }
    addArea(classifyArea(relPath), prod, test, total, relPath);

    for (const target of SHARED_TARGETS) {
      if (target.lang !== "rs") continue;
      if (relPath.startsWith(target.relPrefix)) {
        targetLines.set(target.modulePath, (targetLines.get(target.modulePath) ?? 0) + total);
      } else if (target.patterns.some((pat) => text.includes(pat))) {
        reuseCounts.set(target.modulePath, (reuseCounts.get(target.modulePath) ?? 0) + 1);
      }
    }
  }

  for (const file of srcFiles) {
    const text = await readFile(file, "utf8");
    const relPath = relSlash(rootDir, file);
    const ext = path.extname(file);
    const total = ext === ".json" ? countJsonLinesHonest(text) : countLines(text);
    totalFiles += 1;
    if (ext === ".css") {
      cssLoc += total;
    } else if (ext === ".json") {
      localeJsonLoc += total;
    } else {
      srcTsLoc += total;
    }
    if (total > maxFileLoc) {
      maxFileLoc = total;
      maxFilePath = relPath;
    }
    addArea(classifyArea(relPath), total, 0, total, relPath);

    if (ext === ".ts" || ext === ".tsx") {
      for (const target of SHARED_TARGETS) {
        if (target.lang !== "ts") continue;
        if (relPath === target.relPrefix || relPath.startsWith(target.relPrefix)) {
          targetLines.set(target.modulePath, (targetLines.get(target.modulePath) ?? 0) + total);
        } else if (target.patterns.some((pat) => text.includes(pat))) {
          reuseCounts.set(target.modulePath, (reuseCounts.get(target.modulePath) ?? 0) + 1);
        }
      }
    }
  }

  for (const file of sidecarFiles) {
    const text = await readFile(file, "utf8");
    const relPath = relSlash(rootDir, file);
    const total = countLines(text);
    totalFiles += 1;
    sidecarLoc += total;
    if (total > maxFileLoc) {
      maxFileLoc = total;
      maxFilePath = relPath;
    }
    addArea(classifyArea(relPath), total, 0, total, relPath);
  }

  for (const file of testJsFiles) {
    const text = await readFile(file, "utf8");
    const relPath = relSlash(rootDir, file);
    const total = countLines(text);
    totalFiles += 1;
    testLoc += total;
    addArea("tests", 0, total, total, relPath);
  }

  const tsLoc = srcTsLoc + sidecarLoc;
  const frontendLoc = srcTsLoc + cssLoc + localeJsonLoc;
  const prodLoc = rustLoc + frontendLoc + sidecarLoc;

  const topReused = SHARED_TARGETS.map((t) => ({
    modulePath: t.modulePath,
    importCount: reuseCounts.get(t.modulePath) ?? 0,
    lines: targetLines.get(t.modulePath) ?? 0,
  }))
    .filter((entry) => entry.importCount > 0 || entry.lines > 0)
    .sort((a, b) => b.importCount - a.importCount || a.modulePath.localeCompare(b.modulePath))
    .slice(0, 15);

  const ledger = await parseFixLedger(rootDir);
  const hasTrilingualTs =
    (await isFile(path.join(rootDir, "src/core/i18n/en.ts"))) &&
    (await isFile(path.join(rootDir, "src/core/i18n/zh-CN.ts"))) &&
    (await isFile(path.join(rootDir, "src/core/i18n/zh-TW.ts")));
  const hasTrilingualJson = localeJsonLoc > 0;
  const rule17Items = [
    {
      name: "Backend dispatch & store",
      ok: await isFile(path.join(rootDir, "crates/app/src/dispatch.rs")),
    },
    {
      name: "Frontend features & shell",
      ok:
        (await isFile(path.join(rootDir, "src/App.tsx"))) &&
        (await isDir(path.join(rootDir, "src/features"))),
    },
    { name: "Trilingual i18n (en/zh-CN/zh-TW)", ok: hasTrilingualTs || hasTrilingualJson },
    { name: "Automated tests", ok: testLoc > 0 && (await isDir(path.join(rootDir, "tests"))) },
    {
      name: "Docs (README + Glossary)",
      ok:
        (await isFile(path.join(rootDir, "README.md"))) &&
        (await isFile(path.join(rootDir, "docs/glossary.md"))),
    },
    { name: "Rule 10 file size <= 1000 LOC", ok: maxFileLoc > 0 && maxFileLoc <= 1000 },
    {
      name: `Kernel file size <= ${KERNEL_MAX_FILE_LINES} LOC (ADR-012)`,
      ok: kernelMaxFileLoc <= KERNEL_MAX_FILE_LINES,
    },
  ];
  const rule17ScorePct = Math.round(
    (rule17Items.filter((c) => c.ok).length * 100) / rule17Items.length,
  );
  const ledgerPct = ledger.total > 0 ? Math.round((ledger.closed * 100) / ledger.total) : 100;
  const completenessPct = Math.round((rule17ScorePct + ledgerPct) / 2);

  return {
    totalFiles,
    totalLoc: prodLoc + testLoc,
    prodLoc,
    rustLoc,
    tsLoc,
    srcTsLoc,
    cssLoc,
    localeJsonLoc,
    sidecarLoc,
    frontendLoc,
    testLoc,
    kernelLoc,
    kernelMaxFileLoc,
    kernelMaxFilePath,
    maxFileLoc,
    maxFilePath,
    completenessPct,
    ledger,
    rule17ScorePct,
    rule17Items,
    topReused,
    byArea: [...areas.values()].sort((a, b) => a.area.localeCompare(b.area)),
    generatedAt: new Date().toISOString(),
  };
}

function formatMarkdownReport(m) {
  const lines = [];
  lines.push("# noexp Workspace Code Metrics & Reuse Report");
  lines.push("");
  lines.push(`Generated: ${m.generatedAt}`);
  lines.push("");
  lines.push("## Summary");
  lines.push("");
  lines.push("| Metric | Value |");
  lines.push("|---|---|");
  lines.push(`| Total scanned files | ${m.totalFiles} |`);
  lines.push(`| Honest Product LOC (Rust + src TS/TSX/CSS/JSON + sidecar/pi-extension) | ${m.prodLoc.toLocaleString()} |`);
  lines.push(`| Total LOC (prod + test) | ${m.totalLoc.toLocaleString()} |`);
  lines.push(`| Production Rust LOC | ${m.rustLoc.toLocaleString()} |`);
  lines.push(`| Production Frontend LOC (TS/TSX ${m.srcTsLoc.toLocaleString()} + CSS ${m.cssLoc.toLocaleString()} + JSON ${m.localeJsonLoc.toLocaleString()}) | ${m.frontendLoc.toLocaleString()} |`);
  lines.push(`| Production pi-extension LOC (sidecar/pi-extension) | ${m.sidecarLoc.toLocaleString()} |`);
  lines.push(`| Test LOC (Rust + Node) | ${m.testLoc.toLocaleString()} |`);
  lines.push(
    `| Kernel total (crates/kernel/src, no total limit) | ${m.kernelLoc.toLocaleString("en-US")} LOC |`,
  );
  lines.push(
    `| Largest kernel file (ADR-012 <= ${KERNEL_MAX_FILE_LINES.toLocaleString("en-US")} per file) | ${m.kernelMaxFileLoc} LOC (${m.kernelMaxFilePath || "none"}) |`,
  );
  lines.push(
    `| Largest non-kernel file (Rule 10 <= 1,000) | ${m.maxFileLoc} LOC (${m.maxFilePath}) |`,
  );
  lines.push(`| Repair ledger closure | ${m.ledger.closed} / ${m.ledger.total} |`);
  lines.push(
    `| Completeness score (Ledger + Rule 17) | ${m.completenessPct}% (Rule 17: ${m.rule17ScorePct}%) |`,
  );
  lines.push("");
  lines.push("## LOC by Crate & Frontend Area");
  lines.push("");
  lines.push("| Area | Files | Prod LOC | Test LOC | Max File |");
  lines.push("|---|---:|---:|---:|---:|");
  for (const a of m.byArea) {
    lines.push(
      `| \`${a.area}\` | ${a.files} | ${a.prodLoc} | ${a.testLoc} | ${a.maxFileLoc} |`,
    );
  }
  lines.push("");
  lines.push("## Shared Module Reuse Leaderboard (Rule 5)");
  lines.push("");
  lines.push("| Shared Module | Reference Files | Module LOC |");
  lines.push("|---|---:|---:|");
  for (const r of m.topReused) {
    lines.push(`| \`${r.modulePath}\` | ${r.importCount} | ${r.lines} |`);
  }
  lines.push("");
  lines.push("## Rule 17 Six-Element Completeness");
  lines.push("");
  for (const item of m.rule17Items) {
    lines.push(`- [${item.ok ? "x" : " "}] ${item.name}`);
  }
  lines.push("");
  return lines.join("\n");
}

const isCli =
  process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isCli) {
  const args = new Set(process.argv.slice(2));
  const rootDir = path.resolve(".");
  collectMetrics(rootDir)
    .then((report) => {
      if (args.has("--json")) {
        process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
      } else {
        process.stdout.write(formatMarkdownReport(report));
      }
    })
    .catch((err) => {
      process.stderr.write(`metrics failed: ${err?.message ?? String(err)}\n`);
      process.exitCode = 1;
    });
}
