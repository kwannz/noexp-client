/**
 * 职责：中间聊天栏顶部导航栏（侧栏切换、模型选择、灰度标记、常驻账户余额与一键充值胶囊、网关与模型目录胶囊、注册表快捷工具、主题与右侧工作区开关）。
 * 边界与依赖：归属 `src/app/`，依赖 `@/core/account/accountFlow`、`@/core/layoutStore`、`@/core/transport` 与 `./toolRegistry`。
 * 核心不变量/约束：桌面与 390px 窄屏均常驻展示真实余额或显式不可用态（绝不硬编码数字）；充值跳转桌面走 `openNoexpPage`，Web 走安全外链。
 */
import { useEffect, useRef, useState } from "react";
import { ChevronDown, Film, Image as ImageIcon, Moon, PanelLeft, PanelRight, Presentation, Sun } from "lucide-react";
import { canSignInHere, formatAccountMoney, resolveAccountDisplayState, type AccountState } from "@/core/account/accountFlow";
import type { GlobalConfig, ModelSpec, RunUsagePayload } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { useLayoutStore } from "@/core/layoutStore";
import { formatGatewayHost } from "@/ui/format";
import { logWarn } from "@/core/log";
import type { ModelCatalogStatus } from "@/core/models";
import type { ResolvedTheme } from "@/core/theme";
import { ipc, isTauriRuntime } from "@/core/transport";
import { BrandMark } from "@/ui/BrandMark";
import { PRESS_TRANSITION } from "@/ui/motion";
import { Badge, Button, Tooltip } from "@/ui/primitives";
import { cn, formatShortcut } from "@/ui/utils";
import { NotificationsPopover } from "./NotificationsPopover";
import { TOPNAV_BUTTON_TOOLS, openTool, toggleTool } from "@/app/toolRegistry";

interface TopNavProps {
  sidebarOpen: boolean; sidebarSide?: "left" | "right"; compactViewport?: boolean; onToggleSidebar: () => void;
  activeModelId: string | null; activeModel: ModelSpec | null; modelCatalogStatus?: ModelCatalogStatus; modelCount?: number;
  onToggleModelPalette: () => void; hasMessages?: boolean; splitOpen: boolean; hasReadyArtifact: boolean;
  onToggleSplit: () => void; config: GlobalConfig | null; resolvedTheme: ResolvedTheme; onToggleQuickTheme: () => void;
  usage?: RunUsagePayload | null; onShowAsk?: (conversationId: string) => void;
  onSelectMediaAction?: (action: "image" | "video" | "slides") => void;
  pendingApprovalCount: number; gatewayConnected: boolean; account?: AccountState | null;
}

