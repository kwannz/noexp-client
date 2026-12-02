import type { NarrationEngine, TranscriptionEngine, VideoEncoderInfo } from "@/core/bindings";
import type { CommandInvoker } from "@/core/transport/types";

/** CREAO-09: Preview's narration tool, rendered by the host's speech engine. CREAO-15: offline transcription.
 * CREAO-14: the video studio's MP4 export encoded by FFmpeg on the computer running noexp. */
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
    /** FFmpeg's program and MP4 encoder and the export's limits; rejects with the reason when there is none. */
    checkVideoEncoder(): Promise<VideoEncoderInfo> {
      return callCommand({ cmd: "check_video_encoder" });
    },
    /** Starts an FFmpeg export of `imageCount` images lasting `totalMillis`; resolves to its id. */
    beginVideoExport(imageCount: number, totalMillis: number): Promise<string> {
      return callCommand({ cmd: "begin_video_export", args: { imageCount, totalMillis } });
    },
    /** Adds the next image, the 1280 × 720 canvas as a base64 PNG shown for `millis`. */
    appendVideoFrame(exportId: string, millis: number, png: string): Promise<null> {
      return callCommand({ cmd: "append_video_frame", args: { exportId, millis, png } });
    },
    /** Encodes the export; resolves to the MP4 file in base64. */
    finishVideoExport(exportId: string): Promise<string> {
      return callCommand({ cmd: "finish_video_export", args: { exportId } });
    },
    /** Stops the export and kills FFmpeg; false when it had already ended. */
    cancelVideoExport(exportId: string): Promise<boolean> {
      return callCommand({ cmd: "cancel_video_export", args: { exportId } });
    },
  };
}
