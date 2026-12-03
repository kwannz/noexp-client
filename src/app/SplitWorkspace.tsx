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
import { Maximize2, Minimize2, RotateCcw, X } from "lucide-react";
import type {
  PermissionMode,
  BrowserAction,
  BrowserExecResult,
  BrowserSpaceState,
} from "@/core/bindings";
import type { ArtifactPreview } from "@/core/artifacts";
import type { RegionId } from "@/core/layoutModel";
import { useI18n } from "@/core/i18n";
import type { ResolvedTheme } from "@/core/theme";
import type { ShowToast } from "@/core/errors";
import { cn } from "@/ui/utils";
import { Button, SegmentedControl, Tooltip, useReturnFocus } from "@/ui/primitives";
import {
  BrowserPane,
  EMPTY_BROWSER_DRAFT,
  type BrowserInputDraft,
  buildManualBrowserActions,
  normalizeBrowserUrlInput,
} from "@/features/browser/BrowserPane";
import { LiveStudioPane } from "@/features/preview/LiveStudioPane";
import { ReviewPane } from "@/features/review/ReviewPane";
import { FilesPane } from "@/features/files/FilesPane";
import { useFilesStore } from "@/features/files/store";
import { TerminalPane } from "@/features/terminal/TerminalPane";
import { ComputerPane } from "@/features/computer/ComputerPane";
import { WorkspaceHooksSection } from "@/features/workspace/WorkspaceHooksSection";
import { toolAreaTabs } from "@/app/toolRegistry";
import { ToolSelectionQuote } from "@/app/ToolSelectionQuote";
import { useWorkspaceStore, useWorkspaceSnapshot } from "@/features/workspace/store";
import { initWorkspaceGit } from "@/app/workspaceGit";

export type SplitWorkspaceTab = SplitPaneTab;

export const FANOUT_LAUNCH_TAB: SplitWorkspaceTab = "review";

