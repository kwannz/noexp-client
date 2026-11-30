import { useEffect, useMemo, useState } from "react";
import {
  Camera,
  FileText,
  Loader2,
  Play,
  Plus,
  ShieldCheck,
  SlidersHorizontal,
  Terminal,
  X,
} from "lucide-react";
import type {
  BrowserAction,
  BrowserExecResult,
  BrowserSpaceState,
} from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { isImeComposing } from "@/ui/ime";
import { cn } from "@/ui/utils";
import {
  Badge,
  Button,
  SegmentedControl,
  Switch,
} from "@/ui/primitives";

export function normalizeBrowserUrlInput(url?: string | null): string {
  const trimmed = url?.trim() ?? "";
  if (!trimmed || trimmed.toLowerCase() === "about:blank") return "";
  return trimmed;
}

export function buildManualBrowserActions(
  urlInput: string,
  selectorInput: string,
): BrowserAction[] | null {
  const target = urlInput.trim();
  if (!target) return null;
  const selector = selectorInput.trim();
  return [
    { type: "navigate", url: target },
    ...(selector ? [{ type: "click" as const, selector }] : []),
    { type: "snapshot", max_chars: 2400 },
  ];
}

interface BrowserPaneProps {
  visible: boolean;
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
}

export function BrowserPane({
  visible,
  spaces,
  activeSpaceId,
  onSelectSpace,
  onAllocateSpace,
  onReleaseSpace,
  onRunBrowserActions,
  lastExecResult,
}: BrowserPaneProps) {
  const { t } = useI18n();
  const activeSpace = useMemo(
    () => spaces.find((s) => s.spaceId === activeSpaceId) ?? spaces[0] ?? null,
    [spaces, activeSpaceId],
  );

  const [urlInput, setUrlInput] = useState(() =>
    normalizeBrowserUrlInput(activeSpace?.url),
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

  useEffect(() => {
    setUrlInput(normalizeBrowserUrlInput(activeSpace?.url));
  }, [activeSpace?.spaceId, activeSpace?.url]);

  useEffect(() => {
    if (!confirmCloseSpaceId) return;
    const t = window.setTimeout(() => setConfirmCloseSpaceId(null), 3000);
    return () => window.clearTimeout(t);
  }, [confirmCloseSpaceId]);

  const handleNavigateRun = async () => {
    if (!activeSpace || runningBrowser) return;
    const actions = buildManualBrowserActions(urlInput, selectorInput);
    if (!actions) return;
    setRunningBrowser(true);
    try {
      await onRunBrowserActions(activeSpace.spaceId, actions, cleanupAfterRead);
    } finally {
      setRunningBrowser(false);
    }
  };

  const activeExec =
    lastExecResult &&
    activeSpace &&
    lastExecResult.spaceId === activeSpace.spaceId
      ? lastExecResult
      : null;

  const liveScreenshot =
    activeExec?.screenshotBase64 ?? activeSpace?.screenshotBase64 ?? null;

  return (
    <div
      aria-hidden={!visible}
      className={cn(
        "absolute inset-0 flex flex-col transition-opacity duration-[150ms]",
        visible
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
                {t("browser.spaceNumber", { index: idx + 1 })}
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
                      ? t("browser.confirmCloseSpaceTitle")
                      : t("browser.closeSpaceTitle")
                  }
                  aria-label={
                    confirmingClose
                      ? t("browser.confirmCloseSpaceTitle")
                      : t("browser.closeSpaceTitle")
                  }
                >
                  {confirmingClose ? (
                    <span className="text-[10px]">
                      {t("browser.closeConfirm")}
                    </span>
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
          {t("browser.newSpace")}
        </Button>
      </div>

      {/* Clean URL Bar + Collapsible Options */}
      <div className="p-3 space-y-2 border-b border-hairline shrink-0">
        <div className="flex items-center gap-1.5">
          <input
            value={urlInput}
            onChange={(e) => setUrlInput(e.target.value)}
            onKeyDown={(e) => {
              if (isImeComposing(e)) return;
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
            title={t("browser.optionsTitle")}
            aria-label={t("browser.optionsAria")}
          >
            <SlidersHorizontal className="h-3.5 w-3.5" />
          </Button>
          <Button
            variant="accent"
            size="sm"
            className="h-8 shrink-0"
            disabled={!activeSpace || runningBrowser || !urlInput.trim()}
            onClick={() => void handleNavigateRun()}
          >
            {runningBrowser ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Play className="h-3 w-3 fill-current" />
            )}
            {t("common.run")}
          </Button>
        </div>

        {showBrowserOptions && (
          <div className="flex items-center justify-between gap-2 pt-1 text-[11px] animate-surface-enter">
            <input
              value={selectorInput}
              onChange={(e) => setSelectorInput(e.target.value)}
              placeholder={t("browser.selectorPlaceholder")}
              className="flex-1 h-7 px-2.5 rounded-md bg-canvas border border-hairline font-mono text-[11px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-strong"
            />
            <div className="flex items-center gap-1.5 shrink-0">
              <Switch
                checked={cleanupAfterRead}
                onCheckedChange={setCleanupAfterRead}
                label={t("browser.autoClearAria")}
              />
              <span className="text-ink-secondary">
                {t("browser.autoClear")}
              </span>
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
                          label: t("browser.viewLive"),
                          icon: <Camera className="h-2.5 w-2.5" />,
                        },
                        {
                          value: "snapshot",
                          label: t("browser.viewDom"),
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
                    {activeSpace.status === "awaiting_approval"
                      ? t("browser.status.awaiting_approval")
                      : activeSpace.status === "busy"
                        ? t("browser.status.busy")
                        : t("browser.status.idle")}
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
                    alt={activeSpace.title || t("browser.viewportAlt")}
                    className="w-full max-h-[320px] object-contain"
                  />
                </div>
              ) : (
                <div className="p-3.5 text-[12px] leading-relaxed font-mono text-ink-secondary whitespace-pre-wrap">
                  {activeExec
                    ? activeExec.semanticSnapshot
                    : activeSpace.lastSnapshotSummary ||
                      t("browser.emptySnapshot")}
                </div>
              )}
            </div>

            {activeExec && activeExec.stepLogs.length > 0 && (
              <div className="rounded-xl bg-canvas border border-hairline p-3 space-y-1.5">
                <div className="flex items-center justify-between text-[11px] text-ink-secondary">
                  <span className="inline-flex items-center gap-1.5 font-medium">
                    <Terminal className="h-3 w-3 text-accent-cool" />
                    {t("browser.executionLog")}
                  </span>
                  {activeExec.cleanedUp && (
                    <Badge variant="emerald" className="text-[9.5px]">
                      {t("browser.autoCleared")}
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
                {t("browser.protectedNotice")}
              </span>
            </div>
          </>
        ) : (
          <div className="py-12 flex flex-col items-center gap-2 text-center text-[12.5px] text-ink-muted">
            <Loader2 className="h-4 w-4 animate-spin text-accent-cool" />
            <span>{t("browser.preparingSpace")}</span>
          </div>
        )}
      </div>
    </div>
  );
}
