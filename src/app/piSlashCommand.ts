/**
 * 职责：分发并执行 `pi` 斜杠命令（`/new`、`/model`、`/thinking`、`/copy`、`/hotkeys`、`/session`、`/export`）及三语用户反馈。
 * 边界与依赖：归属 `src/app/` 组装层，依赖 `@/core/bindings`、`@/core/errors`、`@/core/i18n`、`@/features/chat/composerPiHelpers` 与 `@/ui/utils`。
 * 核心不变量/约束：零静默吞错或无反馈空操作；`/copy` 空回复、剪贴板失败与 `/export` 无活跃会话均向用户展示本地化 toast。
 */
import type { ModelSpec, ReasoningEffort } from "@/core/bindings";
import type { ShowToast } from "@/core/errors";
import type { TranslateFn } from "@/core/i18n";
import { nextReasoningEffort, type PiSlashCommandId } from "@/features/chat/composerPiHelpers";
import { formatTokens } from "@/ui/utils";

export interface PiSlashCommandContext {
  conversationId: string | null;
  latestReplyText: string;
  effectiveModelId: string;
  activeModel?: ModelSpec;
  effectiveReasoningEffort: ReasoningEffort;
  contextTokens: number;
  contextWindow: number;
  onNewChat?: () => void;
  onOpenModelPalette?: () => void;
  updateReasoningEffort: (effort: ReasoningEffort) => void;
  copyText: (text: string) => Promise<boolean>;
  exportHtml: (conversationId: string) => Promise<{ fileName: string; html: string }>;
  downloadHtml?: (fileName: string, html: string) => void;
  t: TranslateFn;
  showToast: ShowToast;
}

function triggerHtmlDownload(fileName: string, html: string) {
  if (typeof document === "undefined" || typeof URL === "undefined" || typeof URL.createObjectURL !== "function") {
    return;
  }
  const blob = new Blob([html], { type: "text/html;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = fileName;
  a.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export async function executePiSlashCommand(cmd: PiSlashCommandId, ctx: PiSlashCommandContext): Promise<void> {
  if (cmd === "new") {
    ctx.onNewChat?.();
    return;
  }
  if (cmd === "model") {
    ctx.onOpenModelPalette?.();
    return;
  }
  if (cmd === "thinking") {
    ctx.updateReasoningEffort(nextReasoningEffort(ctx.effectiveReasoningEffort, ctx.activeModel));
    return;
  }
  if (cmd === "copy") {
    if (!ctx.latestReplyText.trim()) {
      ctx.showToast(ctx.t("chat.piCopyNoReply"), "info");
      return;
    }
    try {
      const ok = await ctx.copyText(ctx.latestReplyText);
      if (ok) {
        ctx.showToast(ctx.t("chat.piCopiedReply"));
      } else {
        ctx.showToast(ctx.t("chat.piCopyFailed"), "error");
      }
    } catch (err) {
      ctx.showToast(err, "error");
    }
    return;
  }
  if (cmd === "hotkeys") {
    ctx.showToast(ctx.t("chat.piHotkeysSummary"), "info");
    return;
  }
  if (cmd === "session") {
    const pct = ctx.contextWindow > 0 ? Math.round((ctx.contextTokens / ctx.contextWindow) * 100) : 0;
    ctx.showToast(
      `${ctx.activeModel?.name || ctx.effectiveModelId} · ${formatTokens(ctx.contextTokens)}/${formatTokens(ctx.contextWindow)} (${pct}%)`,
      "info",
    );
    return;
  }
  if (cmd === "export") {
    if (!ctx.conversationId) {
      ctx.showToast(ctx.t("chat.piExportNoConversation"), "info");
      return;
    }
    try {
      const res = await ctx.exportHtml(ctx.conversationId);
      ctx.showToast(ctx.t("chat.piExported", { file: res.fileName }), "info");
      (ctx.downloadHtml ?? triggerHtmlDownload)(res.fileName, res.html);
    } catch (err) {
      ctx.showToast(err, "error");
    }
  }
}
