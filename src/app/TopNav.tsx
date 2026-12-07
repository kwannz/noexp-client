/**
 * 职责：中间聊天栏顶部导航栏（侧栏切换、CREAO 风格无边框模型与媒体选择、常驻账户登录/授权/余额与充值胶囊、注册表快捷工具、主题与右侧工作区开关）。
 * 边界与依赖：归属 `src/app/`，依赖 `@/core/account/accountFlow`、`@/core/layoutStore`、`@/core/transport` 与 `./toolRegistry`。
 * 核心不变量/约束：欢迎页未登录态不重复展示登录/状态胶囊；顶部图标保持低饱和单色；桌面与 390px 窄屏均常驻展示真实余额或显式不可用态。
 */
import { useRef, useState } from "react";
import { ChevronDown, Film, Image as ImageIcon, Loader2, Moon, PanelLeft, PanelRight, Presentation, Sun } from "lucide-react";
import { canSignInHere, formatAccountMoney, resolveAccountDisplayState, SIGN_IN_PHASE_KEYS, type AccountState } from "@/core/account/accountFlow";
import type { NoexpAccount } from "@/core/account/useNoexpAccount";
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
import { Badge, Button, Tooltip, useDismissPopover } from "@/ui/primitives";
import { cn, formatShortcut } from "@/ui/utils";
import { NotificationsPopover } from "./NotificationsPopover";
import { TOPNAV_BUTTON_TOOLS, openTool, toggleTool } from "@/app/toolRegistry";

type TopNavAccount = AccountState & Partial<Pick<NoexpAccount, "busy" | "startSignIn" | "cancel">>;

interface TopNavProps {
  sidebarOpen: boolean; sidebarSide?: "left" | "right"; compactViewport?: boolean; onToggleSidebar: () => void;
  activeModelId: string | null; activeModel: ModelSpec | null; modelCatalogStatus?: ModelCatalogStatus; modelCount?: number;
  onToggleModelPalette: () => void; hasMessages?: boolean; splitOpen: boolean; hasReadyArtifact: boolean;
  onToggleSplit: () => void; config: GlobalConfig | null; resolvedTheme: ResolvedTheme; onToggleQuickTheme: () => void;
  usage?: RunUsagePayload | null; onShowAsk?: (conversationId: string) => void;
  onSelectMediaAction?: (action: "image" | "video" | "slides") => void;
  pendingApprovalCount: number; gatewayConnected: boolean; account?: TopNavAccount | null;
  isWelcomeHome?: boolean;
  isGroupRoom?: boolean;
}

