/**
 * 职责：渲染多模型并行对比（Fanout）结果栏、分支回复、工作树 Diff 与合并/丢弃控制。
 * 边界与依赖：归属 `features/fanout`；仅依赖 `@/core/*`、`@/ui/*` 与 `./store`。
 * 核心不变量：仅展示归属当前会话的对比任务；丢弃操作移除触发按钮后将焦点安全移交至结果提示。
 */
import { useEffect, useMemo, useRef } from "react";
import {
  AlertTriangle, CheckCircle2, Clock, FileDiff, GitMerge,
  Layers, Loader2, RefreshCw, Trash2, XCircle,
} from "lucide-react";
import { parseRoutedTaskId } from "@/core/backgroundTaskId";
import type { FanoutBranchSummary } from "@/core/bindings";
import { describeAppError, describeErrorSummary } from "@/core/errors";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { ipc } from "@/core/transport";
import { Badge, Button } from "@/ui/primitives";
import { statusTone } from "@/ui/status";
import { cn } from "@/ui/utils";
import { useFanoutStore } from "@/features/fanout/store";
import { logWarn } from "@/core/log";

export interface FanoutComparisonBarProps {
  conversationId: string | null;
  onWorkspaceMutated?: () => void;
  className?: string;
}

type DiffLineKind = "add" | "del" | "hunk" | "meta" | "ctx";

function branchTokenTotal(branch: FanoutBranchSummary): number | null {
  if (branch.totalTokens != null) return branch.totalTokens;
  return branch.promptTokens != null && branch.completionTokens != null ? branch.promptTokens + branch.completionTokens : null;
}

function classifyDiffLines(rawDiff: string): Array<{ kind: DiffLineKind; text: string }> {
  if (!rawDiff.trim()) return [];
  return rawDiff.split("\n").map((line) => {
    if (line.startsWith("diff --git") || line.startsWith("index ") || line.startsWith("--- ") || line.startsWith("+++ ")) {
      return { kind: "meta", text: line };
    }
    if (line.startsWith("@@")) return { kind: "hunk", text: line };
    if (line.startsWith("+")) return { kind: "add", text: line };
    if (line.startsWith("-")) return { kind: "del", text: line };
    return { kind: "ctx", text: line };
  });
}

const formatDuration = (ms: number) => (ms < 1000 ? `${ms}ms` : `${(ms / 1000).toFixed(1)}s`);

const FANOUT_TONES = {
  conflict: "warm",
  interrupted: "warm",
  incomplete: "warm",
  merge_failed: "danger",
} as const;

const STATUS_KEYS: Readonly<Record<string, TranslationKey>> = {
  pending: "fanout.status.pending",
  running: "fanout.status.running",
  completed: "fanout.status.completed",
  incomplete: "fanout.status.incomplete",
  unverified: "fanout.status.unverified",
  passed: "fanout.status.passed",
  failed: "fanout.status.failed",
  cancelled: "fanout.status.cancelled",
  interrupted: "fanout.status.interrupted",
  merged: "fanout.status.merged",
  conflict: "fanout.status.conflict",
  merge_failed: "fanout.status.merge_failed",
  discarded: "fanout.status.discarded",
};

function BranchStatusIcon({ status }: { status: string }) {
  if (status === "running") return <Loader2 className="h-3 w-3 animate-spin text-accent-cool shrink-0" />;
  if (status === "passed") return <CheckCircle2 className="h-3 w-3 text-accent-emerald shrink-0" />;
  if (status === "failed") return <XCircle className="h-3 w-3 text-accent-rose shrink-0" />;
  if (status === "interrupted" || status === "conflict" || status === "incomplete") {
    return <AlertTriangle className="h-3 w-3 text-accent-warm shrink-0" />;
  }
  return <Clock className="h-3 w-3 text-ink-muted shrink-0" />;
}

