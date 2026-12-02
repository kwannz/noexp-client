import { useEffect, useState } from "react";
import { AlertCircle, Loader2 } from "lucide-react";
import type { AccountStatus } from "@/core/bindings";
import { describeAppError, parseAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { ipc } from "@/core/transport";
import { Button } from "@/ui/primitives";
import { copyToClipboard } from "@/ui/utils";

interface AccountStatusState {
  status: AccountStatus | null;
  loadError: unknown;
}

/** EXT-OPEN-01: reads the account status (no network request) each time Settings opens. */
export function useAccountStatus(open: boolean): AccountStatusState {
  const [state, setState] = useState<AccountStatusState>({ status: null, loadError: null });
  useEffect(() => {
    if (!open) return;
    let current = true;
    setState({ status: null, loadError: null });
    ipc.noexpAccountStatus().then(
      (status) => { if (current) setState({ status, loadError: null }); },
      (loadError: unknown) => { if (current) setState({ status: null, loadError }); },
    );
    return () => { current = false; };
  }, [open]);
  return state;
}

function ErrorNotice({ error, testId }: { error: unknown; testId: string }) {
  const { t } = useI18n();
  const view = describeAppError(error, t);
  return (
    <div
      role="alert"
      data-testid={testId}
      className="rounded-lg border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-2.5 py-1.5 text-[11px] text-accent-rose flex items-start gap-1.5"
    >
      <AlertCircle className="h-3.5 w-3.5 shrink-0 mt-0.5" />
      <span className="break-words">
        {view.summary} {view.nextStep}
        <span className="ml-1 font-mono text-ink-muted">{view.code}</span>
      </span>
    </div>
  );
}

interface AccountSectionProps extends AccountStatusState {
  /** The desktop window opens gateway pages through the system launcher; the Web shell links to them. */
  desktop: boolean;
}

/** The NOEXP account section of Settings. For now it offers the gateway's top-up page. */
export function AccountSection({ status, loadError, desktop }: AccountSectionProps) {
  const { t } = useI18n();
  const [opening, setOpening] = useState(false);
  const [openError, setOpenError] = useState<unknown>(null);
  const [copied, setCopied] = useState(false);

  const openPurchase = async () => {
    setOpening(true);
    setOpenError(null);
    setCopied(false);
    try {
      await ipc.openNoexpPage("purchase");
    } catch (err) {
      setOpenError(err);
    } finally {
      setOpening(false);
    }
  };

  const copyPurchaseLink = async () => {
    if (status) setCopied(await copyToClipboard(status.pages.purchase));
  };

  return (
    <section
      aria-busy={!status && !loadError}
      data-testid="account-section"
      className="rounded-xl bg-elevated/70 border border-hairline p-4 space-y-2"
    >
      <div className="flex items-center justify-between gap-3">
        <h3 className="text-[13px] font-medium text-ink-primary">{t("account.title")}</h3>
        {status && (desktop ? (
          <Button variant="outline" size="sm" disabled={opening} onClick={() => void openPurchase()}>
            {opening && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            {t("account.purchase")}
          </Button>
        ) : (
          <a
            href={status.pages.purchase}
            target="_blank"
            rel="noopener noreferrer"
            className="inline-flex h-7 items-center rounded-[6px] border border-hairline px-2.5 text-xs font-medium text-ink-primary hover:bg-subtle hover:border-strong"
          >
            {t("account.purchase")}
          </a>
        ))}
      </div>
      {loadError != null && <ErrorNotice error={loadError} testId="account-status-error" />}
      {openError != null && (
        <div className="space-y-1.5">
          <ErrorNotice error={openError} testId="account-open-error" />
          {status && parseAppError(openError).code === "ACC-116" && (
            <div className="flex items-center gap-2 text-[11px]">
              <span className="min-w-0 truncate font-mono text-ink-secondary select-all">
                {status.pages.purchase}
              </span>
              <Button variant="ghost" size="xs" onClick={() => void copyPurchaseLink()}>
                {copied ? t("account.linkCopied") : t("account.copyLink")}
              </Button>
            </div>
          )}
        </div>
      )}
    </section>
  );
}
