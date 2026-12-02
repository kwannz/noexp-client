// CREAO-08: Preview's local video studio. Images from this device are painted on one canvas by one
// timeline, for the preview and for the recording; the browser's MediaRecorder encodes the recording.
import type { ArtifactPreview } from "@/core/artifacts";
import { inkBackground } from "./slides";

export const VIDEO_WIDTH = 1280;
export const VIDEO_HEIGHT = 720;
/** The still image formats the studio accepts. */
export const VIDEO_IMAGE_TYPES = ["image/png", "image/jpeg", "image/webp", "image/avif", "image/bmp"];
const FRAME_RATE = 24;
// A recording whose canvas went this long without a new frame has lost the images' timing (a hidden or
// throttled window paints rarely, sometimes without reporting itself hidden), so it is refused.
const MAX_FRAME_GAP_MS = 250;

export interface VideoFrame {
  image: HTMLImageElement;
  seconds: number;
}

/**
 * The Preview item for the video studio of the conversation `conversationId`. Preview keeps one studio
 * per conversation; it edits device images, not a message.
 */
export function videoStudioArtifact(conversationId: string, title: string): ArtifactPreview {
  return { id: "local-video-studio", conversationId, title, language: "video", code: "", localTool: true };
}

/** Where each image ends on the timeline. Every duration must be a positive number of seconds. */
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
    /** The image shown at `seconds`; the last one holds until the end. */
    frameAt(seconds: number) {
      const next = ends.findIndex((end) => seconds < end);
      return next === -1 ? ends.length - 1 : next;
    },
  };
}

/** The first container this browser can record a canvas into, or null when it cannot record one. */
export function videoMimeType(): string | null {
  if (typeof MediaRecorder === "undefined" || typeof MediaRecorder.isTypeSupported !== "function"
    || typeof HTMLCanvasElement === "undefined" || typeof HTMLCanvasElement.prototype.captureStream !== "function") return null;
  return ["video/mp4;codecs=avc1.42E01E", "video/webm;codecs=vp9", "video/webm;codecs=vp8", "video/mp4", "video/webm"]
    .find((type) => MediaRecorder.isTypeSupported(type)) ?? null;
}

/** Paints `image` scaled to fit the canvas, letterboxed with the Ink background. */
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

/**
 * Raised when the page is hidden during playback, or a recording's canvas stops getting frames: the
 * browser no longer paints on time, so the video would not match the durations.
 */
export class PageHiddenError extends Error {
  constructor() {
    super("The window was hidden or stopped drawing frames during playback");
    this.name = "PageHiddenError";
  }
}

/**
 * Plays `frames` on `canvas` in real time. With `mimeType` the canvas is recorded and the encoded video
 * is returned; without it this is a preview and returns null. A stop through `signal` rejects with an
 * AbortError and never yields a file.
 */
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
        recorder.ondataavailable = (event) => { if (event.data.size) chunks.push(event.data); };
        recorder.onerror = (event) => fail("error" in event ? event.error : new Error("The video encoder failed"));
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
          // A recording needs a new canvas frame each tick; a preview repaints only on a change.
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
      try {
        recorder?.start();
        paint();
      } catch (err) { fail(err); }
    });
  } finally {
    stream?.getTracks().forEach((track) => track.stop());
  }
}
