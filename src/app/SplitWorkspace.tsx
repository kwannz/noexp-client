import { useEffect, useRef, useState } from "react";
import {
  FileDiff,
  Globe,
  Maximize2,
  Minimize2,
  Monitor,
  Sparkles,
  Terminal,
  X,
} from "lucide-react";
import type {
  ApprovalDecision,
  ApprovalRequest,
  BrowserAction,
  BrowserExecResult,
  BrowserSpaceState,
} from "@/core/bindings";
import type { ArtifactPreview } from "@/core/artifacts";
import { useI18n } from "@/core/i18n";
import type { ResolvedTheme } from "@/core/theme";
import { cn } from "@/ui/utils";
import { Button, Tooltip } from "@/ui/primitives";
import {
  BrowserPane,
  buildManualBrowserActions,
  normalizeBrowserUrlInput,
} from "@/features/browser/BrowserPane";
import { HitlApprovalBanner } from "@/features/ask/HitlApprovalBanner";
import { LiveStudioPane } from "@/features/preview/LiveStudioPane";
import { TerminalPane } from "@/features/terminal/TerminalPane";
import { ComputerPane } from "@/features/computer/ComputerPane";
import { WorkspaceDiffPanel } from "@/features/workspace/DiffCheckpointDrawer";
import { useWorkspaceStore } from "@/features/workspace/store";

export type SplitWorkspaceTab =
  | "diff"
  | "browser"
  | "preview"
  | "terminal"
  | "desktop";

export {
  HitlApprovalBanner,
  buildManualBrowserActions,
  normalizeBrowserUrlInput,
};

interface SplitWorkspaceProps {
  open: boolean;
  isOverlay: boolean;
  sidebarOpen?: boolean;
  widthPx: number;
  isDragging: boolean;
  resolvedTheme: ResolvedTheme;
  tab: SplitWorkspaceTab;
  onTabChange: (tab: SplitWorkspaceTab) => void;
  onClose: () => void;
  // Managed Local Terminal props
  activeConvId?: string | null;
  workspaceCwd?: string | null;
  workspaceBranch?: string | null;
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
  lastExecResult: BrowserExecResult | null;
  // Artifact Live Studio props
  artifact: ArtifactPreview | null;
  artifacts?: ArtifactPreview[];
  onSelectArtifact?: (artifact: ArtifactPreview) => void;
  onAskFixError?: (errorSummary: string) => void;
  // Approvals
  pendingApprovals: ApprovalRequest[];
  onResolveApproval: (
    requestId: string,
    approved: boolean,
    decision?: ApprovalDecision,
  ) => void;
}

