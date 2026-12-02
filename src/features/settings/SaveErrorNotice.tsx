import { AlertCircle } from "lucide-react";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";

/**
 * Why a Settings action was refused, shown next to the fields it concerns: the drawer's save
 * (default test id) and the account section's status read and gateway-page opening.
 */
export function SaveErrorNotice({
  error,
  testId = "settings-save-error",
}: {
  error: unknown;
  testId?: string;
}) {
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
