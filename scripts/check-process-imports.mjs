/**
 * 职责：静态检查 #3 辅助模块（INFRA-06），扫描 Rust 源码中跨行的 `std/tokio::process::Command` 及 `process` 模块整体导入与别名。
 * 边界与依赖：无外部依赖，由 `scripts/check.mjs` 的 `checkCrateDependencies` 与 `checkDriverProcessBoundary` 调用。
 * 核心不变量/约束：允许 `use std::process::{ExitStatus, Stdio}` 与 `CommandExt` 等非启动导入，但严禁导入 `Command` 或整个 `process` 模块（含 `as` 别名）。
 *
 * @param {string[]} lines Rust source lines (test modules already blanked out).
 * @returns {{ lines: Set<number>, names: Set<string> }} 0-based indexes of the lines inside such
 *   a `use` that name `Command` or the `process` module itself, and the local names (`Command` or its `as` alias).
 */
export function scanProcessCommandImports(lines) {
  const found = new Set();
  const names = new Set();
  const code = (line) => line.replace(/\/\/.*$/, "");
  const bareProcessRe = /(?:^|[\s{,])(?:(?:::)?(?:std|tokio)\s*::\s*)?process(?:\s+as\s+(\w+))?\s*(?=[,};])/g;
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
    bareProcessRe.lastIndex = 0;
    let procMatch;
    let matchedBareProcess = false;
    while ((procMatch = bareProcessRe.exec(statement)) !== null) {
      matchedBareProcess = true;
      const modAlias = procMatch[1] ?? "process";
      names.add(`${modAlias}::Command`);
    }
    if (matchedBareProcess) {
      for (let j = i; j <= end; j += 1) {
        if (/\bprocess\b/.test(code(lines[j]))) found.add(j);
      }
    }
    i = end;
  }
  return { lines: found, names };
}