export function TopNav({
  sidebarOpen, sidebarSide = "left", compactViewport = false, onToggleSidebar,
  activeModelId, activeModel, modelCatalogStatus = "idle", modelCount = 0,
  onToggleModelPalette, hasMessages = false, splitOpen, hasReadyArtifact,
  onToggleSplit, config, resolvedTheme, onToggleQuickTheme, pendingApprovalCount, gatewayConnected,
  account = null, usage = null, onShowAsk, onSelectMediaAction,
  isWelcomeHome = false,
}: TopNavProps) {
  const { t, locale } = useI18n();
  const activeDrawer = useLayoutStore((s) => s.activeDrawer);
  const modelPaletteOpen = useLayoutStore((s) => s.modelPaletteOpen);
  const showSidebarToggle = compactViewport;
  const [mediaOpen, setMediaOpen] = useState(false);
  const mediaRef = useRef<HTMLDivElement>(null);

  useDismissPopover(mediaOpen, () => setMediaOpen(false), mediaRef, activeDrawer !== null || modelPaletteOpen);

  const gatewayHost = formatGatewayHost(config?.gatewayBaseUrl) || t("common.live");
  // U-04: the empty-chat home has its own "connect" prompt, so the bar does not repeat it there.
  const showGateway = gatewayConnected || hasMessages;
  const directoryLabel = modelCatalogStatus === "synced" ? t("nav.modelCount", { count: modelCount })
    : modelCatalogStatus === "loading" ? t("common.loading") : modelCatalogStatus === "error" ? t("models.unavailableTitle") : null;
  const segment = cn("inline-flex items-center gap-1.5 h-full px-3 whitespace-nowrap duration-fast hover:bg-black/5 dark:hover:bg-subtle focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/30", PRESS_TRANSITION);
  const SidebarIcon = sidebarSide === "right" ? PanelRight : PanelLeft;
  const ThemeIcon = resolvedTheme === "dark" ? Sun : Moon;

  const desktop = isTauriRuntime();
  const accountView = account ? resolveAccountDisplayState(account, account.local ?? canSignInHere(desktop, typeof location === "undefined" ? "" : location.hostname)) : null;
  const purchaseUrl = account?.status?.pages.purchase ?? null;
  const hideWelcomeSignedOutPills = isWelcomeHome && (!accountView || accountView.kind === "signed_out");
  const topUpClass = cn(
    "inline-flex items-center h-full px-2.5 text-xs font-medium whitespace-nowrap duration-fast hover:bg-black/5 dark:hover:bg-subtle focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/30",
    PRESS_TRANSITION, accountView?.kind === "balance_low" ? "text-amber-700 dark:text-accent-warm" : "text-neutral-600 hover:text-neutral-900 dark:text-ink-secondary dark:hover:text-ink-primary",
  );
  const framelessTrigger = (active: boolean) => cn(
    "group inline-flex items-center gap-1.5 h-8 px-2.5 rounded-lg text-sm font-medium min-w-0 duration-fast active:scale-[0.98] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/25",
    PRESS_TRANSITION,
    active
      ? "bg-black/[0.06] text-neutral-900 dark:bg-subtle dark:text-ink-primary"
      : "text-neutral-700 hover:bg-black/5 hover:text-neutral-900 dark:text-ink-secondary dark:hover:bg-subtle dark:hover:text-ink-primary",
  );
  const calmIconBtn = "shrink-0 text-neutral-600 hover:text-neutral-900 hover:bg-black/5 dark:text-ink-secondary dark:hover:text-ink-primary dark:hover:bg-subtle";

  return (
    <header className="relative z-[45] h-12 shrink-0 flex items-center justify-between gap-1.5 sm:gap-2 px-2 sm:px-3 bg-canvas select-none">
      <div className="flex items-center gap-1 sm:gap-1.5 min-w-0 flex-1">
        <Tooltip label={sidebarOpen ? t("nav.hideSidebar") : t("nav.showSidebar")} align="start">
          <Button variant="ghost" size="icon" data-testid="topnav-sidebar-toggle" onClick={onToggleSidebar}
            className={cn(calmIconBtn, !showSidebarToggle && "hidden")}
            aria-label={t("nav.toggleSidebarAria")} aria-expanded={sidebarOpen}>
            <SidebarIcon className="h-4 w-4" strokeWidth={1.6} />
          </Button>
        </Tooltip>
        {showSidebarToggle && <BrandMark size={17} showWordmark className="hidden md:inline-flex shrink-0 mr-1" />}

        <button type="button" onClick={onToggleModelPalette} aria-expanded={modelPaletteOpen}
          title={activeModel ? t("models.listedByNoexp") : t("models.unverified")}
          className={cn(framelessTrigger(modelPaletteOpen), "max-w-full")}>
          <span aria-hidden="true" className={cn("h-1.5 w-1.5 rounded-full shrink-0", activeModel ? "bg-accent-emerald" : modelCatalogStatus === "error" ? "bg-accent-rose" : "bg-neutral-400 dark:bg-ink-muted")} />
          <span data-testid="topnav-model-name" className="truncate max-w-[7rem] sm:max-w-[12rem] 2xl:max-w-[16rem]">{activeModel?.name ?? activeModelId ?? ""}</span>
          <span className="hidden xl:inline font-mono text-[11px] font-normal text-neutral-400 dark:text-ink-muted">{formatShortcut("⌘K", "Ctrl+K")}</span>
          <ChevronDown strokeWidth={1.6} className={cn("h-3.5 w-3.5 text-neutral-500 group-hover:text-neutral-900 dark:text-ink-muted dark:group-hover:text-ink-primary shrink-0 transition-transform duration-base ease-spring", modelPaletteOpen && "rotate-180")} />
        </button>

        {onSelectMediaAction && (
          <div ref={mediaRef} className="relative hidden sm:block">
            <button type="button" data-testid="topnav-media-menu" aria-expanded={mediaOpen} aria-haspopup="menu"
              onClick={() => setMediaOpen((v) => !v)}
              className={framelessTrigger(mediaOpen)}>
              <ImageIcon className="h-3.5 w-3.5 text-neutral-500 dark:text-ink-muted" strokeWidth={1.6} aria-hidden="true" />
              <span>{t("nav.mediaMenu")}</span>
              <ChevronDown className={cn("h-3.5 w-3.5 text-neutral-500 dark:text-ink-muted transition-transform duration-fast", mediaOpen && "rotate-180")} strokeWidth={1.6} />
            </button>
            {mediaOpen && (
              <div role="menu" aria-label={t("nav.mediaMenu")} className="absolute left-0 top-full z-40 mt-1 w-48 rounded-xl border border-[#e8e5df] dark:border-hairline bg-surface p-1 shadow-popover animate-surface-enter">
                <button type="button" role="menuitem" onClick={() => { setMediaOpen(false); onSelectMediaAction("image"); }}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-xs text-ink-primary hover:bg-subtle">
                  <ImageIcon className="h-3.5 w-3.5 text-neutral-500 dark:text-ink-muted" strokeWidth={1.6} /><span>{t("nav.mediaImage")}</span>
                </button>
                <button type="button" role="menuitem" onClick={() => { setMediaOpen(false); onSelectMediaAction("video"); }}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-xs text-ink-primary hover:bg-subtle">
                  <Film className="h-3.5 w-3.5 text-neutral-500 dark:text-ink-muted" strokeWidth={1.6} /><span>{t("nav.mediaVideo")}</span>
                </button>
                <button type="button" role="menuitem" onClick={() => { setMediaOpen(false); onSelectMediaAction("slides"); }}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-xs text-ink-primary hover:bg-subtle">
                  <Presentation className="h-3.5 w-3.5 text-neutral-500 dark:text-ink-muted" strokeWidth={1.6} /><span>{t("nav.mediaSlides")}</span>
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

        {!hideWelcomeSignedOutPills && accountView && accountView.kind === "signed_out" && (
          <div data-testid="topnav-auth-pill" className="hidden sm:inline-flex items-center h-8 rounded-full border border-[#e8e5df] dark:border-hairline bg-surface text-xs overflow-hidden shrink-0">
            <button
              type="button"
              data-testid="topnav-sign-in-btn"
              disabled={Boolean(account?.local && account.busy)}
              onClick={() => {
                if (account && account.local && account.startSignIn) {
                  void account.startSignIn(account.status?.suggestedDeviceName?.trim() || t("account.defaultDeviceName"));
                } else {
                  openTool("settings");
                }
              }}
              className={cn("inline-flex items-center gap-1.5 h-full px-3 text-neutral-700 hover:text-neutral-900 hover:bg-black/5 dark:text-ink-secondary dark:hover:text-ink-primary dark:hover:bg-subtle disabled:opacity-60 duration-fast", PRESS_TRANSITION)}
            >
              {account?.local && account.busy && <Loader2 className="h-3 w-3 animate-spin shrink-0" aria-hidden="true" />}
              <span>{t("account.signInHero")}</span>
            </button>
            {account?.status?.pages.register && (
              <>
                <span aria-hidden="true" className="h-3.5 w-px bg-hairline" />
                {desktop ? (
                  <button type="button" data-testid="topnav-register-btn" className={topUpClass}
                    onClick={() => void ipc.openNoexpPage("register").catch((err) => { logWarn("account", "topnav_open_register_failed", err); openTool("settings"); })}>
                    {t("account.register")}
                  </button>
                ) : <a data-testid="topnav-register-btn" href={account.status.pages.register} target="_blank" rel="noopener noreferrer" className={topUpClass}>{t("account.register")}</a>}
              </>
            )}
          </div>
        )}

        {!isWelcomeHome && accountView?.kind === "signing_in" && account && (
          <div data-testid="topnav-signing-in-pill" className="h-8 rounded-full border border-[#e8e5df] dark:border-hairline bg-surface text-xs overflow-hidden shrink-0 inline-flex items-center">
            {desktop ? (
              <button
                type="button"
                disabled={!accountView.canOpen || accountView.phase !== "waiting_browser"}
                onClick={() => void ipc.noexpSignInOpen(accountView.loginId).catch((err) => { logWarn("account", "topnav_reopen_failed", err); openTool("settings"); })}
                className={cn("inline-flex items-center gap-1.5 h-full px-2.5 text-neutral-700 hover:text-neutral-900 hover:bg-black/5 dark:text-ink-secondary dark:hover:text-ink-primary dark:hover:bg-subtle disabled:opacity-60 duration-fast", PRESS_TRANSITION)}
              >
                <Loader2 className="h-3 w-3 animate-spin shrink-0" aria-hidden="true" />
                <span>{t("account.authorize")}</span>
              </button>
            ) : accountView.authorizeUrl ? (
              <a
                href={accountView.authorizeUrl}
                target="_blank"
                rel="noopener noreferrer"
                className={cn("inline-flex items-center gap-1.5 h-full px-2.5 text-neutral-700 hover:text-neutral-900 hover:bg-black/5 dark:text-ink-secondary dark:hover:text-ink-primary dark:hover:bg-subtle duration-fast", PRESS_TRANSITION)}
              >
                <Loader2 className="h-3 w-3 animate-spin shrink-0" aria-hidden="true" />
                <span>{t("account.authorize")}</span>
              </a>
            ) : (
              <span className="inline-flex items-center gap-1.5 h-full px-2.5 text-neutral-700 dark:text-ink-secondary">
                <Loader2 className="h-3 w-3 animate-spin shrink-0" aria-hidden="true" />
                <span>{t(SIGN_IN_PHASE_KEYS[accountView.phase])}</span>
              </span>
            )}
            <span aria-hidden="true" className="h-3.5 w-px bg-hairline" />
            <button
              type="button"
              disabled={Boolean(account.busy) || accountView.phase === "setting_up" || !account.cancel}
              onClick={() => void account.cancel?.()}
              className={cn(topUpClass, "disabled:opacity-50")}
            >
              {t("account.cancel")}
            </button>
          </div>
        )}

        {accountView && (accountView.kind === "balance_ok" || accountView.kind === "balance_low" || accountView.kind === "balance_unavailable") && (
          <div data-testid="topnav-balance-pill" data-balance-state={accountView.kind}
            className={cn("inline-flex items-center h-8 rounded-full border bg-surface text-xs overflow-hidden shrink-0", accountView.kind === "balance_low" ? "border-amber-500/45" : "border-[#e8e5df] dark:border-hairline")}>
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
              className={cn("inline-flex items-center gap-1.5 h-full px-2.5 whitespace-nowrap duration-fast hover:bg-black/5 dark:hover:bg-subtle focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/30", PRESS_TRANSITION, accountView.kind === "balance_low" ? "text-amber-700 dark:text-accent-warm font-medium" : "text-ink-primary")}>
              <span aria-hidden="true" className={cn("h-1.5 w-1.5 rounded-full shrink-0", accountView.kind === "balance_low" ? "bg-amber-500" : accountView.kind === "balance_ok" ? "bg-accent-emerald" : "bg-neutral-400")} />
              <span data-testid="topnav-balance-amount" className="font-mono tabular-nums">
                {accountView.kind === "balance_ok" || accountView.kind === "balance_low"
                  ? formatAccountMoney(accountView.summary.balance, accountView.summary.currency, locale)
                  : accountView.refreshing ? t("common.loading") : t("account.balanceUnavailableShort")}
              </span>
              {accountView.kind === "balance_low" && <span data-testid="topnav-low-balance-flag" className="hidden sm:inline text-[10.5px] font-medium text-amber-700 dark:text-accent-warm">· {t("account.lowBalanceShort")}</span>}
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

        {!hideWelcomeSignedOutPills && (accountView?.kind !== "signed_out" || gatewayConnected) && (showGateway || directoryLabel) && (
          <div data-testid="topnav-status-pill" className="hidden md:inline-flex items-center h-8 rounded-full border border-[#e8e5df] dark:border-hairline bg-surface text-xs text-neutral-600 dark:text-ink-secondary overflow-hidden">
            {showGateway && (
              <Tooltip align="end" label={!gatewayConnected ? t("nav.gatewayNotConfigured") : t("nav.gatewayConnected", { host: config?.gatewayBaseUrl || t("common.live") })}>
                <button type="button" onClick={() => toggleTool("settings")} className={segment}>
                  <span aria-hidden="true" className={cn("h-1.5 w-1.5 rounded-full shrink-0", gatewayConnected ? "bg-accent-emerald" : "bg-amber-500")} />
                  <span className={cn("truncate max-w-[10rem]", !gatewayConnected && "text-amber-700 dark:text-accent-warm")}>{gatewayConnected ? gatewayHost : t("nav.connectApi")}</span>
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
          <Button variant="ghost" size="icon" onClick={onToggleQuickTheme} className={calmIconBtn} aria-label={t("nav.toggleThemeAria")}>
            <ThemeIcon key={resolvedTheme} className="h-4 w-4 animate-icon-morph" strokeWidth={1.6} />
          </Button>
        </Tooltip>

        <Tooltip label={splitOpen ? t("nav.closeWorkspace") : t("nav.openWorkspace")} align="end">
          <Button variant="ghost" size="icon" onClick={onToggleSplit} aria-label={t("nav.toggleWorkspaceAria")} aria-expanded={splitOpen}
            className={cn("relative", calmIconBtn, splitOpen && "bg-black/[0.06] text-neutral-900 dark:bg-subtle dark:text-ink-primary")}>
            <PanelRight className="h-4 w-4" strokeWidth={1.6} />
            {!splitOpen && (pendingApprovalCount > 0 || hasReadyArtifact) && (
              <span className={cn("absolute top-1 right-1 h-1.5 w-1.5 rounded-full", pendingApprovalCount > 0 ? "bg-accent-rose" : "bg-neutral-500")} />
            )}
          </Button>
        </Tooltip>
      </div>
    </header>
  );
}
