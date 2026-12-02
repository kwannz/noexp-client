/**
 * Part of check #7 (Rules 13/14, FE-STATE-03): a promise `.catch` whose callback only yields a
 * literal turns a failed read into a normal-looking value. `.catch(() => [])` on the pending
 * approvals left the backend waiting while the UI showed nothing to approve. A rejection must be
 * logged and shown, so every such callback in src/ is rejected, with no exemptions: a caller that
 * truly expects a value on failure handles the error explicitly (log + visible state) instead.
 *
 * Works on code whose comments and string contents are already blanked (`maskTsNonCode` in
 * check.mjs): a string literal arrives as its quotes around spaces, so every string counts.
 */

// A literal value: [] {} null undefined true false void 0, a number, or a string / plain template.
const LITERAL = String.raw`(?:\[\s*\]|\{\s*\}|null|undefined|true|false|void\s+0|-?\d[\d_.eExXa-fA-F]*n?|'\s*'|"\s*"|\`\s*\`)`;
// Optionally parenthesised and/or followed by a type assertion: `({})`, `[] as Item[]`.
const VALUE = String.raw`\(?\s*${LITERAL}\s*\)?(?:\s+as\s+[\w$.<>\[\]|, ]+?)?`;
// An arrow body yielding VALUE directly, an empty block, or a block that only returns VALUE.
const BODY = String.raw`(?:${VALUE}|\{\s*(?:return(?:\s+${VALUE})?\s*;?\s*)?\})`;
const PARAMS = String.raw`(?:\(\s*[^()]*\)|[A-Za-z_$][\w$]*)`;
const ARROW = String.raw`(?:async\s+)?${PARAMS}\s*(?::\s*[^=()]+)?=>\s*${BODY}`;
const FUNCTION = String.raw`(?:async\s+)?function\s*[\w$]*\s*\([^()]*\)\s*(?::\s*[^{()]+)?\{\s*(?:return(?:\s+${VALUE})?\s*;?\s*)?\}`;
const CATCH_LITERAL = new RegExp(String.raw`\.catch\s*\(\s*(?:${ARROW}|${FUNCTION})\s*,?\s*\)`, "g");

/** Returns the 1-based line of every `.catch` callback in `maskedCode` that only yields a literal. */
export function findLiteralCatches(maskedCode) {
  const lines = [];
  for (const match of maskedCode.matchAll(CATCH_LITERAL)) {
    lines.push(maskedCode.slice(0, match.index).split("\n").length);
  }
  return lines;
}
