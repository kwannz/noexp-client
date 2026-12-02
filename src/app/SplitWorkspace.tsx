import { WorkspacePanelHeader } from "@/app/WorkspacePanelHeader";
import { openTerminalAddress } from "@/app/terminalAddress";
import type { SplitPaneTab } from "@/core/layoutModel";
import { isTauriRuntime } from "@/core/transport";
import {
  useEffect,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
} from "react";
import {
  FileDiff,
  FolderOpen,
  Globe,
  Maximize2,
  Minimize2,
  RotateCcw,
  Monitor,
  Sparkles,
  Terminal,
  X,
} from "lucide-react";
import type {
  PermissionMode,
  AskDecision,
  AskRequest,
  BrowserAction,
  BrowserExecResult,
  BrowserSpaceState,
} from "@/core/bindings";
import type { ArtifactPreview } from "@/core/artifacts";
import type { RegionId } from "@/core/layoutModel";
import { useI18n } from "@/core/i18n";
import type { ResolvedTheme } from "@/core/theme";
import { cn } from "@/ui/utils";
import { Button, SegmentedControl, Tooltip, useReturnFocus } from "@/ui/primitives";
import {
  BrowserPane,
  EMPTY_BROWSER_DRAFT,
  type BrowserInputDraft,
  buildManualBrowserActions,
  normalizeBrowserUrlInput,
} from "@/features/browser/BrowserPane";
import { AskBanner } from "@/features/ask/AskBanner";
import { LiveStudioPane } from "@/features/preview/LiveStudioPane";
import { ReviewPane } from "@/features/review/ReviewPane";
import { FilesPane } from "@/features/files/FilesPane";
import { TerminalPane } from "@/features/terminal/TerminalPane";
import { ComputerPane } from "@/features/computer/ComputerPane";
import { WorkspaceDiffPanel } from "@/features/workspace/DiffCheckpointDrawer";
import { ToolSelectionQuote } from "@/app/ToolSelectionQuote";
import { useWorkspaceStore, useWorkspaceSnapshot } from "@/features/workspace/store";
import { initWorkspaceGit } from "@/app/workspaceGit";

export type SplitWorkspaceTab = SplitPaneTab;

export const FANOUT_LAUNCH_TAB: SplitWorkspaceTab = "review";

export {
  AskBanner,
  buildManualBrowserActions,
  normalizeBrowserUrlInput,
};

interface SplitWorkspaceProps {
  open: boolean;
  isOverlay: boolean;
  region?: RegionId;
  canSwap?: boolean;
  isDragging: boolean;
  onSwapPanels?: () => void;
  onResetLayout?: () => void;
  onHeaderPointerDown?: (e: ReactPointerEvent<HTMLElement>) => void;
  resolvedTheme: ResolvedTheme;
  tab: SplitWorkspaceTab;
  onTabChange: (tab: SplitWorkspaceTab) => void;
  onClose: () => void;
  /** Receives keyboard focus on close when the control that opened the workspace is gone. */
  focusFallback?: () => HTMLElement | null;
  onBrowserNotice: (message: string, kind: "info" | "error", meta?: { err?: unknown }) => void;
  // Managed Local Terminal & Review props
  activeConvId?: string | null;
  workspaceCwd?: string | null;
  workspaceBranch?: string | null;
  permissionMode?: PermissionMode;
  onOpenFolder: () => void;
  sideConversationId?: string | null;
  onFileReference?: (reference: string, owner: string) => void;
  onSendReviewAnnotations?: (formattedMessage: string) => void;
  onReviewWorkspaceMutated?: () => void;
  // ego lite Browser View props
  spaces: BrowserSpaceState[];
  spacesError: string | null;
  onRetrySpaces: () => Promise<void>;
  activeSpaceId: string | null;
  onSelectSpace: (spaceId: string) => void;
  onAllocateSpace: (profileId?: string | null) => Promise<BrowserSpaceState | null>;
  onReleaseSpace: (spaceId: string) => Promise<void>;
  onRunBrowserActions: (
    spaceId: string,
    actions: BrowserAction[],
    taskDoneCleanup: boolean,
  ) => Promise<BrowserExecResult>;
  onPickBrowserElement?: (spaceId: string) => Promise<void>;
  lastExecResult: BrowserExecResult | null;
  // Artifact Live Studio props
  artifact: ArtifactPreview | null;
  artifacts?: ArtifactPreview[];
  onSelectArtifact?: (artifact: ArtifactPreview) => void;
  onAskFixError?: (errorSummary: string) => void;
  localPreviewUrl?: string | null;
  /** Shows a local web server printed in `owner`'s terminal in that task's preview. */
  onOpenLocalPreview: (owner: string, url: string) => void;
  onCloseLocalPreview?: () => void;
  // Approvals
  pendingApprovals: AskRequest[];
  onResolveApproval: (
    requestId: string,
    approved: boolean,
    decision?: AskDecision,
  ) => Promise<boolean>;
  // R15 Prompt Fanout candidate comparison switcher bar mounted at top of workspace/review pane
  fanoutBar?: ReactNode;
  /** The SSH host the active conversation works on; Files and Terminal use it instead of the local folder. */
  remote?: { profileId: string; label: string; dir: string | null; ready: boolean } | null;
}

