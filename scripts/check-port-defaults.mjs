/**
 * Static check #18 (INFRA-01): a kernel port must not fabricate a result in a default method body.
 *
 * The traits every driver and store implements live in `crates/kernel/src` (`ports.rs`,
 * `computer.rs`, and any file a later split creates: rule 15 caps each kernel file at 1,500
 * lines, which encourages splitting). Every `.rs` file under that directory, subdirectories
 * included, is scanned. A default body such as
 * `async fn allocate_page(..) -> AppResult<String> { Ok("p1".to_string()) }` lets an implementor
 * that never did the work report success with an invented value, which AGENTS.md forbids. A
 * default body is only allowed when it derives its result from the implementor, i.e. it calls
 * other methods through `self` (for example `finish_space` delegating to `release_space`). Any
 * default body that never touches `self` returns a fixed value (a literal, `Ok(..)` of a literal,
 * an empty `Vec`, a built struct or a fixed error) and is rejected: remove the body so each
 * implementor provides the real behaviour or its own explicit coded error.
 *
 * A body that mentions `self` is still rejected when the value it returns is fixed: the tail
 * expression, or a top-level `return`, is a literal or a literal wrapped in constructors and
 * conversions (`Ok("p1".into())`, `Some(3)`, `vec![]`, `Vec::new()`, `String::new()`, `0`,
 * `true`, `Err(AppError::X("..".into()))`), so `{ let _ = self; Ok("p1".into()) }` cannot pass by
 * naming `self`. A default that delegates through `self` but drops an argument is not detected
 * statically (follow-up INFRA-01c in the fix ledger).
 *
 * If no trait is found under `crates/kernel/src` at all (the directory moved, or the scan broke),
 * the rule fails instead of passing with nothing checked.
 *
 * Comments and string contents are blanked before scanning, so braces inside them do not count.
 */

import { readFile } from "node:fs/promises";
import path from "node:path";
import { KERNEL_SRC, kernelRustFiles } from "./check-kernel-files.mjs";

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

const CONVERSIONS = /\.(?:into|to_string|to_owned)\(\s*\)$/;
const EMPTY_CTORS = /^(?:[A-Z]\w*(?:::<[^()]*>)?::)?(?:new|default)\(\s*\)$/;

/** Splits `text` at top-level occurrences of `sep` (outside (), [], {}). */
function splitTopLevel(text, sep) {
  const parts = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < text.length; i += 1) {
    const c = text[i];
    if (c === "(" || c === "[" || c === "{") depth += 1;
    else if (c === ")" || c === "]" || c === "}") depth -= 1;
    else if (c === sep && depth === 0) {
      parts.push(text.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(text.slice(start));
  return parts;
}

/**
 * True when `expr` (comments and string contents already blanked) is a fixed value: a literal,
 * an empty collection or default, a path such as `None` or `Status::Unknown`, or a call / `vec!`
 * whose arguments are all fixed values, possibly followed by `.into()` style conversions.
 */
function isFixedExpr(raw) {
  let expr = raw.trim();
  while (CONVERSIONS.test(expr)) expr = expr.replace(CONVERSIONS, "").trim();
  if (expr === "") return false;
  if (/^-?\d[\d_]*(?:\.\d[\d_]*)?(?:[iuf](?:8|16|32|64|128|size))?$/.test(expr)) return true;
  if (/^(?:true|false|None|\(\s*\))$/.test(expr)) return true;
  if (/^b?"[^"]*"$/.test(expr) || /^r#*"[^"]*"#*$/.test(expr) || /^'(?:[^'\\]|\\.[^']*)'$/.test(expr)) return true;
  if (EMPTY_CTORS.test(expr)) return true;
  if (/^(?:\w+::)*[A-Z][A-Z0-9_]*[a-z]\w*$/.test(expr) && expr.includes("::")) return true;
  const call = expr.match(/^(vec!\s*\[|(?:\w+::)*\w+\s*\()([\s\S]*)[\])]$/);
  if (call && !/^self\b/.test(expr)) {
    const args = call[2].trim();
    if (args === "") return true;
    return splitTopLevel(args, ",").every((arg) => arg.trim() === "" || isFixedExpr(arg));
  }
  return false;
}

/** The value expressions a body returns at top level: its tail expression and any `return`. */
function returnedExprs(body) {
  const statements = splitTopLevel(body, ";").map((part) => part.trim());
  const exprs = [];
  statements.forEach((stmt, idx) => {
    const ret = stmt.match(/^return\b([\s\S]*)$/);
    if (ret) exprs.push(ret[1].trim() || "()");
    else if (idx === statements.length - 1 && stmt !== "") exprs.push(stmt);
  });
  return exprs;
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

function countTraits(source) {
  return [...maskRust(source).matchAll(/\btrait\s+\w+[^{;]*\{/g)].length;
}

/**
 * Returns `{ trait, method, line, reason }` for every trait method in `source` whose default body
 * never refers to `self` (`no-self`) or returns a fixed value (`fixed-return`).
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
      const body = code.slice(j + 1, end);
      if (!/\bself\b/.test(body)) {
        found.push({ trait: match[1], method: m[1], line: lineOf(code, m.index), reason: "no-self" });
      } else if (returnedExprs(body).some(isFixedExpr)) {
        found.push({ trait: match[1], method: m[1], line: lineOf(code, m.index), reason: "fixed-return" });
      }
      i = end + 1;
    }
  }
  return found;
}

export async function checkPortDefaults(rootDir) {
  const findings = [];
  let traits = 0;
  for (const file of (await kernelRustFiles(rootDir)).sort()) {
    const rel = path.relative(rootDir, file).split(path.sep).join("/");
    const source = await readFile(file, "utf8");
    traits += countTraits(source);
    for (const { trait, method, line, reason } of findFabricatedDefaults(source)) {
      const what = reason === "no-self" ? "never uses self" : "returns a fixed value (a literal or literal-wrapped expression)";
      findings.push({
        rule: "port-defaults",
        file: rel,
        line,
        message: `default body of ${trait}::${method} ${what}, so it fabricates a fixed result for every implementor that omits it (INFRA-01); remove the body so each implementor provides the real behaviour or its own explicit coded error`,
      });
    }
  }
  if (traits === 0) {
    findings.push({
      rule: "port-defaults",
      file: KERNEL_SRC,
      line: 0,
      message: `no trait found in any .rs file under ${KERNEL_SRC}, so rule 18 would check nothing (INFRA-01); the kernel port traits moved or the scan broke, fix the rule before relying on it`,
    });
  }
  return { status: "active", severity: "error", findings };
}
