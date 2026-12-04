/**
 * 职责：中间聊天栏顶部导航栏（侧栏切换、模型选择、灰度标记、网关与模型目录状态胶囊、注册表按钮工具、主题与右侧工作区开关）。
 * 边界与依赖：归属 `src/app/`，读取 `@/core/layoutStore` 与 `./toolRegistry`，通过受控回调驱动布局切换。
 * 核心不变量/约束：侧栏折叠或窄屏抽屉态时显示侧栏开关与品牌字标；灰度网关强制显式文字提示（ADR-016）。
 */
import { ChevronDown, Moon, PanelLeft, PanelRight, Sun } from "lucide-react";
import type { GlobalConfig, ModelSpec } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { useLayoutStore } from "@/core/layoutStore";
import type { ModelCatalogStatus } from "@/core/models";
import type { ResolvedTheme } from "@/core/theme";
import { BrandMark } from "@/ui/BrandMark";
import { PRESS_TRANSITION } from "@/ui/motion";
import { Badge, Button, Tooltip } from "@/ui/primitives";
import { cn, formatShortcut } from "@/ui/utils";
import { TOPNAV_BUTTON_TOOLS, toggleDrawerTool } from "@/app/toolRegistry";

interface TopNavProps {
  sidebarOpen: boolean;
  sidebarSide?: "left" | "right";
  compactViewport?: boolean;
  onToggleSidebar: () => void;
  activeModelId: string | null;
  activeModel: ModelSpec | null;
  modelCatalogStatus?: ModelCatalogStatus;
  modelCount?: number;
  onToggleModelPalette: () => void;
  hasMessages?: boolean;
  splitOpen: boolean;
  hasReadyArtifact: boolean;
  onToggleSplit: () => void;
  config: GlobalConfig | null;
  resolvedTheme: ResolvedTheme;
  onToggleQuickTheme: () => void;
  pendingApprovalCount: number;
  gatewayConnected: boolean;
}

