import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Check,
  Code2,
  Copy,
  Download,
  Eye,
  ImageDown,
  Monitor,
  RefreshCw,
  Smartphone,
  Sparkles,
  Tablet,
  Wrench,
} from "lucide-react";
import type { ArtifactPreview } from "@/core/artifacts";
import { useI18n } from "@/core/i18n";
import { getPreviewSandboxUrl } from "@/core/transport";
import type { ResolvedTheme } from "@/core/theme";
import { buildArtifactSrcDoc } from "@/core/markdown";
import { cn, copyToClipboard } from "@/ui/utils";
import {
  Badge,
  Button,
  SegmentedControl,
  Tooltip,
} from "@/ui/primitives";
import { logError } from "@/core/log";
import { describeAppError } from "@/core/errors";
import { buildExportFilename, triggerBlobDownload, triggerTextDownload } from "@/ui/download";
import { renderSvgPng } from "./svgPng";
import { loopbackPreviewUrl } from "@/core/loopbackPreview";
import { LocalVideoStudio } from "./LocalVideoStudio";
import { NarrationPane } from "./NarrationPane";
import { TranscriptionPane } from "./TranscriptionPane";
import { SlideEditor } from "./SlideEditor";

export function createPreviewRenderMessage(html: string) {
  return { type: "noexp-preview-render" as const, html };
}

interface SandboxConsoleEntry {
  id: number;
  level: "error" | "warn";
  message: string;
}

type ViewportPreset = "full" | "tablet" | "mobile";

interface LiveStudioPaneProps {
  open: boolean;
  visible: boolean;
  widthPx: number;
  isDragging: boolean;
  isMaximized: boolean;
  resolvedTheme: ResolvedTheme;
  artifact: ArtifactPreview | null;
  artifacts: ArtifactPreview[];
  /**
   * CREAO-08: conversations whose video studio stays mounted, owned by the Preview selection and pruned
   * when a conversation is deleted.
   */
  videoConversations?: string[];
  onSelectArtifact?: (artifact: ArtifactPreview) => void;
  onAskFixError?: (errorSummary: string) => void;
  /**
   * Adds text to the end of the shown item's conversation draft: a slide deck's instructions (CREAO-05)
   * or an offline transcript (CREAO-15).
   */
  onAppendToDraft?: (text: string) => void;
  onErrorCountChange: (count: number) => void;
  localPreviewUrl?: string | null;
  onCloseLocalPreview?: () => void;
}

