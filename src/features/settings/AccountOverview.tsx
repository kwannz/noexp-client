import type { AccountSummary } from "@/core/bindings";
import { useI18n } from "@/core/i18n";

/** Amounts come only from the account endpoint. Zero usage is an explicit empty state. */
export function AccountOverview({ summary }: { summary: AccountSummary }) {
  const { locale, t } = useI18n();
  const money = (amount: number) => new Intl.NumberFormat(locale, {
    style: "currency", currency: summary.currency, maximumFractionDigits: 8,
  }).format(amount);
  const integer = (value: number) => new Intl.NumberFormat(locale).format(value);
  const low = summary.lowBalanceThreshold !== null && summary.balance < summary.lowBalanceThreshold;
  const credit = summary.betaCredit;
  return <div className="space-y-2 text-xs" data-testid="account-overview">
    <dl className="grid grid-cols-2 gap-3 rounded-lg bg-subtle p-3">
      <div><dt className="text-ink-secondary">{t("account.balance")}</dt><dd className="mt-1 text-lg font-semibold tabular-nums">{money(summary.balance)}</dd></div>
      <div><dt className="text-ink-secondary">{t("account.monthCharge")}</dt><dd className="mt-1 text-lg font-semibold tabular-nums">{money(summary.month.actualCost)}</dd></div>
      <div><dt className="text-ink-secondary">{t("account.requests")}</dt><dd className="tabular-nums">{integer(summary.month.requests)}</dd></div>
      <div><dt className="text-ink-secondary">{t("account.tokens")}</dt><dd className="tabular-nums">{integer(summary.month.totalTokens)}</dd></div>
    </dl>
    {low && <p role="status" data-testid="account-low-balance" className="text-accent-warm">{t("account.lowBalance", { threshold: money(summary.lowBalanceThreshold!) })}</p>}
    {summary.month.requests === 0 && <p data-testid="account-empty-usage" className="text-ink-secondary">{t("account.emptyUsage")}</p>}
    <p className="text-ink-secondary">{t("account.asOf", { date: summary.month.asOf, timezone: summary.month.timezone })}</p>
    <p className="text-ink-muted">{t("account.usageDelay")}</p>
    {summary.appGroup && <p className="text-ink-secondary">{t("account.group", { name: summary.appGroup.name })}</p>}
    <p className="text-ink-secondary">{credit.status === "granted" && credit.amount !== null
      ? t("account.creditGranted", { amount: money(credit.amount) })
      : credit.status === "budget_exhausted" ? t("account.creditExhausted")
        : credit.status === "not_granted" ? t("account.creditNotGranted")
          : credit.status === "disabled" ? t("account.creditDisabled") : t("account.creditUnavailable")}</p>
  </div>;
}