export function TopNav({
  sidebarOpen, sidebarSide = "left", compactViewport = false, onToggleSidebar,
  activeModelId, activeModel, modelCatalogStatus = "idle", modelCount = 0,
  onToggleModelPalette, hasMessages = false, splitOpen, hasReadyArtifact,
  onToggleSplit, config, resolvedTheme, onToggleQuickTheme, pendingApprovalCount, gatewayConnected,
}: TopNavProps) {
  const { t } = useI18n();
  const activeDrawer = useLayoutStore((s) => s.activeDrawer);
  const modelPaletteOpen = useLayoutStore((s) => s.modelPaletteOpen);
  const showSidebarToggle = compactViewport || !sidebarOpen;

  const gatewayHost = config?.gatewayBaseUrl ? new URL(config.gatewayBaseUrl).host : t("common.live");
  const showGateway = gatewayConnected || hasMessages;
  const directoryLabel = modelCatalogStatus === "synced"
    ? t("nav.modelCount", { count: modelCount })
    : modelCatalogStatus === "loading" ? t("common.loading")
      : modelCatalogStatus === "error" ? t("models.unavailableTitle") : null;
  const segment = cn(
    "inline-flex items-center gap-1.5 h-full px-3 whitespace-nowrap duration-fast hover:bg-subtle focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/30",
    PRESS_TRANSITION,
  );
  const SidebarIcon = sidebarSide === "right" ? PanelRight : PanelLeft;
  const ThemeIcon = resolvedTheme === "dark" ? Sun : Moon;

  return (
    <header className="relative z-30 h-12 shrink-0 flex items-center justify-between gap-1.5 sm:gap-2 px-2 sm:px-3 bg-canvas select-none">
      <div className="flex items-center gap-1 sm:gap-1.5 min-w-0 flex-1">
        <Tooltip label={sidebarOpen ? t("nav.hideSidebar") : t("nav.showSidebar")} align="start">
          <Button variant="ghost" size="icon" data-testid="topnav-sidebar-toggle" onClick={onToggleSidebar}
            className={cn("shrink-0 text-ink-secondary", !showSidebarToggle && "hidden")}
            aria-label={t("nav.toggleSidebarAria")} aria-expanded={sidebarOpen}>
            <SidebarIcon className="h-4 w-4" strokeWidth={1.6} />
          </Button>
        </Tooltip>
        {showSidebarToggle && <BrandMark size={17} showWordmark className="hidden md:inline-flex shrink-0 mr-1" />}

        <button type="button" onClick={onToggleModelPalette} aria-expanded={modelPaletteOpen}
          title={activeModel ? t("models.listedByNoexp") : t("models.unverified")}
          className={cn(
            "group inline-flex items-center gap-1.5 h-8 px-2 rounded-md text-sm min-w-0 max-w-full duration-fast ease-spring active:scale-[0.98]",
            "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
            PRESS_TRANSITION,
            modelPaletteOpen ? "bg-subtle text-ink-primary" : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
          )}>
          <span aria-hidden="true" className={cn(
            "h-1.5 w-1.5 rounded-full shrink-0",
            activeModel ? "bg-accent-emerald" : modelCatalogStatus === "error" ? "bg-accent-rose" : "bg-ink-muted",
          )} />
          <span data-testid="topnav-model-name" className="truncate max-w-[9rem] sm:max-w-[12rem] 2xl:max-w-[16rem]">
            {activeModel?.name ?? activeModelId ?? ""}
          </span>
          <span className="hidden xl:inline font-mono text-xs text-ink-muted">{formatShortcut("⌘K", "Ctrl+K")}</span>
          <ChevronDown strokeWidth={1.6} className={cn(
            "h-3.5 w-3.5 text-ink-muted group-hover:text-ink-primary shrink-0 transition-transform duration-base ease-spring",
            modelPaletteOpen && "rotate-180",
          )} />
        </button>
      </div>

      <div className="flex items-center gap-1 sm:gap-1.5 shrink-0">
        {config?.gatewayGray && (
          <Badge variant="warm" data-testid="gray-build-badge" className="shrink-0"
            aria-label={t("nav.grayAria", { host: gatewayHost })} title={t("nav.grayAria", { host: gatewayHost })}>
            {t("nav.grayBadge")}
          </Badge>
        )}

        {(showGateway || directoryLabel) && (
          <div data-testid="topnav-status-pill"
            className="hidden md:inline-flex items-center h-8 rounded-full border border-hairline bg-surface text-sm text-ink-secondary overflow-hidden">
            {showGateway && (
              <Tooltip align="end" label={!gatewayConnected ? t("nav.gatewayNotConfigured") : t("nav.gatewayConnected", { host: config?.gatewayBaseUrl || t("common.live") })}>
                <button type="button" onClick={() => toggleDrawerTool("settings")} className={segment}>
                  <span aria-hidden="true" className={cn("h-1.5 w-1.5 rounded-full shrink-0", gatewayConnected ? "bg-accent-emerald" : "bg-accent-warm")} />
                  <span className={cn("truncate max-w-[10rem]", !gatewayConnected && "text-accent-warm")}>
                    {gatewayConnected ? gatewayHost : t("nav.connectApi")}
                  </span>
                </button>
              </Tooltip>
            )}
            {showGateway && directoryLabel && <span aria-hidden="true" className="h-3.5 w-px bg-hairline" />}
            {directoryLabel && (
              <button type="button" onClick={onToggleModelPalette} className={segment}>
                <span className="font-display tabular-nums">{directoryLabel}</span>
              </button>
            )}
          </div>
        )}

        {TOPNAV_BUTTON_TOOLS.map((tool) => (
          <tool.button key={tool.id} tool={tool} active={activeDrawer === tool.id} onClick={() => toggleDrawerTool(tool.id)} />
        ))}

        <Tooltip label={resolvedTheme === "dark" ? t("nav.switchToLight") : t("nav.switchToDark")} align="end">
          <Button variant="ghost" size="icon" onClick={onToggleQuickTheme} className="shrink-0" aria-label={t("nav.toggleThemeAria")}>
            <ThemeIcon key={resolvedTheme} className="h-4 w-4 text-ink-muted hover:text-ink-primary animate-icon-morph" strokeWidth={1.5} />
          </Button>
        </Tooltip>

        <Tooltip label={splitOpen ? t("nav.closeWorkspace") : t("nav.openWorkspace")} align="end">
          <Button variant="ghost" size="icon" onClick={onToggleSplit} aria-label={t("nav.toggleWorkspaceAria")} aria-expanded={splitOpen}
            className={cn("relative shrink-0", splitOpen ? "bg-subtle text-ink-primary" : "text-ink-secondary")}>
            <PanelRight className="h-4 w-4" strokeWidth={1.6} />
            {!splitOpen && (pendingApprovalCount > 0 || hasReadyArtifact) && (
              <span className={cn("absolute top-1 right-1 h-1.5 w-1.5 rounded-full", pendingApprovalCount > 0 ? "bg-accent-rose" : "bg-accent-warm")} />
            )}
          </Button>
        </Tooltip>
      </div>
    </header>
  );
}