export function LiveStudioPane({
  open,
  visible,
  widthPx,
  isDragging,
  isMaximized,
  resolvedTheme,
  artifact,
  artifacts,
  videoConversations = [],
  onSelectArtifact,
  onAskFixError,
  onAppendToDraft,
  onErrorCountChange,
  localPreviewUrl = null,
  onCloseLocalPreview,
}: LiveStudioPaneProps) {
  const { t } = useI18n();
  // CREAO-05: a slide deck is edited and exported in its own editor, not run in the sandbox.
  const isDeck = artifact?.language === "slides";
  // CREAO-09: a narration is rendered by the host's speech engine in its own tool.
  const isNarration = artifact?.language === "narration";
  // CREAO-08: each conversation has its own video studio. A studio stays mounted while its conversation is
  // in `videoConversations`, so moving to another Preview item or conversation and back keeps its sequence.
  const isVideo = artifact?.language === "video";
  const videoConversation = isVideo ? artifact.conversationId ?? null : null;
  // A local tool is not a version of the replies' artifacts; while it is shown the picker offers the latest one.
  const toolShown = !!artifact?.localTool;
  // CREAO-15: offline transcription of an audio file from this device by whisper.cpp.
  const isTranscription = artifact?.language === "transcription";
  const isLocalTool = isDeck || isNarration || isVideo || isTranscription;
  const [previewMode, setPreviewMode] = useState<"preview" | "code">("preview");
  const [viewportPreset, setViewportPreset] = useState<ViewportPreset>("full");
  const [reloadNonce, setReloadNonce] = useState(0);
  const [copiedHtml, setCopiedHtml] = useState(false);
  const [consoleLogs, setConsoleLogs] = useState<SandboxConsoleEntry[]>([]);
  const [consoleOpen, setConsoleOpen] = useState(false);
  // CREAO-13: why the shown SVG artifact's PNG export failed; cleared when another artifact is shown.
  const [pngError, setPngError] = useState("");

  const iframeRef = useRef<HTMLIFrameElement | null>(null);
  const initialThemeRef = useRef<ResolvedTheme>(resolvedTheme);
  initialThemeRef.current = resolvedTheme;
  const sandboxReadyRef = useRef(false);
  const lastDeliveredKeyRef = useRef("");
  const sandboxUrl = useMemo(() => getPreviewSandboxUrl(), []);

  // Reset to live preview + clear runtime console whenever artifact changes (including to null)
  useEffect(() => {
    setPreviewMode("preview");
    setConsoleLogs([]);
    setConsoleOpen(false);
    setPngError("");
    sandboxReadyRef.current = false;
    lastDeliveredKeyRef.current = "";
  }, [artifact?.id, reloadNonce]);

  const selectedIndex = artifact ? artifacts.findIndex((item) => item.id === artifact.id) : -1;
  const newerArtifact = selectedIndex >= 0 && selectedIndex < artifacts.length - 1
    ? artifacts[artifacts.length - 1] : null;
  const latestArtifact = toolShown ? artifacts[artifacts.length - 1] ?? null : null;

  const errorCount = consoleLogs.filter((l) => l.level === "error").length;

  useEffect(() => {
    onErrorCountChange(errorCount);
  }, [errorCount, onErrorCountChange]);

  // Build standalone HTML document ONLY when artifact changes — NEVER rebuild on theme toggle!
  // Theme updates are synced live via postMessage so WebGL/Three.js contexts stay alive.
  const artifactSrcDoc = useMemo(
    () =>
      artifact && !isLocalTool
        ? buildArtifactSrcDoc(
            artifact.language,
            artifact.code,
            initialThemeRef.current,
          )
        : "",
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [artifact?.id, artifact?.code, artifact?.language],
  );

  const artifactIdRef = useRef(artifact?.id);
  artifactIdRef.current = artifact?.id;
  const latestDocRef = useRef(artifactSrcDoc);
  latestDocRef.current = artifactSrcDoc;
  const paneRootRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const el = paneRootRef.current as (HTMLDivElement & { inert?: boolean }) | null;
    if (el) el.inert = !visible;
  }, [visible]);

  const deliverArtifactToSandbox = useCallback(
    (force = false) => {
      const html = latestDocRef.current;
      const win = iframeRef.current?.contentWindow;
      if (!win || !html) return;
      const renderKey = `${artifact?.id ?? ""}:${reloadNonce}:${html}`;
      if (!force && lastDeliveredKeyRef.current === renderKey) return;
      lastDeliveredKeyRef.current = renderKey;
      try {
        win.postMessage(createPreviewRenderMessage(html), "*");
      } catch (err) {
        logError("preview", "deliver_html_to_sandbox_failed", err);
      }
    },
    [artifact?.id, reloadNonce],
  );

  // Deliver updated HTML whenever artifact source changes on an already-loaded sandbox host
  useEffect(() => {
    if (sandboxReadyRef.current && artifactSrcDoc) {
      deliverArtifactToSandbox();
    }
  }, [artifactSrcDoc, deliverArtifactToSandbox]);

  // Sync theme live to the mounted iframe without destroying WebGL/JS state
  useEffect(() => {
    const win = iframeRef.current?.contentWindow;
    if (!win) return;
    try {
      win.postMessage({ type: "prism:theme", theme: resolvedTheme }, "*");
    } catch (err) {
      logError("preview", "sync_theme_to_sandbox_failed", err);
    }
  }, [resolvedTheme]);

  // Trigger resize inside iframe whenever pane visibility, width, viewport, or maximize changes
  useEffect(() => {
    if (!open || !visible || previewMode !== "preview") return;
    const notifyResize = () => {
      try {
        iframeRef.current?.contentWindow?.postMessage(
          { type: "prism:resize" },
          "*",
        );
      } catch (err) {
        logError("preview", "notify_sandbox_resize_failed", err);
      }
    };
    const raf = requestAnimationFrame(notifyResize);
    const t = window.setTimeout(notifyResize, 270);
    return () => {
      cancelAnimationFrame(raf);
      window.clearTimeout(t);
    };
  }, [
    open,
    visible,
    previewMode,
    widthPx,
    viewportPreset,
    isMaximized,
    artifact?.id,
  ]);

  // Listen for sandbox host ready handshake, runtime console messages, and inner bridge ready pings
  useEffect(() => {
    const onMessage = (ev: MessageEvent) => {
      if (ev.source !== iframeRef.current?.contentWindow) return;
      const data = ev.data as {
        __prismSandbox?: boolean;
        __noexpPreviewHost?: boolean;
        type?: string;
        level?: "error" | "warn";
        message?: string;
      } | null;
      if (!data || typeof data !== "object") return;

      if (
        data.type === "noexp-preview-ready" ||
        (data.__noexpPreviewHost && data.type === "ready")
      ) {
        sandboxReadyRef.current = true;
        deliverArtifactToSandbox();
        return;
      }

      if (!data.__prismSandbox) return;
      if (data.type === "console" && data.message) {
        const level = data.level === "warn" ? "warn" : "error";
        setConsoleLogs((prev) => [
          ...prev.slice(-24),
          {
            id: Date.now() + Math.random(),
            level,
            message: data.message!,
          },
        ]);
      } else if (data.type === "ready") {
        try {
          iframeRef.current?.contentWindow?.postMessage(
            { type: "prism:theme", theme: resolvedTheme },
            "*",
          );
        } catch (err) {
          logError("preview", "reply_with_theme_failed", err);
        }
      }
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [deliverArtifactToSandbox, resolvedTheme]);

  const handleCopyArtifactDoc = async () => {
    if (!artifactSrcDoc) return;
    if (await copyToClipboard(artifactSrcDoc)) {
      setCopiedHtml(true);
      setTimeout(() => setCopiedHtml(false), 1600);
    }
  };

  const handleDownloadArtifact = () => {
    if (!artifact || !artifactSrcDoc) return;
    triggerTextDownload(artifactSrcDoc, buildExportFilename(artifact.title, "html", { fallback: "noexp-artifact" }),
      "text/html;charset=utf-8");
  };

  const handleExportPng = async () => {
    if (!artifact) return;
    const shown = artifact.id;
    try {
      const png = await renderSvgPng(artifact.code, t);
      triggerBlobDownload(png, buildExportFilename(artifact.title, "png", { fallback: "noexp-artifact" }));
      setPngError("");
    } catch (err) {
      logError("preview", "export_svg_png_failed", err);
      if (shown === artifactIdRef.current) {
        setPngError(t("studio.exportPngFailed", { reason: describeAppError(err, t).summary }));
      }
    }
  };

  const iframeWidthClass =
    viewportPreset === "mobile"
      ? "w-[390px] max-w-full rounded-xl border border-hairline shadow-popover"
      : viewportPreset === "tablet"
        ? "w-[768px] max-w-full rounded-xl border border-hairline shadow-popover"
        : "w-full";

  const validatedLocalPreviewUrl = localPreviewUrl ? loopbackPreviewUrl(localPreviewUrl) : null;

  return (
    <div
      ref={paneRootRef}
      aria-hidden={!visible}
      {...(!visible ? { inert: "" } : {})}
      className={cn(
        "absolute inset-0 flex flex-col transition-opacity duration-fast",
        visible
          ? "opacity-100 z-10 pointer-events-auto visible"
          : "opacity-0 z-0 pointer-events-none invisible",
      )}
    >
      {/* Studio Toolbar */}
      <div className="px-3 py-2 flex flex-wrap items-center justify-between gap-2 border-b border-hairline bg-canvas/60 shrink-0">
        <div className="min-w-0 flex items-center gap-2 flex-1">
          <Badge variant="warm" className="uppercase font-mono text-[10px] shrink-0">
            {artifact?.language ?? t("common.none")}
          </Badge>
          {toolShown ? (
            <>
              <span className="text-[12px] font-medium text-ink-primary truncate">{artifact?.title}</span>
              {latestArtifact && onSelectArtifact && (
                <Button type="button" variant="ghost" size="xs" onClick={() => onSelectArtifact(latestArtifact)}>
                  {t("studio.viewVersion", { version: artifacts.length })}
                </Button>
              )}
            </>
          ) : artifacts.length > 1 && onSelectArtifact ? (
            <select
              aria-label={t("studio.selectVersionAria")}
              value={artifact?.id ?? ""}
              onChange={(e) => {
                const next = artifacts.find((a) => a.id === e.target.value);
                if (next) onSelectArtifact(next);
              }}
              className="min-w-0 max-w-[200px] h-6 px-2 rounded-md bg-surface border border-hairline text-[11.5px] font-medium text-ink-primary focus:outline-none focus:border-strong truncate"
            >
              {artifacts.map((item, idx) => (
                <option key={item.id} value={item.id} className="bg-surface">
                  v{idx + 1} · {item.title}
                </option>
              ))}
            </select>
          ) : (
            <span className="text-[12px] font-medium text-ink-primary truncate">
              {artifact?.title ?? t("studio.noArtifact")}
            </span>
          )}
        </div>

        {artifact && !isLocalTool && (
          <div className="flex items-center gap-1 shrink-0">
            <SegmentedControl
              size="xs"
              value={previewMode}
              onChange={setPreviewMode}
              options={[
                {
                  value: "preview",
                  label: t("studio.stage"),
                  icon: <Eye className="h-3 w-3" />,
                },
                {
                  value: "code",
                  label: t("common.code"),
                  icon: <Code2 className="h-3 w-3" />,
                },
              ]}
            />

            {previewMode === "preview" && (
              <div className="hidden sm:inline-flex items-center rounded-lg bg-surface border border-hairline p-0.5">
                {(
                  [
                    { id: "full", icon: Monitor, tip: t("studio.viewportFull") },
                    { id: "tablet", icon: Tablet, tip: t("studio.viewportTablet") },
                    { id: "mobile", icon: Smartphone, tip: t("studio.viewportMobile") },
                  ] as const
                ).map((vp) => {
                  const Icon = vp.icon;
                  return (
                    <Tooltip key={vp.id} label={vp.tip} align="end">
                      <button
                        type="button"
                        onClick={() => setViewportPreset(vp.id)}
                        aria-label={vp.tip}
                        className={cn(
                          "h-6 w-6 inline-flex items-center justify-center rounded-md transition-colors",
                          viewportPreset === vp.id
                            ? "bg-elevated text-ink-primary"
                            : "text-ink-muted hover:text-ink-primary",
                        )}
                      >
                        <Icon className="h-3 w-3" />
                      </button>
                    </Tooltip>
                  );
                })}
              </div>
            )}

            <Tooltip label={t("studio.reloadStage")} align="end">
              <Button
                variant="ghost"
                size="icon"
                className="h-6 w-6"
                onClick={() => setReloadNonce((n) => n + 1)}
                aria-label={t("studio.reloadAria")}
              >
                <RefreshCw className="h-3 w-3" />
              </Button>
            </Tooltip>

            {artifact.language === "svg" && (
              <Tooltip label={t("studio.exportPng")} align="end">
                <Button
                  variant="ghost"
                  size="icon"
                  className="h-6 w-6"
                  onClick={() => void handleExportPng()}
                  aria-label={t("studio.exportPng")}
                >
                  <ImageDown className="h-3 w-3" />
                </Button>
              </Tooltip>
            )}

            <Tooltip label={t("studio.downloadHtml")} align="end">
              <Button
                variant="ghost"
                size="icon"
                className="h-6 w-6"
                onClick={handleDownloadArtifact}
                aria-label={t("studio.downloadHtml")}
              >
                <Download className="h-3 w-3" />
              </Button>
            </Tooltip>

            <Tooltip
              label={copiedHtml ? t("common.copied") : t("studio.copyHtml")}
              align="end"
            >
              <Button
                variant="ghost"
                size="icon"
                className="h-6 w-6"
                onClick={() => void handleCopyArtifactDoc()}
                aria-label={t("studio.copyHtml")}
              >
                {copiedHtml ? (
                  <Check
                    key="copied"
                    className="h-3 w-3 text-accent-emerald animate-icon-morph"
                  />
                ) : (
                  <Copy key="copy" className="h-3 w-3" />
                )}
              </Button>
            </Tooltip>
          </div>
        )}
      </div>

      {!validatedLocalPreviewUrl && newerArtifact && onSelectArtifact && (
        <div className="flex shrink-0 flex-wrap items-center gap-x-2 border-b border-hairline bg-surface px-3 py-1 text-xs">
          <span role="status" className="text-ink-secondary">{t("studio.newerVersion")}</span>
          <Button type="button" variant="ghost" size="xs" onClick={() => onSelectArtifact(newerArtifact)}>
            {t("studio.viewVersion", { version: artifacts.length })}
          </Button>
        </div>
      )}

      {pngError && (
        <p role="alert" className="shrink-0 border-b border-hairline bg-surface px-3 py-1 text-xs text-accent-rose">
          {pngError}
        </p>
      )}

      {/* Stage + Code Container (iframe stays mounted when toggling Code view!) */}
      <div className="relative flex-1 min-h-0 bg-canvas overflow-hidden">
        {videoConversations.map((id) => {
          const shown = videoConversation === id && !validatedLocalPreviewUrl;
          return (
            <div key={id} className="h-full" hidden={!shown}>
              <LocalVideoStudio active={shown && visible} />
            </div>
          );
        })}
        {validatedLocalPreviewUrl ? (
          <div
            data-testid="studio-local-preview"
            className="absolute inset-0 flex flex-col bg-canvas"
          >
            <div className="px-3 py-1.5 flex items-center justify-between gap-2 border-b border-hairline bg-elevated/60 shrink-0">
              <div className="flex items-center gap-2 min-w-0">
                <Badge variant="cool" className="shrink-0">
                  {t("studio.localPreviewBadge")}
                </Badge>
                <span className="font-mono text-[11.5px] text-ink-primary truncate">
                  {validatedLocalPreviewUrl}
                </span>
              </div>
              {onCloseLocalPreview && (
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  onClick={onCloseLocalPreview}
                >
                  {t("studio.closeLocalPreview")}
                </Button>
              )}
            </div>
            <iframe
              key={`${validatedLocalPreviewUrl}-${reloadNonce}`}
              title={validatedLocalPreviewUrl}
              src={validatedLocalPreviewUrl}
              className={cn(
                "flex-1 w-full h-full border-0 bg-canvas",
                isDragging && "pointer-events-none",
              )}
            />
          </div>
        ) : !artifact ? (
          <div className="h-full flex flex-col items-center justify-center p-8 text-center space-y-2.5">
            <div className="h-10 w-10 rounded-xl bg-elevated border border-hairline flex items-center justify-center">
              <Sparkles className="h-5 w-5 text-accent-warm" />
            </div>
            <div className="text-[13.5px] font-semibold text-ink-primary">
              {t("studio.emptyTitle")}
            </div>
            <p className="text-[12px] text-ink-muted max-w-[290px] leading-relaxed">
              {t("studio.emptyDescription")}
            </p>
          </div>
        ) : isVideo ? null : isTranscription ? (
          <TranscriptionPane key={artifact.conversationId ?? artifact.id} onAppendToDraft={onAppendToDraft} />
        ) : isNarration ? (
          <NarrationPane key={artifact.id} initial={artifact.code} />
        ) : isDeck ? (
          <SlideEditor
            key={artifact.id}
            owner={artifact.conversationId && artifact.messageId
              ? { conversationId: artifact.conversationId, messageId: artifact.messageId }
              : null}
            documentId={artifact.id}
            initial={artifact.code}
            onDraft={onAppendToDraft}
          />
        ) : (
          <>
            {/* Always-Mounted Live Iframe Layer */}
            <div
              aria-hidden={previewMode !== "preview"}
              {...(previewMode !== "preview" ? { inert: "" } : {})}
              className={cn(
                "absolute inset-0 flex items-center justify-center transition-opacity duration-fast",
                viewportPreset !== "full" && "p-4 bg-canvas",
                previewMode === "preview"
                  ? "opacity-100 z-10 pointer-events-auto visible"
                  : "opacity-0 z-0 pointer-events-none invisible",
              )}
            >
              <iframe
                ref={iframeRef}
                key={`${artifact.id}-${reloadNonce}`}
                title={artifact.title}
                src={sandboxUrl}
                sandbox="allow-scripts"
                onLoad={() => {
                  sandboxReadyRef.current = true;
                  deliverArtifactToSandbox();
                }}
                className={cn(
                  "h-full border-0 bg-canvas transition-[width] duration-base ease-spring",
                  iframeWidthClass,
                  isDragging && "pointer-events-none",
                )}
              />
            </div>

            {/* Code Inspector Layer */}
            {previewMode === "code" && (
              <pre className="absolute inset-0 z-20 overflow-auto p-4 bg-canvas font-mono text-[12px] leading-relaxed text-ink-primary">
                <code>{artifact.code}</code>
              </pre>
            )}
          </>
        )}
      </div>

      {/* Runtime Console Bar (surfaces JS / WebGL errors + 1-click Fix with AI) */}
      {artifact && consoleLogs.length > 0 && (
        <div className="shrink-0 border-t border-hairline bg-surface">
          <div className="px-3 py-1.5 flex items-center justify-between gap-2 text-[11px]">
            <button
              type="button"
              onClick={() => setConsoleOpen((o) => !o)}
              className="inline-flex items-center gap-1.5 font-medium text-ink-primary hover:opacity-85"
            >
              <AlertTriangle
                className={cn(
                  "h-3.5 w-3.5 shrink-0",
                  errorCount > 0 ? "text-accent-rose" : "text-accent-warm",
                )}
              />
              <span>
                {t("studio.console", {
                  summary:
                    errorCount > 0
                      ? `${t(errorCount === 1 ? "studio.errorOne" : "studio.errorOther", { count: errorCount })}${
                          consoleLogs.length > errorCount
                            ? ` · ${t(
                                consoleLogs.length - errorCount === 1
                                  ? "studio.warnOne"
                                  : "studio.warnOther",
                                { count: consoleLogs.length - errorCount },
                              )}`
                            : ""
                        }`
                      : t(
                          consoleLogs.length === 1
                            ? "studio.warnOne"
                            : "studio.warnOther",
                          { count: consoleLogs.length },
                        ),
                })}
              </span>
            </button>
            <div className="flex items-center gap-1.5">
              {errorCount > 0 && onAskFixError && (
                <Button
                  variant="outline"
                  size="xs"
                  onClick={() => {
                    const summary = consoleLogs
                      .filter((l) => l.level === "error")
                      .slice(-3)
                      .map((l) => l.message)
                      .join("\n");
                    onAskFixError(summary);
                  }}
                  className="border-accent-rose/40 text-accent-rose hover:bg-[var(--accent-rose-soft)]"
                >
                  <Wrench className="h-3 w-3" />
                  {t("studio.fixWithAi")}
                </Button>
              )}
              <button
                type="button"
                onClick={() => setConsoleLogs([])}
                className="text-ink-muted hover:text-ink-primary px-1"
              >
                {t("common.clear")}
              </button>
            </div>
          </div>
          {consoleOpen && (
            <div className="max-h-[120px] overflow-y-auto px-3 pb-2.5 space-y-1 font-mono text-[11px]">
              {consoleLogs.map((entry) => (
                <div
                  key={entry.id}
                  className={cn(
                    "rounded-md px-2 py-1 border whitespace-pre-wrap break-all",
                    entry.level === "error"
                      ? "bg-[var(--accent-rose-soft)] border-accent-rose/30 text-accent-rose"
                      : "bg-[var(--accent-warm-soft)] border-accent-warm/30 text-accent-warm",
                  )}
                >
                  {entry.message}
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
