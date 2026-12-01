import type { HarnessPhase } from "@/core/bindings";

export interface PhaseLabelOptions {
  hasContent?: boolean;
  hasReasoning?: boolean;
  t?: (key:
    | "phase.preparingContext"
    | "phase.generatingResponse"
    | "phase.thinking"
    | "phase.waitingResponse"
    | "phase.runningTool"
    | "phase.retryingConnection"
    | "phase.waitingConfirmation"
    | "phase.completed"
    | "phase.stopped"
    | "phase.failed"
    | "phase.interrupted",
  ) => string;
}

/**
 * Single source of truth for user-facing run phase labels across
 * ChatStream, LiveAgentTrace, and Composer (Rule 5 & U-05).
 */
export function getRunPhaseLabel(
  phase: HarnessPhase,
  options?: PhaseLabelOptions,
): string {
  const tr = options?.t;
  switch (phase) {
    case "compiling_prompt":
      return tr ? tr("phase.preparingContext") : "Preparing context";
    case "streaming":
      if (options?.hasContent) {
        return tr ? tr("phase.generatingResponse") : "Generating response";
      }
      if (options?.hasReasoning) {
        return tr ? tr("phase.thinking") : "Thinking";
      }
      return tr ? tr("phase.waitingResponse") : "Waiting for response";
    case "executing_tool":
      return tr ? tr("phase.runningTool") : "Running tool";
    case "self_healing":
      return tr ? tr("phase.retryingConnection") : "Retrying connection";
    case "awaiting_approval":
      return tr ? tr("phase.waitingConfirmation") : "Waiting for confirmation";
    case "completed":
      return tr ? tr("phase.completed") : "Completed";
    case "cancelled":
      return tr ? tr("phase.stopped") : "Stopped";
    case "failed":
      return tr ? tr("phase.failed") : "Request failed";
    case "interrupted":
      return tr ? tr("phase.interrupted") : "Interrupted";
    case "idle":
    default:
      return "";
  }
}

/**
 * Determines whether the Composer should show its phase status chip.
 * Active streaming phases are shown once inside the message stream
 * (LiveAgentTrace), avoiding duplicate or contradictory indicators (U-05).
 */
export function shouldShowComposerPhaseChip(
  phase: HarnessPhase,
  isStreaming: boolean,
): boolean {
  if (phase === "idle" || phase === "completed") {
    return false;
  }
  if (isStreaming) {
    return phase === "awaiting_approval";
  }
  return true;
}
