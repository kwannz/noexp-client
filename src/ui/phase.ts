import type { HarnessPhase } from "@/core/bindings";

export interface PhaseLabelOptions {
  hasContent?: boolean;
  hasReasoning?: boolean;
}

/**
 * Single source of truth for user-facing run phase labels across
 * ChatStream, LiveAgentTrace, and Composer (Rule 5 & U-05).
 */
export function getRunPhaseLabel(
  phase: HarnessPhase,
  options?: PhaseLabelOptions,
): string {
  switch (phase) {
    case "compiling_prompt":
      return "Preparing context";
    case "streaming":
      if (options?.hasContent) return "Generating response";
      if (options?.hasReasoning) return "Thinking";
      return "Waiting for response";
    case "executing_tool":
      return "Running tool";
    case "self_healing":
      return "Retrying connection";
    case "awaiting_approval":
      return "Waiting for confirmation";
    case "completed":
      return "Completed";
    case "cancelled":
      return "Stopped";
    case "failed":
      return "Request failed";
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
