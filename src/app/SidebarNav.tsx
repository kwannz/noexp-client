/**
 * 职责：侧边栏工具行、“更多”展开菜单（语言切换、布局翻转/重置与次级工具）以及底部真实 NOEXP 账户摘要与设置入口。
 * 边界与依赖：归属 `src/app/`，由 `./toolRegistry` 单一数据源驱动，不自持有独立工具定义（ADR-019）。
 * 核心不变量/约束：菜单内联展开避免滚动裁剪；支持方向键循环导航与 `Escape` 焦点归还；底部不暴露原始 `127.0.0.1` 调试端口；零 `as` 断言。
 */
import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { ChevronRight, Languages, MoreHorizontal, PanelLeft, PanelRight, RotateCcw, User } from "lucide-react";
import { LOCALE_OPTIONS, useI18n } from "@/core/i18n";
import { useLayoutStore } from "@/core/layoutStore";
import { isTauriRuntime } from "@/core/transport";
import { sidebarRowClass } from "@/ui/sidebarRow";
import { cn } from "@/ui/utils";
import { SIDEBAR_FOOTER_TOOLS, toggleTool, toolsWithEntry } from "@/app/toolRegistry";

interface SidebarNavProps {
  beforeOpen: () => void;
}

export interface SidebarAccountSummary {
  email?: string | null;
  balanceLabel?: string | null;
  signedIn: boolean;
}

interface SidebarFooterProps extends SidebarNavProps {
  accountSummary?: SidebarAccountSummary;
}

function tr(locale: string, en: string, zhCN: string, zhTW: string): string {
  if (locale === "zh-CN") return zhCN;
  if (locale === "zh-TW") return zhTW;
  return en;
}

export function SidebarToolRows({ beforeOpen }: SidebarNavProps) {
  const { t } = useI18n();
  const activeDrawer = useLayoutStore((s) => s.activeDrawer ?? s.activePage);
  return (
    <>
      {toolsWithEntry("sidebar").map((tool) => {
        const Icon = tool.icon;
        const active = activeDrawer === tool.id;
        return (
          <button key={tool.id} type="button" data-tool-entry={tool.id} data-testid={`sidebar-tool-${tool.id}`}
            aria-pressed={active} onClick={() => { beforeOpen(); toggleTool(tool.id); }} className={sidebarRowClass(active)}>
            <Icon className="h-4 w-4 shrink-0" strokeWidth={1.6} aria-hidden="true" />
            <span className="min-w-0 flex-1 truncate">{t(tool.labelKey)}</span>
          </button>
        );
      })}
    </>
  );
}

interface SidebarMoreProps extends SidebarNavProps {
  onFlipSide?: () => void;
  onResetLayout?: () => void;
  side: "left" | "right";
}

