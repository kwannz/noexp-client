/**
 * Static check #18 (INFRA-01): a kernel port must not fabricate a result in a default method body.
 *
 * `crates/kernel/src/ports.rs` declares the traits every driver and store implements. A default
 * body such as `async fn allocate_page(..) -> AppResult<String> { Ok("p1".to_string()) }` lets an
 * implementor that never did the work report success with an invented value, which AGENTS.md
 * forbids. A default body is only allowed when it derives its result from the implementor, i.e.
 * it calls other methods through `self` (for example `finish_space` delegating to
 * `release_space`). Any default body that never touches `self` returns a fixed value (a literal,
 * `Ok(..)` of a literal, an empty `Vec`, a built struct or a fixed error) and is rejected: remove
 * the body so each implementor provides the real behaviour or its own explicit coded error.
 *
 * Comments and string contents are blanked before scanning, so braces inside them do not count.
 */

import { readFile } from "node:fs/promises";
import path from "node:path";

export const PORTS_FILE = "crates/kernel/src/ports.rs";

/** Blanks comments and the contents of string literals, keeping line breaks and offsets. */
function maskRust(text) {
  let out = "";
  let i = 0;
  const n = text.length;
  const blank = (s) => s.replace(/[^\n]/g, " ");
  while (i < n) {
    const ch = text[i];
    const next = text[i + 1];
    if (ch === "/" && next === "/") {
      const end = text.indexOf("\n", i);
      const stop = end === -1 ? n : end;
      out += blank(text.slice(i, stop));
      i = stop;
    } else if (ch === "/" && next === "*") {
      const end = text.indexOf("*/", i + 2);
      const stop = end === -1 ? n : end + 2;
      out += blank(text.slice(i, stop));
      i = stop;
    } else if (ch === "r" && /^r#*"/.test(text.slice(i, i + 10)) && !/[\w]/.test(text[i - 1] ?? "")) {
      const hashes = text.slice(i + 1).match(/^#*/)[0];
      const open = i + 1 + hashes.length + 1;
      const close = text.indexOf(`"${hashes}`, open);
      const stop = close === -1 ? n : close + 1 + hashes.length;
      out += text.slice(i, open) + blank(text.slice(open, stop - 1 - hashes.length)) + text.slice(stop - 1 - hashes.length, stop);
      i = stop;
    } else if (ch === '"') {
      let j = i + 1;
      while (j < n && text[j] !== '"') j += text[j] === "\\" ? 2 : 1;
      out += '"' + blank(text.slice(i + 1, j)) + '"';
      i = j + 1;
    } else {
      out += ch;
      i += 1;
    }
  }
  return out;
}

/** Index of the brace closing the one at `open`, or -1. */
function matchBrace(code, open) {
  let depth = 0;
  for (let i = open; i < code.length; i += 1) {
    if (code[i] === "{") depth += 1;
    else if (code[i] === "}") {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

function lineOf(code, index) {
  return code.slice(0, index).split("\n").length;
}

/**
 * Returns `{ trait, method, line }` for every trait method in `source` whose default body never
 * refers to `self`.
 */
export function findFabricatedDefaults(source) {
  const code = maskRust(source);
  const found = [];
  for (const match of code.matchAll(/\btrait\s+(\w+)[^{;]*\{/g)) {
    const open = match.index + match[0].length - 1;
    const close = matchBrace(code, open);
    if (close === -1) continue;
    let i = open + 1;
    while (i < close) {
      const fnMatch = /\bfn\s+(\w+)/g;
      fnMatch.lastIndex = i;
      const m = fnMatch.exec(code);
      if (!m || m.index >= close) break;
      let j = m.index + m[0].length;
      let parens = 0;
      while (j < close) {
        const c = code[j];
        if (c === "(" || c === "[") parens += 1;
        else if (c === ")" || c === "]") parens -= 1;
        else if (parens === 0 && (c === "{" || c === ";")) break;
        j += 1;
      }
      if (code[j] !== "{") {
        i = j + 1;
        continue;
      }
      const end = matchBrace(code, j);
      if (end === -1) break;
      if (!/\bself\b/.test(code.slice(j + 1, end))) {
        found.push({ trait: match[1], method: m[1], line: lineOf(code, m.index) });
      }
      i = end + 1;
    }
  }
  return found;
}

export async function checkPortDefaults(rootDir) {
  const file = path.join(rootDir, PORTS_FILE);
  let source;
  try {
    source = await readFile(file, "utf8");
  } catch (err) {
    if (err.code === "ENOENT") return { status: "active", severity: "error", findings: [] };
    throw err;
  }
  const findings = findFabricatedDefaults(source).map(({ trait, method, line }) => ({
    rule: "port-defaults",
    file: PORTS_FILE,
    line,
    message: `default body of ${trait}::${method} never uses self, so it fabricates a fixed result for every implementor that omits it (INFRA-01); remove the body so each implementor provides the real behaviour or its own explicit coded error`,
  }));
  return { status: "active", severity: "error", findings };
}
