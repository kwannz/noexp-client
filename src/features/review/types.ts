/**
 * 职责：代码审阅范围解析与行内批注消息格式化的纯函数类型模块。
 * 边界与依赖：无外部业务依赖，供 `features/review` 各组件共享。
 * 核心不变量/约束：`conversation` 范围定位最早非 `pre-rollback:` 检查点；单条批注最多附带 5 行源码引用。
 */
export type ReviewDiffScope = "this_turn" | "conversation";

export interface CheckpointRefItem {
  id: string;
  label: string;
}

export function resolveEffectiveCheckpointId(
  scope: ReviewDiffScope,
  checkpoints: readonly CheckpointRefItem[],
  selectedCheckpointId: string | null,
): string | null {
  if (checkpoints.length === 0) return null;
  if (scope === "conversation") {
    for (let i = checkpoints.length - 1; i >= 0; i -= 1) {
      if (!checkpoints[i].label.startsWith("pre-rollback:")) return checkpoints[i].id;
    }
    return checkpoints[checkpoints.length - 1]?.id ?? null;
  }
  if (selectedCheckpointId) return selectedCheckpointId;
  return checkpoints.find((c) => !c.label.startsWith("pre-rollback:"))?.id ?? checkpoints[0]?.id ?? null;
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

export function formatReviewAnnotationsMessage(annotations: ReviewAnnotation[]): string {
  const blocks: string[] = [];
  for (const item of annotations) {
    const filePath = item.filePath.trim();
    const comment = item.comment.trim();
    if (!filePath || !comment) continue;
    const start = Math.max(1, Math.trunc(item.startLine));
    const end = Math.max(start, Math.trunc(item.endLine));
    const location = start === end ? `${filePath}:${start}` : `${filePath}:${start}-${end}`;
    const quoted = item.quotedLines.slice(0, MAX_QUOTED_ANNOTATION_LINES).map((line) => `> ${line}`);
    blocks.push([location, ...quoted, comment].join("\n"));
  }
  return blocks.join("\n\n");
}
