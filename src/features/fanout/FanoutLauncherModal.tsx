/**
 * 职责：渲染多模型并行对比（Fanout）启动弹窗，支持设置分支数量与各工位独立模型。
 * 边界与依赖：归属 `features/fanout`；仅依赖 `@/core/*`、`@/ui/primitives` 与 `./store`。
 * 核心不变量：弹窗打开期间渲染期同步重置初始草稿；运行中提前关闭弹窗不中断后台分支执行。
 */
import { useEffect, useRef, useState } from "react";
import { AlertCircle, Layers, Loader2, X } from "lucide-react";
import type { ModelSpec } from "@/core/bindings";
import { describeErrorSummary } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { groupModelsByProvider } from "@/core/models";
import { Button, Dialog } from "@/ui/primitives";
import { useFanoutStore } from "@/features/fanout/store";

export interface FanoutLauncherModalProps {
  open: boolean;
  conversationId: string | null;
  initialPrompt?: string;
  hasGitWorkspace: boolean;
  models: ModelSpec[];
  conversationModelId: string | null;
  onClose: () => void;
  onStarted?: () => void;
}

export function FanoutLauncherModal({
  open, conversationId, initialPrompt = "", hasGitWorkspace,
  models, conversationModelId, onClose, onStarted,
}: FanoutLauncherModalProps) {
  const { t } = useI18n();
  const mutating = useFanoutStore((s) => s.starting);
  const error = useFanoutStore((s) => s.error);
  const startFanout = useFanoutStore((s) => s.startFanout);
  const clearError = useFanoutStore((s) => s.clearError);

  const [prompt, setPrompt] = useState(initialPrompt);
  const [workerCount, setWorkerCount] = useState(2);
  const [agentModels, setAgentModels] = useState<string[]>([]);
  const chatModels = models.filter((m) => m.kind !== "image");
  const validConvModel = conversationModelId && chatModels.some((m) => m.id === conversationModelId) ? conversationModelId : null;
  const startModel = validConvModel ?? chatModels[0]?.id ?? "";
  const choices: Array<Pick<ModelSpec, "id" | "name"> & { providerId?: string }> =
    chatModels.some((m) => m.id === startModel) || !startModel
      ? chatModels : [{ id: startModel, name: startModel, providerId: "noexp" }, ...chatModels];
  const choiceGroups = groupModelsByProvider(choices);
  const openRef = useRef(open);
  openRef.current = open;

  const formKey = open ? `${conversationId ?? ""}\u0000${initialPrompt}` : null;
  const [shownFormKey, setShownFormKey] = useState<string | null>(null);
  if (formKey !== shownFormKey) {
    setShownFormKey(formKey);
    if (formKey !== null) {
      setPrompt(initialPrompt);
      setWorkerCount(2);
      setAgentModels([]);
    }
  }

  useEffect(() => {
    if (open) clearError();
  }, [open, conversationId, clearError]);

  const canSubmit = Boolean(conversationId) && hasGitWorkspace && startModel.length > 0 && prompt.trim().length > 0 && !mutating;

  const handleSubmit = async () => {
    if (!conversationId || !canSubmit) return;
    const created = await startFanout(conversationId, prompt.trim(),
      Array.from({ length: workerCount }, (_, idx) => agentModels[idx] ?? startModel));
    if (created && openRef.current) {
      onStarted?.();
      onClose();
    }
  };

  return (
    <Dialog open={open} onClose={onClose} ariaLabel={t("fanout.title")} className="rounded-2xl">
      <div data-testid="fanout-launcher-modal" className="p-4 flex flex-col gap-3">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-2">
            <Layers className="h-4 w-4 text-ink-secondary shrink-0" />
            <div>
              <h2 className="text-sm font-semibold text-ink-primary">{t("fanout.title")}</h2>
              <p className="text-[11.5px] text-ink-secondary mt-0.5">{t("fanout.launcherDesc")}</p>
            </div>
          </div>
          <Button type="button" variant="ghost" size="icon" onClick={onClose} aria-label={t(mutating ? "common.close" : "common.cancel")}>
            <X className="h-4 w-4" />
          </Button>
        </div>

        {!hasGitWorkspace && (
          <div className="flex items-center gap-2 rounded-lg border border-accent-warm/40 bg-accent-warm/10 px-2.5 py-2 text-xs text-accent-warm">
            <AlertCircle className="h-3.5 w-3.5 shrink-0" /><span>{t("fanout.requiresGit")}</span>
          </div>
        )}

        <div className="flex flex-col gap-1.5">
          <label htmlFor="fanout-prompt" className="text-xs font-medium text-ink-secondary">{t("fanout.promptLabel")}</label>
          <textarea id="fanout-prompt" data-testid="fanout-prompt-input" rows={3} value={prompt}
            onChange={(e) => setPrompt(e.target.value)} placeholder={t("fanout.promptPlaceholder")}
            className="w-full rounded-xl border border-hairline bg-elevated px-3 py-2 text-xs text-ink-primary placeholder:text-ink-muted focus:border-strong focus:outline-none resize-y" />
        </div>

        <label className="flex items-center justify-between gap-3 text-xs font-medium text-ink-secondary">
          {t("fanout.workerCount")}
          <select value={workerCount} disabled={mutating} onChange={(e) => setWorkerCount(Number(e.currentTarget.value))}
            className="rounded-lg border border-hairline bg-elevated px-2 py-1 text-ink-primary">
            {[2, 3, 4].map((count) => <option key={count} value={count}>{count}</option>)}
          </select>
        </label>

        {Array.from({ length: workerCount }, (_, idx) => (
          <label key={idx} className="flex items-center justify-between gap-3 text-xs font-medium text-ink-secondary">
            {t("fanout.agentModel", { n: idx + 1 })}
            <select data-testid={`fanout-agent-model-${idx + 1}`} value={agentModels[idx] ?? startModel}
              disabled={mutating || choices.length === 0}
              onChange={(e) => {
                const value = e.currentTarget.value;
                setAgentModels((prev) => {
                  const next = Array.from({ length: workerCount }, (_, i) => prev[i] ?? startModel);
                  next[idx] = value;
                  return next;
                });
              }}
              className="min-w-0 max-w-[60%] rounded-lg border border-hairline bg-elevated px-2 py-1 text-ink-primary">
              {choiceGroups.length > 1
                ? choiceGroups.map((g) => (
                  <optgroup key={g.providerId} label={g.label}>
                    {g.items.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
                  </optgroup>
                ))
                : choices.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
            </select>
          </label>
        ))}

        {mutating && <p role="status" className="text-[11.5px] text-ink-secondary">{t("fanout.keepsRunning")}</p>}
        {error != null && (
          <div role="alert" className="flex items-center gap-2 rounded-lg border border-accent-rose/40 bg-accent-rose/10 px-2.5 py-1.5 text-xs text-accent-rose">
            <AlertCircle className="h-3.5 w-3.5 shrink-0" /><span>{describeErrorSummary(error, t)}</span>
          </div>
        )}

        <div className="flex items-center justify-end gap-2 pt-1 border-t border-hairline">
          <Button type="button" variant="ghost" size="sm" onClick={onClose}>{t(mutating ? "common.close" : "common.cancel")}</Button>
          <Button type="button" variant="accent" size="sm" data-testid="fanout-start-button" disabled={!canSubmit} onClick={() => void handleSubmit()}>
            {mutating ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Layers className="h-3.5 w-3.5" />}
            <span>{t(mutating ? "fanout.starting" : "fanout.start")}</span>
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
