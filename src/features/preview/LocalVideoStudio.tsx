/**
 * 职责：渲染会话级本地视频合成工作台（图片序列编排、1280×720 画布预览与浏览器/FFmpeg 导出）。
 * 边界与依赖：归属 `features/preview`；仅依赖 `@/core/*`、`@/ui/*` 与 `./localVideo`。
 * 核心不变量：面板不可见时自动中止播放与录制；卸载或移除帧时必须释放全部 `ObjectURL`。
 */
import { useEffect, useRef, useState, type ChangeEvent } from "react";
import { ArrowDown, ArrowUp, Download, Film, ImagePlus, Play, Square, Trash2 } from "lucide-react";
import type { VideoEncoderInfo } from "@/core/bindings";
import { describeErrorSummary } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";
import { buildExportFilename, triggerBlobDownload } from "@/ui/download";
import { Button, InlineNotice } from "@/ui/primitives";
import {
  VIDEO_HEIGHT, VIDEO_IMAGE_TYPES, VIDEO_WIDTH, PageHiddenError,
  createTimeline, drawVideoFrame, encodeWithFfmpeg, playFrames, videoMimeType,
} from "./localVideo";

interface StudioImage {
  url: string;
  name: string;
  image: HTMLImageElement;
  duration: string;
}

type Encoder =
  | { status: "unchecked" }
  | { status: "checking" }
  | { status: "ready"; info: VideoEncoderInfo }
  | { status: "missing"; error: unknown };

type Problem =
  | { kind: "unreadable"; files: string[] }
  | { kind: "hidden" }
  | { kind: "failed"; error: unknown };

const DEFAULT_SECONDS = "2";
const MIN_SECONDS = 0.1;
const IMAGE_NAME = /\.(png|jpe?g|webp|avif|bmp)$/i;

