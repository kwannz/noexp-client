/** A file reference quotes its path; file contents remain behind the workspace read boundary. */
export function formatFileReference(path: string, content: string, start: number, end: number): string {
  const firstLine = content.slice(0, start).split("\n").length;
  const lastLine = content.slice(0, Math.max(start, end - 1)).split("\n").length;
  return `${JSON.stringify(path)}:${firstLine}${lastLine > firstLine ? `-${lastLine}` : ""}`;
}
