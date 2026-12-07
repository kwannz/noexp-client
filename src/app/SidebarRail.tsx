/**
 * 职责：侧栏折叠时保留 50px CREAO 风格极简图标导航、品牌黑方标、圆形新建对话、搜索、创建群聊与底部账户/设置入口。
 * 边界与依赖：仅消费现有工具注册表与布局状态，不另建功能入口清单。
 * 核心不变量：宽度恒定 50px；只在桌面折叠态挂载，与展开侧栏互斥；每个工具仅挂载唯一 `data-tool-entry`。
 */
import { Loader2, PanelLeft, PanelRight, Plus, Search, User, Users } from "lucide-react";
import { useI18n } from "@/core/i18n";
import { useLayoutStore } from "@/core/layoutStore";
import { BrandMark } from "@/ui/BrandMark";
import { Button, Tooltip } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import { SIDEBAR_FOOTER_TOOLS, toggleTool, toolsWithEntry } from "./toolRegistry";
import type { SidebarAccountSummary } from "./SidebarNav";

export function SidebarRail({
  side = "left",
  onExpand,
  onNewChat,
  onOpenSearch,
  onCreateGroupRoom,
  accountSummary,
}: {
  side?: "left" | "right";
  onExpand: () => void;
  onNewChat: () => void;
  onOpenSearch?: () => void;
  onCreateGroupRoom?: () => void;
  accountSummary?: SidebarAccountSummary;
}) {
  const { t } = useI18n();
  const active = useLayoutStore((state) => state.activeDrawer ?? state.activePage);
  const tooltipAlign = side === "right" ? "end" : "start";
  const ExpandIcon = side === "right" ? PanelRight : PanelLeft;
  const canDirectSignIn = Boolean(!accountSummary?.signedIn && accountSummary?.canSignIn && accountSummary?.onSignIn);
  const signingIn = Boolean(canDirectSignIn && accountSummary?.signingIn);
  const showSpinner = canDirectSignIn && (signingIn || Boolean(accountSummary?.busy));
  const accountInitial = accountSummary?.signedIn && accountSummary.email?.trim()
    ? accountSummary.email.trim().charAt(0).toUpperCase()
    : null;
  const accountLabel = accountSummary?.signedIn
    ? [accountSummary.email?.trim(), accountSummary.balanceLabel?.trim()].filter(Boolean).join(" · ") || "NOEXP"
    : t("account.signInHero");

  return (
    <nav
      aria-label={t("nav.rail")}
      data-testid="sidebar-rail"
      className="flex w-[50px] min-w-[50px] shrink-0 flex-col items-center gap-1.5 border-x border-hairline bg-sidebar py-3"
    >
      <Tooltip label={t("nav.showSidebar")} align={tooltipAlign}>
        <button
          type="button"
          onClick={onExpand}
          aria-label={t("nav.showSidebar")}
          className="mb-1.5 grid h-8 w-8 shrink-0 place-items-center rounded-lg bg-[#18181b] text-white hover:bg-[#27272a] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30"
        >
          <BrandMark size={16} inverted />
        </button>
      </Tooltip>

      <Tooltip label={t("sidebar.newChat")} align={tooltipAlign}>
        <Button
          size="icon"
          variant="ghost"
          onClick={onNewChat}
          aria-label={t("sidebar.newChat")}
          className="h-8 w-8 rounded-full border border-[#e5e2dc] dark:border-hairline bg-surface text-neutral-800 hover:bg-black/5 hover:text-neutral-950 dark:text-ink-primary dark:hover:bg-subtle"
        >
          <Plus className="h-4 w-4" strokeWidth={1.8} />
        </Button>
      </Tooltip>

      {onOpenSearch && (
        <Tooltip label={t("sidebar.searchAria")} align={tooltipAlign}>
          <Button
            size="icon"
            variant="ghost"
            onClick={onOpenSearch}
            aria-label={t("sidebar.searchAria")}
            className="text-neutral-600 hover:text-neutral-900 hover:bg-black/5 dark:text-ink-sidebar dark:hover:text-ink-primary"
          >
            <Search className="h-4 w-4" strokeWidth={1.6} />
          </Button>
        </Tooltip>
      )}

      {onCreateGroupRoom && (
        <Tooltip label={t("sidebar.createRoom")} align={tooltipAlign}>
          <Button
            size="icon"
            variant="ghost"
            onClick={onCreateGroupRoom}
            aria-label={t("sidebar.createRoom")}
            className="text-neutral-600 hover:text-neutral-900 hover:bg-black/5 dark:text-ink-sidebar dark:hover:text-ink-primary"
          >
            <Users className="h-4 w-4" strokeWidth={1.6} />
          </Button>
        </Tooltip>
      )}

      <div className="mt-1 flex min-h-0 flex-1 flex-col gap-1.5 overflow-visible">
        {[...toolsWithEntry("sidebar"), ...toolsWithEntry("sidebar-more")].map((tool) => (
          <Tooltip key={tool.id} label={t(tool.labelKey)} align={tooltipAlign}>
            <Button
              size="icon"
              variant="ghost"
              data-tool-entry={tool.id}
              aria-label={t(tool.labelKey)}
              aria-pressed={active === tool.id}
              onClick={() => toggleTool(tool.id)}
              className={cn(
                "text-neutral-600 hover:text-neutral-900 hover:bg-black/5 dark:text-ink-sidebar dark:hover:text-ink-primary",
                active === tool.id && "bg-sidebar-active text-ink-sidebar-active",
              )}
            >
              <tool.icon className="h-4 w-4" strokeWidth={1.6} />
            </Button>
          </Tooltip>
        ))}
      </div>

      <Tooltip label={t("nav.showSidebar")} align={tooltipAlign}>
        <Button
          size="icon"
          variant="ghost"
          onClick={onExpand}
          aria-label={t("nav.showSidebar")}
          className="text-neutral-500 hover:text-neutral-900 hover:bg-black/5 dark:text-ink-muted dark:hover:text-ink-primary"
        >
          <ExpandIcon className="h-3.5 w-3.5" strokeWidth={1.6} />
        </Button>
      </Tooltip>

      <Tooltip label={accountLabel} align={tooltipAlign} side="top">
        <button
          type="button"
          disabled={canDirectSignIn && Boolean(accountSummary?.busy)}
          onClick={() => {
            if (canDirectSignIn && !signingIn) {
              accountSummary?.onSignIn?.();
            } else {
              toggleTool("settings");
            }
          }}
          aria-label={accountLabel}
          className={cn(
            "grid h-7 w-7 shrink-0 place-items-center rounded-full text-[11px] font-semibold transition-colors disabled:opacity-60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
            accountSummary?.signedIn
              ? "bg-[#1f1f1f] text-white hover:bg-[#333333] dark:bg-primary dark:text-primary-ink"
              : "border border-[#e5e2dc] dark:border-hairline bg-surface text-neutral-600 hover:text-neutral-900 dark:text-ink-secondary",
          )}
        >
          {showSpinner
            ? <Loader2 className="h-3.5 w-3.5 animate-spin" strokeWidth={1.6} />
            : (accountInitial ?? <User className="h-3.5 w-3.5" strokeWidth={1.6} />)}
        </button>
      </Tooltip>

      {SIDEBAR_FOOTER_TOOLS.map((tool) => (
        <tool.button
          key={tool.id}
          tool={tool}
          active={active === tool.id}
          tooltipSide="top"
          tooltipAlign={tooltipAlign}
          onClick={() => toggleTool(tool.id)}
        />
      ))}
    </nav>
  );
}