export function SidebarMoreMenu({ beforeOpen, onFlipSide, onResetLayout, side }: SidebarMoreProps) {
  const { t, locale, setLocale } = useI18n();
  const activeDrawer = useLayoutStore((s) => s.activeDrawer ?? s.activePage);
  const [open, setOpen] = useState(false);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const menuId = useId();
  const tools = toolsWithEntry("sidebar-more");
  const lit = tools.some((tool) => tool.id === activeDrawer);

  useEffect(() => {
    if (!open) return;
    requestAnimationFrame(() => menuRef.current?.querySelector<HTMLElement>('[role^="menuitem"]')?.focus());
    const onPointerDown = (e: MouseEvent) => {
      const target = e.target;
      if (!(target instanceof Node)) return;
      if (menuRef.current?.contains(target) || triggerRef.current?.contains(target)) return;
      setOpen(false);
    };
    document.addEventListener("mousedown", onPointerDown);
    return () => document.removeEventListener("mousedown", onPointerDown);
  }, [open]);

  const close = () => {
    setOpen(false);
    triggerRef.current?.focus({ preventScroll: true });
  };
  const onMenuKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const items = [...(menuRef.current?.querySelectorAll<HTMLElement>('[role^="menuitem"]') ?? [])];
    const at = document.activeElement instanceof HTMLElement ? items.indexOf(document.activeElement) : -1;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      items[(at + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length]?.focus();
    } else if (e.key === "Home" || e.key === "End") {
      e.preventDefault();
      items[e.key === "Home" ? 0 : items.length - 1]?.focus();
    }
  };
  const itemClass = (active = false) => sidebarRowClass(active, "h-7 text-xs");
  const FlipIcon = side === "right" ? PanelLeft : PanelRight;

  return (
    <div className="relative">
      <button ref={triggerRef} type="button" data-testid="sidebar-more-trigger" aria-haspopup="menu"
        aria-expanded={open} aria-controls={open ? menuId : undefined}
        onClick={() => setOpen((v) => !v)} className={sidebarRowClass(open || lit)}>
        <MoreHorizontal className="h-4 w-4 shrink-0" strokeWidth={1.6} aria-hidden="true" />
        <span className="min-w-0 flex-1 truncate">{t("nav.more")}</span>
        <ChevronRight className={cn("h-3.5 w-3.5 shrink-0 text-ink-muted transition-transform duration-fast", open && "rotate-90")} strokeWidth={1.6} aria-hidden="true" />
      </button>
      {open && (
        <div ref={menuRef} id={menuId} role="menu" aria-label={t("nav.more")} data-testid="sidebar-more-menu"
          onKeyDown={onMenuKey} className="absolute left-0 right-0 top-full z-40 mt-1 rounded-xl border border-hairline bg-surface p-1.5 shadow-popover space-y-0.5 animate-surface-enter">
          {tools.map((tool) => {
            const Icon = tool.icon;
            return (
              <button key={tool.id} type="button" role="menuitem" data-tool-entry={tool.id}
                onClick={() => { close(); beforeOpen(); toggleTool(tool.id); }} className={itemClass(activeDrawer === tool.id)}>
                <Icon className="h-3.5 w-3.5 shrink-0" strokeWidth={1.6} aria-hidden="true" />
                <span className="min-w-0 flex-1 truncate">{t(tool.labelKey)}</span>
              </button>
            );
          })}
          <div role="group" aria-label={t("nav.languageLabel")} className="pt-1">
            <div className="flex items-center gap-1.5 px-2 pb-1 font-display text-xs uppercase tracking-wider text-ink-muted">
              <Languages className="h-3 w-3" strokeWidth={1.6} aria-hidden="true" />
              <span>{t("nav.languageLabel")}</span>
            </div>
            <div className="grid grid-cols-3 gap-1 px-1">
              {LOCALE_OPTIONS.map((opt) => {
                const selected = opt.code === locale;
                return (
                  <button key={opt.code} type="button" role="menuitemradio" aria-checked={selected}
                    onClick={() => { setLocale(opt.code); close(); }}
                    className={cn(
                      "h-6 rounded-md border text-xs transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
                      selected ? "bg-sidebar-active border-strong text-ink-sidebar-active font-medium" : "border-hairline text-ink-sidebar hover:bg-sidebar-hover",
                    )}>
                    {opt.shortLabel}
                  </button>
                );
              })}
            </div>
          </div>
          {(onFlipSide || onResetLayout) && <div className="my-1 border-t border-hairline" />}
          {onFlipSide && (
            <button type="button" role="menuitem" onClick={() => { close(); onFlipSide(); }} className={itemClass()}>
              <FlipIcon className="h-3.5 w-3.5 shrink-0" strokeWidth={1.6} aria-hidden="true" />
              <span className="min-w-0 flex-1 truncate">{t("layout.flipSidebar")}</span>
            </button>
          )}
          {onResetLayout && (
            <button type="button" role="menuitem" onClick={() => { close(); onResetLayout(); }} className={itemClass()}>
              <RotateCcw className="h-3.5 w-3.5 shrink-0" strokeWidth={1.6} aria-hidden="true" />
              <span className="min-w-0 flex-1 truncate">{t("layout.resetLayout")}</span>
            </button>
          )}
        </div>
      )}
    </div>
  );
}

export function SidebarFooter({ beforeOpen, accountSummary }: SidebarFooterProps) {
  const { t, locale } = useI18n();
  const activeDrawer = useLayoutStore((s) => s.activeDrawer ?? s.activePage);
  const signedIn = Boolean(accountSummary?.signedIn);
  const email = accountSummary?.email?.trim() || null;
  const balanceLabel = accountSummary?.balanceLabel?.trim() || null;
  const initial = signedIn && email ? email.charAt(0).toUpperCase() : null;
  const primaryLabel = signedIn
    ? (email ?? "NOEXP")
    : tr(locale, "Sign in", "登录 NOEXP", "登入 NOEXP");
  const secondaryLabel = signedIn
    ? (balanceLabel ?? tr(locale, "NOEXP Account", "NOEXP 账号", "NOEXP 帳號"))
    : (isTauriRuntime()
      ? t("nav.runsInDesktop")
      : tr(locale, "Connect account & balance", "连接账号与实时余额", "連結帳號與即時餘額"));

  return (
    <div className="shrink-0 flex items-center gap-2.5 border-t border-hairline/70 px-3 py-2.5 bg-sidebar">
      <button
        type="button"
        data-testid="sidebar-account-summary"
        onClick={() => { beforeOpen(); toggleTool("settings"); }}
        className="flex min-w-0 flex-1 items-center gap-2.5 rounded-lg py-0.5 text-left hover:bg-sidebar-hover transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/25"
      >
        <span
          className={cn(
            "grid h-7 w-7 shrink-0 place-items-center rounded-full text-xs font-semibold",
            signedIn
              ? "bg-[#1f1f1f] text-white dark:bg-primary dark:text-primary-ink"
              : "border border-[#e5e2dc] dark:border-hairline bg-surface text-neutral-600 dark:text-ink-sidebar-active",
          )}
          aria-hidden="true"
        >
          {initial ?? <User className="h-3.5 w-3.5" strokeWidth={1.6} />}
        </span>
        <span className="min-w-0 flex-1">
          <span className="block truncate text-[13px] font-medium text-ink-sidebar-active">{primaryLabel}</span>
          <span className="block truncate text-[11px] text-ink-muted tabular-nums" title={secondaryLabel}>{secondaryLabel}</span>
        </span>
      </button>
      {SIDEBAR_FOOTER_TOOLS.map((tool) => (
        <tool.button key={tool.id} tool={tool} active={activeDrawer === tool.id} tooltipSide="top"
          onClick={() => { beforeOpen(); toggleTool(tool.id); }} />
      ))}
    </div>
  );
}
