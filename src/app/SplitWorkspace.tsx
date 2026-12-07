/**
 * 职责：右侧工作区多页签容器（Files / Studio / Browser / Terminal / Desktop / Review），在相对定位栈中保活各面板实例。
 * 边界与依赖：位于 `src/app/` 组装层，编排 `files`/`preview`/`browser`/`terminal`/`computer`/`review`/`ask` 视图与 `./toolRegistry`。
 * 核心不变量/约束：Browser 与 Live Studio 切换页签、互换左右侧或切换主题时永不卸载以保活 WebGL 上下文；隐藏页签强制附加 `inert` 与 `aria-hidden`。
 */
import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type ReactNode } from "react";
import { Maximize2, Minimize2, RotateCcw, X } from "lucide-react";
import type { ArtifactPreview } from "@/core/artifacts";
import type { BrowserAction, BrowserExecResult, BrowserSpaceState, PermissionMode } from "@/core/bindings";
import type { ShowToast } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import type { RegionId, SplitPaneTab } from "@/core/layoutModel";
import type { ResolvedTheme } from "@/core/theme";
import { isTauriRuntime } from "@/core/transport";
import { Button, SegmentedControl, Tooltip, useReturnFocus } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import {
  BrowserPane, buildManualBrowserActions, EMPTY_BROWSER_DRAFT,
  normalizeBrowserUrlInput, type BrowserInputDraft,
} from "@/features/browser/BrowserPane";
import { ComputerPane } from "@/features/computer/ComputerPane";
import { useFilesStore } from "@/features/files/store";
import { FilesPane } from "@/features/files/FilesPane";
import { LiveStudioPane } from "@/features/preview/LiveStudioPane";
import { ReviewPane } from "@/features/review/ReviewPane";
import { TerminalPane } from "@/features/terminal/TerminalPane";
import { useWorkspaceSnapshot, useWorkspaceStore } from "@/features/workspace/store";
import { openTerminalAddress } from "@/app/terminalAddress";
import { toolAreaTabs } from "@/app/toolRegistry";
import { ToolSelectionQuote } from "@/app/ToolSelectionQuote";
import { initWorkspaceGit } from "@/app/workspaceGit";
import { WorkspacePanelHeader } from "@/app/WorkspacePanelHeader";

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
  focusFallback?: () => HTMLElement | null;
  onBrowserNotice: ShowToast;
  activeConvId?: string | null;
  workspaceCwd?: string | null;
  workspaceBranch?: string | null;
  permissionMode?: PermissionMode;
  onOpenFolder: () => void;
  sideConversationId?: string | null;
  onFileReference?: (reference: string, owner: string) => void;
  onFileAttach?: (relPath: string, owner: string) => Promise<string[]>;
  onSendReviewAnnotations?: (formattedMessage: string) => void;
  onReviewWorkspaceMutated?: () => void;
  spaces: BrowserSpaceState[];
  spacesError: unknown;
  onRetrySpaces: () => Promise<void>;
  activeSpaceId: string | null;
  onSelectSpace: (spaceId: string) => void;
  onAllocateSpace: (profileId?: string | null) => Promise<BrowserSpaceState | null>;
  onReleaseSpace: (spaceId: string) => Promise<void>;
  onRunBrowserActions: (spaceId: string, actions: BrowserAction[], taskDoneCleanup: boolean) => Promise<BrowserExecResult>;
  onPickBrowserElement?: (spaceId: string) => Promise<void>;
  lastExecResult: BrowserExecResult | null;
  artifact: ArtifactPreview | null;
  artifacts?: ArtifactPreview[];
  videoConversations?: string[];
  onSelectArtifact?: (artifact: ArtifactPreview) => void;
  onAskFixError?: (errorSummary: string) => void;
  onAppendToDraft?: (instructions: string) => void;
  localPreviewUrl?: string | null;
  onOpenLocalPreview: (owner: string, url: string) => void;
  onCloseLocalPreview?: () => void;
  // R15 Prompt Fanout candidate comparison switcher bar mounted at top of workspace/review pane
  fanoutBar?: ReactNode;
  remote?: { profileId: string; label: string; dir: string | null; ready: boolean } | null;
}

function TabLayer({ active, open, dataTab, className, children }: {
  active: boolean; open: boolean; dataTab?: string; className?: string; children: ReactNode;
}) {
  return (
    <div aria-hidden={!active} data-split-tab={dataTab} {...(!open || !active ? { inert: "" } : {})}
      className={cn("absolute inset-0 transition-opacity duration-base",
        active ? "opacity-100 pointer-events-auto z-10 visible" : "opacity-0 pointer-events-none z-0 invisible", className)}>
      {children}
    </div>
  );
}

