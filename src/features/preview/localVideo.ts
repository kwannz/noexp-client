/**
 * 职责：提供本地视频合成时间线计算、Canvas 帧绘制、MediaRecorder 录制与 FFmpeg 回退编码。
 * 边界与依赖：归属 `features/preview`；仅依赖 `@/core/artifacts`、`@/core/base64` 与 `./slides`。
 * 核心不变量：页面隐藏或帧间隔超过 `250ms` 时立即抛出 `PageHiddenError`；取消操作必须终止底层录制与导出会话。
 */
import type { ArtifactPreview } from "@/core/artifacts";
import { base64ToBytes, bytesToBase64 } from "@/core/base64";
import { inkBackground } from "./slides";

export const VIDEO_WIDTH = 1280;
export const VIDEO_HEIGHT = 720;
export const VIDEO_IMAGE_TYPES = ["image/png", "image/jpeg", "image/webp", "image/avif", "image/bmp"];
const FRAME_RATE = 24;
const MAX_FRAME_GAP_MS = 250;

export interface VideoFrame {
  image: HTMLImageElement;
  seconds: number;
}

export function videoStudioArtifact(conversationId: string, title: string): ArtifactPreview {
  return { id: "local-video-studio", conversationId, title, language: "video", code: "", localTool: true };
}

export function createTimeline(frames: readonly { seconds: number }[]) {
  if (!frames.length) throw new RangeError("A video needs at least one image");
  let duration = 0;
  const ends = frames.map(({ seconds }) => {
    if (!Number.isFinite(seconds) || seconds <= 0) throw new RangeError("Each image needs a positive duration");
    duration += seconds;
    return duration;
  });
  return {
    duration,
    frameAt(seconds: number) {
      const next = ends.findIndex((end) => seconds < end);
      return next === -1 ? ends.length - 1 : next;
    },
  };
}

export function videoMimeType(): string | null {
  if (typeof MediaRecorder === "undefined" || typeof MediaRecorder.isTypeSupported !== "function"
    || typeof HTMLCanvasElement === "undefined" || typeof HTMLCanvasElement.prototype.captureStream !== "function") return null;
  return ["video/mp4;codecs=avc1.42E01E", "video/webm;codecs=vp9", "video/webm;codecs=vp8", "video/mp4", "video/webm"]
    .find((type) => MediaRecorder.isTypeSupported(type)) ?? null;
}

export function drawVideoFrame(canvas: HTMLCanvasElement, image: HTMLImageElement) {
  const ctx = canvas.getContext("2d", { alpha: false });
  if (!ctx) throw new Error("This browser cannot draw on a canvas");
  const scale = Math.min(canvas.width / image.naturalWidth, canvas.height / image.naturalHeight);
  const width = image.naturalWidth * scale;
  const height = image.naturalHeight * scale;
  ctx.fillStyle = inkBackground();
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.drawImage(image, (canvas.width - width) / 2, (canvas.height - height) / 2, width, height);
}

export class PageHiddenError extends Error {
  constructor() {
    super("The window was hidden or stopped drawing frames during playback");
    this.name = "PageHiddenError";
  }
}

