import { useEffect, useState } from "react";
import type { StartupCleanupFailure, WorktreeCleanupStep } from "@/core/bindings";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { logError } from "@/core/log";
import { ipc } from "@/core/transport";

const STEP_LABEL: Record<WorktreeCleanupStep, TranslationKey> = {
  scan: "worktreeCleanup.step.scan",
  worktreeRemove: "worktreeCleanup.step.worktreeRemove",
  worktreePrune: "worktreeCleanup.step.worktreePrune",
  branchLookup: "worktreeCleanup.step.branchLookup",
  branchDelete: "worktreeCleanup.step.branchDelete",
  directoryRemove: "worktreeCleanup.step.directoryRemove",
};

type CleanupState = { kind: "loading" } | { kind: "read"; failures: StartupCleanupFailure[] } | { kind: "unknown" };

/**
 * INFRA-07b: the startup cleanup of temporary Git worktrees left by earlier tasks reports every
 * step that failed. Those leftovers stay on disk or registered in Git, so the app lists them and
 * says how to remove them. When the report cannot be read the notice says so.
 */
export function WorktreeCleanupNotice() {
  const { t } = useI18n();
  const [state, setState] = useState<CleanupState>({ kind: "loading" });
  const [dismissed, setDismissed] = useState(false);

  useEffect(() => {
    let alive = true;
    ipc.listStartupCleanupFailures().then(
      (failures) => { if (alive) setState({ kind: "read", failures }); },
      (err) => {
        logError("worktree_cleanup_notice", "read_startup_cleanup_failures_failed", err);
        if (alive) setState({ kind: "unknown" });
      },
    );
    return () => { alive = false; };
  }, []);

  if (dismissed || state.kind === "loading" || (state.kind === "read" && state.failures.length === 0)) return null;
  const count = state.kind === "read" ? new Set(state.failures.map((failure) => failure.path)).size : 0;
  return (
    <div role="alert" data-testid="worktree-cleanup-notice" className="flex items-start justify-between gap-2 bg-subtle px-4 py-2 text-xs text-ink-secondary">
      <div className="min-w-0 space-y-1">
        {state.kind === "unknown" ? <p>{t("worktreeCleanup.unknown")}</p> : (
          <>
            <p>{t("worktreeCleanup.notice", { count })}</p>
            <ul className="space-y-0.5 font-mono">
              {state.failures.map((failure) => (
                <li key={`${failure.path}\n${failure.step}`} className="break-all">{failure.path} — {t(STEP_LABEL[failure.step])}: {failure.detail}</li>
              ))}
            </ul>
            <p>{t("worktreeCleanup.hint")}</p>
          </>
        )}
      </div>
      <button type="button" onClick={() => setDismissed(true)} className="shrink-0 text-accent-warm">{t("common.close")}</button>
    </div>
  );
}
