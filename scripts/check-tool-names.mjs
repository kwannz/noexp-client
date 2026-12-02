/**
 * Static check #19 (CORE-02): built-in tool names belong to the one tool registry.
 *
 * Reads the names the registry owns from `crates/core/src/tools/registry.rs`
 * (`const *_TOOL_NAME: &str = "..."`) and fails on any exact string literal of one of those names
 * in production Rust under `crates/` outside the registry. Tests (`/tests/`, `tests*.rs`,
 * `*_tests.rs`, `#[cfg(test)]` modules) and comments are not scanned. Once `crates/core/src`
 * exists, a missing registry, or one declaring no names, fails too.
 *
 * Exemption: `crates/store/src/builtin_skills.rs` seeds skill rows whose `allowed_tools` name
 * tools as stored data; `store` may depend only on `kernel` (Rule 1), so it cannot import the
 * registry. Its literals are listed as exempt rather than hidden.
 */

import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";
import { isRustTestFile } from "./check-exports.mjs";

export const TOOL_REGISTRY_FILE = "crates/core/src/tools/registry.rs";
const EXEMPT_FILES = new Map([
  [
    "crates/store/src/builtin_skills.rs",
    "seed skill data in the store crate, which may depend only on kernel and cannot import the registry",
  ],
]);
const SKIP_DIRS = new Set(["target", "node_modules", ".git"]);

async function walkRust(dir, out = []) {
  let entries;
  try {
    entries = await readdir(dir, { withFileTypes: true });
  } catch {
    return out;
  }
  for (const entry of entries) {
    if (SKIP_DIRS.has(entry.name)) continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) await walkRust(full, out);
    else if (entry.isFile() && entry.name.endsWith(".rs")) out.push(full);
  }
  return out;
}

/** The line up to a `//` comment that starts outside a string literal. */
function stripLineComment(line) {
  let inString = false;
  for (let i = 0; i < line.length; i += 1) {
    const ch = line[i];
    if (inString) {
      if (ch === "\\") i += 1;
      else if (ch === '"') inString = false;
    } else if (ch === '"') {
      inString = true;
    } else if (ch === "/" && line[i + 1] === "/") {
      return line.slice(0, i);
    }
  }
  return line;
}

/** The tool names the registry declares, in declaration order. */
export function registryToolNames(source) {
  const names = [];
  const re = /\bconst\s+[A-Z0-9_]+_TOOL_NAME\s*:\s*&(?:'static\s+)?str\s*=\s*"([^"]+)"\s*;/g;
  let match;
  while ((match = re.exec(source)) !== null) names.push(match[1]);
  return names;
}

export async function checkToolNameLiterals(rootDir, stripRustTestModules) {
  const findings = [];
  const exempted = [];
  try {
    await stat(path.join(rootDir, "crates", "core", "src"));
  } catch {
    return { status: "reserved", note: "crates/core/src/ not created yet", findings, exempted };
  }
  const registryPath = path.join(rootDir, TOOL_REGISTRY_FILE);
  let registrySource;
  try {
    if (!(await stat(registryPath)).isFile()) throw new Error("not a file");
    registrySource = await readFile(registryPath, "utf8");
  } catch {
    findings.push({
      rule: "tool-name-literals",
      file: TOOL_REGISTRY_FILE,
      line: 1,
      message: "the tool registry is missing, so tool-name literals cannot be checked (CORE-02)",
    });
    return { status: "active", severity: "error", findings, exempted };
  }
  const names = registryToolNames(registrySource);
  if (names.length === 0) {
    findings.push({
      rule: "tool-name-literals",
      file: TOOL_REGISTRY_FILE,
      line: 1,
      message: "the tool registry declares no `*_TOOL_NAME` constants (CORE-02)",
    });
    return { status: "active", severity: "error", findings, exempted };
  }
  const literal = new RegExp(`"(${names.map((n) => n.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|")})"`, "g");

  for (const file of await walkRust(path.join(rootDir, "crates"))) {
    const relPath = path.relative(rootDir, file).split(path.sep).join("/");
    if (relPath === TOOL_REGISTRY_FILE || isRustTestFile(relPath)) continue;
    const raw = await readFile(file, "utf8");
    const lines = stripRustTestModules(raw);
    for (let i = 0; i < lines.length; i += 1) {
      const trimmed = lines[i].trim();
      if (!trimmed || trimmed.startsWith("//")) continue;
      const code = stripLineComment(lines[i]);
      literal.lastIndex = 0;
      let match;
      while ((match = literal.exec(code)) !== null) {
        const finding = {
          rule: "tool-name-literals",
          file: relPath,
          line: i + 1,
          message: `tool name literal "${match[1]}" outside the tool registry; use the registry's constant or descriptor (CORE-02)`,
        };
        const reason = EXEMPT_FILES.get(relPath);
        if (reason) exempted.push({ ...finding, message: `${finding.message} — exempt: ${reason}` });
        else findings.push(finding);
      }
    }
  }
  return { status: "active", severity: "error", findings, exempted };
}
