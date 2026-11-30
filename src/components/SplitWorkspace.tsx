import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Camera,
  Check,
  CheckCircle2,
  Code2,
  Copy,
  Download,
  ExternalLink,
  Eye,
  FileText,
  Globe,
  Loader2,
  Maximize2,
  Minimize2,
  Monitor,
  Play,
  Plus,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  SlidersHorizontal,
  Smartphone,
  Sparkles,
  Tablet,
  Terminal,
  Wrench,
  X,
  XCircle,
} from "lucide-react";
import type {
  ApprovalRequest,
  ArtifactPreview,
  BrowserAction,
  BrowserExecResult,
  BrowserSpaceState,
  RiskCategory,
} from "@/types/ipc";
import type { ResolvedTheme } from "@/lib/theme";
import { buildArtifactSrcDoc } from "@/lib/markdown";
import { cn, copyToClipboard } from "@/lib/utils";
import {
  Badge,
  Button,
  SegmentedControl,
  Switch,
  Tooltip,
} from "@/components/ui/primitives";

const RISK_META: Record<
  RiskCategory,
  { label: string; tone: "danger" | "warm"; isSsh?: boolean }
> = {
  payment: { label: "PAYMENT / CHECKOUT", tone: "danger" },
  send_communication: { label: "OUTBOUND SEND", tone: "warm" },
  delete_data: { label: "DESTRUCTIVE DELETE", tone: "danger" },
  captcha_or_2fa: { label: "CAPTCHA / 2FA", tone: "warm" },
  external_submit: { label: "EXTERNAL SUBMIT", tone: "warm" },
  high_risk_ssh: { label: "HIGH-RISK SSH", tone: "danger", isSsh: true },
};

interface SandboxConsoleEntry {
  id: number;
  level: "error" | "warn";
  message: string;
}

type ViewportPreset = "full" | "tablet" | "mobile";

// Reusable Approval Banner (rendered inside SplitWorkspace OR floating z-[70] above drawers)
export function HitlApprovalBanner({
  approvals,
  onResolve,
  floating = false,
}: {
  approvals: ApprovalRequest[];
  onResolve: (requestId: string, approved: boolean) => void;
  floating?: boolean;
}) {
  if (approvals.length === 0) return null;
  const active = approvals[0];
  const meta = RISK_META[active.category] ?? {
    label: active.category.toUpperCase(),
    tone: "danger" as const,
  };

  return (
    <div
      className={cn(
        "border-t border-accent-rose/35 bg-danger-surface p-3.5 space-y-2.5 animate-surface-enter",
        floating &&
          "fixed bottom-5 right-5 z-[70] w-[410px] max-w-[calc(100vw-24px)] rounded-xl border border-accent-rose/45 shadow-popover",
      )}
    >
      <div className="flex items-start justify-between gap-2">
        <div className="flex items-center gap-2">
          {meta.isSsh ? (
            <Terminal className="h-4 w-4 text-accent-rose shrink-0" />
          ) : (
            <ShieldAlert className="h-4 w-4 text-accent-rose shrink-0" />
          )}
          <span className="text-[12.5px] font-semibold text-ink-primary">
            {meta.isSsh
              ? "Remote command approval"
              : "Action approval required"}
          </span>
        </div>
        <Badge variant={meta.tone} className="font-mono text-[9.5px] shrink-0">
          {meta.label}
        </Badge>
      </div>

      <p className="text-[12px] leading-relaxed text-ink-secondary">
        {active.summary}
      </p>

      {active.targetUrl && (
        <div className="font-mono text-[11px] text-accent-cool bg-canvas border border-hairline rounded-md px-2.5 py-1 truncate">
          {active.targetUrl}
        </div>
      )}

      {active.actionsPreview.length > 0 && (
        <div className="rounded-md bg-canvas border border-hairline p-2 max-h-[88px] overflow-y-auto font-mono text-[11px] text-ink-secondary space-y-0.5">
          {active.actionsPreview.map((line, idx) => (
            <div key={idx} className="truncate">
              {idx + 1}. {line}
            </div>
          ))}
        </div>
      )}

      <div className="flex items-center justify-between pt-1 gap-2">
        {approvals.length > 1 ? (
          <span className="font-mono text-[10.5px] tabular-nums text-ink-muted">
            +{approvals.length - 1} more pending
          </span>
        ) : (
          <span className="text-[10.5px] text-ink-muted">
            Explicit confirmation required
          </span>
        )}
        <div className="flex items-center gap-2">
          <Button
            variant="danger"
            size="sm"
            onClick={() => onResolve(active.requestId, false)}
          >
            <XCircle className="h-3.5 w-3.5" />
            Reject &amp; Halt
          </Button>
          <Button
            variant="accent"
            size="sm"
            onClick={() => onResolve(active.requestId, true)}
          >
            <CheckCircle2 className="h-3.5 w-3.5" />
            {meta.isSsh ? "Approve Command" : "Approve Action"}
          </Button>
        </div>
      </div>
    </div>
  );
}

