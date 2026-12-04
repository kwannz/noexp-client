import { useEffect, useMemo, useRef, useState } from "react";
import { ChevronLeft, ChevronRight, Download, FileInput, Wand2 } from "lucide-react";
import { describeAppError, LocalizedError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { logError, logWarn } from "@/core/log";
import { buildExportFilename, triggerBlobDownload, triggerTextDownload } from "@/ui/download";
import { Button, InlineNotice } from "@/ui/primitives";
import {
  readSlideDraft, slideDraftKey, writeSlideDraft, type SlideDraftOwner, type SlideTheme,
} from "@/core/slideDrafts";
import { paintSlide, parseSlides, readSlideFonts, slidesHtml, slidesPdf, slidesPptx, type SlideFonts } from "./slides";

const IMPORT_LIMIT_BYTES = 256 * 1024;
type ExportFormat = "pptx" | "pdf" | "html" | "md";
const EXPORT_FORMATS: readonly ExportFormat[] = ["pptx", "pdf", "html", "md"];

interface SlideEditorProps {
  /**
   * The message the deck came from. Its draft is kept on this device under that conversation and
   * message, and removed with them; without an owner, edits are not kept.
   */
  owner: SlideDraftOwner | null;
  /** The deck's artifact ID within its message. */
  documentId: string;
  /** The outline the deck starts from when this device has no draft for it. */
  initial: string;
  /** Puts instructions in the conversation's draft for the user to review and send. */
  onDraft?: (instructions: string) => void;
}

export function SlideEditor({ owner, documentId, initial, onDraft }: SlideEditorProps) {
  const { t } = useI18n();
  const key = owner ? slideDraftKey(owner, documentId) : null;
  const [source, setSource] = useState(initial);
  const [theme, setTheme] = useState<SlideTheme>("paper");
  const [loaded, setLoaded] = useState(false);
  const [page, setPage] = useState(0);
  const [error, setError] = useState("");
  const [overflow, setOverflow] = useState(false);
  const [busy, setBusy] = useState(false);
  const canvas = useRef<HTMLCanvasElement>(null);
  const upload = useRef<HTMLInputElement>(null);
  const slides = useMemo(() => parseSlides(source), [source]);
  const current = Math.max(0, Math.min(slides.length - 1, page));
  const fonts = useMemo<SlideFonts | null>(() => {
    try {
      return readSlideFonts(document.documentElement);
    } catch (err) {
      logError("slides", "read_font_tokens_failed", err);
      return null;
    }
  }, []);

  const fail = (event: string, err: unknown, prefix = "") => {
    logError("slides", event, err);
    setError(prefix + describeAppError(err, t).summary);
  };

  useEffect(() => {
    if (!key) {
      logWarn("slides", "draft_not_kept", documentId);
      setLoaded(true);
      return;
    }
    try {
      const draft = readSlideDraft(key);
      if (draft) {
        setSource(draft.source);
        setTheme(draft.theme);
      }
    } catch (err) {
      logWarn("slides", "read_draft_failed", err);
      setError(t("slides.storageError"));
    }
    setLoaded(true);
    // The draft is read once per document; a locale change must not reload it over an edit.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  const update = (value: string, nextTheme: SlideTheme) => {
    setSource(value);
    setTheme(nextTheme);
    if (!key) return;
    try {
      writeSlideDraft(key, { source: value, theme: nextTheme });
      setError("");
    } catch (err) {
      logWarn("slides", "save_draft_failed", err);
      setError(t("slides.storageError"));
    }
  };

  const slide = slides[current];
  useEffect(() => {
    const target = canvas.current;
    if (!target || !slide) return;
    if (!fonts) { setError(t("slides.previewError")); return; }
    let live = true;
    paintSlide(target, slide, theme, fonts, current, slides.length).then(
      (fits) => { if (live) setOverflow(!fits); },
      (err) => { if (live) { logError("slides", "paint_preview_failed", err); setError(t("slides.previewError")); } },
    );
    return () => { live = false; };
  }, [slide, current, slides.length, theme, fonts, t]);

  const download = async (format: ExportFormat) => {
    if (!slides.length || busy) return;
    setBusy(true);
    const filename = buildExportFilename(slides[0].title, format, { fallback: "slides" });
    try {
      if (format === "md") triggerTextDownload(source, filename, "text/markdown;charset=utf-8");
      else if (format === "pptx") triggerBlobDownload(await slidesPptx(slides, theme), filename);
      else {
        if (!fonts) throw new LocalizedError(t("slides.previewError"));
        if (format === "html") triggerTextDownload(slidesHtml(slides, theme, fonts), filename, "text/html;charset=utf-8");
        else triggerBlobDownload(await slidesPdf(slides, theme, fonts, (n) => t("slides.overflow", { page: n })), filename);
      }
      setError("");
    } catch (err) {
      fail("export_failed", err, t("slides.exportError") + " ");
    } finally {
      setBusy(false);
    }
  };

  const importOutline = async (file: File) => {
    try {
      if (file.size > IMPORT_LIMIT_BYTES) throw new LocalizedError(t("slides.fileLimit"));
      const text = await file.text();
      // Importing appends pages, so opening a file never discards an edit.
      update(source.trim() ? source.trimEnd() + "\n\n---\n\n" + text : text, theme);
    } catch (err) {
      fail("import_outline_failed", err);
    }
  };

  return (
    <div className="flex h-full flex-col gap-3 overflow-auto p-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-sm font-semibold text-ink-primary">{t("slides.title")}</h2>
        <select
          aria-label={t("slides.theme")}
          className="h-6 rounded-md border border-hairline bg-surface px-2 text-xs text-ink-primary"
          value={theme}
          disabled={!loaded}
          onChange={(event) => update(source, event.target.value === "ink" ? "ink" : "paper")}
        >
          <option value="paper">{t("slides.paper")}</option>
          <option value="ink">{t("slides.ink")}</option>
        </select>
      </div>
      {slide && (
        <>
          <canvas
            ref={canvas}
            className="aspect-video w-full shrink-0 rounded-lg border border-hairline"
            role="img"
            aria-label={slide.title}
          />
          {overflow && <InlineNotice tone="error">{t("slides.overflow", { page: current + 1 })}</InlineNotice>}
          <div className="flex items-center justify-center gap-3">
            <Button variant="ghost" size="xs" disabled={current === 0} onClick={() => setPage(current - 1)} aria-label={t("slides.prev")}>
              <ChevronLeft className="h-3.5 w-3.5" />
            </Button>
            <span className="text-xs tabular-nums text-ink-secondary">{current + 1} / {slides.length}</span>
            <Button variant="ghost" size="xs" disabled={current + 1 >= slides.length} onClick={() => setPage(current + 1)} aria-label={t("slides.next")}>
              <ChevronRight className="h-3.5 w-3.5" />
            </Button>
          </div>
        </>
      )}
      <label className="grid gap-1 text-xs text-ink-secondary">
        {t("slides.outline")}
        <textarea
          className="min-h-36 w-full rounded-lg border border-hairline bg-surface p-3 font-mono text-xs leading-relaxed text-ink-primary"
          value={source}
          disabled={!loaded}
          onChange={(event) => update(event.target.value, theme)}
          aria-describedby="slide-outline-help"
        />
      </label>
      <p id="slide-outline-help" className="text-xs leading-relaxed text-ink-muted">{t("slides.help")}</p>
      {!key && <InlineNotice tone="error">{t("slides.notKept")}</InlineNotice>}
      <div className="flex flex-wrap gap-2">
        <Button size="xs" variant="outline" disabled={!loaded} onClick={() => upload.current?.click()}>
          <FileInput className="h-3.5 w-3.5" />{t("slides.import")}
        </Button>
        <input
          type="file"
          accept=".md,.txt,text/plain,text/markdown"
          ref={upload}
          hidden
          onChange={(event) => {
            const file = event.target.files?.[0];
            event.target.value = "";
            if (file) void importOutline(file);
          }}
        />
        {onDraft && (
          <Button size="xs" variant="outline" onClick={() => onDraft(t("slides.modelRequest") + (source.trim() ? "\n\n" + source : ""))}>
            <Wand2 className="h-3.5 w-3.5" />{t("slides.toChat")}
          </Button>
        )}
      </div>
      <div className="mt-auto flex flex-wrap items-center gap-2 border-t border-hairline pt-3">
        <Download className="h-3.5 w-3.5 text-ink-muted" aria-label={t("common.export")} />
        {EXPORT_FORMATS.map((format) => (
          <Button
            key={format}
            variant={format === "pptx" ? "accent" : "outline"}
            size="xs"
            disabled={!slides.length || busy}
            onClick={() => void download(format)}
          >
            {format.toUpperCase()}
          </Button>
        ))}
      </div>
      {error && <InlineNotice tone="error">{error}</InlineNotice>}
    </div>
  );
}
