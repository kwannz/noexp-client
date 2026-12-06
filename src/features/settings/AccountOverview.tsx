/**
 * 职责：设置抽屉内 NOEXP 账户实时余额、本月用量与试用额度总览。
 * 边界与依赖：归属 `src/features/settings/`，依赖 `@/core/account/accountFlow` 与 `@/core/i18n`。
 * 核心不变量/约束：所有数值严格取自账户接口响应，零请求时显式渲染空态提示。
 */
import { describeBetaCredit, formatAccountMoney } from "@/core/account/accountFlow";
import type { AccountSummary } from "@/core/bindings";
import { useI18n } from "@/core/i18n";

export function AccountOverview({ summary }: { summary: AccountSummary }) {
  const { locale, t } = useI18n();
  const money = (amount: number) => formatAccountMoney(amount, summary.currency, locale, 8);
  const integer = (value: number) => new Intl.NumberFormat(locale).format(value);
  const low = (summary.lowBalanceThreshold !== null && summary.balance < summary.lowBalanceThreshold)
    || (summary.lowBalanceThreshold === null && summary.balance <= 0);
  const hasMonthlyUsage = summary.month.requests > 0;
  const saved = hasMonthlyUsage && summary.month.cost > summary.month.actualCost && summary.month.cost > 0
    ? summary.month.cost - summary.month.actualCost
    : 0;
  const offPct = saved > 0 ? Math.round((saved / summary.month.cost) * 100) : 0;
  return <div className="space-y-2 text-xs" data-testid="account-overview">
    <dl className="grid grid-cols-2 gap-3 rounded-lg bg-subtle p-3">
      <div><dt className="text-ink-secondary">{t("account.balance")}</dt><dd className="mt-1 text-lg font-semibold tabular-nums">{money(summary.balance)}</dd></div>
      <div>
        <dt className="text-ink-secondary">{t("account.monthCharge")}</dt>
        <dd className="mt-1 text-lg font-semibold tabular-nums">{money(summary.month.actualCost)}</dd>
        {saved > 0 && offPct > 0 && offPct < 100 && (
          <p className="mt-0.5 text-[11px] text-accent-emerald tabular-nums" data-testid="account-month-saved">
            {t("account.monthSaved", { saved: money(saved), offPct: String(offPct) })}
          </p>
        )}
      </div>
      {hasMonthlyUsage && summary.month.cost > 0 && (
        <div className="col-span-2"><dt className="text-ink-secondary">{t("account.monthStandardCost")}</dt><dd className="tabular-nums">{money(summary.month.cost)}</dd></div>
      )}
      <div><dt className="text-ink-secondary">{t("account.requests")}</dt><dd className="tabular-nums">{integer(summary.month.requests)}</dd></div>
      <div><dt className="text-ink-secondary">{t("account.tokens")}</dt><dd className="tabular-nums">{integer(summary.month.totalTokens)}</dd></div>
    </dl>
    {low && (
      <p role="status" data-testid="account-low-balance" className="text-accent-warm">
        {summary.lowBalanceThreshold !== null
          ? t("account.lowBalance", { threshold: money(summary.lowBalanceThreshold) })
          : t("account.lowBalanceShort")}
      </p>
    )}
    {summary.month.requests === 0 && <p data-testid="account-empty-usage" className="text-ink-secondary">{t("account.emptyUsage")}</p>}
    <p className="text-ink-secondary">{t("account.asOf", { date: summary.month.asOf, timezone: summary.month.timezone })}</p>
    <p className="text-ink-muted">{t("account.usageDelay")}</p>
    {summary.appGroup && <p className="text-ink-secondary">{t("account.group", { name: summary.appGroup.name })}</p>}
    <p className="text-ink-secondary">{describeBetaCredit(summary, locale, t, 8)}</p>
  </div>;
}