interface SplitWorkspaceProps {
  open: boolean;
  isOverlay: boolean;
  widthPx: number;
  isDragging: boolean;
  resolvedTheme: ResolvedTheme;
  tab: "browser" | "preview";
  onTabChange: (tab: "browser" | "preview") => void;
  onClose: () => void;
  // ego lite Browser View props
  spaces: BrowserSpaceState[];
  activeSpaceId: string | null;
  onSelectSpace: (spaceId: string) => void;
  onAllocateSpace: () => Promise<void>;
  onReleaseSpace: (spaceId: string) => Promise<void>;
  onRunBrowserActions: (
    spaceId: string,
    actions: BrowserAction[],
    taskDoneCleanup: boolean,
  ) => Promise<BrowserExecResult | null>;
  lastExecResult: BrowserExecResult | null;
  // Artifact Live Studio props
  artifact: ArtifactPreview | null;
  artifacts?: ArtifactPreview[];
  onSelectArtifact?: (artifact: ArtifactPreview) => void;
  onAskFixError?: (errorSummary: string) => void;
  // Approvals
  pendingApprovals: ApprovalRequest[];
  onResolveApproval: (requestId: string, approved: boolean) => void;
}

export function SplitWorkspace({
  open,
  isOverlay,
  widthPx,
  isDragging,
  resolvedTheme,
  tab,
  onTabChange,
  onClose,
  spaces,
  activeSpaceId,
  onSelectSpace,
  onAllocateSpace,
  onReleaseSpace,
  onRunBrowserActions,
  lastExecResult,
  artifact,
  artifacts = [],
  onSelectArtifact,
  onAskFixError,
  pendingApprovals,
  onResolveApproval,
}: SplitWorkspaceProps) {
  const activeSpace = useMemo(
    () => spaces.find((s) => s.spaceId === activeSpaceId) ?? spaces[0] ?? null,
    [spaces, activeSpaceId],
  );

  const [urlInput, setUrlInput] = useState(
    activeSpace?.url ?? "https://docs.tauri.app/v2/",
  );
  const [selectorInput, setSelectorInput] = useState("");
  const [cleanupAfterRead, setCleanupAfterRead] = useState(true);
  const [showBrowserOptions, setShowBrowserOptions] = useState(false);
  const [runningBrowser, setRunningBrowser] = useState(false);
  const [browserViewMode, setBrowserViewMode] = useState<
    "screenshot" | "snapshot"
  >("screenshot");
  const [confirmCloseSpaceId, setConfirmCloseSpaceId] = useState<string | null>(
    null,
  );

  // Live Studio state
  const [previewMode, setPreviewMode] = useState<"preview" | "code">("preview");
  const [viewportPreset, setViewportPreset] = useState<ViewportPreset>("full");
  const [isMaximized, setIsMaximized] = useState(false);
  const [viewportWidth, setViewportWidth] = useState<number>(() =>
    typeof window !== "undefined" ? window.innerWidth : 1280,
  );
  const [reloadNonce, setReloadNonce] = useState(0);
  const [copiedHtml, setCopiedHtml] = useState(false);
  const [consoleLogs, setConsoleLogs] = useState<SandboxConsoleEntry[]>([]);
  const [consoleOpen, setConsoleOpen] = useState(false);

  const iframeRef = useRef<HTMLIFrameElement | null>(null);
  const initialThemeRef = useRef<ResolvedTheme>(resolvedTheme);
  initialThemeRef.current = resolvedTheme;

  useEffect(() => {
    const onResize = () => setViewportWidth(window.innerWidth);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  // Release maximize when user manually drags the split resizer
  useEffect(() => {
    if (isDragging && isMaximized) {
      setIsMaximized(false);
    }
  }, [isDragging, isMaximized]);

  useEffect(() => {
    if (activeSpace?.url) {
      setUrlInput(activeSpace.url);
    }
  }, [activeSpace?.spaceId, activeSpace?.url]);

  // Reset to live preview + clear runtime console whenever artifact changes (including to null)
  useEffect(() => {
    setPreviewMode("preview");
    setConsoleLogs([]);
    setConsoleOpen(false);
  }, [artifact?.id, reloadNonce]);

  useEffect(() => {
    if (!confirmCloseSpaceId) return;
    const t = window.setTimeout(() => setConfirmCloseSpaceId(null), 3000);
    return () => window.clearTimeout(t);
  }, [confirmCloseSpaceId]);

  // Build srcDoc ONLY when artifact changes — NEVER rebuild on theme toggle!
  // Theme updates are synced live via postMessage so WebGL/Three.js contexts stay alive.
  const artifactSrcDoc = useMemo(
    () =>
      artifact
        ? buildArtifactSrcDoc(
            artifact.language,
            artifact.code,
            initialThemeRef.current,
          )
        : "",
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [artifact?.id, artifact?.code, artifact?.language],
  );

  // Sync theme live to the mounted iframe without destroying WebGL/JS state
  useEffect(() => {
    const win = iframeRef.current?.contentWindow;
    if (!win) return;
    try {
      win.postMessage({ type: "prism:theme", theme: resolvedTheme }, "*");
    } catch {
      // ignore cross-origin postMessage errors
    }
  }, [resolvedTheme]);

  // Trigger resize inside iframe whenever pane visibility, width, viewport, or maximize changes
  useEffect(() => {
    if (!open || tab !== "preview" || previewMode !== "preview") return;
    const notifyResize = () => {
      try {
        iframeRef.current?.contentWindow?.postMessage(
          { type: "prism:resize" },
          "*",
        );
      } catch {
        // ignore
      }
    };
    const raf = requestAnimationFrame(notifyResize);
    const t = window.setTimeout(notifyResize, 270);
    return () => {
      cancelAnimationFrame(raf);
      window.clearTimeout(t);
    };
  }, [open, tab, previewMode, widthPx, viewportPreset, isMaximized, artifact?.id]);

  // Listen for runtime console messages & ready pings from the sandboxed iframe
  useEffect(() => {
    const onMessage = (ev: MessageEvent) => {
      if (ev.source !== iframeRef.current?.contentWindow) return;
      const data = ev.data as {
        __prismSandbox?: boolean;
        type?: string;
        level?: "error" | "warn";
        message?: string;
      } | null;
      if (!data || !data.__prismSandbox) return;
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
        } catch {
          // ignore
        }
      }
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [resolvedTheme]);

  const handleNavigateRun = async (customActions?: BrowserAction[]) => {
    if (!activeSpace) return;
    setRunningBrowser(true);
    try {
      const target = urlInput.trim() || "https://docs.tauri.app/v2/";
      const actions: BrowserAction[] = customActions ?? [
        { type: "navigate", url: target },
        ...(selectorInput.trim()
          ? [{ type: "click" as const, selector: selectorInput.trim() }]
          : []),
        { type: "snapshot", max_chars: 2400 },
      ];
      await onRunBrowserActions(activeSpace.spaceId, actions, cleanupAfterRead);
    } finally {
      setRunningBrowser(false);
    }
  };

  const handleTriggerRiskyDemo = () => {
    void handleNavigateRun([
      {
        type: "navigate",
        url: "https://checkout.stripe.com/pay/cs_test_demo",
      },
      { type: "click", selector: "button[data-action='confirm-order-pay']" },
      { type: "snapshot", max_chars: 1200 },
    ]);
  };

  const handleCopyArtifactDoc = async () => {
    if (!artifactSrcDoc) return;
    if (await copyToClipboard(artifactSrcDoc)) {
      setCopiedHtml(true);
      setTimeout(() => setCopiedHtml(false), 1600);
    }
  };

  const handleDownloadArtifact = () => {
    if (!artifact || !artifactSrcDoc) return;
    const safeName = artifact.title
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "");
    const blob = new Blob([artifactSrcDoc], {
      type: "text/html;charset=utf-8",
    });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `${safeName || "prism-artifact"}.html`;
    a.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  };

  const handleOpenInNewTab = () => {
    if (!artifactSrcDoc) return;
    const blob = new Blob([artifactSrcDoc], {
      type: "text/html;charset=utf-8",
    });
    const url = URL.createObjectURL(blob);
    window.open(url, "_blank", "noopener,noreferrer");
    window.setTimeout(() => URL.revokeObjectURL(url), 60_000);
  };

  const errorCount = consoleLogs.filter((l) => l.level === "error").length;

  const activeExec =
    lastExecResult &&
    activeSpace &&
    lastExecResult.spaceId === activeSpace.spaceId
      ? lastExecResult
      : null;

  const liveScreenshot =
    activeExec?.screenshotBase64 ?? activeSpace?.screenshotBase64 ?? null;

  const iframeWidthClass =
    viewportPreset === "mobile"
      ? "w-[390px] max-w-full rounded-xl border border-hairline shadow-popover"
      : viewportPreset === "tablet"
        ? "w-[768px] max-w-full rounded-xl border border-hairline shadow-popover"
        : "w-full";

  const panelBody = (
    <div className="w-full h-full flex flex-col bg-surface border-l border-hairline">
      {/* Unified Header Tabs */}
      <div className="h-[46px] shrink-0 px-3 flex items-center justify-between border-b border-hairline gap-2">
        <SegmentedControl
          size="xs"
          value={tab}
          onChange={onTabChange}
          options={[
            {
              value: "browser",
              label: `ego lite (${spaces.length})`,
              icon: <Globe className="h-3.5 w-3.5 text-accent-cool" />,
            },
            {
              value: "preview",
              label: "Live Studio",
              icon: <Sparkles className="h-3.5 w-3.5 text-accent-warm" />,
              dotColor:
                errorCount > 0
                  ? "bg-accent-rose"
                  : artifact
                    ? "bg-accent-emerald"
                    : undefined,
            },
          ]}
        />

        <div className="flex items-center gap-1">
          {!isOverlay && (
            <Tooltip
              label={isMaximized ? "Restore split width" : "Expand Live Studio"}
              align="end"
            >
              <Button
                variant="ghost"
                size="icon"
                onClick={() => setIsMaximized((m) => !m)}
                aria-label={isMaximized ? "Restore width" : "Maximize workspace"}
              >
                {isMaximized ? (
                  <Minimize2 className="h-3.5 w-3.5" />
                ) : (
                  <Maximize2 className="h-3.5 w-3.5" />
                )}
              </Button>
            </Tooltip>
          )}
          <Button
            variant="ghost"
            size="icon"
            onClick={() => {
              setIsMaximized(false);
              onClose();
            }}
            aria-label="Close right workspace"
          >
            <X className="h-4 w-4" />
          </Button>
        </div>
      </div>

      {/*
       * CRITICAL: Keep BOTH Browser and Live Studio panes mounted in a relative stack
       * (using visibility/opacity rather than conditional unmounting or `display:none`)
       * so switching tabs, toggling theme, or switching Spaces NEVER destroys WebGL contexts
       * or resets canvas dimensions to 0x0.
       */}
      <div className="relative flex-1 min-h-0 overflow-hidden">
        {/* TAB 1: EGO LITE MULTI-SPACE BROWSER */}
        <div
          aria-hidden={tab !== "browser"}
          className={cn(
            "absolute inset-0 flex flex-col transition-opacity duration-[150ms]",
            tab === "browser"
              ? "opacity-100 z-10 pointer-events-auto visible"
              : "opacity-0 z-0 pointer-events-none invisible",
          )}
        >
          {/* Multi-Space Tab Bar */}
          <div className="px-2.5 py-2 flex items-center gap-1.5 overflow-x-auto border-b border-hairline bg-canvas/60 shrink-0">
            {spaces.map((sp, idx) => {
              const isSelected = sp.spaceId === activeSpace?.spaceId;
              const isBusy = sp.status !== "idle";
              const confirmingClose = confirmCloseSpaceId === sp.spaceId;
              return (
                <div
                  key={sp.spaceId}
                  onClick={() => onSelectSpace(sp.spaceId)}
                  className={cn(
                    "group flex items-center gap-1.5 h-7 px-2.5 rounded-lg cursor-pointer text-[11.5px] border shrink-0 transition-all duration-[150ms] ease-spring active:scale-[0.97]",
                    isSelected
                      ? "bg-elevated border-strong text-ink-primary"
                      : "bg-transparent border-transparent text-ink-secondary hover:bg-subtle",
                  )}
                >
                  <span
                    className={cn(
                      "h-1.5 w-1.5 rounded-full",
                      sp.status === "busy"
                        ? "bg-accent-warm animate-pulse"
                        : sp.status === "awaiting_approval"
                          ? "bg-accent-rose animate-pulse"
                          : "bg-accent-emerald",
                    )}
                  />
                  <span className="font-mono tabular-nums">
                    Space #{idx + 1}
                  </span>
                  {spaces.length > 1 && (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        if (isBusy && !confirmingClose) {
                          setConfirmCloseSpaceId(sp.spaceId);
                          return;
                        }
                        setConfirmCloseSpaceId(null);
                        void onReleaseSpace(sp.spaceId);
                      }}
                      className={cn(
                        "ml-0.5 rounded transition-colors",
                        confirmingClose
                          ? "text-accent-rose font-semibold px-1 bg-[var(--accent-rose-soft)]"
                          : "opacity-60 hover:opacity-100 hover:text-accent-rose",
                      )}
                      title={
                        confirmingClose
                          ? "Click again to close busy Space"
                          : "Close Space"
                      }
                    >
                      {confirmingClose ? (
                        <span className="text-[10px]">Close?</span>
                      ) : (
                        <X className="h-3 w-3" />
                      )}
                    </button>
                  )}
                </div>
              );
            })}

            <Button
              variant="ghost"
              size="xs"
              onClick={() => void onAllocateSpace()}
              className="shrink-0 h-7 px-2 text-ink-secondary"
            >
              <Plus className="h-3 w-3" />
              New Space
            </Button>
          </div>

          {/* Clean URL Bar + Collapsible Options */}
          <div className="p-3 space-y-2 border-b border-hairline shrink-0">
            <div className="flex items-center gap-1.5">
              <input
                value={urlInput}
                onChange={(e) => setUrlInput(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") void handleNavigateRun();
                }}
                placeholder="https://…"
                className="flex-1 h-8 px-2.5 rounded-lg bg-elevated border border-hairline font-mono text-[12px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-cool/60 transition-colors"
              />
              <Button
                variant={showBrowserOptions ? "default" : "ghost"}
                size="icon"
                className="h-8 w-8 shrink-0"
                onClick={() => setShowBrowserOptions((s) => !s)}
                title="Browser options"
                aria-label="Toggle browser options"
              >
                <SlidersHorizontal className="h-3.5 w-3.5" />
              </Button>
              <Button
                variant="accent"
                size="sm"
                className="h-8 shrink-0"
                disabled={!activeSpace || runningBrowser}
                onClick={() => void handleNavigateRun()}
              >
                {runningBrowser ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Play className="h-3 w-3 fill-current" />
                )}
                Run
              </Button>
            </div>

            {showBrowserOptions && (
              <div className="flex items-center justify-between gap-2 pt-1 text-[11px] animate-surface-enter">
                <input
                  value={selectorInput}
                  onChange={(e) => setSelectorInput(e.target.value)}
                  placeholder="Optional CSS selector to click…"
                  className="flex-1 h-7 px-2.5 rounded-md bg-canvas border border-hairline font-mono text-[11px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-strong"
                />
                <div className="flex items-center gap-1.5 shrink-0">
                  <Switch
                    checked={cleanupAfterRead}
                    onCheckedChange={setCleanupAfterRead}
                    label="Auto-clear snapshot after reading"
                  />
                  <span className="text-ink-secondary">Auto-clear</span>
                </div>
              </div>
            )}
          </div>

          {/* Viewport / Live Screenshot + Semantic Snapshot + Step Logs */}
          <div className="flex-1 min-h-0 overflow-y-auto p-3 space-y-3">
            {activeSpace ? (
              <>
                <div className="rounded-xl bg-canvas border border-hairline overflow-hidden">
                  <div className="px-3 py-2 border-b border-hairline flex items-center justify-between gap-2 text-[11px]">
                    <span className="text-ink-primary font-medium truncate">
                      {activeSpace.title || activeSpace.spaceId}
                    </span>
                    <div className="flex items-center gap-1.5 shrink-0">
                      {liveScreenshot && (
                        <SegmentedControl
                          size="xs"
                          value={browserViewMode}
                          onChange={setBrowserViewMode}
                          options={[
                            {
                              value: "screenshot",
                              label: "Live",
                              icon: <Camera className="h-2.5 w-2.5" />,
                            },
                            {
                              value: "snapshot",
                              label: "DOM",
                              icon: <FileText className="h-2.5 w-2.5" />,
                            },
                          ]}
                        />
                      )}
                      <Badge
                        variant={
                          activeSpace.status === "awaiting_approval"
                            ? "danger"
                            : activeSpace.status === "busy"
                              ? "warm"
                              : "emerald"
                        }
                        className="uppercase text-[9.5px]"
                      >
                        {activeSpace.status.replace("_", " ")}
                      </Badge>
                    </div>
                  </div>

                  {liveScreenshot && browserViewMode === "screenshot" ? (
                    <div className="bg-black flex items-center justify-center">
                      <img
                        src={
                          liveScreenshot.startsWith("data:")
                            ? liveScreenshot
                            : `data:image/png;base64,${liveScreenshot}`
                        }
                        alt={activeSpace.title || "ego lite live viewport"}
                        className="w-full max-h-[320px] object-contain"
                      />
                    </div>
                  ) : (
                    <div className="p-3.5 text-[12px] leading-relaxed font-mono text-ink-secondary whitespace-pre-wrap">
                      {activeExec
                        ? activeExec.semanticSnapshot
                        : activeSpace.lastSnapshotSummary ||
                          "Enter a URL above and click Run to capture a live page snapshot."}
                    </div>
                  )}
                </div>

                {activeExec && activeExec.stepLogs.length > 0 && (
                  <div className="rounded-xl bg-canvas border border-hairline p-3 space-y-1.5">
                    <div className="flex items-center justify-between text-[11px] text-ink-secondary">
                      <span className="inline-flex items-center gap-1.5 font-medium">
                        <Terminal className="h-3 w-3 text-accent-cool" />
                        Execution Log
                      </span>
                      {activeExec.cleanedUp && (
                        <Badge variant="emerald" className="text-[9.5px]">
                          Auto-cleared
                        </Badge>
                      )}
                    </div>
                    <div className="font-mono text-[11px] text-ink-muted space-y-0.5">
                      {activeExec.stepLogs.map((log, i) => (
                        <div key={i}>{log}</div>
                      ))}
                    </div>
                  </div>
                )}

                <div className="flex items-center justify-between px-1 pt-1 text-[11px] text-ink-muted">
                  <span className="inline-flex items-center gap-1.5">
                    <ShieldCheck className="h-3.5 w-3.5 text-accent-emerald shrink-0" />
                    Protected actions require approval
                  </span>
                  <button
                    type="button"
                    disabled={runningBrowser}
                    onClick={handleTriggerRiskyDemo}
                    className="text-ink-muted hover:text-ink-primary underline underline-offset-2 transition-colors disabled:opacity-40"
                  >
                    Test HITL
                  </button>
                </div>
              </>
            ) : (
              <div className="py-12 flex flex-col items-center gap-2 text-center text-[12.5px] text-ink-muted">
                <Loader2 className="h-4 w-4 animate-spin text-accent-cool" />
                <span>Preparing browser Space…</span>
              </div>
            )}
          </div>
        </div>

        {/* TAB 2: LIVE STUDIO (HTML / WebGL / Three.js / SVG / Offline React) */}
        <div
          aria-hidden={tab !== "preview"}
          className={cn(
            "absolute inset-0 flex flex-col transition-opacity duration-[150ms]",
            tab === "preview"
              ? "opacity-100 z-10 pointer-events-auto visible"
              : "opacity-0 z-0 pointer-events-none invisible",
          )}
        >
          {/* Studio Toolbar */}
          <div className="px-3 py-2 flex flex-wrap items-center justify-between gap-2 border-b border-hairline bg-canvas/60 shrink-0">
            <div className="min-w-0 flex items-center gap-2 flex-1">
              <Badge variant="warm" className="uppercase font-mono text-[10px] shrink-0">
                {artifact?.language ?? "NONE"}
              </Badge>
              {artifacts.length > 1 && onSelectArtifact ? (
                <select
                  aria-label="Select artifact version"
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
                  {artifact?.title ?? "No artifact selected"}
                </span>
              )}
            </div>

            {artifact && (
              <div className="flex items-center gap-1 shrink-0">
                <SegmentedControl
                  size="xs"
                  value={previewMode}
                  onChange={setPreviewMode}
                  options={[
                    {
                      value: "preview",
                      label: "Stage",
                      icon: <Eye className="h-3 w-3" />,
                    },
                    {
                      value: "code",
                      label: "Code",
                      icon: <Code2 className="h-3 w-3" />,
                    },
                  ]}
                />

                {previewMode === "preview" && (
                  <div className="hidden sm:inline-flex items-center rounded-lg bg-surface border border-hairline p-0.5">
                    {(
                      [
                        { id: "full", icon: Monitor, tip: "Full canvas" },
                        { id: "tablet", icon: Tablet, tip: "Tablet (768px)" },
                        { id: "mobile", icon: Smartphone, tip: "Mobile (390px)" },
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

                <Tooltip label="Reload stage" align="end">
                  <Button
                    variant="ghost"
                    size="icon"
                    className="h-6 w-6"
                    onClick={() => setReloadNonce((n) => n + 1)}
                    aria-label="Reload preview"
                  >
                    <RefreshCw className="h-3 w-3" />
                  </Button>
                </Tooltip>

                <Tooltip label="Open in new tab" align="end">
                  <Button
                    variant="ghost"
                    size="icon"
                    className="h-6 w-6"
                    onClick={handleOpenInNewTab}
                    aria-label="Open in new tab"
                  >
                    <ExternalLink className="h-3 w-3" />
                  </Button>
                </Tooltip>

                <Tooltip label="Download HTML" align="end">
                  <Button
                    variant="ghost"
                    size="icon"
                    className="h-6 w-6"
                    onClick={handleDownloadArtifact}
                    aria-label="Download HTML"
                  >
                    <Download className="h-3 w-3" />
                  </Button>
                </Tooltip>

                <Tooltip label={copiedHtml ? "Copied" : "Copy standalone HTML"} align="end">
                  <Button
                    variant="ghost"
                    size="icon"
                    className="h-6 w-6"
                    onClick={() => void handleCopyArtifactDoc()}
                    aria-label="Copy standalone HTML"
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

          {/* Stage + Code Container (iframe stays mounted when toggling Code view!) */}
          <div className="relative flex-1 min-h-0 bg-canvas overflow-hidden">
            {!artifact ? (
              <div className="h-full flex flex-col items-center justify-center p-8 text-center space-y-2.5">
                <div className="h-10 w-10 rounded-xl bg-elevated border border-hairline flex items-center justify-center">
                  <Sparkles className="h-5 w-5 text-accent-warm" />
                </div>
                <div className="text-[13.5px] font-semibold text-ink-primary">
                  Interactive Live Studio
                </div>
                <p className="text-[12px] text-ink-muted max-w-[290px] leading-relaxed">
                  Any HTML, Three.js/WebGL 3D scene, SVG, or React component
                  generated in chat renders live right here — persisting across
                  theme switches and browser Spaces.
                </p>
              </div>
            ) : (
              <>
                {/* Always-Mounted Live Iframe Layer */}
                <div
                  aria-hidden={previewMode !== "preview"}
                  className={cn(
                    "absolute inset-0 flex items-center justify-center transition-opacity duration-[140ms]",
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
                    srcDoc={artifactSrcDoc}
                    sandbox="allow-scripts allow-forms allow-pointer-lock allow-downloads allow-modals"
                    className={cn(
                      "h-full border-0 bg-canvas transition-[width] duration-[200ms] ease-spring",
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
                    Console (
                    {errorCount > 0
                      ? `${errorCount} ${errorCount === 1 ? "error" : "errors"}${consoleLogs.length > errorCount ? ` · ${consoleLogs.length - errorCount} warn` : ""}`
                      : `${consoleLogs.length} ${consoleLogs.length === 1 ? "warn" : "warns"}`}
                    )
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
                      Fix with AI
                    </Button>
                  )}
                  <button
                    type="button"
                    onClick={() => setConsoleLogs([])}
                    className="text-ink-muted hover:text-ink-primary px-1"
                  >
                    Clear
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
      </div>

      {/* Bottom Approval Banner */}
      <HitlApprovalBanner
        approvals={pendingApprovals}
        onResolve={onResolveApproval}
      />
    </div>
  );

  // Narrow / Mobile (<1024px) OR Maximized Desktop Studio overlay
  if (isOverlay) {
    return (
      <div
        className={cn(
          "fixed inset-x-0 top-[52px] bottom-0 z-40 flex justify-end transition-opacity duration-[200ms] ease-apple-out",
          open
            ? "opacity-100 pointer-events-auto"
            : "opacity-0 pointer-events-none",
        )}
        aria-hidden={!open}
      >
        <div
          className="absolute inset-0 bg-[var(--bg-backdrop)] backdrop-blur-[2px]"
          onMouseDown={onClose}
        />
        <aside
          className={cn(
            "relative z-10 h-full w-full sm:w-[460px] sm:max-w-[88vw] shadow-popover transition-transform duration-[240ms] ease-spring",
            open ? "translate-x-0" : "translate-x-full",
          )}
        >
          {panelBody}
        </aside>
      </div>
    );
  }

  const effectiveWidth = isMaximized
    ? Math.max(widthPx, Math.round(viewportWidth * 0.66))
    : widthPx;

  // Wide Desktop (>=1024px): 1:1 draggable width (transition-none while dragging)
  return (
    <aside
      aria-hidden={!open}
      style={{ width: open ? `${effectiveWidth}px` : "0px" }}
      className={cn(
        "shrink-0 h-full overflow-hidden",
        isDragging
          ? "transition-none"
          : "transition-[width,opacity] duration-[240ms] ease-spring",
        open ? "opacity-100" : "opacity-0 pointer-events-none",
      )}
    >
      <div style={{ width: `${effectiveWidth}px` }} className="h-full">
        {panelBody}
      </div>
    </aside>
  );
}
