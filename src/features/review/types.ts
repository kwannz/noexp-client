export type ReviewDiffScope = "this_turn" | "conversation";

export interface CheckpointRefItem {
  id: string;
  label: string;
}

/**
 * Resolves the target checkpoint ID for Rollback / single-file Revert matching backend diff scope:
 * - `"conversation"`: oldest non-`pre-rollback:` checkpoint (input list is newest-first DESC)
 * - `"this_turn"`: explicit `selectedCheckpointId`, else newest non-`pre-rollback:` checkpoint
 */
export function resolveEffectiveCheckpointId(
  scope: ReviewDiffScope,
  checkpoints: readonly CheckpointRefItem[],
  selectedCheckpointId: string | null,
): string | null {
  if (checkpoints.length === 0) return null;
  if (scope === "conversation") {
    for (let i = checkpoints.length - 1; i >= 0; i -= 1) {
      if (!checkpoints[i].label.startsWith("pre-rollback:")) {
        return checkpoints[i].id;
      }
    }
    return checkpoints[checkpoints.length - 1]?.id ?? null;
  }
  if (selectedCheckpointId) return selectedCheckpointId;
  const latestTurn = checkpoints.find(
    (c) => !c.label.startsWith("pre-rollback:"),
  );
  return latestTurn?.id ?? checkpoints[0]?.id ?? null;
}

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