export function LocalVideoStudio({ active }: { active: boolean }) {
  const { t } = useI18n();
  const [images, setImages] = useState<StudioImage[]>([]);
  const [selected, setSelected] = useState("");
  const [mode, setMode] = useState<"preview" | "export" | null>(null);
  const [importing, setImporting] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [stopped, setStopped] = useState(false);
  const [output, setOutput] = useState<{ blob: Blob; filename: string } | null>(null);
  const [mimeType] = useState(videoMimeType);
  const [encoder, setEncoder] = useState<Encoder>({ status: "unchecked" });
  const [encodedBy, setEncodedBy] = useState<"window" | "ffmpeg" | "fallback">("window");

  const canvas = useRef<HTMLCanvasElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const run = useRef<AbortController | null>(null);
  const mounted = useRef(false);
  const urls = useRef(new Set<string>());

  const busy = mode !== null || importing;
  const frames = images.map((item) => ({ image: item.image, seconds: Number(item.duration) }));
  const durationsValid = frames.every((f) => Number.isFinite(f.seconds) && f.seconds >= MIN_SECONDS);
  const total = frames.length && durationsValid ? createTimeline(frames).duration : null;
  const current = images.find((item) => item.url === selected) ?? images[0];
  const canExport = Boolean(mimeType) || encoder.status === "ready";

  useEffect(() => {
    mounted.current = true;
    const owned = urls.current;
    return () => {
      mounted.current = false;
      run.current?.abort();
      for (const url of owned) URL.revokeObjectURL(url);
      owned.clear();
    };
  }, []);

  const checkEncoder = async (): Promise<boolean> => {
    setEncoder({ status: "checking" });
    try {
      const info = await ipc.checkVideoEncoder();
      if (mounted.current) setEncoder({ status: "ready", info });
      return true;
    } catch (err) {
      logWarn("video", "ffmpeg_unavailable", err);
      if (mounted.current) setEncoder({ status: "missing", error: err });
      return false;
    }
  };

  useEffect(() => {
    if (!mimeType) void checkEncoder();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (!active) run.current?.abort();
  }, [active]);

  useEffect(() => {
    if (!canvas.current || !current || mode) return;
    try { drawVideoFrame(canvas.current, current.image); }
    catch (err) { logWarn("video", "draw_frame_failed", err); setProblem({ kind: "failed", error: err }); }
  }, [current, mode]);

  const release = (url: string) => { urls.current.delete(url); URL.revokeObjectURL(url); };
  const edited = () => { setOutput(null); setProblem(null); setStopped(false); };

  const importFiles = async (event: ChangeEvent<HTMLInputElement>) => {
    const files = Array.from(event.target.files ?? []);
    event.target.value = "";
    if (!files.length || busy) return;
    setImporting(true);
    setProblem(null);
    const added: StudioImage[] = [];
    const unreadable: string[] = [];
    for (const file of files) {
      let url: string | null = null;
      try {
        const supported = file.type ? VIDEO_IMAGE_TYPES.includes(file.type) : IMAGE_NAME.test(file.name);
        if (!supported) throw new Error(`Unsupported image type: ${file.type || file.name}`);
        url = URL.createObjectURL(file);
        urls.current.add(url);
        const image = new Image();
        image.src = url;
        await image.decode();
        added.push({ url, name: file.name, image, duration: DEFAULT_SECONDS });
      } catch (err) {
        logWarn("video", "image_unreadable", err);
        if (url) release(url);
        unreadable.push(file.name);
      }
      if (!mounted.current) return;
    }
    if (added.length) {
      edited();
      setImages((prev) => [...prev, ...added]);
      setSelected((prev) => prev || added[0].url);
    }
    if (unreadable.length) setProblem({ kind: "unreadable", files: unreadable });
    setImporting(false);
  };

  const move = (index: number, delta: number) => {
    const next = [...images];
    [next[index], next[index + delta]] = [next[index + delta], next[index]];
    edited();
    setImages(next);
  };

  const remove = (index: number) => {
    const removed = images[index];
    const next = images.filter((item) => item !== removed);
    if (removed === current) setSelected((next[index] ?? next[index - 1])?.url ?? "");
    edited();
    setImages(next);
    release(removed.url);
  };

  const start = async (nextMode: "preview" | "export") => {
    if (total === null || !canvas.current || busy || (nextMode === "export" && !canExport)) return;
    const target = canvas.current;
    const controller = new AbortController();
    run.current = controller;
    const onFrame = (index: number) => setSelected(images[index].url);
    const withFfmpeg = () => encodeWithFfmpeg(target, frames, controller.signal, onFrame, ipc,
      (err) => logWarn("video", "ffmpeg_cancel_failed", err));
    setMode(nextMode);
    setProblem(null);
    setStopped(false);
    if (nextMode === "export") {
      setOutput(null);
      setEncodedBy(mimeType ? "window" : "ffmpeg");
    }
    try {
      let blob: Blob | null;
      if (nextMode === "export" && !mimeType) {
        blob = await withFfmpeg();
      } else {
        try {
          blob = await playFrames(target, frames, controller.signal, onFrame, nextMode === "export" ? mimeType ?? undefined : undefined);
        } catch (err) {
          if (nextMode !== "export" || controller.signal.aborted || err instanceof PageHiddenError) throw err;
          logWarn("video", "recorder_failed_using_ffmpeg", err);
          if (!(encoder.status === "ready" || (await checkEncoder()))) throw err;
          if (controller.signal.aborted) throw new DOMException("Stopped", "AbortError");
          if (mounted.current) setEncodedBy("fallback");
          blob = await withFfmpeg();
        }
      }
      if (blob && mounted.current) {
        const ext = blob.type.startsWith("video/mp4") ? "mp4" : "webm";
        setOutput({ blob, filename: buildExportFilename(images[0].name.replace(/\.[^.]+$/, ""), ext, { fallback: "video" }) });
      }
    } catch (err) {
      if (controller.signal.aborted) {
        if (mounted.current) setStopped(true);
      } else {
        logWarn("video", nextMode === "export" ? "export_failed" : "preview_failed", err);
        if (mounted.current) setProblem(err instanceof PageHiddenError ? { kind: "hidden" } : { kind: "failed", error: err });
      }
    } finally {
      run.current = null;
      if (mounted.current) setMode(null);
    }
  };

  const status = importing ? t("video.importing")
    : mode === "export" ? t(encodedBy === "window" ? "video.exporting" : "video.ffmpegExporting")
      : mode === "preview" ? t("video.previewing") : stopped ? t("video.stopped") : "";
  const problemText = problem?.kind === "unreadable" ? t("video.unreadable", { files: problem.files.join(", ") })
    : problem?.kind === "hidden" ? t("video.keepVisible") : problem ? describeErrorSummary(problem.error, t) : null;

  return (
    <section className="flex h-full min-h-0 flex-col gap-3 overflow-y-auto p-4 text-ink-primary" aria-label={t("video.title")}>
      <header className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="flex items-center gap-2 text-sm font-semibold"><Film aria-hidden="true" className="h-4 w-4" />{t("video.title")}</h2>
        <Button size="xs" variant="outline" disabled={busy} onClick={() => picker.current?.click()}>
          <ImagePlus aria-hidden="true" className="h-3.5 w-3.5" />{t("video.import")}
        </Button>
        <input ref={picker} type="file" accept={VIDEO_IMAGE_TYPES.join(",")} multiple hidden aria-label={t("video.import")} onChange={(e) => void importFiles(e)} />
      </header>
      <div className="relative aspect-video shrink-0 overflow-hidden rounded-lg border border-hairline bg-elevated">
        <canvas ref={canvas} width={VIDEO_WIDTH} height={VIDEO_HEIGHT} aria-label={current?.name ?? t("video.title")}
          className={current ? "block h-full w-full" : "hidden"} />
        {!current && <p className="absolute inset-0 flex items-center justify-center px-5 text-center text-xs text-ink-muted">{t("video.empty")}</p>}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        {mode ? (
          <Button size="xs" variant="outline" onClick={() => run.current?.abort()}>
            <Square aria-hidden="true" className="h-3 w-3" />{t("common.stop")}
          </Button>
        ) : (
          <>
            <Button size="xs" variant="outline" disabled={total === null || busy} onClick={() => void start("preview")}>
              <Play aria-hidden="true" className="h-3 w-3" />{t("video.preview")}
            </Button>
            <Button size="xs" variant="accent" disabled={total === null || busy || !canExport} onClick={() => void start("export")}>
              {t("video.export")}
            </Button>
          </>
        )}
        {total !== null && (
          <span className="ml-auto text-xs tabular-nums text-ink-secondary">
            {t("video.total", { seconds: Number(total.toFixed(2)), width: VIDEO_WIDTH, height: VIDEO_HEIGHT })}
          </span>
        )}
      </div>
      <div role="status" aria-live="polite" className="text-xs text-ink-secondary empty:hidden">{status}</div>
      {!mimeType && (
        <p className="text-xs text-ink-muted">
          {encoder.status === "ready"
            ? t("video.ffmpegReady", { name: encoder.info.name, codec: encoder.info.codec, images: encoder.info.maxImages, seconds: encoder.info.maxSeconds })
            : encoder.status === "missing" ? t("video.unsupported") : t("video.ffmpegChecking")}
        </p>
      )}
      {encoder.status === "missing" && <InlineNotice tone="error">{describeErrorSummary(encoder.error, t)}</InlineNotice>}
      {encodedBy === "fallback" && mode === null && output && <p className="text-xs text-ink-secondary">{t("video.ffmpegFallback")}</p>}
      {problemText && <InlineNotice tone="error">{problemText}</InlineNotice>}
      {images.length > 0 && !durationsValid && <InlineNotice tone="error">{t("video.minDuration")}</InlineNotice>}
      {output && (
        <div>
          <Button size="xs" variant="outline" onClick={() => triggerBlobDownload(output.blob, output.filename)}>
            <Download aria-hidden="true" className="h-3.5 w-3.5" />{t("video.download", { name: output.filename })}
          </Button>
        </div>
      )}
      {images.length > 0 && (
        <ol aria-label={t("video.sequence")} className="divide-y divide-hairline border-t border-hairline">
          {images.map((item, index) => (
            <li key={item.url} className="flex flex-wrap items-center gap-2 py-2">
              <button type="button" disabled={busy} aria-pressed={current === item} onClick={() => setSelected(item.url)}
                className="flex min-w-0 flex-1 items-center gap-2 text-left">
                <img src={item.url} alt="" className={`h-9 w-12 shrink-0 rounded bg-elevated object-contain${current === item ? " ring-2 ring-accent-warm" : ""}`} />
                <span className="truncate text-xs" title={item.name}>{item.name}</span>
              </button>
              <label className="flex items-center gap-1 text-xs text-ink-secondary">
                <input type="number" min={MIN_SECONDS} step="any" value={item.duration} disabled={busy}
                  aria-label={t("video.duration", { name: item.name })} aria-invalid={!(Number(item.duration) >= MIN_SECONDS)}
                  className="w-14 rounded border border-hairline bg-surface px-1 py-1 text-ink-primary"
                  onChange={(e) => {
                    const duration = e.target.value;
                    edited();
                    setImages((prev) => prev.map((other) => (other === item ? { ...other, duration } : other)));
                  }} />
                {t("video.seconds")}
              </label>
              <Button size="icon" variant="ghost" aria-label={t("video.up", { name: item.name })} disabled={busy || index === 0} onClick={() => move(index, -1)}>
                <ArrowUp aria-hidden="true" className="h-3 w-3" />
              </Button>
              <Button size="icon" variant="ghost" aria-label={t("video.down", { name: item.name })} disabled={busy || index === images.length - 1} onClick={() => move(index, 1)}>
                <ArrowDown aria-hidden="true" className="h-3 w-3" />
              </Button>
              <Button size="icon" variant="ghost" aria-label={t("common.removeNamed", { name: item.name })} disabled={busy} onClick={() => remove(index)}>
                <Trash2 aria-hidden="true" className="h-3 w-3" />
              </Button>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}