export function SplitWorkspace({
  open,
  isOverlay,
  sidebarOpen = false,
  widthPx,
  isDragging,
  resolvedTheme,
  tab,
  onTabChange,
  onClose,
  activeConvId = null,
  workspaceCwd = null,
  workspaceBranch = null,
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
  const { t } = useI18n();
  const workspaceStatus = useWorkspaceStore((s) => s.status);
  const dirtyCount = workspaceStatus?.dirtyCount ?? 0;
  const [isMaximized, setIsMaximized] = useState(false);
  const [errorCount, setErrorCount] = useState(0);
  const [viewportWidth, setViewportWidth] = useState<number>(() =>
    typeof window !== "undefined" ? window.innerWidth : 1280,
  );
  const splitContainerRef = useRef<HTMLElement | null>(null);
  const diffTabRef = useRef<HTMLDivElement | null>(null);
  const terminalTabRef = useRef<HTMLDivElement | null>(null);
  const desktopTabRef = useRef<HTMLDivElement | null>(null);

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
        <div
          role="tablist"
          className="inline-flex min-w-0 max-w-full overflow-x-auto items-center gap-0.5 rounded-[6px] bg-surface border border-hairline p-0.5 select-none"
        >
          {[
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
              icon: <Terminal className="h-3.5 w-3.5 shrink-0 text-ink-muted" strokeWidth={1.5} />,
            },
            {
              value: "desktop" as const,
              label: t("computer.tabTitle"),
              icon: <Monitor className="h-3.5 w-3.5 shrink-0 text-ink-muted" strokeWidth={1.5} />,
            },
          ].map((opt) => {
            const selected = tab === opt.value;
            return (
              <button
                key={opt.value}
                type="button"
                role="tab"
                aria-selected={selected}
                onClick={() => onTabChange(opt.value)}
                className={cn(
                  "inline-flex shrink-0 items-center justify-center gap-1 rounded-[4px] h-6 px-2 text-[11px] font-medium transition-colors duration-[150ms] active:scale-[0.97] whitespace-nowrap",
                  selected
                    ? "bg-elevated border border-hairline shadow-sm text-ink-primary"
                    : "text-ink-secondary hover:text-ink-primary",
                )}
              >
                {opt.icon}
                <span>{opt.label}</span>
                {opt.dotColor && (
                  <span className={cn("h-1.5 w-1.5 rounded-full shrink-0", opt.dotColor)} />
                )}
              </button>
            );
          })}
        </div>

        <div className="flex items-center gap-1 shrink-0">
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
       * (using visibility/opacity rather than conditional unmounting or `display:none`)
       * so switching tabs, toggling theme, or switching Spaces NEVER destroys WebGL contexts
       * or resets canvas dimensions to 0x0.
       */}
      <div className="relative flex-1 min-h-0 overflow-hidden">
        <div
          ref={diffTabRef}
          aria-hidden={tab !== "diff"}
          {...(!open || tab !== "diff" ? { inert: "" } : {})}
          className={cn(
            "absolute inset-0 transition-opacity duration-[160ms]",
            tab === "diff"
              ? "opacity-100 pointer-events-auto z-10 visible"
              : "opacity-0 pointer-events-none z-0 invisible",
          )}
        >
          <WorkspaceDiffPanel
            conversationId={activeConvId}
            active={open && tab === "diff"}
            mode="split"
          />
        </div>

        <BrowserPane
          visible={open && tab === "browser"}
          spaces={spaces}
          activeSpaceId={activeSpaceId}
          onSelectSpace={onSelectSpace}
          onAllocateSpace={onAllocateSpace}
          onReleaseSpace={onReleaseSpace}
          onRunBrowserActions={onRunBrowserActions}
          lastExecResult={lastExecResult}
        />

        <LiveStudioPane
          open={open}
          visible={open && tab === "preview"}
          widthPx={widthPx}
          isDragging={isDragging}
          isMaximized={isMaximized}
          resolvedTheme={resolvedTheme}
          artifact={artifact}
          artifacts={artifacts}
          onSelectArtifact={onSelectArtifact}
          onAskFixError={onAskFixError}
          onErrorCountChange={setErrorCount}
        />

        <div
          ref={terminalTabRef}
          aria-hidden={tab !== "terminal"}
          {...(!open || tab !== "terminal" ? { inert: "" } : {})}
          className={cn(
            "absolute inset-0 transition-opacity duration-[160ms]",
            tab === "terminal"
              ? "opacity-100 pointer-events-auto z-10 visible"
              : "opacity-0 pointer-events-none z-0 invisible",
          )}
        >
          <TerminalPane
            conversationId={activeConvId}
            cwd={workspaceCwd}
            branch={workspaceBranch}
          />
        </div>

        <div
          ref={desktopTabRef}
          aria-hidden={tab !== "desktop"}
          {...(!open || tab !== "desktop" ? { inert: "" } : {})}
          className={cn(
            "absolute inset-0 transition-opacity duration-[160ms]",
            tab === "desktop"
              ? "opacity-100 pointer-events-auto z-10 visible"
              : "opacity-0 pointer-events-none z-0 invisible",
          )}
        >
          <ComputerPane visible={open && tab === "desktop"} />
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
        ref={(node) => {
          splitContainerRef.current = node;
        }}
        className={cn(
          "fixed inset-x-0 top-[52px] bottom-0 z-40 flex justify-end transition-opacity duration-[200ms] ease-apple-out",
          open
            ? "opacity-100 pointer-events-auto"
            : "opacity-0 pointer-events-none",
        )}
        aria-hidden={!open}
        {...(!open ? { inert: "" } : {})}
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

  const maxInlineWidth = Math.max(
    320,
    viewportWidth - (sidebarOpen ? 264 : 0) - 360,
  );
  const effectiveWidth = isMaximized
    ? Math.min(maxInlineWidth, Math.max(widthPx, Math.round(viewportWidth * 0.66)))
    : widthPx;

  // Wide Desktop (>=1024px): 1:1 draggable width (transition-none while dragging)
  return (
    <aside
      ref={splitContainerRef}
      aria-hidden={!open}
      {...(!open ? { inert: "" } : {})}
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
