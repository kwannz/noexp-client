/**
 * 职责：统一 Git Diff 纯解析与结构化适配层，将 `get_git_diff` 原始补丁与后端 `StructuredDiff` 归一化为 `UnifiedDiffFile[]`。
 * 边界与依赖：位于 `src/core/`，仅依赖生成的 `@/core/bindings` 类型，供 `src/ui/DiffView.tsx` 与各功能面板共享，无 UI 或 store 依赖。
 * 核心不变量/约束：保留 Git C-quote 非 ASCII 路径解码、512 KiB 截断守卫（截断前一行不附带 `anchor`）与完整 Git blob `revision` 锚点；统计值严格满足 `filesChanged === files.length` 与逐文件增删行守恒。
 */
import type { StructuredDiff } from "@/core/bindings";

export type DiffFileStatus =
  | "added"
  | "modified"
  | "deleted"
  | "renamed"
  | "copied"
  | "untracked"
  | "changed";

export type DiffLineKind = "add" | "del" | "context";

/** Where a changed line lives: the side's file path, its 1-based line number and its Git object ID. */
export interface DiffAnchor {
  path: string;
  line: number;
  revision: string | null;
}

export interface UnifiedDiffLine {
  kind: DiffLineKind;
  oldLine: number | null;
  newLine: number | null;
  /** Content text without the leading `+` / `-` / ` ` diff sigil. */
  text: string;
  /** Present on added/removed lines that were not cut off by the 512 KiB limit. */
  anchor?: DiffAnchor;
}

export interface UnifiedDiffHunk {
  header: string;
  lines: UnifiedDiffLine[];
}

export interface UnifiedDiffFile {
  path: string;
  oldPath?: string | null;
  status: DiffFileStatus;
  additions: number;
  deletions: number;
  hunks: UnifiedDiffHunk[];
  truncated?: boolean;
}

export interface UnifiedDiffStats {
  filesChanged: number;
  additions: number;
  deletions: number;
}

export interface ParsedUnifiedDiff {
  files: UnifiedDiffFile[];
  stats: UnifiedDiffStats;
  truncated: boolean;
}

const TRUNCATION_MARKER = "...[diff truncated at 512 KiB]";
const ZERO_OBJECT = /^0+$/;

const ESCAPES: Record<string, string> = {
  a: "\x07",
  b: "\b",
  t: "\t",
  n: "\n",
  v: "\v",
  f: "\f",
  r: "\r",
};

