import { useEffect, useRef, useState } from "react";
import { AlertCircle, Layers, Loader2, X } from "lucide-react";
import { NOEXP_MODEL_ID } from "@/core/models";
import { useI18n } from "@/core/i18n";
import { Button, Dialog } from "@/ui/primitives";
import { useFanoutStore } from "@/features/fanout/store";

export interface FanoutLauncherModalProps {
  open: boolean;
  conversationId: string | null;
  initialPrompt?: string;
  hasGitWorkspace: boolean;
  onClose: () => void;
  onStarted?: () => void;
}

export function FanoutLauncherModal({
  open,
  conversationId,
  initialPrompt = "",
  hasGitWorkspace,
  onClose,
  onStarted,
}: FanoutLauncherModalProps) {
  const { t } = useI18n();
  const mutating = useFanoutStore((s) => s.starting);
  const error = useFanoutStore((s) => s.error);
  const startFanout = useFanoutStore((s) => s.startFanout);
  const clearError = useFanoutStore((s) => s.clearError);

  const [prompt, setPrompt] = useState(initialPrompt);
  const [workerCount, setWorkerCount] = useState(2);
  // The start request answers only when every agent has finished. Closing the window early leaves
  // the agents running; their progress, failures and Discard live in the comparison bar.
  const openRef = useRef(open);
  openRef.current = open;

  useEffect(() => {
    if (open) {
      clearError();
      setPrompt(initialPrompt);
      setWorkerCount(2);
    }
  }, [open, conversationId, initialPrompt, clearError]);

  const canSubmit =
    Boolean(conversationId) &&
    hasGitWorkspace &&
    prompt.trim().length > 0 &&
    !mutating;

  const handleSubmit = async () => {
    if (!conversationId || !canSubmit) return;
    const created = await startFanout(
      conversationId,
      prompt.trim(),
      Array.from({ length: workerCount }, () => NOEXP_MODEL_ID),
    );
    if (created && openRef.current) {
      onStarted?.();
      onClose();
    }
  };

  return (
    <Dialog
      open={open}
      onClose={onClose}
      ariaLabel={t("fanout.title")}
      className="rounded-2xl"
    >
      <div
        data-testid="fanout-launcher-modal"
        className="p-4 flex flex-col gap-3"
      >
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-2">
            <Layers className="h-4 w-4 text-accent-warm shrink-0" />
            <div>
              <h2 className="text-sm font-semibold text-ink-primary">
                {t("fanout.title")}
              </h2>
              <p className="text-[11.5px] text-ink-secondary mt-0.5">
                {t("fanout.launcherDesc", { model: NOEXP_MODEL_ID })}
              </p>
            </div>
          </div>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            onClick={onClose}
            aria-label={mutating ? t("common.close") : t("fanout.cancel")}
          >
            <X className="h-4 w-4" />
          </Button>
        </div>

        {!hasGitWorkspace && (
          <div className="flex items-center gap-2 rounded-lg border border-accent-warm/40 bg-accent-warm/10 px-2.5 py-2 text-xs text-accent-warm">
            <AlertCircle className="h-3.5 w-3.5 shrink-0" />
            <span>{t("fanout.requiresGit")}</span>
          </div>
        )}

        <div className="flex flex-col gap-1.5">
          <label htmlFor="fanout-prompt" className="text-xs font-medium text-ink-secondary">
            {t("fanout.promptLabel")}
          </label>
          <textarea
            id="fanout-prompt"
            data-testid="fanout-prompt-input"
            rows={3}
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
            placeholder={t("fanout.promptPlaceholder")}
            className="w-full rounded-xl border border-hairline bg-elevated px-3 py-2 text-xs text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/50 focus:outline-none resize-y"
          />
        </div>

        <label className="flex items-center justify-between gap-3 text-xs font-medium text-ink-secondary">
          {t("fanout.workerCount")}
          <select
            value={workerCount}
            disabled={mutating}
            onChange={(event) => setWorkerCount(Number(event.currentTarget.value))}
            className="rounded-lg border border-hairline bg-elevated px-2 py-1 text-ink-primary"
          >
            {[2, 3, 4].map((count) => <option key={count} value={count}>{count}</option>)}
          </select>
        </label>

        {mutating && (
          <p role="status" className="text-[11.5px] text-ink-secondary">{t("fanout.keepsRunning")}</p>
        )}

        {error && (
          <div role="alert" className="flex items-center gap-2 rounded-lg border border-accent-rose/40 bg-accent-rose/10 px-2.5 py-1.5 text-xs text-accent-rose">
            <AlertCircle className="h-3.5 w-3.5 shrink-0" />
            <span>{error}</span>
          </div>
        )}

        <div className="flex items-center justify-end gap-2 pt-1 border-t border-hairline">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={onClose}
          >
            {/* Closing while agents run does not stop them, so the button does not say Cancel. */}
            {mutating ? t("common.close") : t("fanout.cancel")}
          </Button>
          <Button
            type="button"
            variant="accent"
            size="sm"
            data-testid="fanout-start-button"
            disabled={!canSubmit}
            onClick={() => {
              void handleSubmit();
            }}
          >
            {mutating ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Layers className="h-3.5 w-3.5" />
            )}
            <span>{mutating ? t("fanout.starting") : t("fanout.start")}</span>
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
