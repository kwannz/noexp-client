// CREAO-15: Preview's offline transcription tool. An audio file from this device is decoded by the
// browser, mixed down to 16 kHz mono and sent as a 16-bit PCM WAV to whisper.cpp on this computer.
import type { ArtifactPreview } from "@/core/artifacts";

const TRANSCRIPTION_SAMPLE_RATE = 16_000;
/** The largest audio file read; a clip within the time limit is far smaller in any common format. */
export const MAX_AUDIO_FILE_BYTES = 24 * 1024 * 1024;

/** Why an audio file was not sent for transcription. */
export type AudioRefusal = "tooLarge" | "unreadable" | "empty" | "tooLong";

export class AudioRefusedError extends Error {
  /** `decoderError` is the browser decoder's own error, kept for the log. */
  constructor(readonly reason: AudioRefusal, readonly decoderError?: unknown) {
    super(`Audio refused: ${reason}`);
    this.name = "AudioRefusedError";
  }
}

/** Preview's transcription tool for the conversation `conversationId`; it belongs to no message. */
export function transcriptionStudioArtifact(conversationId: string, title: string): ArtifactPreview {
  return { id: "local-transcription", conversationId, title, language: "transcription", code: "", localTool: true };
}

/** `samples` (mono, 16 kHz, -1..1) as a 16-bit PCM WAV file in base64. */
export function speechWavBase64(samples: Float32Array): string {
  const bytes = new Uint8Array(44 + samples.length * 2);
  const view = new DataView(bytes.buffer);
  const tag = (at: number, text: string) => { for (let i = 0; i < 4; i += 1) bytes[at + i] = text.charCodeAt(i); };
  tag(0, "RIFF");
  view.setUint32(4, bytes.length - 8, true);
  tag(8, "WAVE");
  tag(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, TRANSCRIPTION_SAMPLE_RATE, true);
  view.setUint32(28, TRANSCRIPTION_SAMPLE_RATE * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  tag(36, "data");
  view.setUint32(40, samples.length * 2, true);
  for (let i = 0; i < samples.length; i += 1) {
    const sample = Math.max(-1, Math.min(1, samples[i]));
    view.setInt16(44 + i * 2, Math.round(sample < 0 ? sample * 32768 : sample * 32767), true);
  }
  let binary = "";
  for (let at = 0; at < bytes.length; at += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
  }
  return btoa(binary);
}

/**
 * Decodes `file` with the browser's audio decoder and returns it mixed down to 16 kHz mono. A file that
 * is too large, cannot be decoded, holds no audio or runs longer than `maxSeconds` is refused.
 */
export async function decodeSpeech(file: Blob, maxSeconds: number): Promise<Float32Array> {
  if (file.size > MAX_AUDIO_FILE_BYTES) throw new AudioRefusedError("tooLarge");
  const context = new AudioContext();
  let decoded: AudioBuffer;
  try {
    decoded = await context.decodeAudioData(await file.arrayBuffer());
  } catch (err) {
    throw new AudioRefusedError("unreadable", err);
  } finally {
    await context.close();
  }
  if (!decoded.length || !(decoded.duration > 0)) throw new AudioRefusedError("empty");
  if (decoded.duration > maxSeconds) throw new AudioRefusedError("tooLong");
  const frames = Math.max(1, Math.round(decoded.duration * TRANSCRIPTION_SAMPLE_RATE));
  const mixer = new OfflineAudioContext(1, frames, TRANSCRIPTION_SAMPLE_RATE);
  const source = mixer.createBufferSource();
  source.buffer = decoded;
  source.connect(mixer.destination);
  source.start();
  return (await mixer.startRendering()).getChannelData(0);
}
