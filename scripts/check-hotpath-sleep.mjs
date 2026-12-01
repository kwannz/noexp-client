/**
 * Static check #12 (Card 3 / M13 #6):
 * Verifies ZERO artificial `sleep` calls (`tokio::time::sleep`, `std::thread::sleep`,
 * `sleep_until`, `SPAWN_START_DEFER_MS`) exist on the Send -> gateway request hot path.
 */

import { readFile, stat } from "node:fs/promises";
import path from "node:path";

export const SEND_HOTPATH_FILES = [
  "crates/core/src/run/prepare.rs",
  "crates/core/src/run/runner.rs",
  "crates/core/src/run/context_gather.rs",
  "crates/core/src/run/memory_recall.rs",
  "crates/core/src/run/workspace_hooks.rs",
  "crates/core/src/prompt/compiler.rs",
  "crates/core/src/prompt/project_context.rs",
];

const FORBIDDEN_PATTERNS = [
  { name: "tokio::time::sleep", re: /\btokio::time::sleep(?:_until)?\s*\(/ },
  { name: "std::thread::sleep", re: /\bstd::thread::sleep\s*\(/ },
  { name: "time::sleep", re: /\btime::sleep(?:_until)?\s*\(/ },
  { name: "SPAWN_START_DEFER_MS", re: /\bSPAWN_START_DEFER_MS\b/ },
];

async function fileExists(p) {
  try {
    const st = await stat(p);
    return st.isFile();
  } catch {
    return false;
  }
}

export async function checkHotpathSleep(rootDir, stripRustTestModules) {
  const findings = [];

  for (const relPath of SEND_HOTPATH_FILES) {
    const full = path.join(rootDir, relPath);
    if (!(await fileExists(full))) continue;

    const raw = await readFile(full, "utf8");
    const lines = stripRustTestModules ? stripRustTestModules(raw) : raw.split("\n");

    for (let i = 0; i < lines.length; i += 1) {
      const line = lines[i];
      const trimmed = line.trim();
      if (!trimmed || trimmed.startsWith("//")) continue;
      // Strip trailing line comments so explanatory comments do not false-positive.
      const codeOnly = line.replace(/\/\/.*$/, "");
      for (const pat of FORBIDDEN_PATTERNS) {
        if (pat.re.test(codeOnly)) {
          findings.push({
            rule: "hotpath-sleep",
            file: relPath,
            line: i + 1,
            message: `forbidden sleep/defer '${pat.name}' on Send -> gateway hot path (Card 3 / M13 #6)`,
          });
        }
      }
    }
  }

  return { status: "active", severity: "error", findings };
}
