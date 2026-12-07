/**
 * 职责：侧边栏工具行，以及两行式底部真实 NOEXP 账户摘要、注册入口与反馈/设置图标入口。
 * 边界与依赖：归属 `src/app/`，由 `./toolRegistry` 单一数据源驱动，不自持有独立工具定义（ADR-019）。
 * 核心不变量/约束：232px 侧栏下底部两行不横向溢出；注册入口仅在未登录且有链接时显示；零 `as` 断言。
 */
import { Loader2, User } from "lucide-react";
import { useI18n } from "@/core/i18n";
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
  canSignIn?: boolean;
  signingIn?: boolean;
  busy?: boolean;
  registerUrl?: string | null;
  onSignIn?: () => void;
  onCancelSignIn?: () => void;
  onRegister?: () => void;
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

export function SidebarFooter({ beforeOpen, accountSummary }: SidebarFooterProps) {
  const { t, locale } = useI18n();
  const activeDrawer = useLayoutStore((s) => s.activeDrawer ?? s.activePage);
  const desktop = isTauriRuntime();
  const signedIn = Boolean(accountSummary?.signedIn);
  const canDirectSignIn = Boolean(!signedIn && accountSummary?.canSignIn && accountSummary?.onSignIn);
  const signingIn = Boolean(canDirectSignIn && accountSummary?.signingIn);
  const busy = Boolean(accountSummary?.busy);
  const email = accountSummary?.email?.trim() || null;
  const balanceLabel = accountSummary?.balanceLabel?.trim() || null;
  const registerUrl = accountSummary?.registerUrl?.trim() || "";
  const initial = signedIn && email ? email.charAt(0).toUpperCase() : null;
  const primaryLabel = signedIn
    ? (email ?? "NOEXP")
    : tr(locale, "Sign in", "登录 NOEXP", "登入 NOEXP");
  const secondaryLabel = signedIn
    ? (balanceLabel ?? tr(locale, "NOEXP Account", "NOEXP 账号", "NOEXP 帳號"))
    : (desktop
      ? t("nav.runsInDesktop")
      : tr(locale, "Connect account & balance", "连接账号与实时余额", "連結帳號與即時餘額"));

  return (
    <div className="flex flex-col gap-1.5 border-t border-hairline/70 px-2.5 py-2 bg-sidebar">
      <div className="flex items-center gap-1.5">
        {signingIn ? (
          <div
            data-testid="sidebar-account-summary"
            className="flex min-w-0 flex-1 items-center gap-2 rounded-lg py-0.5 text-left"
          >
            <span
              className="grid h-7 w-7 shrink-0 place-items-center rounded-full border border-[#e5e2dc] dark:border-hairline bg-surface text-neutral-600 dark:text-ink-sidebar-active"
              aria-hidden="true"
            >
              <Loader2 className="h-3.5 w-3.5 animate-spin" strokeWidth={1.6} />
            </span>
            <span className="min-w-0 flex-1 truncate text-xs font-medium text-ink-sidebar-active">
              {tr(locale, "Waiting for browser…", "等待浏览器授权…", "等待瀏覽器授權…")}
            </span>
            {accountSummary?.onCancelSignIn && (
              <button
                type="button"
                disabled={busy}
                onClick={() => accountSummary.onCancelSignIn?.()}
                className="shrink-0 h-6 px-2 rounded-md border border-hairline bg-surface text-[11px] font-medium text-ink-secondary hover:bg-sidebar-hover hover:text-ink-primary disabled:opacity-50 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/25"
              >
                {t("account.cancel")}
              </button>
            )}
          </div>
        ) : (
          <button
            type="button"
            data-testid="sidebar-account-summary"
            disabled={canDirectSignIn && busy}
            onClick={() => {
              if (canDirectSignIn) {
                accountSummary?.onSignIn?.();
              } else {
                beforeOpen();
                toggleTool("settings");
              }
            }}
            className="flex min-w-0 flex-1 items-center gap-2.5 rounded-lg py-0.5 text-left hover:bg-sidebar-hover disabled:opacity-60 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/25"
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
              {canDirectSignIn && busy
                ? <Loader2 className="h-3.5 w-3.5 animate-spin" strokeWidth={1.6} />
                : (initial ?? <User className="h-3.5 w-3.5" strokeWidth={1.6} />)}
            </span>
            <span className="min-w-0 flex-1">
              <span className="block truncate text-[13px] font-medium text-ink-sidebar-active">{primaryLabel}</span>
              <span className="block truncate text-[11px] text-ink-muted tabular-nums" title={secondaryLabel}>{secondaryLabel}</span>
            </span>
          </button>
        )}
        <div className="flex shrink-0 items-center gap-0.5">
          {SIDEBAR_FOOTER_TOOLS.map((tool) => (
            <tool.button key={tool.id} tool={tool} active={activeDrawer === tool.id} tooltipSide="top"
              onClick={() => { beforeOpen(); toggleTool(tool.id); }} />
          ))}
        </div>
      </div>
      {!signedIn && registerUrl && (
        desktop ? (
          <button
            type="button"
            data-testid="sidebar-register-btn"
            onClick={() => { beforeOpen(); accountSummary?.onRegister?.(); }}
            className="min-h-6 w-full rounded-md border border-hairline bg-surface px-2 py-1 text-[11px] font-medium text-ink-secondary hover:bg-sidebar-hover hover:text-ink-primary transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/25"
          >
            {t("account.register")}
          </button>
        ) : (
          <a
            data-testid="sidebar-register-btn"
            href={registerUrl}
            target="_blank"
            rel="noopener noreferrer"
            className="inline-flex min-h-6 w-full items-center justify-center rounded-md border border-hairline bg-surface px-2 py-1 text-center text-[11px] font-medium text-ink-secondary hover:bg-sidebar-hover hover:text-ink-primary transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/25"
          >
            {t("account.register")}
          </a>
        )
      )}
    </div>
  );
}
