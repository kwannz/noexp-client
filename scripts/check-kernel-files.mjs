/**
 * Static check #15 (KERNEL-CAP-02, ADR-012): every file of the shared `kernel` crate stays small.
 *
 * AGENTS.md caps each file under `crates/kernel/src` (subdirectories included) at 1,500
 * lines. The user clarified decision D3 on 2026-12-02: the limit applies per file and
 * there is no total limit for the crate (the 2,500-line total read by KERNEL-CAP-01 is
 * withdrawn). Kernel files are therefore governed by this rule instead of the repo-wide
 * 1,000-line rule (rule 1), so each file gets exactly one size finding. Lines are counted
 * the way the in-app code metrics count them (`str::lines`).
 */

import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";

export const KERNEL_MAX_FILE_LINES = 1500;
export const KERNEL_SRC = "crates/kernel/src";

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

export async function checkKernelFileLines(rootDir, limit = KERNEL_MAX_FILE_LINES) {
  const findings = [];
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
  findings.sort((a, b) => b.line - a.line);
  return { status: "active", severity: "error", findings };
}