// Git C-quotes names with tabs, quotes or non-ASCII bytes. Decode contiguous octal UTF-8
// bytes together; keep Git's spelling of names that are not valid UTF-8.
function decodeGitPath(raw: string): string {
  let name = raw;
  if (name.startsWith('"') && name.endsWith('"') && name.length >= 2) {
    name = name.slice(1, -1).replace(/(?:\\[0-7]{3})+|\\(.)/g, (whole: string, char?: string) => {
      if (char) return ESCAPES[char] ?? char;
      const bytes = (whole.match(/[0-7]{3}/g) ?? []).map((octal) => parseInt(octal, 8));
      const decoded = new TextDecoder().decode(new Uint8Array(bytes));
      return decoded.includes("\uFFFD") ? whole : decoded;
    });
  }
  return name.replace(/^[ab]\//, "");
}

function headerPath(raw: string): string | null {
  const name = raw.split("\t", 1)[0];
  if (name === "/dev/null") return null;
  return decodeGitPath(name);
}

/** Extracts fallback `(aPath, bPath)` from a `diff --git ...` header (used for binary/mode-only files without `---`/`+++`). */
function parseGitDiffHeaderPaths(rest: string): { before: string | null; after: string | null } {
  const tokens: string[] = [];
  let i = 0;
  while (i < rest.length && tokens.length < 2) {
    while (i < rest.length && rest[i] === " ") i += 1;
    if (i >= rest.length) break;
    if (rest[i] === '"') {
      let j = i + 1;
      while (j < rest.length) {
        if (rest[j] === "\\" && j + 1 < rest.length) {
          j += 2;
          continue;
        }
        if (rest[j] === '"') {
          j += 1;
          break;
        }
        j += 1;
      }
      tokens.push(rest.slice(i, j));
      i = j;
    } else {
      const nextB = rest.indexOf(" b/", i);
      if (tokens.length === 0 && nextB !== -1) {
        tokens.push(rest.slice(i, nextB));
        i = nextB + 1;
      } else {
        const space = rest.indexOf(" ", i);
        if (space === -1) {
          tokens.push(rest.slice(i));
          break;
        }
        tokens.push(rest.slice(i, space));
        i = space + 1;
      }
    }
  }
  const before = tokens[0] ? decodeGitPath(tokens[0]) : null;
  const after = tokens[1] ? decodeGitPath(tokens[1]) : before;
  return { before, after };
}

function normalizeDiffFileStatus(raw: string): DiffFileStatus {
  switch (raw) {
    case "added":
    case "modified":
    case "deleted":
    case "renamed":
    case "copied":
    case "untracked":
      return raw;
    default:
      return "changed";
  }
}

function normalizeDiffLineKind(raw: string): DiffLineKind {
  if (raw === "add") return "add";
  if (raw === "del") return "del";
  return "context";
}

/** Canonical 1-based line number for a diff line (prefers `newLine`, falls back to `oldLine`). */
export function diffLineNumber(line: UnifiedDiffLine): number {
  return line.newLine ?? line.oldLine ?? 1;
}

/**
 * Parses the review patch from `get_git_diff` into normalized `UnifiedDiffFile[]`.
 * Added and removed lines carry the anchor a quote needs; a line cut off by the 512 KiB limit carries none.
 */
export function parseWorkspaceDiff(text: string): ParsedUnifiedDiff {
  const files: UnifiedDiffFile[] = [];
  const stats: UnifiedDiffStats = { filesChanged: 0, additions: 0, deletions: 0 };
  let truncated = false;
  if (!text.trim()) return { files, stats, truncated };

  const lines = text.split(/\r?\n/);
  let currentFile: UnifiedDiffFile | null = null;
  let currentHunk: UnifiedDiffHunk | null = null;
  let beforePath: string | null = null;
  let afterPath: string | null = null;
  let beforeRevision: string | null = null;
  let afterRevision: string | null = null;
  let sawPlusHeader = false;
  let inUntrackedSection = false;
  let oldLine = 0;
  let newLine = 0;
  let oldRemaining = 0;
  let newRemaining = 0;

  const ensureFile = (fallbackPath: string): UnifiedDiffFile => {
    if (!currentFile) {
      currentFile = {
        path: fallbackPath,
        status: "modified",
        additions: 0,
        deletions: 0,
        hunks: [],
      };
      files.push(currentFile);
    }
    return currentFile;
  };

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];

    if (line === TRUNCATION_MARKER) {
      truncated = true;
      if (currentFile) currentFile.truncated = true;
      oldRemaining = 0;
      newRemaining = 0;
      continue;
    }

    if (line.startsWith("diff --git ")) {
      inUntrackedSection = false;
      const { before, after } = parseGitDiffHeaderPaths(line.slice("diff --git ".length));
      beforePath = before;
      afterPath = after;
      beforeRevision = null;
      afterRevision = null;
      sawPlusHeader = false;
      currentHunk = null;
      oldRemaining = 0;
      newRemaining = 0;
      currentFile = {
        path: after ?? before ?? "",
        oldPath: before && after && before !== after ? before : null,
        status: "modified",
        additions: 0,
        deletions: 0,
        hunks: [],
      };
      files.push(currentFile);
      continue;
    }

    const hunk = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/.exec(line);
    if (hunk && (oldRemaining === 0 && newRemaining === 0)) {
      inUntrackedSection = false;
      const file = ensureFile(afterPath ?? beforePath ?? "");
      oldLine = Number(hunk[1]);
      oldRemaining = Number(hunk[2] ?? 1);
      newLine = Number(hunk[3]);
      newRemaining = Number(hunk[4] ?? 1);
      currentHunk = { header: line, lines: [] };
      file.hunks.push(currentHunk);
      continue;
    }

    if (oldRemaining > 0 || newRemaining > 0) {
      if (line.startsWith("\\ No newline at end of file")) {
        continue;
      }
      const partial = lines[i + 1] === TRUNCATION_MARKER;
      if (partial) {
        truncated = true;
        if (currentFile) currentFile.truncated = true;
      }
      const file = ensureFile(afterPath ?? beforePath ?? "");
      if (!currentHunk) {
        currentHunk = { header: "@@", lines: [] };
        file.hunks.push(currentHunk);
      }

      if (line.startsWith("-") && oldRemaining > 0) {
        const entry: UnifiedDiffLine = {
          kind: "del",
          oldLine,
          newLine: null,
          text: line.slice(1),
        };
        if (beforePath && !partial) {
          entry.anchor = { path: beforePath, line: oldLine, revision: beforeRevision };
        }
        currentHunk.lines.push(entry);
        file.deletions += 1;
        stats.deletions += 1;
        oldLine += 1;
        oldRemaining -= 1;
      } else if (line.startsWith("+") && newRemaining > 0) {
        const entry: UnifiedDiffLine = {
          kind: "add",
          oldLine: null,
          newLine,
          text: line.slice(1),
        };
        if (afterPath && !partial) {
          entry.anchor = { path: afterPath, line: newLine, revision: afterRevision };
        }
        currentHunk.lines.push(entry);
        file.additions += 1;
        stats.additions += 1;
        newLine += 1;
        newRemaining -= 1;
      } else if ((line.startsWith(" ") || line === "") && oldRemaining > 0 && newRemaining > 0) {
        currentHunk.lines.push({
          kind: "context",
          oldLine,
          newLine,
          text: line.startsWith(" ") ? line.slice(1) : "",
        });
        oldLine += 1;
        newLine += 1;
        oldRemaining -= 1;
        newRemaining -= 1;
      }
      continue;
    }

    if (line === "# Untracked files:") {
      inUntrackedSection = true;
      currentFile = null;
      currentHunk = null;
      continue;
    }

    if (inUntrackedSection && line.startsWith("?? ")) {
      const rel = decodeGitPath(line.slice(3).trim());
      if (rel) {
        files.push({
          path: rel,
          status: "untracked",
          additions: 0,
          deletions: 0,
          hunks: [],
        });
      }
      continue;
    }

    if (line.startsWith("new file mode ")) {
      if (currentFile) currentFile.status = "added";
      continue;
    }
    if (line.startsWith("deleted file mode ")) {
      if (currentFile) currentFile.status = "deleted";
      continue;
    }
    if (line.startsWith("rename from ")) {
      beforePath = decodeGitPath(line.slice("rename from ".length));
      if (currentFile) {
        currentFile.status = "renamed";
        currentFile.oldPath = beforePath;
      }
      continue;
    }
    if (line.startsWith("rename to ")) {
      afterPath = decodeGitPath(line.slice("rename to ".length));
      if (currentFile) {
        currentFile.status = "renamed";
        currentFile.path = afterPath;
      }
      continue;
    }
    if (line.startsWith("copy from ")) {
      beforePath = decodeGitPath(line.slice("copy from ".length));
      if (currentFile) {
        currentFile.status = "copied";
        currentFile.oldPath = beforePath;
      }
      continue;
    }
    if (line.startsWith("copy to ")) {
      afterPath = decodeGitPath(line.slice("copy to ".length));
      if (currentFile) {
        currentFile.status = "copied";
        currentFile.path = afterPath;
      }
      continue;
    }

    const index = /^index ([\da-f]+)\.\.([\da-f]+)/.exec(line);
    if (index) {
      beforeRevision = ZERO_OBJECT.test(index[1]) ? null : index[1];
      afterRevision = ZERO_OBJECT.test(index[2]) ? null : index[2];
    } else if (line.startsWith("--- ")) {
      if (!currentFile || sawPlusHeader) {
        beforeRevision = null;
        afterRevision = null;
        afterPath = null;
        sawPlusHeader = false;
        currentHunk = null;
        currentFile = {
          path: "",
          status: "modified",
          additions: 0,
          deletions: 0,
          hunks: [],
        };
        files.push(currentFile);
      }
      beforePath = headerPath(line.slice(4));
      if (beforePath === null) {
        currentFile.status = "added";
      } else if (!currentFile.path) {
        currentFile.path = beforePath;
      }
    } else if (line.startsWith("+++ ")) {
      sawPlusHeader = true;
      afterPath = headerPath(line.slice(4));
      const file = ensureFile(afterPath ?? beforePath ?? "");
      if (afterPath === null) {
        file.status = "deleted";
        if (beforePath) file.path = beforePath;
      } else {
        file.path = afterPath;
        if (beforePath === null) {
          file.status = "added";
        } else if (beforePath !== afterPath && file.status === "modified") {
          file.status = "renamed";
          file.oldPath = beforePath;
        }
      }
    }
  }

  stats.filesChanged = files.length;
  return { files, stats, truncated };
}

/** Normalizes a backend `StructuredDiff` into the same `UnifiedDiffFile[]` rendered by `DiffView`. */
export function fromStructuredDiff(diff: StructuredDiff | null | undefined): UnifiedDiffFile[] {
  if (!diff) return [];
  return diff.files.map((file) => ({
    path: file.path,
    status: normalizeDiffFileStatus(file.status),
    additions: file.additions,
    deletions: file.deletions,
    hunks: file.hunks.map((hunk) => ({
      header: hunk.header,
      lines: hunk.lines.map((line) => ({
        kind: normalizeDiffLineKind(line.kind),
        oldLine: line.oldLine ?? null,
        newLine: line.newLine ?? null,
        text: line.text,
      })),
    })),
  }));
}
