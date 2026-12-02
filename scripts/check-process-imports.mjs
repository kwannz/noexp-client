/**
 * INFRA-06: finds imports of std/tokio `process::Command` in Rust source lines, including
 * `use` statements that span several lines (`use std::process::{\n ExitStatus,\n Command as X,\n};`),
 * which a line-by-line pattern cannot see, and the names `Command` is imported under.
 *
 * @param {string[]} lines Rust source lines (test modules already blanked out).
 * @returns {{ lines: Set<number>, names: Set<string> }} 0-based indexes of the lines inside such
 *   a `use` that name `Command`, and the local names (`Command` or its `as` alias).
 */
export function scanProcessCommandImports(lines) {
  const found = new Set();
  const names = new Set();
  const code = (line) => line.replace(/\/\/.*$/, "");
  for (let i = 0; i < lines.length; i += 1) {
    if (!/^\s*(?:pub(?:\([^)]*\))?\s+)?use\s+(?:::)?(?:std|tokio)\b/.test(code(lines[i]))) continue;
    let end = i;
    while (!code(lines[end]).includes(";") && end + 1 < lines.length) end += 1;
    const statement = lines.slice(i, end + 1).map(code).join(" ");
    if (/\bprocess\s*::/.test(statement) && /\bCommand\b/.test(statement)) {
      for (let j = i; j <= end; j += 1) {
        if (/\bCommand\b/.test(code(lines[j]))) found.add(j);
      }
      for (const match of statement.matchAll(/\bCommand\b(?:\s+as\s+(\w+))?/g)) {
        names.add(match[1] ?? "Command");
      }
    }
    i = end;
  }
  return { lines: found, names };
}
