import type { InterruptedRunInfo } from "@/core/bindings";
import type { Locale } from "@/core/i18n";

/**
 * Maps interrupted runs by their assistant message ID so ChatStream can attach
 * an explicit Continue button to each interrupted message without auto-continuing (M18 R5).
 */
export function indexInterruptedRunsByMessage(
  runs: ReadonlyArray<InterruptedRunInfo> | undefined | null,
): Record<string, InterruptedRunInfo> {
  const indexed: Record<string, InterruptedRunInfo> = {};
  if (!runs || runs.length === 0) return indexed;
  for (const run of runs) {
    if (run.messageId && !indexed[run.messageId]) {
      indexed[run.messageId] = run;
    }
  }
  return indexed;
}

/**
 * Builds the explicit user-triggered continuation prompt per M18 R5:
 * tells the assistant that the previous run was interrupted, preserves existing output,
 * and warns to inspect current state if a tool call was in flight when the crash occurred.
 */
export function buildContinueInterruptedPrompt(
  info: InterruptedRunInfo,
  locale: Locale = "en",
): string {
  const toolName = info.lastToolName?.trim() || "";
  if (locale === "zh-CN") {
    if (info.hadInProgressTool && toolName) {
      return `上一次运行在执行工具 ${toolName} 期间被中断，该工具的结果未知（可能已经执行）。请先检查现状，避免重复执行有副作用的操作，然后基于已输出的内容继续完成。`;
    }
    return "上一次运行在完成前被中断，已保留之前输出的内容。请检查现状并从中断处继续完成。";
  }
  if (locale === "zh-TW") {
    if (info.hadInProgressTool && toolName) {
      return `上一次執行在呼叫工具 ${toolName} 期間被中斷，該工具的結果未知（可能已經執行）。請先檢查現狀，避免重複執行有副作用的操作，然後基於已輸出的內容繼續完成。`;
    }
    return "上一次執行在完成前被中斷，已保留先前輸出的內容。請檢查現狀並從中斷處繼續完成。";
  }
  if (info.hadInProgressTool && toolName) {
    return `The previous run was interrupted while tool "${toolName}" was in progress; its outcome is unknown and it may have already executed. Check the current state first to avoid repeating side effects, then continue from the preserved output above.`;
  }
  return "The previous run was interrupted before finishing, and the partial output above was preserved. Please check the current state and continue from where it left off.";
}
