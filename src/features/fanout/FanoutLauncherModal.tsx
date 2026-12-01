import { useEffect, useState } from "react";
import { AlertCircle, Check, Layers, Loader2, Plus, X } from "lucide-react";
import type { ModelSpec } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { isImeComposing } from "@/ui/ime";
import { Badge, Button } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import { useFanoutStore } from "@/features/fanout/store";

export interface FanoutLauncherModalProps {
  open: boolean;
  conversationId: string | null;
  initialPrompt?: string;
  models: ModelSpec[];
  hasGitWorkspace: boolean;
  onClose: () => void;
  onStarted?: () => void;
}

export function FanoutLauncherModal({
  open,
  conversationId,
  initialPrompt = "",
  models,
  hasGitWorkspace,
  onClose,
  onStarted,
}: FanoutLauncherModalProps) {
  const { t } = useI18n();
  const mutating = useFanoutStore((s) => s.mutating);
  const error = useFanoutStore((s) => s.error);
  const startFanout = useFanoutStore((s) => s.startFanout);
  const clearError = useFanoutStore((s) => s.clearError);

  const [prompt, setPrompt] = useState(initialPrompt);
  const [selectedTargets, setSelectedTargets] = useState<string[]>([]);
  const [customModel, setCustomModel] = useState("");

  useEffect(() => {
    if (!open) return;
    clearError();
    if (initialPrompt.trim()) {
      setPrompt(initialPrompt);
    }
    setSelectedTargets((prev) => {
      if (prev.length >= 2) return prev;
      return models.slice(0, 2).map((m) => m.id);
    });
  }, [open, initialPrompt, models, clearError]);

  if (!open) return null;

  const toggleModel = (modelId: string) => {
    setSelectedTargets((prev) => {
      if (prev.includes(modelId)) {
        return prev.filter((id) => id !== modelId);
      }
      if (prev.length >= 4) return prev;
      return [...prev, modelId];
    });
  };

  const addCustomTarget = () => {
    const trimmed = customModel.trim();
    if (!trimmed || selectedTargets.length >= 4) return;
    if (!selectedTargets.includes(trimmed)) {
      setSelectedTargets((prev) => [...prev, trimmed]);
    }
    setCustomModel("");
  };

  const canSubmit =
    Boolean(conversationId) &&
    hasGitWorkspace &&
    prompt.trim().length > 0 &&
    selectedTargets.length >= 2 &&
    selectedTargets.length <= 4 &&
    !mutating;

  const handleSubmit = async () => {
    if (!conversationId || !canSubmit) return;
    const created = await startFanout(
      conversationId,
      prompt.trim(),
      selectedTargets,
    );
    if (created) {
      onStarted?.();
      onClose();
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={t("fanout.title")}
      data-testid="fanout-launcher-modal"
      className="fixed inset-0 z-50 flex items-center justify-center p-4"
    >
      <div
        className="absolute inset-0 bg-[var(--bg-backdrop)] backdrop-blur-[2px]"
        onMouseDown={() => {
          if (!mutating) onClose();
        }}
      />
      <div className="relative z-10 w-full max-w-[560px] rounded-2xl border border-hairline bg-surface shadow-popover p-4 flex flex-col gap-3">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-2">
            <Layers className="h-4 w-4 text-accent-warm shrink-0" />
            <div>
              <h2 className="text-sm font-semibold text-ink-primary">
                {t("fanout.title")}
              </h2>
              <p className="text-[11.5px] text-ink-secondary mt-0.5">
                {t("fanout.launcherDesc")}
              </p>
            </div>
          </div>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            disabled={mutating}
            onClick={onClose}
            aria-label={t("fanout.cancel")}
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
          <label className="text-xs font-medium text-ink-secondary">
            {t("fanout.promptLabel")}
          </label>
          <textarea
            data-testid="fanout-prompt-input"
            rows={3}
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
            placeholder={t("fanout.promptPlaceholder")}
            className="w-full rounded-xl border border-hairline bg-elevated px-3 py-2 text-xs text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/50 focus:outline-none resize-y"
          />
        </div>

        <div className="flex flex-col gap-2">
          <div className="flex items-center justify-between">
            <span className="text-xs font-medium text-ink-secondary">
              {t("fanout.targetsLabel", { count: selectedTargets.length })}
            </span>
            <span className="text-[11px] text-ink-muted">
              {t("fanout.targetsHint")}
            </span>
          </div>

          {models.length > 0 && (
            <div className="flex flex-wrap gap-1.5 max-h-[140px] overflow-y-auto p-1">
              {models.map((m) => {
                const active = selectedTargets.includes(m.id);
                return (
                  <button
                    key={m.id}
                    type="button"
                    onClick={() => toggleModel(m.id)}
                    className={cn(
                      "inline-flex items-center gap-1.5 rounded-lg border px-2 py-1 text-[11px] font-mono transition-colors",
                      active
                        ? "border-accent-warm/60 bg-accent-warm/15 text-ink-primary"
                        : "border-hairline bg-elevated text-ink-secondary hover:text-ink-primary",
                    )}
                  >
                    {active && <Check className="h-3 w-3 text-accent-warm" />}
                    <span>{m.id}</span>
                  </button>
                );
              })}
            </div>
          )}

          {/* Custom model ID entry */}
          <div className="flex items-center gap-1.5">
            <input
              type="text"
              value={customModel}
              onChange={(e) => setCustomModel(e.target.value)}
              onKeyDown={(e) => {
                if (isImeComposing(e)) return;
                if (e.key === "Enter") {
                  e.preventDefault();
                  addCustomTarget();
                }
              }}
              placeholder={t("fanout.customModelPlaceholder")}
              className="flex-1 h-7 rounded-lg border border-hairline bg-elevated px-2.5 font-mono text-[11.5px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/50 focus:outline-none"
            />
            <Button
              type="button"
              variant="outline"
              size="xs"
              disabled={!customModel.trim() || selectedTargets.length >= 4}
              onClick={addCustomTarget}
            >
              <Plus className="h-3 w-3" />
              <span>{t("fanout.addModel")}</span>
            </Button>
          </div>

          {selectedTargets.length > 0 && (
            <div className="flex flex-wrap items-center gap-1">
              {selectedTargets.map((id) => (
                <Badge key={id} variant="cool" className="font-mono text-[10.5px]">
                  <span>{id}</span>
                  <button
                    type="button"
                    onClick={() => toggleModel(id)}
                    aria-label={id}
                    className="ml-1 hover:text-ink-primary"
                  >
                    <X className="h-2.5 w-2.5" />
                  </button>
                </Badge>
              ))}
            </div>
          )}
        </div>

        {error && (
          <div className="flex items-center gap-2 rounded-lg border border-accent-rose/40 bg-accent-rose/10 px-2.5 py-1.5 text-xs text-accent-rose">
            <AlertCircle className="h-3.5 w-3.5 shrink-0" />
            <span>{error}</span>
          </div>
        )}

        <div className="flex items-center justify-end gap-2 pt-1 border-t border-hairline">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={mutating}
            onClick={onClose}
          >
            {t("fanout.cancel")}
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
    </div>
  );
}
