/**
 * 职责：审查面板核心类型与纯函数，定义三档审查范围、有效检查点解析以及行级批注格式化规则。
 * 边界与依赖：位于 `src/features/review/`，零外部依赖，供 `useReviewStore` 与 `ReviewPane` 复用。
 * 核心不变量/约束：`working_tree` 范围不绑定单个检查点（解析为 `null`）；批注引用最多保留 5 行且自动忽略空路径或空评论。
 */
export type ReviewDiffScope = "working_tree" | "this_turn" | "conversation";

export interface CheckpointRefItem {
  id: string;
  label: string;
}

/**
 * Resolves the target checkpoint ID for Rollback / single-file Revert matching backend diff scope:
 * - `"working_tree"`: `null` (compares HEAD against working tree, not a checkpoint)
 * - `"conversation"`: oldest non-`pre-rollback:` checkpoint (input list is newest-first DESC)
 * - `"this_turn"`: explicit `selectedCheckpointId`, else newest non-`pre-rollback:` checkpoint
 */
export function resolveEffectiveCheckpointId(
  scope: ReviewDiffScope,
  checkpoints: readonly CheckpointRefItem[],
  selectedCheckpointId: string | null,
): string | null {
  if (scope === "working_tree" || checkpoints.length === 0) return null;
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
