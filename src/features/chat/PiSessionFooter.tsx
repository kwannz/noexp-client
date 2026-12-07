/**
 * 职责：渲染 `pi` 风格单行底栏会话统计（目录/分支、权限模式、模型与思考等级、累计用量与缓存命中、上下文窗口占用与队列计数）。
 * 边界与依赖：归属 `src/features/chat/`，仅依赖 `@/core/bindings`、`@/core/i18n` 与 `@/ui/utils`，仅在活跃聊天视图（非 Welcome 首页）挂载。
 * 核心不变量/约束：绝不渲染在 Welcome 首页；零估算伪造，所有数值源自真实 `TokenBudget` 与 `RunUsagePayload`。
 */
import { memo } from "react";
import { GitBranch, Folder } from "lucide-react";
import type { ModelSpec, PermissionMode, ReasoningEffort, RunUsagePayload, TokenBudget } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { cn, formatTokens } from "@/ui/utils";

interface PiSessionFooterProps {
  workspaceFolder: string | null;
  workspaceBranch: string | null;
  permissionMode: PermissionMode;
  model?: ModelSpec;
  modelId: string;
  reasoningEffort: ReasoningEffort;
  budget: TokenBudget | null;
  usage: RunUsagePayload | null;
  queuedCount: number;
  onCycleReasoningEffort?: () => void;
  onOpenModelPalette?: () => void;
}

function folderBasename(path: string | null): string | null {
  if (!path) return null;
  const trimmed = path.replace(/[\\/]+$/, "");
  const parts = trimmed.split(/[\\/]/);
  return parts[parts.length - 1] || trimmed;
}

export const PiSessionFooter = memo(function PiSessionFooter({
  workspaceFolder,
  workspaceBranch,
  permissionMode,
  model,
  modelId,
  reasoningEffort,
  budget,
  usage,
  queuedCount,
  onCycleReasoningEffort,
  onOpenModelPalette,
}: PiSessionFooterProps) {
  const { t } = useI18n();
  const folder = folderBasename(workspaceFolder);
  const ctxTokens = usage?.contextTokens ?? budget?.totalContextTokens ?? 0;
  const ctxWindow = usage?.contextWindow ?? budget?.contextWindow ?? model?.contextWindow ?? 0;
  const pct = ctxWindow > 0 ? Math.min(100, Math.round((ctxTokens / ctxWindow) * 100)) : 0;
  const totalIn = usage?.conversationInputTokens ?? null;
  const totalOut = usage?.conversationOutputTokens ?? null;
  const cached = budget?.lastRequestCache?.cachedTokens ?? null;
  const effortLabel = reasoningEffort === "default" ? "auto" : reasoningEffort;
  const modelLabel = model?.name || modelId;

  return (
    <div
      data-testid="pi-session-footer"
      className="mx-auto w-full max-w-thread px-4 pb-2 -mt-1.5 flex flex-wrap items-center justify-between gap-x-3 gap-y-1 text-[11px] font-mono tabular-nums text-ink-muted select-none"
    >
      <div className="flex items-center gap-2 min-w-0 truncate">
        {folder && (
          <span className="inline-flex items-center gap-1 truncate max-w-[160px]" title={workspaceFolder ?? undefined}>
            <Folder className="h-3 w-3 shrink-0 opacity-75" strokeWidth={1.6} />
            <span className="truncate">{folder}</span>
          </span>
        )}
        {workspaceBranch && (
          <span className="inline-flex items-center gap-0.5 text-ink-secondary shrink-0">
            <GitBranch className="h-3 w-3 shrink-0 opacity-75" strokeWidth={1.6} />
            <span>{workspaceBranch}</span>
          </span>
        )}
        <span className="rounded bg-subtle px-1.5 py-0.5 text-[10px] text-ink-secondary shrink-0" title={t("perm.cycleTooltip", { mode: permissionMode })}>
          {permissionMode}
        </span>
        <button
          type="button"
          onClick={onOpenModelPalette}
          className="truncate max-w-[180px] hover:text-ink-primary transition-colors text-left"
          title="Ctrl+L / Ctrl+P"
        >
          {modelLabel}
        </button>
        <button
          type="button"
          onClick={onCycleReasoningEffort}
          data-testid="pi-footer-thinking"
          className="rounded border border-hairline px-1.5 py-0.5 text-[10px] hover:border-strong hover:text-ink-primary transition-colors shrink-0"
          title="Shift+Tab"
        >
          {t("chat.piFooterThinking", { level: effortLabel })}
        </button>
      </div>

      <div className="flex items-center gap-2.5 shrink-0">
        {totalIn !== null && totalOut !== null && (
          <span title={t("chat.piFooterCumulativeTokens")}>
            ↑{formatTokens(totalIn)} ↓{formatTokens(totalOut)}
            {typeof cached === "number" && cached > 0 ? ` R:${formatTokens(cached)}` : ""}
          </span>
        )}
        {ctxWindow > 0 && (
          <span
            data-testid="pi-footer-context"
            className={cn(
              pct >= 85 ? "text-accent-danger font-medium" : pct >= 70 ? "text-accent-warm font-medium" : "text-ink-muted",
            )}
          >
            {formatTokens(ctxTokens)}/{formatTokens(ctxWindow)} · {pct}%
          </span>
        )}
        {queuedCount > 0 && (
          <span
            data-testid="pi-footer-queue"
            className="rounded bg-accent-warm/15 text-accent-warm px-1.5 py-0.5 text-[10px] font-medium"
            title="Alt+Up"
          >
            {t("chat.piFooterQueued", { count: queuedCount })}
          </span>
        )}
      </div>
    </div>
  );
});