export function TopNav({
  sidebarOpen, sidebarSide = "left", compactViewport = false, onToggleSidebar,
  activeModelId, activeModel, modelCatalogStatus = "idle", modelCount = 0,
  onToggleModelPalette, hasMessages = false, splitOpen, hasReadyArtifact,
  onToggleSplit, config, resolvedTheme, onToggleQuickTheme, pendingApprovalCount, gatewayConnected, account = null, usage = null, onShowAsk, onSelectMediaAction,
}: TopNavProps) {
  const { t, locale } = useI18n();
  const activeDrawer = useLayoutStore((s) => s.activeDrawer);
  const modelPaletteOpen = useLayoutStore((s) => s.modelPaletteOpen);
  const showSidebarToggle = compactViewport;
  const [mediaOpen, setMediaOpen] = useState(false);
  const mediaRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!mediaOpen) return;
    const onDown = (e: MouseEvent) => {
      if (e.target instanceof Node && !mediaRef.current?.contains(e.target)) setMediaOpen(false);
    };
    const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") setMediaOpen(false); };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => { document.removeEventListener("mousedown", onDown); document.removeEventListener("keydown", onKey); };
  }, [mediaOpen]);

  const gatewayHost = formatGatewayHost(config?.gatewayBaseUrl) || t("common.live");
  // U-04: the empty-chat home has its own "connect" prompt, so the bar does not repeat it there.
  const showGateway = gatewayConnected || hasMessages;
  const directoryLabel = modelCatalogStatus === "synced" ? t("nav.modelCount", { count: modelCount })
    : modelCatalogStatus === "loading" ? t("common.loading") : modelCatalogStatus === "error" ? t("models.unavailableTitle") : null;
  const segment = cn("inline-flex items-center gap-1.5 h-full px-3 whitespace-nowrap duration-fast hover:bg-subtle focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/30", PRESS_TRANSITION);
  const SidebarIcon = sidebarSide === "right" ? PanelRight : PanelLeft;
  const ThemeIcon = resolvedTheme === "dark" ? Sun : Moon;

  const desktop = isTauriRuntime();
  const accountView = account ? resolveAccountDisplayState(account, account.local ?? canSignInHere(desktop, typeof location === "undefined" ? "" : location.hostname)) : null;
  const purchaseUrl = account?.status?.pages.purchase ?? null;
  const topUpClass = cn(
    "inline-flex items-center h-full px-2.5 text-xs font-medium whitespace-nowrap duration-fast hover:bg-subtle focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/30",
    PRESS_TRANSITION, accountView?.kind === "balance_low" ? "text-accent-warm" : "text-ink-secondary hover:text-ink-primary",
  );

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
            "group inline-flex items-center gap-1.5 h-8 px-2 rounded-md text-sm min-w-0 max-w-full duration-fast ease-spring active:scale-[0.98] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
            PRESS_TRANSITION, modelPaletteOpen ? "bg-subtle text-ink-primary" : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
          )}>
          <span aria-hidden="true" className={cn("h-1.5 w-1.5 rounded-full shrink-0", activeModel ? "bg-accent-emerald" : modelCatalogStatus === "error" ? "bg-accent-rose" : "bg-ink-muted")} />
          <span data-testid="topnav-model-name" className="truncate max-w-[7rem] sm:max-w-[12rem] 2xl:max-w-[16rem]">{activeModel?.name ?? activeModelId ?? ""}</span>
          <span className="hidden xl:inline font-mono text-xs text-ink-muted">{formatShortcut("⌘K", "Ctrl+K")}</span>
          <ChevronDown strokeWidth={1.6} className={cn("h-3.5 w-3.5 text-ink-muted group-hover:text-ink-primary shrink-0 transition-transform duration-base ease-spring", modelPaletteOpen && "rotate-180")} />
        </button>

        {onSelectMediaAction && (
          <div ref={mediaRef} className="relative hidden sm:block">
            <button type="button" data-testid="topnav-media-menu" aria-expanded={mediaOpen} aria-haspopup="menu"
              onClick={() => setMediaOpen((v) => !v)}
              className={cn(
                "inline-flex items-center gap-1.5 h-8 px-2.5 rounded-md text-sm duration-fast focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
                PRESS_TRANSITION, mediaOpen ? "bg-subtle text-ink-primary" : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
              )}>
              <ImageIcon className="h-3.5 w-3.5 text-ink-muted" strokeWidth={1.6} aria-hidden="true" />
              <span>{t("nav.mediaMenu")}</span>
              <ChevronDown className={cn("h-3.5 w-3.5 text-ink-muted transition-transform duration-fast", mediaOpen && "rotate-180")} strokeWidth={1.6} />
            </button>
            {mediaOpen && (
              <div role="menu" aria-label={t("nav.mediaMenu")} className="absolute left-0 top-full z-40 mt-1 w-48 rounded-xl border border-hairline bg-surface p-1 shadow-popover animate-surface-enter">
                <button type="button" role="menuitem" onClick={() => { setMediaOpen(false); onSelectMediaAction("image"); }}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-xs text-ink-primary hover:bg-subtle">
                  <ImageIcon className="h-3.5 w-3.5 text-accent-warm" strokeWidth={1.6} /><span>{t("nav.mediaImage")}</span>
                </button>
                <button type="button" role="menuitem" onClick={() => { setMediaOpen(false); onSelectMediaAction("video"); }}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-xs text-ink-primary hover:bg-subtle">
                  <Film className="h-3.5 w-3.5 text-accent-cool" strokeWidth={1.6} /><span>{t("nav.mediaVideo")}</span>
                </button>
                <button type="button" role="menuitem" onClick={() => { setMediaOpen(false); onSelectMediaAction("slides"); }}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-xs text-ink-primary hover:bg-subtle">
                  <Presentation className="h-3.5 w-3.5 text-accent-emerald" strokeWidth={1.6} /><span>{t("nav.mediaSlides")}</span>
                </button>
              </div>
            )}
          </div>
        )}
      </div>

      <div className="flex items-center gap-1 sm:gap-1.5 shrink-0">
        {config?.gatewayGray && (
          <Badge variant="warm" data-testid="gray-build-badge" className="shrink-0" aria-label={t("nav.grayAria", { host: gatewayHost })} title={t("nav.grayAria", { host: gatewayHost })}>
            {t("nav.grayBadge")}
          </Badge>
        )}

        {accountView && accountView.kind === "signed_out" && (
          <div data-testid="topnav-auth-pill" className="hidden sm:inline-flex items-center h-8 rounded-full border border-hairline bg-surface text-xs overflow-hidden shrink-0">
            <button type="button" onClick={() => openTool("settings")} className={cn("inline-flex items-center h-full px-3 text-ink-secondary hover:text-ink-primary hover:bg-subtle duration-fast", PRESS_TRANSITION)}>
              {t("account.signInHero")}
            </button>
            {account?.status?.pages.register && (
              <>
                <span aria-hidden="true" className="h-3.5 w-px bg-hairline" />
                {desktop ? (
                  <button type="button" className={topUpClass}
                    onClick={() => void ipc.openNoexpPage("register").catch((err) => { logWarn("account", "topnav_open_register_failed", err); openTool("settings"); })}>
                    {t("account.register")}
                  </button>
                ) : <a href={account.status.pages.register} target="_blank" rel="noopener noreferrer" className={topUpClass}>{t("account.register")}</a>}
              </>
            )}
          </div>
        )}

        {accountView && (accountView.kind === "balance_ok" || accountView.kind === "balance_low" || accountView.kind === "balance_unavailable") && (
          <div data-testid="topnav-balance-pill" data-balance-state={accountView.kind}
            className={cn("inline-flex items-center h-8 rounded-full border bg-surface text-xs overflow-hidden shrink-0", accountView.kind === "balance_low" ? "border-accent-warm/45" : "border-hairline")}>
            <button
              type="button"
              onClick={() => openTool("settings")}
              title={accountView.kind === "balance_ok" || accountView.kind === "balance_low"
                ? t("account.topnavTooltip", {
                    balance: formatAccountMoney(accountView.summary.balance, accountView.summary.currency, locale, 4),
                    charge: formatAccountMoney(accountView.summary.month.actualCost, accountView.summary.currency, locale, 4),
                    requests: new Intl.NumberFormat(locale).format(accountView.summary.month.requests),
                  })
                : t("account.minimumTopUpHint")}
              className={cn("inline-flex items-center gap-1.5 h-full px-2.5 whitespace-nowrap duration-fast hover:bg-subtle focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/30", PRESS_TRANSITION, accountView.kind === "balance_low" ? "text-accent-warm font-medium" : "text-ink-primary")}>
              <span aria-hidden="true" className={cn("h-1.5 w-1.5 rounded-full shrink-0", accountView.kind === "balance_low" ? "bg-accent-warm" : accountView.kind === "balance_ok" ? "bg-accent-emerald" : "bg-ink-muted")} />
              <span data-testid="topnav-balance-amount" className="font-mono tabular-nums">
                {accountView.kind === "balance_ok" || accountView.kind === "balance_low"
                  ? formatAccountMoney(accountView.summary.balance, accountView.summary.currency, locale)
                  : accountView.refreshing ? t("common.loading") : t("account.balanceUnavailableShort")}
              </span>
              {accountView.kind === "balance_low" && <span data-testid="topnav-low-balance-flag" className="hidden sm:inline text-[10.5px] font-medium text-accent-warm">· {t("account.lowBalanceShort")}</span>}
            </button>
            {purchaseUrl && (
              <>
                <span aria-hidden="true" className="h-3.5 w-px bg-hairline" />
                {desktop ? (
                  <button type="button" data-testid="topnav-top-up" title={t("account.minimumTopUpHint")} className={topUpClass}
                    onClick={() => void ipc.openNoexpPage("purchase").catch((err) => { logWarn("account", "topnav_open_purchase_failed", err); openTool("settings"); })}>
                    {t("account.purchase")}
                  </button>
                ) : <a data-testid="topnav-top-up" title={t("account.minimumTopUpHint")} href={purchaseUrl} target="_blank" rel="noopener noreferrer" className={topUpClass}>{t("account.purchase")}</a>}
              </>
            )}
          </div>
        )}

        {(showGateway || directoryLabel) && (
          <div data-testid="topnav-status-pill" className="hidden md:inline-flex items-center h-8 rounded-full border border-hairline bg-surface text-sm text-ink-secondary overflow-hidden">
            {showGateway && (
              <Tooltip align="end" label={!gatewayConnected ? t("nav.gatewayNotConfigured") : t("nav.gatewayConnected", { host: config?.gatewayBaseUrl || t("common.live") })}>
                <button type="button" onClick={() => toggleTool("settings")} className={segment}>
                  <span aria-hidden="true" className={cn("h-1.5 w-1.5 rounded-full shrink-0", gatewayConnected ? "bg-accent-emerald" : "bg-accent-warm")} />
                  <span className={cn("truncate max-w-[10rem]", !gatewayConnected && "text-accent-warm")}>{gatewayConnected ? gatewayHost : t("nav.connectApi")}</span>
                </button>
              </Tooltip>
            )}
            {showGateway && directoryLabel && <span aria-hidden="true" className="h-3.5 w-px bg-hairline" />}
            {directoryLabel && <button type="button" onClick={onToggleModelPalette} className={segment}><span className="font-display tabular-nums">{directoryLabel}</span></button>}
          </div>
        )}

        <NotificationsPopover usage={usage} onShowAsk={onShowAsk} />

        {TOPNAV_BUTTON_TOOLS.map((tool) => <tool.button key={tool.id} tool={tool} active={activeDrawer === tool.id} onClick={() => toggleTool(tool.id)} />)}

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
