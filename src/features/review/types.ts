export type ReviewDiffScope = "this_turn" | "conversation";

export interface ReviewAnnotation {
  id: string;
  filePath: string;
  startLine: number;
  endLine: number;
  quotedLines: string[];
  comment: string;
}

export const MAX_QUOTED_ANNOTATION_LINES = 5;

/**
 * Formats accumulated inline review annotations into a single user chat message
 * sent through the standard `sendMessage` path (R4):
 *
 *   <path>:<line>
 *   > <up to 5 quoted lines>
 *   <annotation>
 */
export function formatReviewAnnotationsMessage(
  annotations: ReviewAnnotation[],
): string {
  const blocks: string[] = [];
  for (const item of annotations) {
    const filePath = item.filePath.trim();
    const comment = item.comment.trim();
    if (!filePath || !comment) {
      continue;
    }
    const start = Math.max(1, Math.trunc(item.startLine));
    const end = Math.max(start, Math.trunc(item.endLine));
    const location = start === end ? `${filePath}:${start}` : `${filePath}:${start}-${end}`;
    const quoted = item.quotedLines
      .slice(0, MAX_QUOTED_ANNOTATION_LINES)
      .map((line) => `> ${line}`);
    const section = [location, ...quoted, comment].join("\n");
    blocks.push(section);
  }
  return blocks.join("\n\n");
}
