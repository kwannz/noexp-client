/**
 * Static check #15 (KERNEL-CAP-01, ADR-012): the shared `kernel` crate stays small.
 *
 * AGENTS.md caps `crates/kernel/src/*.rs` at 2,500 lines. The user set the number
 * on 2026-12-02 without saying whether it applies per file or to the whole crate;
 * the stricter reading, the total over every `.rs` file under `crates/kernel/src`
 * (subdirectories included, so moving code into a submodule does not escape it),
 * is enforced until the user says otherwise. Lines are counted the way the
 * in-app code metrics count them (`str::lines`), so both report the same total.
 */

import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";

export const KERNEL_MAX_TOTAL_LINES = 2500;
const KERNEL_SRC = "crates/kernel/src";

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

export async function checkKernelTotalLines(rootDir, limit = KERNEL_MAX_TOTAL_LINES) {
  let total = 0;
  for (const file of await rustFiles(path.join(rootDir, KERNEL_SRC))) {
    total += countLines(await readFile(file, "utf8"));
  }
  const findings = total > limit
    ? [{
        rule: "kernel-total",
        file: KERNEL_SRC,
        line: total,
        message: `kernel total is ${total} lines (limit ${limit}, AGENTS.md / ADR-012); move single-owner types back to their crate instead of compressing lines`,
      }]
    : [];
  return { status: "active", severity: "error", total, findings };
}