export async function playFrames(
  canvas: HTMLCanvasElement,
  frames: readonly VideoFrame[],
  signal: AbortSignal,
  onFrame: (index: number) => void,
  mimeType?: string,
): Promise<Blob | null> {
  const timeline = createTimeline(frames);
  const stream = mimeType ? canvas.captureStream(FRAME_RATE) : null;
  try {
    const recorder = stream && mimeType ? new MediaRecorder(stream, { mimeType }) : null;
    return await new Promise<Blob | null>((resolve, reject) => {
      let frame = 0;
      let lastIndex = -1;
      let complete = false;
      const chunks: Blob[] = [];
      const cleanup = () => {
        cancelAnimationFrame(frame);
        document.removeEventListener("visibilitychange", checkVisibility);
        signal.removeEventListener("abort", cancel);
        if (recorder) {
          recorder.ondataavailable = null;
          recorder.onerror = null;
          recorder.onstop = null;
          if (recorder.state !== "inactive") recorder.stop();
        }
      };
      const fail = (err: unknown) => { cleanup(); reject(err); };
      const cancel = () => fail(new DOMException("Stopped", "AbortError"));
      const checkVisibility = () => { if (document.hidden) fail(new PageHiddenError()); };
      if (signal.aborted) { cancel(); return; }
      if (document.hidden) { fail(new PageHiddenError()); return; }
      signal.addEventListener("abort", cancel, { once: true });
      document.addEventListener("visibilitychange", checkVisibility);
      if (recorder) {
        recorder.ondataavailable = (ev) => { if (ev.data.size) chunks.push(ev.data); };
        recorder.onerror = (ev) => fail("error" in ev ? ev.error : new Error("The video encoder failed"));
        recorder.onstop = () => {
          const blob = new Blob(chunks, { type: recorder.mimeType || mimeType });
          cleanup();
          if (complete && blob.size) resolve(blob);
          else reject(new Error("The video encoder stopped before the sequence ended"));
        };
      }
      const start = performance.now();
      let lastPaint = start;
      const paint = () => {
        try {
          const now = performance.now();
          if (recorder && now - lastPaint > MAX_FRAME_GAP_MS) throw new PageHiddenError();
          lastPaint = now;
          const elapsed = (now - start) / 1000;
          const index = timeline.frameAt(elapsed);
          if (recorder || index !== lastIndex) drawVideoFrame(canvas, frames[index].image);
          if (index !== lastIndex) { lastIndex = index; onFrame(index); }
          if (elapsed >= timeline.duration) {
            complete = true;
            if (recorder) recorder.stop();
            else { cleanup(); resolve(null); }
          } else {
            frame = requestAnimationFrame(paint);
          }
        } catch (err) { fail(err); }
      };
      try { recorder?.start(); paint(); } catch (err) { fail(err); }
    });
  } finally {
    stream?.getTracks().forEach((track) => track.stop());
  }
}

export interface FfmpegVideoExport {
  beginVideoExport(imageCount: number, totalMillis: number): Promise<string>;
  appendVideoFrame(exportId: string, millis: number, png: string): Promise<unknown>;
  finishVideoExport(exportId: string): Promise<string>;
  cancelVideoExport(exportId: string): Promise<boolean>;
}

function canvasPng(canvas: HTMLCanvasElement): Promise<Blob> {
  return new Promise((resolve, reject) => {
    canvas.toBlob((blob) => (blob ? resolve(blob) : reject(new Error("The canvas could not be saved as a PNG image"))), "image/png");
  });
}

export async function encodeWithFfmpeg(
  canvas: HTMLCanvasElement,
  frames: readonly VideoFrame[],
  signal: AbortSignal,
  onFrame: (index: number) => void,
  host: FfmpegVideoExport,
  onCancelFailed: (err: unknown) => void,
): Promise<Blob> {
  createTimeline(frames);
  const millis = frames.map((frame) => Math.round(frame.seconds * 1000));
  const stopped = () => new DOMException("Stopped", "AbortError");
  if (signal.aborted) throw stopped();
  const id = await host.beginVideoExport(frames.length, millis.reduce((sum, ms) => sum + ms, 0));
  let cancelled: Promise<unknown> | null = null;
  const cancel = () => { cancelled ??= host.cancelVideoExport(id).catch(onCancelFailed); };
  signal.addEventListener("abort", cancel, { once: true });
  let done = false;
  try {
    for (let index = 0; index < frames.length; index += 1) {
      if (signal.aborted) throw stopped();
      drawVideoFrame(canvas, frames[index].image);
      onFrame(index);
      const png = new Uint8Array(await (await canvasPng(canvas)).arrayBuffer());
      if (signal.aborted) throw stopped();
      await host.appendVideoFrame(id, millis[index], bytesToBase64(png));
    }
    if (signal.aborted) throw stopped();
    const mp4 = await host.finishVideoExport(id);
    if (signal.aborted) throw stopped();
    done = true;
    return new Blob([base64ToBytes(mp4)], { type: "video/mp4" });
  } catch (err) {
    throw signal.aborted ? stopped() : err;
  } finally {
    signal.removeEventListener("abort", cancel);
    if (!done) { cancel(); await cancelled; }
  }
}