export function SplitWorkspace({
  open, isOverlay, region = "b", canSwap = false, isDragging, onSwapPanels, onResetLayout, onHeaderPointerDown,
  resolvedTheme, tab, onTabChange, onClose, focusFallback, onBrowserNotice, activeConvId = null, workspaceCwd = null,
  workspaceBranch = null, permissionMode = "collaborate", onOpenFolder, sideConversationId, onFileReference, onFileAttach,
  onSendReviewAnnotations, onReviewWorkspaceMutated, spaces, spacesError, onRetrySpaces, activeSpaceId, onSelectSpace,
  onAllocateSpace, onReleaseSpace, onRunBrowserActions, onPickBrowserElement, lastExecResult, artifact, artifacts = [],
  videoConversations = [], onSelectArtifact, onAskFixError, onAppendToDraft, localPreviewUrl = null, onOpenLocalPreview,
  onCloseLocalPreview, fanoutBar, remote = null,
}: SplitWorkspaceProps) {
  const { t } = useI18n();
  const desktopAvailable = isTauriRuntime();
  const { status: workspaceStatus } = useWorkspaceSnapshot(activeConvId);
  const dirtyCount = workspaceStatus?.dirtyCount ?? 0;
  const [isMaximized, setIsMaximized] = useState(false);
  const [maximizedTop, setMaximizedTop] = useState(0);
  const [errorCount, setErrorCount] = useState(0);
  const containerRef = useRef<HTMLDivElement>(null);
  const [measuredWidth, setMeasuredWidth] = useState<number>(520);
  const splitContainerRef = useRef<HTMLElement>(null);
  const activeConvIdRef = useRef(activeConvId);
  activeConvIdRef.current = activeConvId;
  const openingTerminalAddress = useRef(new Set<string>());
  useReturnFocus(open, containerRef, focusFallback);
  const [browserDrafts, setBrowserDrafts] = useState<Record<string, BrowserInputDraft>>({});

  const changeTab = (next: SplitWorkspaceTab) => {
    onTabChange(next);
    if (next === "browser" && spaces.length === 0 && spacesError === null) void onAllocateSpace();
  };

  const handleOpenTerminalAddress = (owner: string, url: string) => {
    void openTerminalAddress(openingTerminalAddress.current, owner, url, {
      activeOwner: () => activeConvIdRef.current, spaces, activeSpaceId,
      openPreview: (previewUrl) => { onOpenLocalPreview(owner, previewUrl); onTabChange("preview"); },
      showBrowser: () => onTabChange("browser"),
      allocateSpace: () => onAllocateSpace(),
      selectSpace: onSelectSpace,
      runActions: onRunBrowserActions,
      notify: onBrowserNotice,
      busyMessage: t("terminal.browserBusy"),
    });
  };

  useEffect(() => { if (splitContainerRef.current) splitContainerRef.current.inert = !open; }, [open, isOverlay]);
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
      if (typeof w === "number" && w > 0) setMeasuredWidth(Math.round(w));
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [isOverlay]);

  useEffect(() => { if (isDragging && isMaximized) setIsMaximized(false); }, [isDragging, isMaximized]);
  useEffect(() => { if (!open && isMaximized) setIsMaximized(false); }, [open, isMaximized]);
  useEffect(() => {
    if (!open || !isMaximized) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        setIsMaximized(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, isMaximized]);

  const tabMarks: Partial<Record<SplitWorkspaceTab, { label?: string; dotColor?: string }>> = {
    review: { dotColor: dirtyCount > 0 ? "bg-accent-warm" : undefined },
    preview: { dotColor: errorCount > 0 ? "bg-accent-rose" : artifact ? "bg-accent-emerald" : undefined },
    browser: spaces.length > 0 ? { label: t("browser.tabLabel", { count: spaces.length }), dotColor: "bg-accent-cool" } : undefined,
  };

  const panelBody = (
    <div ref={containerRef} data-workbench=""
      className={cn("w-full h-full flex flex-col bg-surface border-hairline", !isOverlay && (region === "a" ? "border-r" : "border-l"))}>
      <WorkspacePanelHeader canSwap={canSwap} onSwap={onSwapPanels ? () => { setIsMaximized(false); onSwapPanels(); } : undefined} onPointerDown={onHeaderPointerDown} swapTestId="workspace-swap-btn"
        actions={
          <>
            {canSwap && onResetLayout && (
              <Tooltip label={t("layout.resetLayout")} align="end">
                <Button variant="ghost" size="icon" onClick={() => { setIsMaximized(false); onResetLayout(); }} aria-label={t("layout.resetLayout")}><RotateCcw className="h-3.5 w-3.5" /></Button>
              </Tooltip>
            )}
            {!isOverlay && (
              <Tooltip label={t(isMaximized ? "split.restoreWidth" : "split.expandStudio")} align="end">
                <Button variant="ghost" size="icon" onClick={() => { if (!isMaximized) measureMaximizedTop(); setIsMaximized((m) => !m); }} aria-label={t(isMaximized ? "split.restoreWidthAria" : "split.maximizeAria")}>
                  {isMaximized ? <Minimize2 className="h-3.5 w-3.5" /> : <Maximize2 className="h-3.5 w-3.5" />}
                </Button>
              </Tooltip>
            )}
            <Button variant="ghost" size="icon" onClick={() => { setIsMaximized(false); onClose(); }} aria-label={t("split.closeAria")}>
              <X className="h-4 w-4" />
            </Button>
          </>
        }>
        <SegmentedControl size="xs" className="workspace-tool-tabs" value={tab} onChange={changeTab}
          options={toolAreaTabs(desktopAvailable).map((tool) => {
            const Icon = tool.icon;
            const mark = tabMarks[tool.id];
            return {
              value: tool.id, label: mark?.label ?? t(tool.labelKey),
              icon: <Icon className="h-3.5 w-3.5 shrink-0 text-ink-muted" strokeWidth={1.5} />,
              dotColor: mark?.dotColor,
            };
          })} />
      </WorkspacePanelHeader>

      <div className="relative flex-1 min-h-0 overflow-hidden">
        <TabLayer active={tab === "files"} open={open}>
          <FilesPane key={JSON.stringify([activeConvId, workspaceCwd, remote?.profileId])} remote={remote}
            conversationId={activeConvId} cwd={workspaceCwd} isGitRepo={workspaceStatus?.isGitRepo ?? false}
            permissionMode={permissionMode} visible={open && tab === "files"} onOpenFolder={onOpenFolder}
            sideConversationId={sideConversationId} onReference={onFileReference}
            onAttach={activeConvId && onFileAttach ? (relPath) => onFileAttach(relPath, activeConvId) : undefined}
            onInitGit={initWorkspaceGit}
            onWorkspaceChanged={() => {
              if (activeConvId) void useWorkspaceStore.getState().refreshStatus(activeConvId);
              onReviewWorkspaceMutated?.();
            }} />
        </TabLayer>

        <BrowserPane key={activeConvId ?? ""} visible={open && tab === "browser"}
          draft={browserDrafts[activeConvId ?? ""] ?? EMPTY_BROWSER_DRAFT}
          onDraftChange={(draft) => setBrowserDrafts((drafts) => ({ ...drafts, [activeConvId ?? ""]: draft }))}
          spaces={spaces} spacesError={spacesError} onRetrySpaces={onRetrySpaces}
          activeSpaceId={activeSpaceId} onSelectSpace={onSelectSpace}
          onAllocateSpace={async (profileId) => { await onAllocateSpace(profileId); }}
          onReleaseSpace={onReleaseSpace} onRunBrowserActions={onRunBrowserActions}
          onPickElement={onPickBrowserElement} lastExecResult={lastExecResult} />

        <LiveStudioPane open={open} visible={open && tab === "preview"} widthPx={measuredWidth}
          isDragging={isDragging} isMaximized={isMaximized} resolvedTheme={resolvedTheme}
          artifact={artifact} artifacts={artifacts} videoConversations={videoConversations}
          onSelectArtifact={onSelectArtifact} onAskFixError={onAskFixError} onAppendToDraft={onAppendToDraft}
          onErrorCountChange={setErrorCount} localPreviewUrl={localPreviewUrl} onCloseLocalPreview={onCloseLocalPreview} />

        <TabLayer active={tab === "terminal"} open={open}>
          <TerminalPane onOpenAddress={handleOpenTerminalAddress} conversationId={activeConvId}
            cwd={workspaceCwd} branch={workspaceBranch} remote={remote} />
        </TabLayer>

        <TabLayer active={tab === "review"} open={open} dataTab="review" className="flex flex-col min-h-0">
          {fanoutBar && (
            <div data-fanout-bar-slot="" className="shrink-0 max-h-[55%] overflow-y-auto border-b border-hairline p-2 empty:hidden">{fanoutBar}</div>
          )}
          <div className="flex-1 min-h-0">
            <ReviewPane visible={open && tab === "review"} conversationId={activeConvId} workspaceCwd={workspaceCwd}
              onSendAnnotations={(msg) => onSendReviewAnnotations?.(msg)} onWorkspaceMutated={() => { if (activeConvId) void useWorkspaceStore.getState().refreshStatus(activeConvId); onReviewWorkspaceMutated?.(); }}
              onInitGit={initWorkspaceGit}
              workspaceBranch={workspaceBranch ?? workspaceStatus?.branch ?? null} worktreePath={workspaceStatus?.worktreePath ?? null}
              onOpenFileInPane={activeConvId && workspaceCwd ? handleOpenFileFromReview : undefined}
              onQuoteDiffLine={activeConvId && onFileReference ? (quote) => onFileReference(quote, activeConvId) : undefined} />
          </div>
        </TabLayer>

        {desktopAvailable && (
          <TabLayer active={tab === "desktop"} open={open}>
            <ComputerPane visible={open && tab === "desktop"} />
          </TabLayer>
        )}
      </div>

      {open && activeConvId && onFileReference && (tab === "terminal" || tab === "browser") && (
        <ToolSelectionQuote key={activeConvId + tab} owner={activeConvId} onQuote={(quote) => onFileReference(quote, activeConvId)} />
      )}
    </div>
  );

  if (isOverlay) {
    return (
      <section aria-label={t("layout.workspacePaneTitle")} style={{ contain: "layout style" }} className="w-full h-full flex flex-col min-w-0">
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
