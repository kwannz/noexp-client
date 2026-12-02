// CREAO-09: turns a reply's Markdown into a script the speech engine reads aloud, and the engine's
// base64 answer back into a WAV file.

/**
 * The reply as plain sentences: code blocks, images, tables' rules, HTML tags and Markdown symbols are
 * left out, link text is kept without its address, and `[[`/`]]` (speech-engine commands on macOS)
 * become single brackets.
 */
export function narrationScript(markdown: string): string {
  return markdown
    .replace(/\r\n?/g, "\n")
    .replace(/^[\t ]*(`{3,}|~{3,})[^\n]*\n[\s\S]*?^[\t ]*\1[^\n]*$/gm, "")
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/<[^>\n]+>/g, "")
    .replace(/^[\t ]*\|?[\t ]*:?-{3,}:?[\t ]*(\|[\t ]*:?-{3,}:?[\t ]*)*\|?[\t ]*$/gm, "")
    .replace(/^[\t ]*\|(.*)\|[\t ]*$/gm, (_, cells: string) => cells.split("|").map((cell) => cell.trim()).filter(Boolean).join(", "))
    .replace(/^[\t ]{0,3}#{1,6}[\t ]+/gm, "")
    .replace(/^[\t ]*(>[\t ]?)+/gm, "")
    .replace(/^[\t ]*(?:[-*+]|\d+[.)])[\t ]+(?:\[[ xX]\][\t ]+)?/gm, "")
    .replace(/^[\t ]*([-*_])([\t ]*\1){2,}[\t ]*$/gm, "")
    .replace(/(\*\*|__|~~)(?=\S)([\s\S]*?\S)\1/g, "$2")
    .replace(/(^|[^\w*])[*_](?=\S)([^*_\n]*?\S)[*_](?![\w*])/g, "$1$2")
    .replace(/`+([^`\n]+)`+/g, "$1")
    .replace(/\[\[/g, "[")
    .replace(/\]\]/g, "]")
    .replace(/[\t ]+$/gm, "")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

/** The length the engine measures: Unicode code points of the trimmed script. */
export function narrationLength(script: string): number {
  return [...script.trim()].length;
}

/** The WAV file the engine rendered, from its base64 transport form. */
export function wavFromBase64(data: string): Blob {
  const binary = atob(data);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  return new Blob([bytes], { type: "audio/wav" });
}
