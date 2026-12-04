/**
 * 职责：`ego lite` 多会话浏览器工作台面板（标签切换、手动地址/选择器执行与取消、元素拾取、配置文件与站点权限管理、实时截图/语义快照切换）。
 * 边界与依赖：归属 `src/features/browser/`，依赖 `./browserLogic`、`@/core/transport` 与 `@/ui/primitives`，零跨 feature 引用。
 * 核心不变量/约束：隐藏态通过 `inert` 移出焦点树；忙碌会话关闭需二次确认；运行结束后归还地址栏焦点；零 `as` 断言。
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle, Camera, Crosshair, FileText, Globe, Hand, Loader2,
  Play, Plus, RefreshCw, ShieldCheck, SlidersHorizontal, Square, Terminal, X,
} from "lucide-react";
import type {
  BrowserAction, BrowserExecResult, BrowserProfileInfo, BrowserSpaceState, SitePermission,
} from "@/core/bindings";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";
import { isImeComposing } from "@/ui/ime";
import { PRESS_TRANSITION } from "@/ui/motion";
import { Badge, Button, InlineNotice, SegmentedControl, Switch } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import {
  cancelActiveBrowserSpace, formatProfileOptionLabel, isEgoUnavailableError,
  pickDefaultProfileId, removeRevokedOrigin, resolveBrowserActionControl,
} from "./browserLogic";

export function normalizeBrowserUrlInput(url?: string | null): string {
  const trimmed = url?.trim() ?? "";
  return !trimmed || trimmed.toLowerCase() === "about:blank" ? "" : trimmed;
}

export function buildManualBrowserActions(urlInput: string, selectorInput: string): BrowserAction[] | null {
  const target = urlInput.trim();
  if (!target) return null;
  const selector = selectorInput.trim();
  return [
    { type: "navigate", url: target },
    ...(selector ? [{ type: "click" as const, selector }] : []),
    { type: "snapshot", max_chars: 2400 },
  ];
}

export interface BrowserInputDraft {
  url: string | null;
  selector: string;
}

export const EMPTY_BROWSER_DRAFT: BrowserInputDraft = { url: null, selector: "" };

interface BrowserPaneProps {
  visible: boolean;
  draft: BrowserInputDraft;
  onDraftChange: (draft: BrowserInputDraft) => void;
  spaces: BrowserSpaceState[];
  spacesError: unknown;
  onRetrySpaces: () => Promise<void>;
  activeSpaceId: string | null;
  onSelectSpace: (spaceId: string) => void;
  onAllocateSpace: (profileId?: string | null) => Promise<void>;
  onReleaseSpace: (spaceId: string) => Promise<void>;
  onRunBrowserActions: (spaceId: string, actions: BrowserAction[], taskDoneCleanup: boolean) => Promise<BrowserExecResult>;
  onPickElement?: (spaceId: string) => Promise<void>;
  lastExecResult: BrowserExecResult | null;
}

export function BrowserPane({
  visible, draft, onDraftChange, spaces, spacesError, onRetrySpaces,
  activeSpaceId, onSelectSpace, onAllocateSpace, onReleaseSpace,
  onRunBrowserActions, onPickElement, lastExecResult,
}: BrowserPaneProps) {
  const { t } = useI18n();
  const [dismissedNotice, setDismissedNotice] = useState<string | null>(null);
  const [pickingElement, setPickingElement] = useState(false);
  const activeSpace = useMemo(() => spaces.find((s) => s.spaceId === activeSpaceId) ?? spaces[0] ?? null, [spaces, activeSpaceId]);

  const urlInput = draft.url ?? normalizeBrowserUrlInput(activeSpace?.url);
  const selectorInput = draft.selector;
  const [cleanupAfterRead, setCleanupAfterRead] = useState(true);
  const [showBrowserOptions, setShowBrowserOptions] = useState(false);
  const [runningBrowser, setRunningBrowser] = useState(false);
  const [cancellingBrowser, setCancellingBrowser] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [browserViewMode, setBrowserViewMode] = useState<"screenshot" | "snapshot">("screenshot");
  const [confirmCloseSpaceId, setConfirmCloseSpaceId] = useState<string | null>(null);
  const [profiles, setProfiles] = useState<BrowserProfileInfo[]>([]);
  const [selectedProfileId, setSelectedProfileId] = useState("");
  const [checkingEgo, setCheckingEgo] = useState(false);
  const [egoSetupError, setEgoSetupError] = useState<unknown>(null);
  const egoFailure = egoSetupError === null ? null : describeAppError(egoSetupError, t);
  const needsRuntimeSetup = egoFailure?.code === "BRW-051" || egoFailure?.code === "BRW-052";
  const [sitePermissions, setSitePermissions] = useState<SitePermission[]>([]);
  const paneRootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (paneRootRef.current) paneRootRef.current.inert = !visible;
  }, [visible]);

  const lastSpace = useRef({ spaceId: activeSpace?.spaceId, url: activeSpace?.url });
  const latestDraft = useRef({ draft, onDraftChange });
  latestDraft.current = { draft, onDraftChange };
  useEffect(() => {
    const previous = lastSpace.current;
    lastSpace.current = { spaceId: activeSpace?.spaceId, url: activeSpace?.url };
    const switched = Boolean(previous.spaceId) && previous.spaceId !== activeSpace?.spaceId;
    const navigated = previous.spaceId === activeSpace?.spaceId && previous.url !== activeSpace?.url && normalizeBrowserUrlInput(activeSpace?.url) !== "";
    if (!switched && !navigated) return;
    const { draft: current, onDraftChange: change } = latestDraft.current;
    if (current.url !== null) change({ ...current, url: null });
  }, [activeSpace?.spaceId, activeSpace?.url]);

  useEffect(() => {
    if (!confirmCloseSpaceId) return;
    const timer = window.setTimeout(() => setConfirmCloseSpaceId(null), 3000);
    return () => window.clearTimeout(timer);
  }, [confirmCloseSpaceId]);

  const probeEgoProfiles = useCallback(async () => {
    setCheckingEgo(true);
    try {
      const list = await ipc.listBrowserProfiles();
      setProfiles(list);
      setSelectedProfileId((current) => pickDefaultProfileId(list, current));
      setEgoSetupError(null);
      setActionError(null);
    } catch (err) {
      if (isEgoUnavailableError(err)) {
        setEgoSetupError(err);
      } else {
        setEgoSetupError(null);
        setActionError(describeAppError(err, t).summary);
        logWarn("browser", "load_ego_lite_profiles_failed", err);
      }
    } finally {
      setCheckingEgo(false);
    }
  }, [t]);

  useEffect(() => {
    if (visible) void probeEgoProfiles();
  }, [visible, probeEgoProfiles]);

  const activeConversationId = activeSpace?.conversationId ?? null;
  useEffect(() => {
    if (!visible || !activeConversationId) { setSitePermissions([]); return; }
    let cancelled = false;
    void ipc.listSitePermissions(activeConversationId)
      .then((list) => { if (!cancelled) setSitePermissions(list); })
      .catch((err) => logWarn("browser", "load_site_permissions_failed", err));
    return () => { cancelled = true; };
  }, [visible, activeConversationId, lastExecResult]);

  const urlInputRef = useRef<HTMLInputElement>(null);
  const wasRunning = useRef(runningBrowser);
  useEffect(() => {
    const ended = wasRunning.current && !runningBrowser;
    wasRunning.current = runningBrowser;
    const pane = paneRootRef.current;
    const focused = document.activeElement;
    if (!ended || !pane || pane.closest("[inert]")) return;
    if (!focused || focused === document.body || pane.contains(focused)) urlInputRef.current?.focus({ preventScroll: true });
  }, [runningBrowser]);

  const actionControl = resolveBrowserActionControl({
    hasActiveSpace: Boolean(activeSpace), runningBrowser, cancelling: cancellingBrowser,
    spaceStatus: activeSpace?.status ?? null, hasUrl: Boolean(urlInput.trim()),
  });

  const handleNavigateRun = async () => {
    if (!activeSpace || actionControl.mode === "stop") return;
    const actions = buildManualBrowserActions(urlInput, selectorInput);
    if (!actions) return;
    setActionError(null);
    setRunningBrowser(true);
    try {
      await onRunBrowserActions(activeSpace.spaceId, actions, cleanupAfterRead);
    } catch (err) {
      if (isEgoUnavailableError(err)) setEgoSetupError(err);
      else setActionError(describeAppError(err, t).summary);
      logWarn("browser", "manual_run_failed", err);
    } finally {
      setRunningBrowser(false);
      setCancellingBrowser(false);
    }
  };

  const handleCancelRun = async () => {
    if (!activeSpace || cancellingBrowser) return;
    setCancellingBrowser(true);
    setActionError(null);
    try {
      const stopped = await cancelActiveBrowserSpace(activeSpace.spaceId, (spaceId) => ipc.cancelBrowserExec(spaceId));
      if (!stopped && !runningBrowser) setActionError(t("browser.ego.cancelFailed"));
    } catch (err) {
      logWarn("browser", "cancel_action_failed", err);
      setActionError(describeAppError(err, t).summary);
    } finally {
      setCancellingBrowser(false);
    }
  };

  const handleRevokeSite = async (origin: string) => {
    if (!activeConversationId) return;
    try {
      if (await ipc.revokeSitePermission({ conversationId: activeConversationId, origin })) {
        setSitePermissions((prev) => removeRevokedOrigin(prev, origin));
      }
    } catch (err) {
      logWarn("browser", "revoke_site_permission_failed", err);
      setActionError(describeAppError(err, t).summary);
    }
  };

  const activeExec = lastExecResult && activeSpace && lastExecResult.spaceId === activeSpace.spaceId ? lastExecResult : null;
  const liveScreenshot = activeExec?.screenshotBase64 ?? activeSpace?.screenshotBase64 ?? null;

  return (
    <div ref={paneRootRef} aria-hidden={!visible} {...(!visible ? { inert: "" } : {})}
      className={cn(
        "absolute inset-0 flex flex-col transition-opacity duration-fast",
        visible ? "opacity-100 z-10 pointer-events-auto visible" : "opacity-0 z-0 pointer-events-none invisible",
      )}>
      {spacesError !== null && (
        <div className="px-2.5 pt-2 shrink-0">
          <InlineNotice tone="error" action={<Button size="xs" variant="danger" onClick={() => void onRetrySpaces()}>{t("common.retry")}</Button>}>
            {t("browser.spacesLoadFailed", { error: describeAppError(spacesError, t).summary })}
          </InlineNotice>
        </div>
      )}

      <div className="px-2.5 py-2 flex items-center gap-1.5 overflow-x-auto border-b border-hairline bg-canvas/60 shrink-0">
        {spaces.map((sp, idx) => {
          const isSelected = sp.spaceId === activeSpace?.spaceId;
          const confirmingClose = confirmCloseSpaceId === sp.spaceId;
          const closeLabel = t(confirmingClose ? "browser.confirmCloseSpaceTitle" : "browser.closeSpaceTitle");
          return (
            <div key={sp.spaceId} onClick={() => onSelectSpace(sp.spaceId)}
              className={cn(
                "group flex items-center gap-1.5 h-7 px-2.5 rounded-lg cursor-pointer text-[11.5px] border shrink-0 duration-fast ease-spring active:scale-[0.97]",
                PRESS_TRANSITION,
                isSelected ? "bg-elevated border-strong text-ink-primary" : "bg-transparent border-transparent text-ink-secondary hover:bg-subtle",
              )}>
              <span className={cn(
                "h-1.5 w-1.5 rounded-full",
                sp.status === "busy" ? "bg-accent-warm animate-pulse" : sp.status === "awaiting_approval" ? "bg-accent-rose animate-pulse" : "bg-accent-emerald",
              )} />
              <span className="font-mono tabular-nums">{t("browser.spaceNumber", { index: idx + 1 })}</span>
              {spaces.length > 1 && (
                <button type="button" title={closeLabel} aria-label={closeLabel}
                  onClick={(e) => {
                    e.stopPropagation();
                    if (sp.status !== "idle" && !confirmingClose) { setConfirmCloseSpaceId(sp.spaceId); return; }
                    setConfirmCloseSpaceId(null);
                    void onReleaseSpace(sp.spaceId);
                  }}
                  className={cn(
                    "ml-0.5 rounded transition-colors",
                    confirmingClose ? "text-accent-rose font-semibold px-1 bg-[var(--accent-rose-soft)]" : "opacity-60 hover:opacity-100 hover:text-accent-rose",
                  )}>
                  {confirmingClose ? <span className="text-[10px]">{t("browser.closeConfirm")}</span> : <X className="h-3 w-3" />}
                </button>
              )}
            </div>
          );
        })}
        <Button variant="ghost" size="xs" onClick={() => void onAllocateSpace(selectedProfileId || null)} className="shrink-0 h-7 px-2 text-ink-secondary">
          <Plus className="h-3 w-3" />{t("browser.newSpace")}
        </Button>
      </div>

      <div className="p-3 space-y-2 border-b border-hairline shrink-0">
        <div className="flex items-center gap-1.5">
          <input ref={urlInputRef} aria-label={t("browser.urlAria")} value={urlInput}
            onChange={(e) => onDraftChange({ ...draft, url: e.target.value })}
            onKeyDown={(e) => { if (!isImeComposing(e) && e.key === "Enter" && actionControl.mode === "run") void handleNavigateRun(); }}
            placeholder="https://…"
            className="flex-1 h-8 px-2.5 rounded-lg bg-elevated border border-hairline font-mono text-[12px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-cool/60 transition-colors" />
          <Button variant={showBrowserOptions ? "default" : "ghost"} size="icon" className="h-8 w-8 shrink-0"
            onClick={() => setShowBrowserOptions((s) => !s)} title={t("browser.optionsTitle")} aria-label={t("browser.optionsAria")}>
            <SlidersHorizontal className="h-3.5 w-3.5" />
          </Button>
          {onPickElement && activeSpace && (
            <Button variant="ghost" size="sm" className="h-8 shrink-0 px-2" disabled={pickingElement || runningBrowser}
              title={t("browser.ego.pickElementTitle")} aria-label={t("browser.ego.pickElementTitle")}
              onClick={async () => {
                setPickingElement(true);
                setActionError(null);
                try { await onPickElement(activeSpace.spaceId); }
                catch (err) { setActionError(describeAppError(err, t).summary); }
                finally { setPickingElement(false); }
              }}>
              {pickingElement ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Crosshair className="h-3.5 w-3.5" />}
              {t(pickingElement ? "browser.ego.pickingElement" : "browser.ego.pickElement")}
            </Button>
          )}
          {actionControl.mode === "stop" ? (
            <Button variant="danger" size="sm" className="h-8 shrink-0" disabled={actionControl.disabled}
              title={t("browser.ego.stopActionTitle")} aria-label={t("browser.ego.stopActionTitle")} onClick={() => void handleCancelRun()}>
              {cancellingBrowser ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Square className="h-3 w-3 fill-current" />}
              {t(cancellingBrowser ? "browser.ego.stoppingAction" : "browser.ego.stopAction")}
            </Button>
          ) : (
            <Button variant="accent" size="sm" className="h-8 shrink-0" disabled={actionControl.disabled} onClick={() => void handleNavigateRun()}>
              <Play className="h-3 w-3 fill-current" />{t("common.run")}
            </Button>
          )}
        </div>

        {showBrowserOptions && (
          <div className="space-y-2.5 pt-1 text-[11px] animate-surface-enter">
            <div className="flex items-center justify-between gap-2">
              <input aria-label={t("browser.selectorPlaceholder")} value={selectorInput}
                onChange={(e) => onDraftChange({ ...draft, selector: e.target.value })}
                placeholder={t("browser.selectorPlaceholder")}
                className="flex-1 h-7 px-2.5 rounded-md bg-canvas border border-hairline font-mono text-[11px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-strong" />
              <div className="flex items-center gap-1.5 shrink-0">
                <Switch checked={cleanupAfterRead} onCheckedChange={setCleanupAfterRead} label={t("browser.autoClearAria")} />
                <span className="text-ink-secondary">{t("browser.autoClear")}</span>
              </div>
            </div>

            <div className="rounded-lg bg-canvas border border-hairline p-2 space-y-1.5">
              <div className="flex items-center justify-between gap-2">
                <label htmlFor="ego-profile-select" className="text-ink-secondary font-medium shrink-0">{t("browser.ego.profileLabel")}</label>
                <select id="ego-profile-select" value={selectedProfileId} onChange={(e) => setSelectedProfileId(e.target.value)} disabled={profiles.length === 0}
                  className="flex-1 max-w-[220px] h-7 px-2 rounded-md bg-elevated border border-hairline text-[11px] text-ink-primary focus:outline-none focus:border-strong disabled:opacity-50">
                  {profiles.length === 0 ? (
                    <option value="">{t("browser.ego.profileDefaultFallback")}</option>
                  ) : (
                    profiles.map((profile) => (
                      <option key={profile.id} value={profile.id}>
                        {formatProfileOptionLabel(profile, (name) => t("browser.ego.profileDefault", { name }))}
                      </option>
                    ))
                  )}
                </select>
              </div>
              <p className="text-[10.5px] text-ink-muted leading-snug">{t("browser.ego.profileIsolationHint")}</p>
            </div>

            {activeConversationId && (
              <div className="rounded-lg bg-canvas border border-hairline p-2 space-y-1.5">
                <div className="flex items-center gap-1.5 text-ink-secondary font-medium">
                  <Globe className="h-3 w-3 text-accent-cool" />
                  <span>{t("browser.ego.sitePermissionsTitle", { count: sitePermissions.length })}</span>
                </div>
                {sitePermissions.length === 0 ? (
                  <p className="text-[10.5px] text-ink-muted">{t("browser.ego.sitePermissionsEmpty")}</p>
                ) : (
                  <div className="flex flex-wrap gap-1.5">
                    {sitePermissions.map((entry) => (
                      <span key={entry.origin} className="inline-flex items-center gap-1 rounded-md bg-elevated border border-hairline px-2 py-0.5 text-[10.5px] font-mono text-ink-primary">
                        <span className="truncate max-w-[180px]">{entry.origin}</span>
                        <button type="button" onClick={() => void handleRevokeSite(entry.origin)} title={t("browser.ego.revokeSite")}
                          className="text-ink-muted hover:text-accent-rose transition-colors font-sans">
                          {t("browser.ego.revokeSite")}
                        </button>
                      </span>
                    ))}
                  </div>
                )}
              </div>
            )}
          </div>
        )}
      </div>

      <div className="flex-1 min-h-0 overflow-y-auto p-3 space-y-3">
        {egoFailure && (
          <div className="rounded-xl bg-[var(--accent-warm-soft)] border border-accent-warm/35 p-3 space-y-2 text-[11.5px]">
            <div className="flex items-start justify-between gap-2">
              <div className="flex items-start gap-2">
                <AlertTriangle className="h-4 w-4 text-accent-warm shrink-0 mt-0.5" />
                <div className="space-y-1">
                  <div className="font-semibold text-ink-primary">{needsRuntimeSetup ? egoFailure.summary : t("browser.ego.installTitle")}</div>
                  <p className="text-ink-secondary leading-relaxed">{needsRuntimeSetup ? egoFailure.nextStep : t("browser.ego.installDescription")}</p>
                  {!needsRuntimeSetup && (
                    <>
                      <div className="font-mono text-[10.5px] text-ink-muted bg-canvas/80 rounded px-2 py-1 border border-hairline inline-block">
                        {t("browser.ego.installCommandHint")}
                      </div>
                      <p className="font-mono text-[10px] text-ink-muted break-all">{egoFailure.summary}</p>
                    </>
                  )}
                </div>
              </div>
              <Button variant="outline" size="xs" disabled={checkingEgo} onClick={() => void probeEgoProfiles()} className="shrink-0">
                <RefreshCw className={cn("h-3 w-3", checkingEgo && "animate-spin")} />
                {t(checkingEgo ? "browser.ego.installChecking" : "browser.ego.installRetry")}
              </Button>
            </div>
          </div>
        )}

        {actionError && (
          <div className="rounded-xl bg-[var(--accent-rose-soft)] border border-accent-rose/35 px-3 py-2 text-[11.5px] text-accent-rose flex items-center justify-between gap-2">
            <span className="truncate"><strong>{t("browser.ego.actionError")}:</strong> {actionError}</span>
            <button type="button" onClick={() => setActionError(null)} className="opacity-75 hover:opacity-100 shrink-0" aria-label="Dismiss">
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        )}

        {activeSpace?.notice && activeSpace.notice !== dismissedNotice && (
          <div className="rounded-xl bg-[var(--accent-cool-soft)] border border-accent-cool/30 px-3 py-2 text-[11px] text-ink-secondary flex items-start justify-between gap-2">
            <div className="space-y-0.5 min-w-0">
              <div className="font-medium text-ink-primary">{t("browser.ego.updateNoticeTitle")}</div>
              <p className="font-mono text-[10.5px] text-ink-secondary break-words">{activeSpace.notice}</p>
            </div>
            <button type="button" onClick={() => setDismissedNotice(activeSpace.notice ?? null)}
              className="opacity-70 hover:opacity-100 shrink-0 text-ink-muted" title={t("browser.ego.updateNoticeDismiss")} aria-label={t("browser.ego.updateNoticeDismiss")}>
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        )}

        {activeSpace?.status === "awaiting_approval" && (
          <div className="rounded-xl bg-[var(--accent-cool-soft)] border border-accent-cool/35 p-3 flex items-start gap-2 text-[11.5px]">
            <Hand className="h-4 w-4 text-accent-cool shrink-0 mt-0.5" />
            <div className="space-y-0.5">
              <div className="font-semibold text-ink-primary">{t("browser.ego.handOffTitle")}</div>
              <p className="text-ink-secondary leading-relaxed">{t("browser.ego.handOffDescription")}</p>
            </div>
          </div>
        )}

        {activeSpace ? (
          <>
            <div className="rounded-xl bg-canvas border border-hairline overflow-hidden">
              <div className="px-3 py-2 border-b border-hairline flex items-center justify-between gap-2 text-[11px]">
                <span className="text-ink-primary font-medium truncate">{activeSpace.title || activeSpace.spaceId}</span>
                <div className="flex items-center gap-1.5 shrink-0">
                  {liveScreenshot && (
                    <SegmentedControl size="xs" value={browserViewMode} onChange={setBrowserViewMode} options={[
                      { value: "screenshot", label: t("browser.viewLive"), icon: <Camera className="h-2.5 w-2.5" /> },
                      { value: "snapshot", label: t("browser.viewDom"), icon: <FileText className="h-2.5 w-2.5" /> },
                    ]} />
                  )}
                  <Badge variant={activeSpace.status === "awaiting_approval" ? "danger" : activeSpace.status === "busy" ? "warm" : "emerald"} className="uppercase text-[9.5px]">
                    {t(activeSpace.status === "awaiting_approval" ? "browser.status.awaiting_approval" : activeSpace.status === "busy" ? "browser.status.busy" : "browser.status.idle")}
                  </Badge>
                </div>
              </div>

              {liveScreenshot && browserViewMode === "screenshot" ? (
                <div className="bg-black flex items-center justify-center">
                  <img src={liveScreenshot.startsWith("data:") ? liveScreenshot : `data:image/png;base64,${liveScreenshot}`}
                    alt={activeSpace.title || t("browser.viewportAlt")} className="w-full max-h-[320px] object-contain" />
                </div>
              ) : (
                <div data-quote-owner={activeSpace.conversationId ?? undefined}
                  data-quote-origin={(activeExec?.semanticSnapshot || activeSpace.lastSnapshotSummary)
                    ? [activeExec?.title ?? activeSpace.title, activeExec?.url ?? activeSpace.url].filter(Boolean).join(" · ")
                    : undefined}
                  className="p-3.5 text-[12px] leading-relaxed font-mono text-ink-secondary whitespace-pre-wrap">
                  {activeExec ? activeExec.semanticSnapshot : (activeSpace.lastSnapshotSummary || t("browser.emptySnapshot"))}
                </div>
              )}
            </div>

            {activeExec && activeExec.stepLogs.length > 0 && (
              <div className="rounded-xl bg-canvas border border-hairline p-3 space-y-1.5">
                <div className="flex items-center justify-between text-[11px] text-ink-secondary">
                  <span className="inline-flex items-center gap-1.5 font-medium">
                    <Terminal className="h-3 w-3 text-accent-cool" />{t("browser.executionLog")}
                  </span>
                  {activeExec.cleanedUp && <Badge variant="emerald" className="text-[9.5px]">{t("browser.autoCleared")}</Badge>}
                </div>
                <div className="font-mono text-[11px] text-ink-muted space-y-0.5">
                  {activeExec.stepLogs.map((log, i) => <div key={i}>{log}</div>)}
                </div>
              </div>
            )}

            <div className="flex items-center justify-between px-1 pt-1 text-[11px] text-ink-muted">
              <span className="inline-flex items-center gap-1.5">
                <ShieldCheck className="h-3.5 w-3.5 text-accent-emerald shrink-0" />{t("browser.protectedNotice")}
              </span>
            </div>
          </>
        ) : (
          <div className="py-12 flex flex-col items-center gap-2 text-center text-[12.5px] text-ink-muted">
            <Loader2 className="h-4 w-4 animate-spin text-accent-cool" /><span>{t("browser.preparingSpace")}</span>
          </div>
        )}
      </div>
    </div>
  );
}
