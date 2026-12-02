/**
 * The one shape of a quote added to a task draft: where it came from, then each quoted line
 * prefixed with "> ". Committed file lines, diff lines and tool output all use this formatter.
 */
export function formatQuote(origin: string, text: string): string {
  return [origin, ...text.split(/\r?\n/).map((line) => `> ${line}`)].join("\n");
}
