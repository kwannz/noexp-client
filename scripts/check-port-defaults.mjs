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
 * A body that mentions `self` is still rejected when ANY value it can return is fixed. The return
 * positions are the tail expression, every `return` expression (nested ones included), and,
 * recursively, the tails of `if`/`else` branches, `match` arms and blocks in those positions, also
 * when wrapped in a one-argument call such as `Ok(if .. { .. } else { .. })`. A value is fixed when
 * it is a literal or a literal wrapped in constructors and conversions (`Ok("p1".into())`,
 * `Some(3)`, `vec![]`, `Vec::new()`, `String::new()`, `0`, `true`,
 * `Err(AppError::X("..".into()))`, `Ok(("p1").into())`), or `format!` with only a literal and no
 * `{..}` placeholder (`Ok(format!("p1"))`). So `{ let _ = self; Ok("p1".into()) }` cannot pass by
 * naming `self`, and neither can a literal hidden in one branch.
 *
 * Known limits of this static rule (INFRA-01c in the fix ledger; reviewers must check every kernel
 * port default body by hand): a literal bound to a variable first (`let v = "p1"; Ok(v.into())`)
 * is not traced, a default that delegates through `self` but drops an argument is not detected,
 * and a `return` inside a closure in the body is treated as a return of the method.
 *
 * If no trait is found under `crates/kernel/src` at all (the directory moved, or the scan broke),
 * the rule fails instead of passing with nothing checked.
 *
 * Comments and string contents are blanked before scanning, so braces inside them do not count.
 */

import { readFile } from "node:fs/promises";
import path from "node:path";
import { KERNEL_SRC, kernelRustFiles } from "./check-kernel-files.mjs";

/** Stands in for `{` inside a masked string literal (a `format!` placeholder). */
const PLACEHOLDER = "\u0001";