export function FanoutComparisonBar({ conversationId, onWorkspaceMutated, className }: FanoutComparisonBarProps) {
  const { t } = useI18n();
  const owned = useFanoutStore((s) => s.owner === conversationId);
  const starting = useFanoutStore((s) => s.starting);
  const outcome = useFanoutStore((s) => s.outcome);
  const session = useFanoutStore((s) => (s.session?.conversationId === conversationId ? s.session : null));
  const selectedBranchId = useFanoutStore((s) => s.selectedBranchId);
  const mutating = useFanoutStore((s) => s.mutating);
  const error = useFanoutStore((s) => s.error);
  const lateError = useFanoutStore((s) => s.lateError);
  const loadForConversation = useFanoutStore((s) => s.loadForConversation);
  const refreshSession = useFanoutStore((s) => s.refreshSession);
  const selectBranch = useFanoutStore((s) => s.selectBranch);
  const mergeSelected = useFanoutStore((s) => s.mergeSelected);
  const discardSession = useFanoutStore((s) => s.discardSession);

  useEffect(() => {
    void loadForConversation(conversationId);
  }, [conversationId, loadForConversation]);

  useEffect(() => {
    if (!conversationId) return;
    let unlisten: (() => void) | null = null;
    let disposed = false;
    void ipc.listen("background:task_updated", (payload) => {
      if (!disposed && payload.conversationId === conversationId && parseRoutedTaskId(payload.taskId)?.kind === "fanout" && payload.runId) {
        void refreshSession(payload.runId);
      }
    }).then((fn) => { if (disposed) fn(); else unlisten = fn; })
      .catch((err) => logWarn("fanout", "subscribe_task_updates_failed", err));
    return () => { disposed = true; unlisten?.(); };
  }, [conversationId, refreshSession]);

  const activeBranch: FanoutBranchSummary | null = useMemo(() => {
    if (!session?.branches.length) return null;
    return session.branches.find((b) => b.branchId === selectedBranchId) ?? session.branches[0] ?? null;
  }, [session, selectedBranchId]);

  const diffLines = useMemo(() => classifyDiffLines(activeBranch?.diff ?? ""), [activeBranch?.diff]);
  const outcomeRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const el = outcomeRef.current;
    const focused = document.activeElement;
    if (!el || el.closest("[inert]") || el.getClientRects().length === 0) return;
    if (!focused || focused === document.body) el.focus({ preventScroll: true });
  }, [outcome, owned, session]);

  if (!owned) return null;
  const lateAlert = lateError ? (
    <div role="alert" data-testid="fanout-late-error" className="flex items-start gap-2 text-accent-rose">
      <XCircle className="h-3.5 w-3.5 shrink-0 mt-0.5" />
      <span className="min-w-0 flex-1 break-words">{t("fanout.lateActionFailed", { reason: describeAppError(lateError, t).summary })}</span>
    </div>
  ) : null;

  if (!session) {
    if (!error && !lateError && !outcome && !starting) return null;
    return (
      <section data-testid="fanout-comparison-bar" className={cn("flex flex-col gap-2 rounded-xl border border-hairline bg-surface/95 p-3 text-xs", className)}>
        {lateAlert}
        {error != null ? (
          <div role="alert" className="flex flex-wrap items-center gap-2 text-accent-rose">
            <XCircle className="h-3.5 w-3.5 shrink-0" />
            <span className="min-w-0 flex-1 break-words">{t("fanout.loadFailed", { reason: describeAppError(error, t).summary })}</span>
            <Button type="button" variant="outline" size="xs" onClick={() => void loadForConversation(conversationId)}>
              <RefreshCw className="h-3 w-3" /><span>{t("common.retry")}</span>
            </Button>
          </div>
        ) : starting ? (
          <div role="status" className="flex items-center gap-2 text-ink-secondary">
            <Loader2 className="h-3.5 w-3.5 animate-spin shrink-0" /><span>{t("fanout.starting")}</span>
          </div>
        ) : outcome ? (
          <div ref={outcomeRef} role="status" tabIndex={-1} className="flex items-center gap-2 text-ink-secondary focus:outline-none">
            <Trash2 className="h-3.5 w-3.5 shrink-0" /><span>{t("fanout.discardedNotice")}</span>
          </div>
        ) : null}
      </section>
    );
  }

  const canMerge = !mutating && !["running", "merged", "discarded"].includes(session.status) && activeBranch?.status === "completed";
  const statusLabel = (raw: string) => (STATUS_KEYS[raw] ? t(STATUS_KEYS[raw]) : raw);
  const totalTokens = activeBranch ? branchTokenTotal(activeBranch) : null;

  const handleMerge = async () => {
    if (!activeBranch || !canMerge) return;
    const updated = await mergeSelected(activeBranch.branchId);
    if (updated?.mergeOutcome?.status === "merged") onWorkspaceMutated?.();
  };

  const handleDiscard = async () => {
    if (await discardSession()) onWorkspaceMutated?.();
  };

  return (
    <section data-testid="fanout-comparison-bar" className={cn("flex flex-col gap-2 rounded-xl border border-hairline bg-surface/95 p-3 text-xs", className)}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <Layers className="h-3.5 w-3.5 text-accent-warm shrink-0" />
          <span className="font-semibold text-ink-primary truncate">{t("fanout.title")}</span>
          <Badge variant={statusTone(session.status, FANOUT_TONES)}>{statusLabel(session.status)}</Badge>
        </div>
        <div className="flex items-center gap-1.5 shrink-0">
          {session.status !== "merged" && (
            <Button type="button" variant="accent" size="xs" data-testid="fanout-merge-button" disabled={!canMerge} onClick={() => void handleMerge()}>
              {mutating ? <Loader2 className="h-3 w-3 animate-spin" /> : <GitMerge className="h-3 w-3" />}
              <span>{t(mutating ? "fanout.merging" : "fanout.mergeSelected")}</span>
            </Button>
          )}
          <Button type="button" variant="outline" size="xs" data-testid="fanout-discard-button" disabled={mutating} onClick={() => void handleDiscard()}>
            <Trash2 className="h-3 w-3" /><span>{t(mutating ? "fanout.discarding" : "fanout.discardAll")}</span>
          </Button>
        </div>
      </div>

      <div role="tablist" aria-label={t("fanout.title")} className="flex flex-wrap items-center gap-1.5">
        {session.branches.map((branch, index) => {
          const isSelected = branch.branchId === activeBranch?.branchId;
          const branchTokens = branchTokenTotal(branch);
          return (
            <button key={branch.branchId} type="button" role="tab" aria-selected={isSelected}
              data-testid={`fanout-branch-tab-${branch.branchId}`} onClick={() => selectBranch(branch.branchId)}
              className={cn("flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-left transition-colors",
                isSelected ? "border-accent-warm/60 bg-accent-warm/10 text-ink-primary" : "border-hairline bg-elevated/60 text-ink-secondary hover:text-ink-primary")}>
              <BranchStatusIcon status={branch.status === "failed" || branch.status === "incomplete" ? branch.status : branch.verificationStatus || branch.status} />
              <span className="font-mono text-[11px] font-medium max-w-[160px] truncate">{t("fanout.workerLabel", { index: index + 1 })} · {branch.modelId}</span>
              <span className="text-[10.5px] text-ink-muted">{formatDuration(branch.durationMs)}</span>
              <span className="text-[10.5px] text-ink-muted">{branchTokens != null ? t("fanout.tokensLabel", { tokens: branchTokens }) : t("fanout.tokensUnavailable")}</span>
              {branch.changedFiles.length > 0 && <Badge variant="cool" className="px-1.5 py-0 text-[10px]">{branch.changedFiles.length}</Badge>}
            </button>
          );
        })}
      </div>

      {session.mergeOutcome?.status === "conflict" && (
        <div data-testid="fanout-conflict-banner" className="flex items-start gap-2 rounded-lg border border-accent-warm/50 bg-accent-warm/10 px-2.5 py-2 text-[11.5px] text-accent-warm">
          <AlertTriangle className="h-3.5 w-3.5 shrink-0 mt-0.5" />
          <span>{t("fanout.conflictBanner", { files: session.mergeOutcome.files.join(", ") })}</span>
        </div>
      )}
      {session.mergeOutcome?.status === "failed" && (
        <div className="flex items-start gap-2 rounded-lg border border-accent-rose/50 bg-accent-rose/10 px-2.5 py-2 text-[11.5px] text-accent-rose">
          <XCircle className="h-3.5 w-3.5 shrink-0 mt-0.5" />
          <span>{t("fanout.mergeFailedBanner", { reason: session.mergeOutcome.reason })}</span>
        </div>
      )}
      {session.mergeOutcome?.status === "merged" && (
        <div className="flex items-start gap-2 rounded-lg border border-accent-emerald/50 bg-accent-emerald/10 px-2.5 py-2 text-[11.5px] text-accent-emerald">
          <CheckCircle2 className="h-3.5 w-3.5 shrink-0 mt-0.5" /><span>{t("fanout.mergedBanner")}</span>
        </div>
      )}
      {session.status === "interrupted" && (
        <div className="flex items-start gap-2 rounded-lg border border-accent-warm/40 bg-accent-warm/10 px-2.5 py-2 text-[11.5px] text-accent-warm">
          <AlertTriangle className="h-3.5 w-3.5 shrink-0 mt-0.5" /><span>{t("fanout.interruptedBanner")}</span>
        </div>
      )}
      {lateAlert}
      {error != null && (
        <div role="alert" className="flex items-start gap-2 rounded-lg border border-accent-rose/40 bg-accent-rose/10 px-2.5 py-1.5 text-[11.5px] text-accent-rose">
          <XCircle className="h-3.5 w-3.5 shrink-0 mt-0.5" /><span>{describeErrorSummary(error, t)}</span>
        </div>
      )}

      {activeBranch && (
        <div className="grid grid-cols-1 gap-2">
          <div className="rounded-lg border border-hairline bg-elevated/50 p-2.5">
            <div className="flex items-center justify-between gap-2 mb-1">
              <span className="font-medium text-ink-secondary">{t("fanout.replyHeading")}</span>
              <div className="flex items-center gap-2 text-[10.5px] text-ink-muted">
                <Badge variant={statusTone(activeBranch.verificationStatus, FANOUT_TONES)}>{statusLabel(activeBranch.verificationStatus)}</Badge>
                <span>{formatDuration(activeBranch.durationMs)}</span>
                <span>{totalTokens != null ? t("fanout.tokensLabel", { tokens: totalTokens }) : t("fanout.tokensUnavailable")}</span>
              </div>
            </div>
            {activeBranch.error ? (
              <p className="text-accent-rose whitespace-pre-wrap break-words">{activeBranch.error}</p>
            ) : activeBranch.reply.trim() ? (
              <p className="text-ink-primary whitespace-pre-wrap break-words max-h-[120px] overflow-y-auto">{activeBranch.reply}</p>
            ) : (
              <p className="text-ink-muted italic">{t("fanout.noReply")}</p>
            )}
          </div>

          <div className="rounded-lg border border-hairline bg-elevated/50 p-2.5">
            <div className="flex flex-wrap items-center justify-between gap-2 mb-1.5">
              <div className="flex items-center gap-1.5 font-medium text-ink-secondary">
                <FileDiff className="h-3.5 w-3.5 text-accent-cool" />
                <span>{t("fanout.diffHeading", { count: activeBranch.changedFiles.length })}</span>
              </div>
              {activeBranch.changedFiles.length > 0 && (
                <div className="flex flex-wrap items-center gap-1">
                  {activeBranch.changedFiles.map((file) => <Badge key={file} variant="neutral" className="font-mono text-[10px]">{file}</Badge>)}
                </div>
              )}
            </div>
            {diffLines.length === 0 ? (
              <p className="text-ink-muted italic">{t("fanout.noDiff")}</p>
            ) : (
              <pre data-testid="fanout-branch-diff" className="font-mono text-[11px] leading-relaxed max-h-[220px] overflow-auto rounded-md border border-hairline/70 bg-surface p-2">
                {diffLines.map((line, i) => (
                  <div key={i} className={cn("px-1 whitespace-pre",
                    line.kind === "add" && "bg-accent-emerald/15 text-accent-emerald",
                    line.kind === "del" && "bg-accent-rose/15 text-accent-rose",
                    line.kind === "hunk" && "text-accent-cool font-semibold",
                    line.kind === "meta" && "text-ink-muted",
                    line.kind === "ctx" && "text-ink-primary")}>
                    {line.text}
                  </div>
                ))}
              </pre>
            )}
          </div>
        </div>
      )}
    </section>
  );
}
