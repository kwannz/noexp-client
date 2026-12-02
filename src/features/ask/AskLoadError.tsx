import { useState } from "react";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { Button, InlineNotice } from "@/ui/primitives";
import { usePendingAsks } from "@/features/ask/store";

/**
 * Shown where approvals appear when the waiting requests could not be read. The backend is still
 * blocked on them, so the user is told and can read them again instead of seeing nothing to answer.
 */
export function AskLoadError() {
  const { t } = useI18n();
  const loadError = usePendingAsks((s) => s.loadError);
  const [retrying, setRetrying] = useState(false);
  if (loadError === null) return null;
  const retry = () => {
    setRetrying(true);
    void usePendingAsks.getState().load().finally(() => setRetrying(false));
  };
  return (
    <div className="fixed bottom-5 left-5 z-[70] w-[440px] max-w-[calc(100vw-24px)] bg-canvas rounded-xl shadow-popover">
      <InlineNotice
        tone="error"
        action={
          <Button size="xs" variant="danger" disabled={retrying} onClick={retry}>
            {t("common.retry")}
          </Button>
        }
      >
        {t("ask.loadFailed", { error: describeAppError(loadError, t).summary })}
      </InlineNotice>
    </div>
  );
}
