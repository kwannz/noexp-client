/**
 * Static check #14 (MOTION-01): motion runs only on the properties that change.
 *
 * `transition-all` (and plain CSS `transition: all`) animates every property,
 * including layout ones such as width, height and padding, whenever any of them
 * changes. UI code names the properties it animates instead, for example
 * `transition-[background-color,border-color,color,opacity,transform]`,
 * `transition-opacity` or `transition-transform`.
 */

import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";

const SCANNED_EXTENSIONS = new Set([".ts", ".tsx", ".css"]);
const TRANSITION_ALL_RE = /(?<![\w-])transition-all(?![\w-])|\btransition(?:-property)?\s*:\s*all\b/;

async function walk(dir, out = []) {
  try {
    await stat(dir);
  } catch {
    return out;
  }
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) await walk(full, out);
    else if (entry.isFile() && SCANNED_EXTENSIONS.has(path.extname(entry.name))) out.push(full);
  }
  return out;
}

export async function checkMotionTransitions(rootDir) {
  const findings = [];
  for (const file of await walk(path.join(rootDir, "src"))) {
    const relPath = path.relative(rootDir, file).split(path.sep).join("/");
    const lines = (await readFile(file, "utf8")).split("\n");
    for (let i = 0; i < lines.length; i += 1) {
      const trimmed = lines[i].trim();
      if (trimmed.startsWith("//") || trimmed.startsWith("*") || trimmed.startsWith("/*")) continue;
      if (TRANSITION_ALL_RE.test(lines[i])) {
        findings.push({
          rule: "motion-transitions",
          file: relPath,
          line: i + 1,
          message: "transition-all animates layout properties; list only the properties that change (transform, opacity, colors)",
        });
      }
    }
  }
  return { status: "active", severity: "error", findings };
}
