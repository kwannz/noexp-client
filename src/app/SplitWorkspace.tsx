import {
  useEffect,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
} from "react";
import {
  ArrowLeftRight,
  FileDiff,
  Globe,
  Maximize2,
  Minimize2,
  RotateCcw,
  Sparkles,
  Terminal,
  X,
} from "lucide-react";
import type {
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
import { cn, formatShortcut } from "@/ui/utils";
import { Button, SegmentedControl, Tooltip } from "@/ui/primitives";
import {
  BrowserPane,
  buildManualBrowserActions,
  normalizeBrowserUrlInput,
} from "@/features/browser/BrowserPane";
import { AskBanner } from "@/features/ask/AskBanner";
import { LiveStudioPane } from "@/features/preview/LiveStudioPane";
import { ReviewPane } from "@/features/review/ReviewPane";
import { TerminalPane } from "@/features/terminal/TerminalPane";

export type SplitWorkspaceTab = "browser" | "preview" | "terminal" | "review";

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
  // Managed Local Terminal & Review props
  activeConvId?: string | null;
  workspaceCwd?: string | null;
  workspaceBranch?: string | null;
  onSendReviewAnnotations?: (formattedMessage: string) => void;
  onReviewWorkspaceMutated?: () => void;
  // ego lite Browser View props
  spaces: BrowserSpaceState[];
  activeSpaceId: string | null;
  onSelectSpace: (spaceId: string) => void;
  onAllocateSpace: (profileId?: string | null) => Promise<void>;
  onReleaseSpace: (spaceId: string) => Promise<void>;
  onRunBrowserActions: (
    spaceId: string,
    actions: BrowserAction[],
    taskDoneCleanup: boolean,
  ) => Promise<BrowserExecResult | null>;
  onPickBrowserElement?: (spaceId: string) => Promise<void>;
  lastExecResult: BrowserExecResult | null;
  // Artifact Live Studio props
  artifact: ArtifactPreview | null;
  artifacts?: ArtifactPreview[];
  onSelectArtifact?: (artifact: ArtifactPreview) => void;
  onAskFixError?: (errorSummary: string) => void;
  localPreviewUrl?: string | null;
  onCloseLocalPreview?: () => void;
  // Approvals
  pendingApprovals: AskRequest[];
  onResolveApproval: (
    requestId: string,
    approved: boolean,
    decision?: AskDecision,
  ) => void;
  // R15 Prompt Fanout candidate comparison switcher bar mounted at top of workspace/review pane
  fanoutBar?: ReactNode;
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
  activeConvId = null,
  workspaceCwd = null,
  workspaceBranch = null,
  onSendReviewAnnotations,
  onReviewWorkspaceMutated,
  spaces,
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
  onCloseLocalPreview,
  pendingApprovals,
  onResolveApproval,
  fanoutBar,
}: SplitWorkspaceProps) {
  const { t } = useI18n();
  const [isMaximized, setIsMaximized] = useState(false);
  const [errorCount, setErrorCount] = useState(0);
  const containerRef = useRef<HTMLDivElement>(null);
  const [measuredWidth, setMeasuredWidth] = useState<number>(520);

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
  }, []);

  useEffect(() => {
    if (isDragging && isMaximized) {
      setIsMaximized(false);
    }
  }, [isDragging, isMaximized]);

  const swapHint = t("layout.swapSidesTooltip", {
    shortcut: formatShortcut("⌘⇧\\", "Ctrl+Shift+\\"),
  });

  const panelBody = (
    <div
      ref={containerRef}
      className={cn(
        "w-full h-full flex flex-col bg-surface border-hairline",
        !isOverlay && (region === "a" ? "border-r" : "border-l"),
      )}
    >
      {/* Unified Draggable Panel Header */}
      <div
        onPointerDown={canSwap ? onHeaderPointerDown : undefined}
        title={canSwap ? t("layout.dragHeaderHint") : undefined}
        className={cn(
          "h-[46px] shrink-0 px-3 flex items-center justify-between border-b border-hairline gap-2 select-none",
          canSwap && "cursor-grab active:cursor-grabbing",
        )}
      >
        <SegmentedControl
          size="xs"
          value={tab}
          onChange={onTabChange}
          options={[
            {
              value: "browser",
              label: t("browser.tabLabel", { count: spaces.length }),
              icon: <Globe className="h-3.5 w-3.5 text-accent-cool" />,
            },
            {
              value: "preview",
              label: t("studio.title"),
              icon: <Sparkles className="h-3.5 w-3.5 text-accent-warm" />,
              dotColor:
                errorCount > 0
                  ? "bg-accent-rose"
                  : artifact
                    ? "bg-accent-emerald"
                    : undefined,
            },
            {
              value: "terminal",
              label: t("terminal.title"),
              icon: <Terminal className="h-3.5 w-3.5 text-accent-emerald" />,
            },
            {
              value: "review",
              label: t("review.tabTitle"),
              icon: <FileDiff className="h-3.5 w-3.5 text-accent-cool" />,
            },
          ]}
        />

        <div className="flex items-center gap-1">
          {canSwap && onSwapPanels && (
            <Tooltip label={swapHint} align="end">
              <Button
                variant="ghost"
                size="icon"
                data-testid="workspace-swap-btn"
                onClick={onSwapPanels}
                aria-label={t("layout.swapSides")}
              >
                <ArrowLeftRight className="h-3.5 w-3.5" />
              </Button>
            </Tooltip>
          )}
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
        </div>
      </div>

      {/*
       * CRITICAL: Keep BOTH Browser and Live Studio panes mounted in a relative stack
       * so switching tabs, swapping sides, or toggling theme NEVER destroys WebGL contexts.
       */}
      <div className="relative flex-1 min-h-0 overflow-hidden">
        <BrowserPane
          visible={tab === "browser"}
          spaces={spaces}
          activeSpaceId={activeSpaceId}
          onSelectSpace={onSelectSpace}
          onAllocateSpace={onAllocateSpace}
          onReleaseSpace={onReleaseSpace}
          onRunBrowserActions={onRunBrowserActions}
          onPickElement={onPickBrowserElement}
          lastExecResult={lastExecResult}
        />

        <LiveStudioPane
          open={open}
          visible={tab === "preview"}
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
          aria-hidden={tab !== "terminal"}
          className={cn(
            "absolute inset-0 transition-opacity duration-[var(--dur-base)]",
            tab === "terminal"
              ? "opacity-100 pointer-events-auto z-10"
              : "opacity-0 pointer-events-none z-0",
          )}
        >
          <TerminalPane
            conversationId={activeConvId}
            cwd={workspaceCwd}
            branch={workspaceBranch}
          />
        </div>

        <div
          aria-hidden={tab !== "review"}
          data-split-tab="review"
          className={cn(
            "absolute inset-0 flex flex-col min-h-0 transition-opacity duration-[var(--dur-base)]",
            tab === "review"
              ? "opacity-100 pointer-events-auto z-10"
              : "opacity-0 pointer-events-none z-0",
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
            />
          </div>
        </div>
      </div>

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
      aria-hidden={!open}
      style={{ contain: "layout style" }}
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
            : "transition-[transform,opacity] duration-[var(--dur-panel)] ease-spring",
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
