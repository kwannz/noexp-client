import type { NarrationEngine, TranscriptionEngine } from "@/core/bindings";
import type { CommandInvoker } from "@/core/transport/types";

/** CREAO-09: Preview's narration tool, rendered by the host's speech engine. CREAO-15: offline transcription. */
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
    /** whisper.cpp's program, model and clip limit; rejects with the reason when there is none. */
    checkTranscriptionEngine(): Promise<TranscriptionEngine> {
      return callCommand({ cmd: "check_transcription_engine" });
    },
    /** The transcript of a 16 kHz mono PCM WAV sent as base64; empty when no speech was recognized. */
    transcribeAudio(wav: string): Promise<string> {
      return callCommand({ cmd: "transcribe_audio", args: { wav } });
    },
  };
}
