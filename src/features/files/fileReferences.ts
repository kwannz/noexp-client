import { formatQuote } from "@/core/quote";

/**
 * A working-tree reference quotes only its path and lines: the file may still change, and its
 * contents remain behind the workspace read boundary. A reference into the last commit pins the
 * commit and quotes the exact lines, because that snapshot cannot change.
 */
export function formatFileReference(path: string, content: string, start: number, end: number, commit?: string): string {
  const firstLine = content.slice(0, start).split("\n").length;
  const lastLine = content.slice(0, Math.max(start, end - 1)).split("\n").length;
  const location = `${JSON.stringify(path)}:${firstLine}${lastLine > firstLine ? `-${lastLine}` : ""}`;
  if (!commit) return location;
  return formatQuote(`${location} @ ${commit}`, content.split("\n").slice(firstLine - 1, lastLine).join("\n"));
}
