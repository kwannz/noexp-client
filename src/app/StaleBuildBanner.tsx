import { useSyncExternalStore } from "react";
import { useI18n } from "@/core/i18n";
import { getStaleBuild, subscribeStaleBuild } from "@/core/transport/httpShell";

/**
 * Shown once the server serves a different build than the one running in this page (the event
 * stream has stopped by then). Stays until the page reloads; there is no way to dismiss it.
 */
export function StaleBuildBanner() {
  const { t } = useI18n();
  const stale = useSyncExternalStore(subscribeStaleBuild, getStaleBuild, getStaleBuild);
  if (!stale) return null;
  return (
    <div role="alert" className="flex items-center justify-between gap-2 bg-[var(--accent-warm-soft)] px-4 py-2 text-xs text-ink-primary">
      <span>{t("staleBuild.message")}</span>
      <button type="button" onClick={() => window.location.reload()} className="rounded-md border border-hairline bg-surface px-2.5 py-1 font-medium">{t("staleBuild.reload")}</button>
    </div>
  );
}