export {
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
  onBrowserNotice: ShowToast;
  // Managed Local Terminal & Review props
  activeConvId?: string | null;
  workspaceCwd?: string | null;
  workspaceBranch?: string | null;
  permissionMode?: PermissionMode;
  onOpenFolder: () => void;
  sideConversationId?: string | null;
  onFileReference?: (reference: string, owner: string) => void;
  /** CREAO-07: attaches a bound-folder file to the owner's draft; resolves with why it was not. */
  onFileAttach?: (relPath: string, owner: string) => Promise<string[]>;
  onSendReviewAnnotations?: (formattedMessage: string) => void;
  onReviewWorkspaceMutated?: () => void;
  // ego lite Browser View props
  spaces: BrowserSpaceState[];
  /** The raw failure of the last browser-session read; null when it succeeded. */
  spacesError: unknown;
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
  /** Conversations whose video studio is kept mounted (CREAO-08). */
  videoConversations?: string[];
  onSelectArtifact?: (artifact: ArtifactPreview) => void;
  onAskFixError?: (errorSummary: string) => void;
  onAppendToDraft?: (instructions: string) => void;
  localPreviewUrl?: string | null;
  /** Shows a local web server printed in `owner`'s terminal in that task's preview. */
  onOpenLocalPreview: (owner: string, url: string) => void;
  onCloseLocalPreview?: () => void;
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
  onFileAttach,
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
  videoConversations = [],
  onSelectArtifact,
  onAskFixError,
  onAppendToDraft,
  localPreviewUrl = null,
  onOpenLocalPreview,
  onCloseLocalPreview,
  fanoutBar,
  remote = null,
}: SplitWorkspaceProps) {
  const { t } = useI18n();
  const desktopAvailable = isTauriRuntime();
  const { status: workspaceStatus, hooks: workspaceHooks } = useWorkspaceSnapshot(activeConvId);
  const dirtyCount = workspaceStatus?.dirtyCount ?? 0;
  const hooksPendingApproval = workspaceHooks.some(
    (hook) => !hook.trusted && !hook.approved && Boolean(hook.configSha256),
  );
  const [isMaximized, setIsMaximized] = useState(false);
  const [maximizedTop, setMaximizedTop] = useState(0);
  const [errorCount, setErrorCount] = useState(0);
  const containerRef = useRef<HTMLDivElement>(null);
  const [measuredWidth, setMeasuredWidth] = useState<number>(520);
  const splitContainerRef = useRef<HTMLElement | null>(null);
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
      notify: onBrowserNotice,
      busyMessage: t("terminal.browserBusy"),
    });
  };

  const handleOpenFileFromReview = (relPath: string) => {
    if (!activeConvId) return;
    const fileScope = remote?.profileId
      ? {
          key: JSON.stringify([activeConvId, "ssh", remote.profileId, remote.dir ?? null]),
          conversationId: activeConvId,
          remoteProfileId: remote.profileId,
        }
      : {
          key: JSON.stringify([activeConvId, workspaceCwd]),
          conversationId: activeConvId,
          committed: false,
        };
    void useFilesStore.getState().openFile(fileScope, relPath);
    changeTab("files");
  };

  const measureMaximizedTop = () => {
    const host =
      splitContainerRef.current?.closest<HTMLElement>('[data-workspace-region="dock"]') ??
      splitContainerRef.current?.parentElement;
    if (host) {
      setMaximizedTop(Math.max(0, Math.round(host.getBoundingClientRect().top)));
    }
  };

  useEffect(() => {
    const root = splitContainerRef.current as (HTMLElement & { inert?: boolean }) | null;
    if (root) root.inert = !open;
    const setInert = (el: HTMLDivElement | null, hidden: boolean) => {
      if (el) (el as HTMLDivElement & { inert?: boolean }).inert = hidden;
    };
    setInert(terminalTabRef.current, !open || tab !== "terminal");
    setInert(desktopTabRef.current, !open || tab !== "desktop");
  }, [open, tab, isOverlay]);

  useEffect(() => {
    if (!open || tab !== "review" || !activeConvId || !workspaceCwd) return;
    void useWorkspaceStore.getState().refreshHooks(activeConvId);
  }, [open, tab, activeConvId, workspaceCwd]);

  useEffect(() => {
    if (!isMaximized) return;
    measureMaximizedTop();
    window.addEventListener("resize", measureMaximizedTop);
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(measureMaximizedTop) : null;
    if (ro && typeof document !== "undefined" && document.body) ro.observe(document.body);
    return () => {
      window.removeEventListener("resize", measureMaximizedTop);
      ro?.disconnect();
    };
  }, [isMaximized]);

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



  // Live state shown on a tool's tab; the tabs themselves come from the tool registry.
  const tabMarks: Partial<Record<SplitWorkspaceTab, { label?: string; dotColor?: string }>> = {
    review: { dotColor: dirtyCount > 0 ? "bg-accent-warm" : undefined },
    preview: { dotColor: errorCount > 0 ? "bg-accent-rose" : artifact ? "bg-accent-emerald" : undefined },
    browser: spaces.length > 0
      ? { label: t("browser.tabLabel", { count: spaces.length }), dotColor: "bg-accent-cool" }
      : undefined,
  };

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
                onClick={() => {
                  if (!isMaximized) measureMaximizedTop();
                  setIsMaximized((m) => !m);
                }}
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
          options={toolAreaTabs(desktopAvailable).map((tool) => {
            const Icon = tool.icon;
            const mark = tabMarks[tool.id];
            return {
              value: tool.id,
              label: mark?.label ?? t(tool.labelKey),
              icon: <Icon className="h-3.5 w-3.5 shrink-0 text-ink-muted" strokeWidth={1.5} />,
              dotColor: mark?.dotColor,
            };
          })}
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
            sideConversationId={sideConversationId} onReference={onFileReference}
            onAttach={activeConvId && onFileAttach ? (relPath) => onFileAttach(relPath, activeConvId) : undefined} onInitGit={initWorkspaceGit} onWorkspaceChanged={() => {
              if (activeConvId) void useWorkspaceStore.getState().refreshStatus(activeConvId);
              onReviewWorkspaceMutated?.();
            }} />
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
          videoConversations={videoConversations}
          onSelectArtifact={onSelectArtifact}
          onAskFixError={onAskFixError}
          onAppendToDraft={onAppendToDraft}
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
              workspaceBranch={workspaceBranch ?? workspaceStatus?.branch ?? null}
              worktreePath={workspaceStatus?.worktreePath ?? null}
              onSendAnnotations={(msg) => onSendReviewAnnotations?.(msg)}
              onWorkspaceMutated={() => {
                if (activeConvId) void useWorkspaceStore.getState().refreshStatus(activeConvId);
                onReviewWorkspaceMutated?.();
              }}
              onInitGit={initWorkspaceGit}
              onQuoteDiffLine={activeConvId && onFileReference ? (quote) => onFileReference(quote, activeConvId) : undefined}
              onOpenFileInPane={activeConvId && workspaceCwd ? handleOpenFileFromReview : undefined}
              hooksCount={workspaceHooks.length}
              hooksPendingApproval={hooksPendingApproval}
              hooksSlot={
                activeConvId && workspaceCwd ? (
                  <WorkspaceHooksSection
                    conversationId={activeConvId}
                    onApproved={() => {
                      if (activeConvId) void useWorkspaceStore.getState().refreshStatus(activeConvId);
                      onReviewWorkspaceMutated?.();
                    }}
                  />
                ) : null
              }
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
      style={isMaximized ? { contain: "layout style", top: `${maximizedTop}px` } : { contain: "layout style" }}
      {...(!open ? { inert: "" } : {})}
      className={cn(
        "relative w-full h-full min-w-0 overflow-hidden",
        isMaximized && "fixed inset-x-0 bottom-0 z-40 shadow-popover",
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
