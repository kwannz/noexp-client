/**
 * 职责：解析 `get_git_diff` 原始统一补丁文本，提取文件变更统计与供行级引用（`PORT-DESK-QUOTE`）使用的行号及 Git Blob 对象锚点。
 * 边界与依赖：位于 `src/core/` 公共纯逻辑层，零外部依赖，供 `features/review` 与测试共用。
 * 核心不变量/约束：C 风格八进制转义路径按 UTF-8 还原；仅完整未截断的新增/删除行携带 `DiffAnchor`（512 KiB 截断边界行不生成伪锚点）。
 */
export interface DiffAnchor {
  path: string;
  line: number;
  revision: string | null;
}

export interface DiffRow {
  text: string;
  kind: "header" | "hunk" | "addition" | "deletion" | "plain";
  anchor?: DiffAnchor;
}

export interface UnifiedDiffStats {
  filesChanged: number;
  additions: number;
  deletions: number;
}

const TRUNCATION_MARKER = "...[diff truncated at 512 KiB]";
const ZERO_OBJECT = /^0+$/;
const C_ESCAPES: Record<string, string> = { a: "\x07", b: "\b", t: "\t", n: "\n", v: "\v", f: "\f", r: "\r" };

function headerPath(raw: string): string | null {
  let name = raw.split("\t", 1)[0];
  if (name === "/dev/null") return null;
  if (name.startsWith('"') && name.endsWith('"')) {
    name = name.slice(1, -1).replace(/(?:\\[0-7]{3})+|\\(.)/g, (whole: string, char?: string) => {
      if (char) return C_ESCAPES[char] ?? char;
      const bytes = (whole.match(/[0-7]{3}/g) ?? []).map((octal) => parseInt(octal, 8));
      const decoded = new TextDecoder().decode(new Uint8Array(bytes));
      return decoded.includes("\uFFFD") ? whole : decoded;
    });
  }
  return name.replace(/^[ab]\//, "");
}

export function parseWorkspaceDiff(text: string): {
  rows: DiffRow[];
  stats: UnifiedDiffStats;
  revisionsByPath: Record<string, { before: string | null; after: string | null }>;
} {
  const rows: DiffRow[] = [];
  const stats: UnifiedDiffStats = { filesChanged: 0, additions: 0, deletions: 0 };
  const revisionsByPath: Record<string, { before: string | null; after: string | null }> = {};
  if (!text.trim()) return { rows, stats, revisionsByPath };

  const lines = text.split(/\r?\n/);
  let beforePath: string | null = null;
  let afterPath: string | null = null;
  let beforeRevision: string | null = null;
  let afterRevision: string | null = null;
  let oldLine = 0;
  let newLine = 0;
  let oldRemaining = 0;
  let newRemaining = 0;
  let gitHeaders = 0;
  let patchHeaders = 0;

  for (const [i, line] of lines.entries()) {
    const row: DiffRow = { text: line, kind: "plain" };
    rows.push(row);
    if (line.startsWith("diff --git ")) {
      gitHeaders++;
      row.kind = "header";
      beforePath = afterPath = beforeRevision = afterRevision = null;
      oldRemaining = newRemaining = 0;
      continue;
    }
    const hunk = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/.exec(line);
    if (hunk) {
      row.kind = "hunk";
      oldLine = Number(hunk[1]);
      oldRemaining = Number(hunk[2] ?? 1);
      newLine = Number(hunk[3]);
      newRemaining = Number(hunk[4] ?? 1);
      continue;
    }
    if (oldRemaining || newRemaining) {
      const partial = lines[i + 1] === TRUNCATION_MARKER;
      if (line.startsWith("-") && oldRemaining) {
        row.kind = "deletion";
        if (beforePath && !partial) row.anchor = { path: beforePath, line: oldLine, revision: beforeRevision };
        stats.deletions++;
        oldLine++;
        oldRemaining--;
      } else if (line.startsWith("+") && newRemaining) {
        row.kind = "addition";
        if (afterPath && !partial) row.anchor = { path: afterPath, line: newLine, revision: afterRevision };
        stats.additions++;
        newLine++;
        newRemaining--;
      } else if ((line.startsWith(" ") || line === "") && oldRemaining && newRemaining) {
        oldLine++;
        newLine++;
        oldRemaining--;
        newRemaining--;
      }
      continue;
    }
    const index = /^index ([\da-f]+)\.\.([\da-f]+)/.exec(line);
    if (index) {
      beforeRevision = ZERO_OBJECT.test(index[1]) ? null : index[1];
      afterRevision = ZERO_OBJECT.test(index[2]) ? null : index[2];
    } else if (line.startsWith("--- ")) {
      row.kind = "header";
      beforePath = headerPath(line.slice(4));
      if (beforePath) revisionsByPath[beforePath] = { before: beforeRevision, after: afterRevision };
    } else if (line.startsWith("+++ ")) {
      row.kind = "header";
      afterPath = headerPath(line.slice(4));
      if (afterPath) revisionsByPath[afterPath] = { before: beforeRevision, after: afterRevision };
      patchHeaders++;
    }
  }
  stats.filesChanged = gitHeaders || patchHeaders;
  return { rows, stats, revisionsByPath };
}
