/** Where a changed line lives: the side's file path, its line number and its Git object ID. */
interface DiffAnchor {
  path: string;
  line: number;
  revision: string | null;
}

interface DiffRow {
  text: string;
  kind: "header" | "hunk" | "addition" | "deletion" | "plain";
  anchor?: DiffAnchor;
}

interface UnifiedDiffStats {
  filesChanged: number;
  additions: number;
  deletions: number;
}

const TRUNCATION_MARKER = "...[diff truncated at 512 KiB]";
const ZERO_OBJECT = /^0+$/;

// Git C-quotes names with tabs, quotes or non-ASCII bytes. Decode contiguous octal UTF-8
// bytes together; keep Git's spelling of names that are not valid UTF-8.
function headerPath(raw: string): string | null {
  let name = raw.split("\t", 1)[0];
  if (name === "/dev/null") return null;
  if (name.startsWith('"') && name.endsWith('"')) {
    const escapes: Record<string, string> = { a: "\x07", b: "\b", t: "\t", n: "\n", v: "\v", f: "\f", r: "\r" };
    name = name.slice(1, -1).replace(/(?:\\[0-7]{3})+|\\(.)/g, (whole: string, char?: string) => {
      if (char) return escapes[char] ?? char;
      const bytes = (whole.match(/[0-7]{3}/g) ?? []).map((octal) => parseInt(octal, 8));
      const decoded = new TextDecoder().decode(new Uint8Array(bytes));
      return decoded.includes("\uFFFD") ? whole : decoded;
    });
  }
  return name.replace(/^[ab]\//, "");
}

/**
 * Parses the review patch from `get_git_diff` into display rows. Added and removed lines carry
 * the anchor a quote needs; a line cut off by the 512 KiB limit carries none.
 */
export function parseWorkspaceDiff(text: string) {
  const rows: DiffRow[] = [];
  const stats: UnifiedDiffStats = { filesChanged: 0, additions: 0, deletions: 0 };
  if (!text.trim()) return { rows, stats };

  const lines = text.split(/\r?\n/);
  let beforePath: string | null = null;
  let afterPath: string | null = null;
  let beforeRevision: string | null = null;
  let afterRevision: string | null = null;
  let oldLine = 0, newLine = 0, oldRemaining = 0, newRemaining = 0;
  let gitHeaders = 0, patchHeaders = 0;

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
    } else if (line.startsWith("+++ ")) {
      row.kind = "header";
      afterPath = headerPath(line.slice(4));
      patchHeaders++;
    }
  }
  stats.filesChanged = gitHeaders || patchHeaders;
  return { rows, stats };
}
