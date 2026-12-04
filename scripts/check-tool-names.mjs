/**
 * Static check #20 (CORE-02): built-in tool names belong to the one tool registry.
 *
 * Reads the names the registry owns from `crates/core/src/tools/registry.rs`
 * (`const *_TOOL_NAME: &str = "..."`) and fails on any exact string literal of one of those names
 * in production Rust under `crates/` outside the registry. Tests (`/tests/`, `tests*.rs`,
 * `*_tests.rs`, `#[cfg(test)]` modules) and comments are not scanned. Once `crates/core/src`
 * exists, a missing registry, or one declaring no names, fails too. No file is exempt.
 */

import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";
import { isRustTestFile } from "./check-exports.mjs";

export const TOOL_REGISTRY_FILE = "crates/core/src/tools/registry.rs";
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

export async function checkToolNameLiterals(rootDir, stripRustTestModules, snapshot = null) {
  const findings = [];
  const hasCoreSrc = snapshot
    ? snapshot.hasDir("crates/core/src")
    : await stat(path.join(rootDir, "crates", "core", "src")).then(() => true, () => false);
  if (!hasCoreSrc) {
    return { status: "reserved", note: "crates/core/src/ not created yet", findings };
  }
  let registrySource;
  if (snapshot) {
    if (snapshot.hasFile(TOOL_REGISTRY_FILE)) {
      registrySource = snapshot.readText(TOOL_REGISTRY_FILE);
    }
  } else {
    const registryPath = path.join(rootDir, TOOL_REGISTRY_FILE);
    try {
      if ((await stat(registryPath)).isFile()) {
        registrySource = await readFile(registryPath, "utf8");
      }
    } catch {
      registrySource = undefined;
    }
  }
  if (registrySource === undefined) {
    findings.push({
      rule: "tool-name-literals",
      file: TOOL_REGISTRY_FILE,
      line: 1,
      message: "the tool registry is missing, so tool-name literals cannot be checked (CORE-02)",
    });
    return { status: "active", severity: "error", findings };
  }
  const names = registryToolNames(registrySource);
  if (names.length === 0) {
    findings.push({
      rule: "tool-name-literals",
      file: TOOL_REGISTRY_FILE,
      line: 1,
      message: "the tool registry declares no `*_TOOL_NAME` constants (CORE-02)",
    });
    return { status: "active", severity: "error", findings };
  }
  const literal = new RegExp(`"(${names.map((n) => n.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|")})"`, "g");

  const scanFile = (relPath, raw, lines) => {
    literal.lastIndex = 0;
    if (!literal.test(raw)) return;
    for (let i = 0; i < lines.length; i += 1) {
      const trimmed = lines[i].trim();
      if (!trimmed || trimmed.startsWith("//")) continue;
      const code = stripLineComment(lines[i]);
      literal.lastIndex = 0;
      let match;
      while ((match = literal.exec(code)) !== null) {
        findings.push({
          rule: "tool-name-literals",
          file: relPath,
          line: i + 1,
          message: `tool name literal "${match[1]}" outside the tool registry; use the registry's constant or descriptor (CORE-02)`,
        });
      }
    }
  };

  if (snapshot) {
    for (const relPath of snapshot.filesUnder("crates/", new Set([".rs"]))) {
      if (relPath === TOOL_REGISTRY_FILE || isRustTestFile(relPath)) continue;
      const raw = snapshot.readText(relPath) ?? "";
      const lines = snapshot.rustStrippedLines(relPath, stripRustTestModules);
      scanFile(relPath, raw, lines);
    }
  } else {
    for (const file of await walkRust(path.join(rootDir, "crates"))) {
      const relPath = path.relative(rootDir, file).split(path.sep).join("/");
      if (relPath === TOOL_REGISTRY_FILE || isRustTestFile(relPath)) continue;
      const raw = await readFile(file, "utf8");
      scanFile(relPath, raw, stripRustTestModules(raw));
    }
  }
  return { status: "active", severity: "error", findings };
}
