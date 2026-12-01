import { useEffect, useState, type ReactNode } from "react";
import { FileDiff, Globe, Maximize2, Minimize2, Sparkles, Terminal, X } from "lucide-react";
import type {
  AskDecision,
  AskRequest,
  BrowserAction,
  BrowserExecResult,
  BrowserSpaceState,
} from "@/core/bindings";
import type { ArtifactPreview } from "@/core/artifacts";
import { useI18n } from "@/core/i18n";
import type { ResolvedTheme } from "@/core/theme";
import { cn } from "@/ui/utils";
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

export {
  AskBanner,
  buildManualBrowserActions,
  normalizeBrowserUrlInput,
};

interface SplitWorkspaceProps {
  open: boolean;
  isOverlay: boolean;
  widthPx: number;
  isDragging: boolean;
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
  widthPx,
  isDragging,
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
  const [viewportWidth, setViewportWidth] = useState<number>(() =>
    typeof window !== "undefined" ? window.innerWidth : 1280,
  );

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

      {fanoutBar && (
        <div className="shrink-0 max-h-[55%] overflow-y-auto border-b border-hairline p-2">
          {fanoutBar}
        </div>
      )}

      {/*
       * CRITICAL: Keep BOTH Browser and Live Studio panes mounted in a relative stack
       * (using visibility/opacity rather than conditional unmounting or `display:none`)
       * so switching tabs, toggling theme, or switching Spaces NEVER destroys WebGL contexts
       * or resets canvas dimensions to 0x0.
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
          widthPx={widthPx}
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
          className={cn(
            "absolute inset-0 transition-opacity duration-[var(--dur-base)]",
            tab === "review"
              ? "opacity-100 pointer-events-auto z-10"
              : "opacity-0 pointer-events-none z-0",
          )}
        >
          <ReviewPane
            visible={open && tab === "review"}
            conversationId={activeConvId}
            workspaceCwd={workspaceCwd}
            onSendAnnotations={(msg) => onSendReviewAnnotations?.(msg)}
            onWorkspaceMutated={onReviewWorkspaceMutated}
          />
        </div>
      </div>

      {/* Bottom Approval Banner */}
      <AskBanner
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
          "fixed inset-x-0 top-[52px] bottom-0 z-40 flex justify-end transition-opacity duration-[var(--dur-base)] ease-apple-out",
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
          style={{ contain: "layout style" }}
          className={cn(
            "relative z-10 h-full w-full sm:w-[460px] sm:max-w-[88vw] shadow-popover transition-transform duration-[var(--dur-panel)] ease-spring",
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

  // Wide Desktop (>=1024px): Reserve slot width discretely (NO per-frame width transition
  // that would reflow <main> across 50+ chat turns) and glide the panel purely on the
  // compositor via transform + opacity with CSS layout/style containment.
  return (
    <aside
      aria-hidden={!open}
      style={{
        width: open ? `${effectiveWidth}px` : "0px",
        contain: "layout style",
      }}
      className="relative shrink-0 h-full overflow-visible"
    >
      <div
        style={{
          width: `${effectiveWidth}px`,
          contain: "layout style",
        }}
        className={cn(
          "absolute top-0 right-0 bottom-0 h-full will-change-transform",
          isDragging
            ? "transition-none"
            : "transition-[transform,opacity] duration-[var(--dur-panel)] ease-spring",
          open
            ? "translate-x-0 opacity-100 pointer-events-auto"
            : "translate-x-full opacity-0 pointer-events-none",
        )}
      >
        {panelBody}
      </div>
    </aside>
  );
}