export function SplitWorkspace({
  open,
  isOverlay,
  region = "b",
  canSwap = false,
  isDragging,
  onSwapPanels,
  onResetLayout,
  onHeaderPointerDown,
  resolvedTheme,
  tab,
  onTabChange,
  onClose,
  focusFallback,
  onBrowserNotice,
  activeConvId = null,
  workspaceCwd = null,
  workspaceBranch = null,
  permissionMode = "collaborate",
  onOpenFolder,
  sideConversationId,
  onFileReference,
  onSendReviewAnnotations,
  onReviewWorkspaceMutated,
  spaces,
  spacesError,
  onRetrySpaces,
  activeSpaceId,
  onSelectSpace,
  onAllocateSpace,
  onReleaseSpace,
  onRunBrowserActions,
  onPickBrowserElement,
  lastExecResult,
  artifact,
  artifacts = [],
  onSelectArtifact,
  onAskFixError,
  localPreviewUrl = null,
  onOpenLocalPreview,
  onCloseLocalPreview,
  pendingApprovals,
  onResolveApproval,
  fanoutBar,
  remote = null,
}: SplitWorkspaceProps) {
  const { t } = useI18n();
  const desktopAvailable = isTauriRuntime();
  const { status: workspaceStatus } = useWorkspaceSnapshot(activeConvId);
  const dirtyCount = workspaceStatus?.dirtyCount ?? 0;
  const [isMaximized, setIsMaximized] = useState(false);
  const [errorCount, setErrorCount] = useState(0);
  const containerRef = useRef<HTMLDivElement>(null);
  const [measuredWidth, setMeasuredWidth] = useState<number>(520);
  const splitContainerRef = useRef<HTMLElement | null>(null);
  const diffTabRef = useRef<HTMLDivElement | null>(null);
  const terminalTabRef = useRef<HTMLDivElement | null>(null);
  const desktopTabRef = useRef<HTMLDivElement | null>(null);
  const activeConvIdRef = useRef(activeConvId);
  activeConvIdRef.current = activeConvId;
  const openingTerminalAddress = useRef(new Set<string>());
  useReturnFocus(open, containerRef, focusFallback);
  // The browser pane remounts per task; each task's typed address and selector live here.
  const [browserDrafts, setBrowserDrafts] = useState<Record<string, BrowserInputDraft>>({});

  const changeTab = (next: SplitWorkspaceTab) => {
    onTabChange(next);
    // An empty list only means "no session yet" when it was read; after a failed read the
    // sessions may exist, so the pane shows the error and its retry instead of opening another.
    if (next === "browser" && spaces.length === 0 && spacesError === null) void onAllocateSpace();
  };

  // The workbench owns link navigation: a terminal address opens in its own task's preview (local
  // web servers) or browser space (everything else).
  const handleOpenTerminalAddress = (owner: string, url: string) => {
    void openTerminalAddress(openingTerminalAddress.current, owner, url, {
      activeOwner: () => activeConvIdRef.current,
      spaces,
      activeSpaceId,
      openPreview: (previewUrl) => {
        onOpenLocalPreview(owner, previewUrl);
        onTabChange("preview");
      },
      showBrowser: () => onTabChange("browser"),
      allocateSpace: () => onAllocateSpace(),
      selectSpace: onSelectSpace,
      runActions: onRunBrowserActions,
      notify: (message, kind, err) => onBrowserNotice(message, kind, { err }),
      busyMessage: t("terminal.browserBusy"),
    });
  };

  useEffect(() => {
    const root = splitContainerRef.current as (HTMLElement & { inert?: boolean }) | null;
    if (root) root.inert = !open;
    const setInert = (el: HTMLDivElement | null, hidden: boolean) => {
      if (el) (el as HTMLDivElement & { inert?: boolean }).inert = hidden;
    };
    setInert(diffTabRef.current, !open || tab !== "diff");
    setInert(terminalTabRef.current, !open || tab !== "terminal");
    setInert(desktopTabRef.current, !open || tab !== "desktop");
  }, [open, tab, isOverlay]);

  useEffect(() => {
    const el = containerRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver((entries) => {
      const w = entries[0]?.contentRect.width;
      if (typeof w === "number" && w > 0) {
        setMeasuredWidth(Math.round(w));
      }
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [isOverlay]);

  useEffect(() => {
    if (isDragging && isMaximized) {
      setIsMaximized(false);
    }
  }, [isDragging, isMaximized]);



  const panelBody = (
    <div
      ref={containerRef}
      data-workbench=""
      className={cn(
        "w-full h-full flex flex-col bg-surface border-hairline",
        !isOverlay && (region === "a" ? "border-r" : "border-l"),
      )}
    >
      <WorkspacePanelHeader
        canSwap={canSwap}
        onSwap={onSwapPanels}
        onPointerDown={onHeaderPointerDown}
        swapTestId="workspace-swap-btn"
        actions={<>
          {canSwap && onResetLayout && (
            <Tooltip label={t("layout.resetLayout")} align="end">
              <Button
                variant="ghost"
                size="icon"
                onClick={onResetLayout}
                aria-label={t("layout.resetLayout")}
              >
                <RotateCcw className="h-3.5 w-3.5" />
              </Button>
            </Tooltip>
          )}
          {!isOverlay && (
            <Tooltip
              label={
                isMaximized ? t("split.restoreWidth") : t("split.expandStudio")
              }
              align="end"
            >
              <Button
                variant="ghost"
                size="icon"
                onClick={() => setIsMaximized((m) => !m)}
                aria-label={
                  isMaximized
                    ? t("split.restoreWidthAria")
                    : t("split.maximizeAria")
                }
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
            aria-label={t("split.closeAria")}
          >
            <X className="h-4 w-4" />
          </Button>
        </>}
      >
        <SegmentedControl
          size="xs"
          className="workspace-tool-tabs"
          value={tab}
          onChange={changeTab}
          options={[
            { value: "files", label: t("files.tab"), icon: <FolderOpen className="h-3.5 w-3.5" /> },
            {
              value: "diff" as const,
              label: t("nav.diffTab"),
              icon: <FileDiff className="h-3.5 w-3.5 shrink-0 text-ink-muted" strokeWidth={1.5} />,
              dotColor: dirtyCount > 0 ? "bg-accent-warm" : undefined,
            },
            {
              value: "preview" as const,
              label: t("studio.title"),
              icon: <Sparkles className="h-3.5 w-3.5 shrink-0 text-ink-muted" strokeWidth={1.5} />,
              dotColor:
                errorCount > 0
                  ? "bg-accent-rose"
                  : artifact
                    ? "bg-accent-emerald"
                    : undefined,
            },
            {
              value: "browser" as const,
              label:
                spaces.length > 0
                  ? t("browser.tabLabel", { count: spaces.length })
                  : "ego lite",
              icon: <Globe className="h-3.5 w-3.5 shrink-0 text-ink-muted" strokeWidth={1.5} />,
              dotColor: spaces.length > 0 ? "bg-accent-cool" : undefined,
            },
            {
              value: "terminal" as const,
              label: t("nav.terminalShort"),
              icon: <Terminal className="h-3.5 w-3.5" />,
            },
            ...(desktopAvailable ? [{
              value: "desktop" as const,
              label: t("computer.tabTitle"),
              icon: <Monitor className="h-3.5 w-3.5" />,
            }] : []),
            {
              value: "review",
              label: t("review.tabTitle"),
              icon: <FileDiff className="h-3.5 w-3.5 text-accent-cool" />,
            },
          ]}
        />
      </WorkspacePanelHeader>

      {/*
       * CRITICAL: Keep BOTH Browser and Live Studio panes mounted in a relative stack
       * so switching tabs, swapping sides, or toggling theme NEVER destroys WebGL contexts.
       */}
      <div className="relative flex-1 min-h-0 overflow-hidden">
        <div aria-hidden={tab !== "files"} {...(!open || tab !== "files" ? { inert: "" } : {})}
          className={cn("absolute inset-0 transition-opacity duration-base", tab === "files" ? "opacity-100 pointer-events-auto z-10 visible" : "opacity-0 pointer-events-none z-0 invisible")}>
          <FilesPane key={JSON.stringify([activeConvId, workspaceCwd, remote?.profileId])} remote={remote} conversationId={activeConvId} cwd={workspaceCwd} isGitRepo={workspaceStatus?.isGitRepo ?? false}
            permissionMode={permissionMode} visible={open && tab === "files"} onOpenFolder={onOpenFolder}
            sideConversationId={sideConversationId} onReference={onFileReference} onInitGit={initWorkspaceGit} onWorkspaceChanged={() => {
              if (activeConvId) void useWorkspaceStore.getState().refreshStatus(activeConvId);
              onReviewWorkspaceMutated?.();
            }} />
        </div>
        <div
          ref={diffTabRef}
          aria-hidden={tab !== "diff"}
          {...(!open || tab !== "diff" ? { inert: "" } : {})}
          className={cn(
            "absolute inset-0 transition-opacity duration-base",
            tab === "diff"
              ? "opacity-100 pointer-events-auto z-10 visible"
              : "opacity-0 pointer-events-none z-0 invisible",
          )}
        >
          <WorkspaceDiffPanel
            conversationId={activeConvId}
            active={open && tab === "diff"}
            mode="split"
            onQuote={activeConvId && onFileReference ? (quote) => onFileReference(quote, activeConvId) : undefined}
          />
        </div>

        <BrowserPane
          key={activeConvId ?? ""}
          visible={open && tab === "browser"}
          draft={browserDrafts[activeConvId ?? ""] ?? EMPTY_BROWSER_DRAFT}
          onDraftChange={(draft) => setBrowserDrafts((drafts) => ({ ...drafts, [activeConvId ?? ""]: draft }))}
          spaces={spaces}
          spacesError={spacesError}
          onRetrySpaces={onRetrySpaces}
          activeSpaceId={activeSpaceId}
          onSelectSpace={onSelectSpace}
          onAllocateSpace={async (profileId) => { await onAllocateSpace(profileId); }}
          onReleaseSpace={onReleaseSpace}
          onRunBrowserActions={onRunBrowserActions}
          onPickElement={onPickBrowserElement}
          lastExecResult={lastExecResult}
        />

        <LiveStudioPane
          open={open}
          visible={open && tab === "preview"}
          widthPx={measuredWidth}
          isDragging={isDragging}
          isMaximized={isMaximized}
          resolvedTheme={resolvedTheme}
          artifact={artifact}
          artifacts={artifacts}
          onSelectArtifact={onSelectArtifact}
          onAskFixError={onAskFixError}
          onErrorCountChange={setErrorCount}
          localPreviewUrl={localPreviewUrl}
          onCloseLocalPreview={onCloseLocalPreview}
        />

        <div
          ref={terminalTabRef}
          aria-hidden={tab !== "terminal"}
          {...(!open || tab !== "terminal" ? { inert: "" } : {})}
          className={cn(
            "absolute inset-0 transition-opacity duration-base",
            tab === "terminal"
              ? "opacity-100 pointer-events-auto z-10 visible"
              : "opacity-0 pointer-events-none z-0 invisible",
          )}
        >
          <TerminalPane
            onOpenAddress={handleOpenTerminalAddress}
            conversationId={activeConvId}
            cwd={workspaceCwd}
            branch={workspaceBranch}
            remote={remote}
          />
        </div>

        <div
          aria-hidden={tab !== "review"}
          data-split-tab="review"
          {...(!open || tab !== "review" ? { inert: "" } : {})}
          className={cn(
            "absolute inset-0 flex flex-col min-h-0 transition-opacity duration-base",
            tab === "review"
              ? "opacity-100 pointer-events-auto z-10 visible"
              : "opacity-0 pointer-events-none z-0 invisible",
          )}
        >
          {fanoutBar && (
            <div
              data-fanout-bar-slot=""
              className="shrink-0 max-h-[55%] overflow-y-auto border-b border-hairline p-2 empty:hidden"
            >
              {fanoutBar}
            </div>
          )}
          <div className="flex-1 min-h-0">
            <ReviewPane
              visible={open && tab === "review"}
              conversationId={activeConvId}
              workspaceCwd={workspaceCwd}
              onSendAnnotations={(msg) => onSendReviewAnnotations?.(msg)}
              onWorkspaceMutated={onReviewWorkspaceMutated}
              onInitGit={initWorkspaceGit}
            />
          </div>
        </div>
        {desktopAvailable && (
          <div
            ref={desktopTabRef}
            aria-hidden={tab !== "desktop"}
            {...(!open || tab !== "desktop" ? { inert: "" } : {})}
            className={cn(
              "absolute inset-0 transition-opacity duration-base",
              tab === "desktop"
                ? "opacity-100 pointer-events-auto z-10 visible"
                : "opacity-0 pointer-events-none z-0 invisible",
            )}
          >
            <ComputerPane visible={open && tab === "desktop"} />
          </div>
        )}
      </div>

      {open && activeConvId && onFileReference && (tab === "terminal" || tab === "browser") && (
        <ToolSelectionQuote key={activeConvId + tab} owner={activeConvId}
          onQuote={(quote) => onFileReference(quote, activeConvId)} />
      )}
      <AskBanner
        approvals={pendingApprovals}
        onResolve={onResolveApproval}
      />
    </div>
  );

  if (isOverlay) {
    return (
      <section
        aria-label={t("layout.workspacePaneTitle")}
        style={{ contain: "layout style" }}
        className="w-full h-full flex flex-col min-w-0"
      >
        {panelBody}
      </section>
    );
  }

  return (
    <aside
      ref={splitContainerRef}
      aria-hidden={!open}
      style={{ contain: "layout style" }}
      {...(!open ? { inert: "" } : {})}
      className={cn(
        "relative w-full h-full min-w-0 overflow-hidden",
        isMaximized && "fixed inset-x-0 top-[52px] bottom-0 z-40 shadow-popover",
      )}
    >
      <div
        style={{ contain: "layout style" }}
        className={cn(
          "w-full h-full will-change-transform",
          isDragging
            ? "transition-none"
            : "transition-[transform,opacity] duration-panel ease-spring",
          open
            ? "translate-x-0 opacity-100 pointer-events-auto"
            : region === "a"
              ? "-translate-x-full opacity-0 pointer-events-none"
              : "translate-x-full opacity-0 pointer-events-none",
        )}
      >
        {panelBody}
      </div>
    </aside>
  );
}