/** Blanks comments and the contents of string literals, keeping line breaks and offsets. */
function maskRust(text) {
  let out = "";
  let i = 0;
  const n = text.length;
  const blank = (s) => s.replace(/[^\n]/g, " ");
  // String contents keep a marker for `{` so a `format!` placeholder stays visible.
  const blankStr = (s) => s.replace(/[^\n{]/g, " ").replace(/\{/g, PLACEHOLDER);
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
      out += text.slice(i, open) + blankStr(text.slice(open, stop - 1 - hashes.length)) + text.slice(stop - 1 - hashes.length, stop);
      i = stop;
    } else if (ch === '"') {
      let j = i + 1;
      while (j < n && text[j] !== '"') j += text[j] === "\\" ? 2 : 1;
      out += '"' + blankStr(text.slice(i + 1, j)) + '"';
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
  if (/^\(\s*\)$/.test(expr)) return true;
  if (expr.startsWith("(") && matchClose(expr, 0) === expr.length - 1) return isFixedExpr(expr.slice(1, -1));
  if (new RegExp(`^format!\\s*\\(\\s*"[^"${PLACEHOLDER}]*"\\s*,?\\s*\\)$`).test(expr)) return true;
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

/** Index of the bracket closing the `(`, `[` or `{` at `open` in `text`, or -1. */
function matchClose(text, open) {
  let depth = 0;
  for (let i = open; i < text.length; i += 1) {
    const c = text[i];
    if (c === "(" || c === "[" || c === "{") depth += 1;
    else if (c === ")" || c === "]" || c === "}") {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

/** Index of the first `{` in `text` from `from` that is outside (), [], or -1. */
function blockOpen(text, from) {
  let depth = 0;
  for (let i = from; i < text.length; i += 1) {
    const c = text[i];
    if (c === "(" || c === "[") depth += 1;
    else if (c === ")" || c === "]") depth -= 1;
    else if (c === "{" && depth === 0) return i;
  }
  return -1;
}

/**
 * For an expression starting with a block-like construct (`if`/`else` chain, `match`, `loop`,
 * `for`, `while`, `unsafe`, a bare block), the end index of that construct and the inner text of
 * each block whose tail is a value of the construct; `null` otherwise.
 */
function blockLike(expr) {
  if (expr.startsWith("{")) {
    const end = matchClose(expr, 0);
    return end === -1 ? null : { end: end + 1, blocks: [expr.slice(1, end)], arms: null };
  }
  const kw = expr.match(/^(if|match|loop|for|while|unsafe)\b/);
  if (!kw) return null;
  if (kw[1] === "if") {
    const blocks = [];
    let at = 0;
    for (;;) {
      const open = blockOpen(expr, at);
      const end = open === -1 ? -1 : matchClose(expr, open);
      if (end === -1) return null;
      blocks.push(expr.slice(open + 1, end));
      const rest = expr.slice(end + 1).match(/^\s*else\b\s*/);
      if (!rest) return { end: end + 1, blocks, arms: null };
      at = end + 1 + rest[0].length;
    }
  }
  const open = blockOpen(expr, kw[0].length);
  const end = open === -1 ? -1 : matchClose(expr, open);
  if (end === -1) return null;
  const inner = expr.slice(open + 1, end);
  if (kw[1] === "match") return { end: end + 1, blocks: [], arms: matchArms(inner) };
  return { end: end + 1, blocks: kw[1] === "unsafe" ? [inner] : [], arms: null };
}

/** The arm expressions of a `match` body. */
function matchArms(inner) {
  const arms = [];
  let i = 0;
  while (i < inner.length) {
    const arrow = inner.indexOf("=>", i);
    if (arrow === -1) break;
    let j = arrow + 2;
    while (/\s/.test(inner[j] ?? "")) j += 1;
    let end;
    if (inner[j] === "{") {
      end = matchClose(inner, j) + 1;
      arms.push(inner.slice(j, end));
    } else {
      const part = splitTopLevel(inner.slice(j), ",")[0];
      end = j + part.length;
      arms.push(part);
    }
    if (end <= j) break;
    i = end + 1;
  }
  return arms;
}

/** The tail expression of a block's inner text ("" when it ends in a statement). */
function blockTail(inner) {
  let rest = splitTopLevel(inner, ";").at(-1).trim();
  for (;;) {
    const construct = blockLike(rest);
    if (!construct || rest.slice(construct.end).trim() === "") return rest;
    rest = rest.slice(construct.end).trim();
  }
}

/**
 * The leaf value expressions `expr` can evaluate to: the branch and arm tails of `if`/`match`
 * and blocks, also inside a one-argument wrapper call such as `Ok(match .. { .. })`.
 */
function valueLeaves(raw) {
  const expr = raw.trim();
  const construct = blockLike(expr);
  if (construct && expr.slice(construct.end).trim() === "") {
    const leaves = construct.blocks.map(blockTail).filter((t) => t !== "").flatMap(valueLeaves);
    return leaves.concat((construct.arms ?? []).flatMap(valueLeaves));
  }
  const call = expr.match(/^(?:\w+::)*\w+\s*\(/);
  if (call && !/^self\b/.test(expr) && matchClose(expr, call[0].length - 1) === expr.length - 1) {
    const arg = expr.slice(call[0].length, -1).trim();
    if (splitTopLevel(arg, ",").filter((a) => a.trim() !== "").length === 1 && blockLike(arg)) {
      return valueLeaves(arg);
    }
  }
  return [expr];
}

/** Every value expression a body can return: its tail and each `return` expression, expanded. */
function returnedExprs(body) {
  const exprs = [];
  for (const m of body.matchAll(/\breturn\b/g)) {
    let depth = 0;
    let j = m.index + m[0].length;
    for (; j < body.length; j += 1) {
      const c = body[j];
      if (c === "(" || c === "[" || c === "{") depth += 1;
      else if (c === ")" || c === "]" || c === "}") {
        if (depth === 0) break;
        depth -= 1;
      } else if ((c === ";" || c === ",") && depth === 0) break;
    }
    exprs.push(...valueLeaves(body.slice(m.index + m[0].length, j).trim() || "()"));
  }
  const tail = blockTail(body);
  if (tail !== "" && !/^return\b/.test(tail)) exprs.push(...valueLeaves(tail));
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

export async function checkPortDefaults(rootDir, snapshot = null) {
  const findings = [];
  let traits = 0;
  const entries = snapshot
    ? snapshot.filesUnder(`${KERNEL_SRC}/`, new Set([".rs"])).map((rel) => ({
        rel,
        source: snapshot.readText(rel) ?? "",
      }))
    : await Promise.all(
        (await kernelRustFiles(rootDir)).sort().map(async (file) => ({
          rel: path.relative(rootDir, file).split(path.sep).join("/"),
          source: await readFile(file, "utf8"),
        })),
      );
  for (const { rel, source } of entries) {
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
