import type { NarrationEngine } from "@/core/bindings";
import type { CommandInvoker } from "@/core/transport/types";

/** CREAO-09: Preview's narration tool, rendered by the host's speech engine. */
export function createStudioTransport(callCommand: CommandInvoker) {
  return {
    /** The speech engine and its text limit; rejects with the reason when there is none. */
    checkNarrationEngine(): Promise<NarrationEngine> {
      return callCommand({ cmd: "check_narration_engine" });
    },
    /** The narration as a WAV file, base64-encoded. */
    renderNarration(text: string): Promise<string> {
      return callCommand({ cmd: "render_narration", args: { text } });
    },
  };
}
