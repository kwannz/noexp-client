/**
 * 职责：静态检查 #15（KERNEL-CAP-02 / ADR-012），约束 `crates/kernel/src` 下每个 `.rs` 文件不超过 1,500 行（含子目录，不设总计上限）。
 * 边界与依赖：依赖 `node:fs/promises`、`node:path` 与可选共享 `RepoSnapshot`，同时向 `check.mjs` 与 `check-port-defaults.mjs` 导出内核文件辅助函数。
 * 核心不变量/约束：行数统计方式与 Rust `str::lines` 一致（忽略末尾单个换行），并保持 `kernelRustFiles`/`isKernelSourceFile` 签名兼容。
 */

import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";

export const KERNEL_MAX_FILE_LINES = 1500;
export const KERNEL_SRC = "crates/kernel/src";
const RS_EXT = new Set([".rs"]);

async function rustFiles(dir, out = []) {
  try {
    await stat(dir);
  } catch {
    return out;
  }
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) await rustFiles(full, out);
    else if (entry.isFile() && entry.name.endsWith(".rs")) out.push(full);
  }
  return out;
}

function countLines(text) {
  if (text.length === 0) return 0;
  const parts = text.split("\n").length;
  return text.endsWith("\n") ? parts - 1 : parts;
}

/** Every `.rs` file under `crates/kernel/src`, subdirectories included (empty when the directory is missing). */
export function kernelRustFiles(rootDir) {
  return rustFiles(path.join(rootDir, KERNEL_SRC));
}

/** True for the files rule 15 governs (and rule 1 therefore skips). */
export function isKernelSourceFile(relPath) {
  return relPath.startsWith(`${KERNEL_SRC}/`) && relPath.endsWith(".rs");
}

export async function checkKernelFileLines(rootDir, limit = KERNEL_MAX_FILE_LINES, snapshot) {
  const findings = [];
  if (snapshot) {
    for (const relPath of snapshot.filesUnder(`${KERNEL_SRC}/`, RS_EXT)) {
      const lines = countLines(snapshot.readText(relPath) ?? "");
      if (lines > limit) {
        findings.push({
          rule: "kernel-file-size",
          file: relPath,
          line: lines,
          message: `${lines} lines (limit ${limit} per kernel file, AGENTS.md / ADR-012); split it into modules or move single-owner types back to their crate instead of compressing lines`,
        });
      }
    }
  } else {
    for (const file of await kernelRustFiles(rootDir)) {
      const lines = countLines(await readFile(file, "utf8"));
      if (lines > limit) {
        findings.push({
          rule: "kernel-file-size",
          file: path.relative(rootDir, file).split(path.sep).join("/"),
          line: lines,
          message: `${lines} lines (limit ${limit} per kernel file, AGENTS.md / ADR-012); split it into modules or move single-owner types back to their crate instead of compressing lines`,
        });
      }
    }
  }
  findings.sort((a, b) => b.line - a.line);
  return { status: "active", severity: "error", findings };
}
