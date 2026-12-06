/**
 * 职责：单次遍历并读取仓库源码与配置，构建供全部 21 项静态检查共享的只读 `RepoSnapshot`。
 * 边界与依赖：仅依赖 Node 标准库（`node:fs/promises`、`node:path`），服务于 `scripts/check.mjs` 及 `scripts/check-*.mjs`，不引入外部依赖。
 * 核心不变量/约束：只读快照在单次 `runAllChecks` 内不可变；目录缺失（`ENOENT`）按不存在记录，真实 I/O 错误直接上抛（fail-closed）；`SKIP_DIRS` 与原规则严格一致。
 */

import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";

export const SKIP_DIRS = new Set([
  "node_modules",
  "dist",
  "target",
  ".git",
  ".test-cache",
  ".claude",
  ".worktrees",
  "gen",
]);

const WALK_ROOTS = [
  {
    dir: "src",
    exts: new Set([".rs", ".ts", ".tsx", ".js", ".mjs", ".cjs", ".css", ".html"]),
  },
  {
    dir: "src-tauri/src",
    exts: new Set([".rs", ".ts", ".tsx", ".js", ".mjs", ".css"]),
  },
  {
    dir: "src-tauri/tests",
    exts: new Set([".rs", ".ts", ".tsx", ".js", ".mjs", ".css"]),
  },
  {
    dir: "crates",
    exts: new Set([".rs", ".ts", ".tsx", ".js", ".mjs", ".css"]),
    exactNames: new Set(["Cargo.toml", "tauri.conf.json", "tauri.gray.conf.json"]),
  },
  {
    dir: "tests",
    exts: new Set([".rs", ".ts", ".tsx", ".js", ".mjs", ".cjs", ".css"]),
  },
  {
    dir: "scripts",
    exts: new Set([".rs", ".ts", ".tsx", ".js", ".mjs", ".css"]),
  },
  {
    dir: "bench",
    exts: new Set([".mjs", ".js", ".ts", ".tsx"]),
    skipRelDirs: new Set(["bench/results"]),
  },
  {
    dir: "clients",
    exts: new Set([".mjs", ".js", ".ts", ".tsx", ".json", ".md"]),
  },
  {
    dir: "docs",
    exts: new Set([".md"]),
  },
  {
    dir: ".github",
    exts: new Set([".yml", ".yaml"]),
  },
];

const EXTRA_FILES = [
  "Cargo.toml",
  "package.json",
  "README.md",
  "AGENTS.md",
  "CLAUDE.md",
  "index.html",
  ".github/workflows/release.yml",
  ".cargo/config.toml",
];

const READ_CONCURRENCY = 32;

async function statOrNull(p) {
  try {
    return await stat(p);
  } catch (err) {
    if (err?.code === "ENOENT" || err?.code === "ENOTDIR") return null;
    throw err;
  }
}

async function mapWithConcurrency(items, limit, worker) {
  if (items.length === 0) return;
  let cursor = 0;
  const count = Math.min(limit, items.length);
  await Promise.all(
    Array.from({ length: count }, async () => {
      while (cursor < items.length) {
        const idx = cursor;
        cursor += 1;
        await worker(items[idx]);
      }
    }),
  );
}

/**
 * 构建仓库只读快照：单次并行遍历全部受检子树并读取所需文件。
 * @param {string} rootDir
 */
export async function createRepoSnapshot(rootDir) {
  const root = path.resolve(rootDir);
  const dirs = new Set([""]);
  const childDirsMap = new Map();
  const discoveredFiles = new Set();

  function recordDir(relDir) {
    if (!dirs.has(relDir)) dirs.add(relDir);
    if (!relDir) return;
    const slash = relDir.lastIndexOf("/");
    const parent = slash === -1 ? "" : relDir.slice(0, slash);
    const name = slash === -1 ? relDir : relDir.slice(slash + 1);
    let set = childDirsMap.get(parent);
    if (!set) {
      set = new Set();
      childDirsMap.set(parent, set);
    }
    set.add(name);
  }

  async function walkRoot(spec) {
    const startAbs = path.join(root, spec.dir);
    const st = await statOrNull(startAbs);
    if (!st || !st.isDirectory()) return;

    // Register ancestor dirs (e.g., "src-tauri" for "src-tauri/src").
    const parts = spec.dir.split("/");
    for (let i = 1; i <= parts.length; i += 1) {
      recordDir(parts.slice(0, i).join("/"));
    }

    async function visit(absDir, relDir) {
      const entries = await readdir(absDir, { withFileTypes: true });
      const subTasks = [];
      for (const entry of entries) {
        if (SKIP_DIRS.has(entry.name)) continue;
        const childRel = relDir ? `${relDir}/${entry.name}` : entry.name;
        if (entry.isDirectory()) {
          if (spec.skipRelDirs?.has(childRel)) continue;
          recordDir(childRel);
          subTasks.push(visit(path.join(absDir, entry.name), childRel));
        } else if (entry.isFile()) {
          const ext = path.extname(entry.name);
          if (spec.exts.has(ext) || spec.exactNames?.has(entry.name)) {
            discoveredFiles.add(childRel);
          }
        }
      }
      if (subTasks.length > 0) await Promise.all(subTasks);
    }

    await visit(startAbs, spec.dir);
  }

  await Promise.all([
    ...WALK_ROOTS.map(walkRoot),
    ...EXTRA_FILES.map(async (relPath) => {
      const st = await statOrNull(path.join(root, relPath));
      if (st?.isFile()) discoveredFiles.add(relPath);
    }),
  ]);

  const sortedFiles = [...discoveredFiles].sort();
  const contents = new Map();
  const filesByExt = new Map();

  for (const relPath of sortedFiles) {
    const ext = path.extname(relPath);
    let list = filesByExt.get(ext);
    if (!list) {
      list = [];
      filesByExt.set(ext, list);
    }
    list.push(relPath);
  }

  await mapWithConcurrency(sortedFiles, READ_CONCURRENCY, async (relPath) => {
    const text = await readFile(path.join(root, relPath), "utf8");
    contents.set(relPath, text);
  });

  const sortedChildDirs = new Map();
  for (const [parent, set] of childDirsMap) {
    sortedChildDirs.set(parent, [...set].sort());
  }

  const strippedCache = new WeakMap();

  const snapshot = {
    root,
    filesByExt,
    contents,
    dirs,
    allFiles: sortedFiles,
    hasFile(relPath) {
      return contents.has(relPath);
    },
    hasDir(relDir) {
      return dirs.has(relDir);
    },
    readText(relPath) {
      return contents.get(relPath);
    },
    childDirs(relDir) {
      return sortedChildDirs.get(relDir) ?? [];
    },
    filesUnder(prefix, exts) {
      const normalized = prefix.endsWith("/") ? prefix : `${prefix}/`;
      if (exts && exts.size === 1) {
        const [onlyExt] = exts;
        const list = filesByExt.get(onlyExt) ?? [];
        return list.filter((p) => p.startsWith(normalized));
      }
      return sortedFiles.filter((p) => {
        if (!p.startsWith(normalized)) return false;
        return !exts || exts.has(path.extname(p));
      });
    },
    rustStrippedLines(relPath, stripFn) {
      let byFile = strippedCache.get(stripFn);
      if (!byFile) {
        byFile = new Map();
        strippedCache.set(stripFn, byFile);
      }
      let lines = byFile.get(relPath);
      if (!lines) {
        const raw = contents.get(relPath) ?? "";
        lines = stripFn(raw);
        byFile.set(relPath, lines);
      }
      return lines;
    },
  };

  return Object.freeze(snapshot);
}
