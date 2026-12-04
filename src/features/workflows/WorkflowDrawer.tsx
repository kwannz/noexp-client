/**
 * 职责：7 类后台任务实时监控与 Plan-First 五阶段工作流 + 事实依据台账（Grounding Evidence Ledger）综合面板。
 * 边界与依赖：复用 `@/ui/EntityDrawer`、`./PlanApprovalCard` 与 `./store`，支持独立抽屉与 `TasksHubDrawer` 嵌入页签，零跨 `features/` 依赖。
 * 核心不变量/约束：审批前若草稿有改动先落库再按最新 `updatedAt` 批准；执行已批计划时不触发 `onWorkflowChanged` 重载聊天以免流式首帧重复追加。
 */
import { useEffect, useState } from "react";
import {
  Activity,
  AlertTriangle,
  ArrowRight,
  Bot,
  Check,
  CheckCircle2,
  Clock,
  ExternalLink,
  FileCode2,
  GitBranch,
  ListChecks,
  Loader2,
  Play,
  Plug,
  Plus,
  RefreshCw,
  Save,
  Server,
  Square,
  Terminal,
  Trash2,
  XCircle,
} from "lucide-react";
import type { BackgroundTaskInfo, BackgroundTaskKind, WorkflowPlanStep, WorkflowState } from "@/core/bindings";
import { parseRoutedTaskId } from "@/core/backgroundTaskId";
import { useI18n } from "@/core/i18n";
import { EntityDrawer } from "@/ui/EntityDrawer";
import { isImeComposing } from "@/ui/ime";
import { Presence } from "@/ui/motion";
import { Badge, Button, Meter } from "@/ui/primitives";
import { statusTone } from "@/ui/status";
import { cn } from "@/ui/utils";
import { PlanApprovalCard } from "@/features/workflows/PlanApprovalCard";
import {
  buildWorkflowPlanPayload,
  createWorkflowStep,
  formatBackgroundJobDuration,
  getWorkflowStageIndex,
  isBackgroundJobActive,
  isWorkflowDraftDirty,
  partitionBackgroundJobs,
  useWorkflowStore,
  WORKFLOW_PROGRESS_STAGES,
} from "@/features/workflows/store";

export interface WorkflowDrawerProps {
  open: boolean;
  onClose: () => void;
  embedded?: boolean;
  conversationId: string | null;
  mainDraft: string;
  gatewayReady: boolean;
  onOpenTrace?: (runId: string | null, conversationId: string | null) => void;
  onWorkflowChanged?: (workflow: WorkflowState) => void;
}

const TASK_KIND_ICON: Record<BackgroundTaskKind, typeof Activity> = {
  agent_run: Bot,
  sub_agent: GitBranch,
  schedule: Clock,
  terminal: Terminal,
  ssh: Server,
  plugin: Plug,
  workflow: ListChecks,
};

function BackgroundTaskCard({
  task,
  nowMs,
  cancelling,
  onCancel,
  onOpenTrace,
}: {
  task: BackgroundTaskInfo;
  nowMs: number;
  cancelling: boolean;
  onCancel: () => void;
  onOpenTrace?: (runId: string | null, conversationId: string | null) => void;
}) {
  const { t } = useI18n();
  const Icon = TASK_KIND_ICON[task.kind] ?? Activity;
  const active = isBackgroundJobActive(task.status);
  const isBackgroundCommand = parseRoutedTaskId(task.taskId)?.kind === "backgroundCommand";

  return (
    <div data-testid={`bg-task-card-${task.taskId}`} className="rounded-xl border border-hairline bg-elevated/50 p-3 space-y-2">
      <div className="flex items-start justify-between gap-2">
        <div className="flex items-start gap-2 min-w-0">
          <Icon className="h-3.5 w-3.5 mt-0.5 text-accent-cool shrink-0" />
          <div className="min-w-0 space-y-1">
            <div className="text-[12.5px] font-medium text-ink-primary truncate">{task.title}</div>
            <div className="flex flex-wrap items-center gap-1.5">
              <Badge variant="neutral">
                {isBackgroundCommand ? t("bg.backgroundCommand") : t(`bg.kind.${task.kind}`)}
              </Badge>
              <Badge variant={statusTone(task.status)}>{t(`bg.status.${task.status}`)}</Badge>
              {task.stage && !isBackgroundCommand && (
                <Badge variant="neutral" className="font-mono">
                  {task.stage}
                </Badge>
              )}
              <span className="font-mono text-[10.5px] text-ink-muted tabular-nums">
                {formatBackgroundJobDuration(task.startedAt, task.updatedAt, nowMs, active)}
              </span>
            </div>
          </div>
        </div>

        <div className="flex items-center gap-1 shrink-0">
          {onOpenTrace && (task.runId || task.conversationId) && (
            <Button
              type="button"
              variant="ghost"
              size="xs"
              data-testid="bg-task-trace-button"
              onClick={() => onOpenTrace(task.runId ?? null, task.conversationId ?? null)}
            >
              <ExternalLink className="h-3 w-3" />
              <span>{t("bg.openDiagnostics")}</span>
            </Button>
          )}
          {active && task.cancellable && (
            <Button
              type="button"
              variant="danger"
              size="xs"
              data-testid="bg-task-stop-button"
              disabled={cancelling}
              onClick={onCancel}
            >
              {cancelling ? <Loader2 className="h-3 w-3 animate-spin" /> : <Square className="h-2.5 w-2.5 fill-current" />}
              <span>{t("common.stop")}</span>
            </Button>
          )}
        </div>
      </div>

      {typeof task.progressPct === "number" && <Meter segments={[{ pct: task.progressPct, className: "bg-accent-cool" }]} />}
      {task.logSummary && (
        <p className="text-[11px] leading-relaxed text-ink-secondary break-words line-clamp-2">{task.logSummary}</p>
      )}
    </div>
  );
}

export function WorkflowDrawer({
  open,
  onClose,
  embedded = false,
  conversationId,
  mainDraft,
  gatewayReady,
  onOpenTrace,
  onWorkflowChanged,
}: WorkflowDrawerProps) {
  const { t } = useI18n();
  const {
    backgroundJobs,
    workflowByConversation,
    loadingBackgroundJobs,
    loadingWorkflow,
    mutating,
    cancellingBackgroundJobId,
    error,
    refreshBackgroundJobs,
    cancelBackgroundJob,
    refreshWorkflow,
    saveWorkflowPlan,
    approveWorkflowPlan,
    runApprovedWorkflow,
    advanceWorkflowStage,
  } = useWorkflowStore();

  const activeWorkflow = conversationId ? (workflowByConversation[conversationId] ?? null) : null;

  const [summaryDraft, setSummaryDraft] = useState("");
  const [stepsDraft, setStepsDraft] = useState<WorkflowPlanStep[]>([]);
  const [newStepTitle, setNewStepTitle] = useState("");
  const [newStepVerify, setNewStepVerify] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());

  useEffect(() => {
    if (!open) return;
    setNotice(null);
    void refreshBackgroundJobs();
    if (conversationId) void refreshWorkflow(conversationId);
    else {
      setSummaryDraft("");
      setStepsDraft([]);
    }
  }, [open, conversationId, refreshBackgroundJobs, refreshWorkflow]);

  useEffect(() => {
    if (!conversationId || !activeWorkflow) {
      setSummaryDraft("");
      setStepsDraft([]);
      return;
    }
    setSummaryDraft(activeWorkflow.summary);
    setStepsDraft(activeWorkflow.steps);
  }, [conversationId, activeWorkflow]);

  useEffect(() => {
    if (!open) return;
    const timer = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [open]);

  const { active: activeTasks, recent: recentTasks } = partitionBackgroundJobs(backgroundJobs);
  const agentBusy = backgroundJobs.some(
    (job) => job.conversationId === conversationId && job.kind === "agent_run" && isBackgroundJobActive(job.status),
  );
  const currentStage = activeWorkflow?.stage ?? "plan";
  const draftDirty = isWorkflowDraftDirty(activeWorkflow, summaryDraft, stepsDraft);
  const currentStageIdx = getWorkflowStageIndex(currentStage);
  const doneSteps = stepsDraft.filter((s) => s.done).length;

  const handleAddStep = () => {
    const created = createWorkflowStep(newStepTitle, newStepVerify);
    if (!created) return;
    setStepsDraft((prev) => [...prev, created]);
    setNewStepTitle("");
    setNewStepVerify("");
  };

  const handleSavePlan = async () => {
    if (!conversationId || mutating) return;
    setNotice(null);
    const saved = await saveWorkflowPlan(buildWorkflowPlanPayload(activeWorkflow, conversationId, summaryDraft, stepsDraft));
    if (saved) {
      setNotice(t("wf.planSaved"));
      onWorkflowChanged?.(saved);
    }
  };

  const handleApprove = async () => {
    if (!conversationId || mutating) return;
    setNotice(null);
    const reviewed = draftDirty
      ? await saveWorkflowPlan(buildWorkflowPlanPayload(activeWorkflow, conversationId, summaryDraft, stepsDraft))
      : activeWorkflow;
    if (!reviewed) return;
    const updated = await approveWorkflowPlan(reviewed);
    if (updated) {
      setNotice(t("wf.planApprovedNotice"));
      onWorkflowChanged?.(updated);
    }
  };

  const handleRunApproved = async () => {
    if (!activeWorkflow || mutating) return;
    setNotice(null);
    if (await runApprovedWorkflow(activeWorkflow)) setNotice(t("wf.runStarted"));
  };

  const handleAdvance = async (nextStage: "awaiting_approval" | "verify" | "completed" | "cancelled") => {
    if (!conversationId || mutating) return;
    setNotice(null);
    if (nextStage !== "cancelled" && isWorkflowDraftDirty(activeWorkflow, summaryDraft, stepsDraft)) {
      const saved = await saveWorkflowPlan(buildWorkflowPlanPayload(activeWorkflow, conversationId, summaryDraft, stepsDraft));
      if (!saved) return;
      if (saved.stage === nextStage) {
        onWorkflowChanged?.(saved);
        return;
      }
    }
    const updated = await advanceWorkflowStage(conversationId, nextStage);
    if (updated) onWorkflowChanged?.(updated);
  };

  return (
    <EntityDrawer
      open={open}
      onClose={onClose}
      embedded={embedded}
      title={t("bg.drawerTitle")}
      subtitle={t("bg.drawerSubtitle")}
      widthClass="w-full sm:w-[580px]"
      error={error}
      notice={notice}
    >
      <div className="space-y-6">
        <section data-testid="workflow-tasks-section" className="space-y-3">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <Activity className="h-4 w-4 text-accent-cool" />
              <h3 className="text-[13px] font-semibold text-ink-primary">{t("bg.sectionTasks")}</h3>
            </div>
            <Button
              type="button"
              variant="ghost"
              size="xs"
              disabled={loadingBackgroundJobs}
              onClick={() => void refreshBackgroundJobs()}
            >
              <RefreshCw className={cn("h-3 w-3", loadingBackgroundJobs && "animate-spin")} />
              <span>{t("common.refresh")}</span>
            </Button>
          </div>

          {backgroundJobs.length === 0 ? (
            <div className="rounded-xl border border-hairline bg-elevated/40 px-4 py-6 text-center text-[12px] text-ink-muted">
              {t("bg.emptyTasks")}
            </div>
          ) : (
            <div className="space-y-3">
              {activeTasks.length > 0 && (
                <div className="space-y-2">
                  <div className="text-[11px] font-semibold uppercase tracking-wide text-accent-cool">
                    {t("bg.runningGroup", { count: activeTasks.length })}
                  </div>
                  {activeTasks.map((task) => (
                    <BackgroundTaskCard
                      key={task.taskId}
                      task={task}
                      nowMs={nowMs}
                      cancelling={cancellingBackgroundJobId === task.taskId}
                      onCancel={() => void cancelBackgroundJob(task.taskId)}
                      onOpenTrace={onOpenTrace}
                    />
                  ))}
                </div>
              )}
              {recentTasks.length > 0 && (
                <div className="space-y-2">
                  <div className="text-[11px] font-semibold uppercase tracking-wide text-ink-muted">
                    {t("bg.recentGroup", { count: recentTasks.length })}
                  </div>
                  {recentTasks.map((task) => (
                    <BackgroundTaskCard
                      key={task.taskId}
                      task={task}
                      nowMs={nowMs}
                      cancelling={false}
                      onCancel={() => {}}
                      onOpenTrace={onOpenTrace}
                    />
                  ))}
                </div>
              )}
            </div>
          )}
        </section>

        <hr className="border-hairline" />

        <section data-testid="workflow-plan-section" className="space-y-4">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <ListChecks className="h-4 w-4 text-accent-warm" />
              <h3 className="text-[13px] font-semibold text-ink-primary">{t("wf.sectionTitle")}</h3>
            </div>
            {conversationId && (
              <Button
                type="button"
                variant="ghost"
                size="xs"
                disabled={loadingWorkflow}
                onClick={() => void refreshWorkflow(conversationId)}
              >
                <RefreshCw className={cn("h-3 w-3", loadingWorkflow && "animate-spin")} />
                <span>{t("common.refresh")}</span>
              </Button>
            )}
          </div>

          {!conversationId ? (
            <div className="rounded-xl border border-hairline bg-elevated/40 px-4 py-6 text-center text-[12px] text-ink-muted">
              {t("wf.noConversation")}
            </div>
          ) : (
            <div className="space-y-4">
              <div className="grid grid-cols-5 gap-1.5">
                {WORKFLOW_PROGRESS_STAGES.map((stage, idx) => {
                  const isCurrent = currentStage === stage || (stage === "execute" && currentStage === "dispatched");
                  const isCompleted = currentStageIdx > idx || currentStage === "completed";
                  return (
                    <div
                      key={stage}
                      className={cn(
                        "rounded-lg border px-2 py-1.5 text-center text-[11px] font-medium transition-colors",
                        isCurrent
                          ? "border-accent-warm bg-[var(--accent-warm-soft)] text-accent-warm"
                          : isCompleted
                            ? "border-accent-emerald/40 bg-[var(--accent-emerald-soft)]/60 text-accent-emerald"
                            : "border-hairline bg-elevated/40 text-ink-muted",
                      )}
                    >
                      {t(`wf.stage.${isCurrent ? currentStage : stage}`)}
                    </div>
                  );
                })}
              </div>

              {currentStage === "cancelled" && <Badge variant="danger">{t("wf.stage.cancelled")}</Badge>}

              <Presence>
                {activeWorkflow && currentStage === "awaiting_approval" && (
                  <PlanApprovalCard
                    workflow={activeWorkflow}
                    busy={mutating}
                    onApprove={handleApprove}
                    onCancel={() => handleAdvance("cancelled")}
                  />
                )}
              </Presence>

              <div className="space-y-1.5">
                <div className="flex items-center justify-between gap-2">
                  <label htmlFor="workflow-summary-input" className="block text-[11.5px] font-medium text-ink-secondary">
                    {t("wf.summaryLabel")}
                  </label>
                  {currentStage === "plan" && mainDraft.trim() && !summaryDraft.trim() && (
                    <Button
                      type="button"
                      variant="outline"
                      size="xs"
                      data-testid="workflow-use-draft"
                      onClick={() => setSummaryDraft(mainDraft.trim())}
                    >
                      {t("wf.useMainDraft")}
                    </Button>
                  )}
                </div>
                <textarea
                  id="workflow-summary-input"
                  rows={3}
                  data-testid="workflow-summary-input"
                  value={summaryDraft}
                  onChange={(e) => setSummaryDraft(e.target.value)}
                  placeholder={t("wf.summaryPlaceholder")}
                  className="w-full resize-y rounded-lg border border-hairline bg-elevated px-2.5 py-1.5 text-[12.5px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/50 focus:outline-none"
                />
              </div>

              <div className="space-y-2">
                <div className="text-[11.5px] font-medium text-ink-secondary">
                  {t("wf.stepsLabel", { done: doneSteps, total: stepsDraft.length })}
                </div>
                {stepsDraft.length === 0 ? (
                  <div className="rounded-lg border border-dashed border-hairline px-3 py-3 text-[11.5px] text-ink-muted">
                    {t("wf.emptyWorkflow")}
                  </div>
                ) : (
                  <div className="space-y-1.5">
                    {stepsDraft.map((step) => (
                      <div
                        key={step.id}
                        className="flex items-start justify-between gap-2 rounded-lg border border-hairline bg-elevated/50 px-2.5 py-2 text-[12px]"
                      >
                        <button
                          type="button"
                          onClick={() =>
                            setStepsDraft((prev) =>
                              prev.map((item) => (item.id === step.id ? { ...item, done: !item.done } : item)),
                            )
                          }
                          className="flex items-start gap-2 text-left min-w-0 flex-1"
                        >
                          <CheckCircle2
                            className={cn("h-3.5 w-3.5 mt-0.5 shrink-0", step.done ? "text-accent-emerald" : "text-ink-muted/60")}
                          />
                          <div className="min-w-0 space-y-0.5">
                            <div className={cn("text-ink-primary", step.done && "line-through opacity-70")}>{step.title}</div>
                            {step.verifyCmd && <div className="font-mono text-[10.5px] text-ink-muted truncate">$ {step.verifyCmd}</div>}
                          </div>
                        </button>
                        <button
                          type="button"
                          aria-label="Remove step"
                          onClick={() => setStepsDraft((prev) => prev.filter((item) => item.id !== step.id))}
                          className="p-0.5 text-ink-muted hover:text-accent-rose"
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                        </button>
                      </div>
                    ))}
                  </div>
                )}

                <div className="grid grid-cols-1 sm:grid-cols-[1fr_1fr_auto] gap-1.5">
                  <input
                    type="text"
                    data-testid="workflow-step-title-input"
                    value={newStepTitle}
                    onChange={(e) => setNewStepTitle(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && !isImeComposing(e)) {
                        e.preventDefault();
                        handleAddStep();
                      }
                    }}
                    placeholder={t("wf.stepTitlePlaceholder")}
                    className="h-8 rounded-lg border border-hairline bg-surface px-2.5 text-[12px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/50 focus:outline-none"
                  />
                  <input
                    type="text"
                    data-testid="workflow-step-verify-input"
                    value={newStepVerify}
                    onChange={(e) => setNewStepVerify(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && !isImeComposing(e)) {
                        e.preventDefault();
                        handleAddStep();
                      }
                    }}
                    placeholder={t("wf.stepVerifyPlaceholder")}
                    className="h-8 rounded-lg border border-hairline bg-surface px-2.5 font-mono text-[11.5px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/50 focus:outline-none"
                  />
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    data-testid="workflow-step-add-button"
                    disabled={!newStepTitle.trim()}
                    onClick={handleAddStep}
                  >
                    <Plus className="h-3.5 w-3.5" />
                    <span>{t("wf.addStep")}</span>
                  </Button>
                </div>
              </div>

              <div className="flex flex-wrap items-center gap-2">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  data-testid="workflow-save-button"
                  disabled={mutating}
                  onClick={() => void handleSavePlan()}
                >
                  <Save className="h-3.5 w-3.5" />
                  <span>{t("wf.savePlan")}</span>
                </Button>

                {currentStage === "plan" && (
                  <Button
                    type="button"
                    variant="accent"
                    size="sm"
                    data-testid="workflow-submit-review-button"
                    disabled={mutating || (!summaryDraft.trim() && stepsDraft.length === 0)}
                    onClick={() => void handleAdvance("awaiting_approval")}
                  >
                    <ArrowRight className="h-3.5 w-3.5" />
                    <span>{t("wf.submitForReview")}</span>
                  </Button>
                )}

                {currentStage === "execute" && activeWorkflow && (
                  <Button
                    type="button"
                    variant="accent"
                    size="sm"
                    data-testid="workflow-run-approved"
                    disabled={mutating || agentBusy || !gatewayReady || draftDirty}
                    onClick={() => void handleRunApproved()}
                  >
                    <Play className="h-3.5 w-3.5" />
                    <span>{t("wf.runApproved")}</span>
                  </Button>
                )}

                {currentStage === "dispatched" && !agentBusy && (
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    data-testid="workflow-review-again"
                    disabled={mutating}
                    onClick={() => void handleAdvance("awaiting_approval")}
                  >
                    <RefreshCw className="h-3.5 w-3.5" />
                    <span>{t("wf.reviewAgain")}</span>
                  </Button>
                )}

                {(currentStage === "execute" || currentStage === "dispatched") && (
                  <Button
                    type="button"
                    variant="accent"
                    size="sm"
                    disabled={mutating || agentBusy}
                    onClick={() => void handleAdvance("verify")}
                  >
                    <ArrowRight className="h-3.5 w-3.5" />
                    <span>{t("wf.advanceVerify")}</span>
                  </Button>
                )}

                {currentStage === "verify" && (
                  <Button type="button" variant="accent" size="sm" disabled={mutating} onClick={() => void handleAdvance("completed")}>
                    <Check className="h-3.5 w-3.5" />
                    <span>{t("wf.markCompleted")}</span>
                  </Button>
                )}

                {currentStage !== "completed" && currentStage !== "cancelled" && (
                  <Button type="button" variant="ghost" size="sm" disabled={mutating} onClick={() => void handleAdvance("cancelled")}>
                    <XCircle className="h-3.5 w-3.5" />
                    <span>{t("wf.cancelWorkflow")}</span>
                  </Button>
                )}
              </div>

              {currentStage === "execute" && (!gatewayReady || agentBusy || draftDirty) && (
                <p data-testid="workflow-run-hint" className="text-[11.5px] text-ink-muted">
                  {!gatewayReady ? t("wf.configureGateway") : agentBusy ? t("wf.runBusy") : t("wf.runUnsaved")}
                </p>
              )}

              <div data-testid="workflow-evidence-ledger" className="rounded-xl border border-hairline bg-elevated/40 p-3 space-y-3">
                <div className="text-[12px] font-semibold text-ink-primary">{t("grounding.evidenceTitle")}</div>

                {activeWorkflow && activeWorkflow.groundingWarnings.length > 0 && (
                  <div className="rounded-lg border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-3 py-2 space-y-1">
                    <div className="flex items-center gap-1.5 text-[11.5px] font-semibold text-accent-rose">
                      <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                      <span>{t("grounding.warningsTitle", { count: activeWorkflow.groundingWarnings.length })}</span>
                    </div>
                    <ul className="list-disc pl-4 space-y-0.5 text-[11px] text-accent-rose">
                      {activeWorkflow.groundingWarnings.map((warn, i) => (
                        <li key={i}>{warn}</li>
                      ))}
                    </ul>
                  </div>
                )}

                <div className="space-y-1">
                  <div className="text-[11px] font-medium text-ink-secondary">
                    {t("grounding.readFilesLabel", { count: activeWorkflow?.readFiles.length ?? 0 })}
                  </div>
                  {activeWorkflow && activeWorkflow.readFiles.length > 0 ? (
                    <div className="flex flex-wrap gap-1.5">
                      {activeWorkflow.readFiles.map((file) => (
                        <Badge key={file} variant="neutral" className="font-mono">
                          <FileCode2 className="h-2.5 w-2.5 shrink-0" />
                          <span>{file}</span>
                        </Badge>
                      ))}
                    </div>
                  ) : (
                    <div className="text-[11px] text-ink-muted">{t("grounding.noReadFiles")}</div>
                  )}
                </div>

                <div className="space-y-1">
                  <div className="text-[11px] font-medium text-ink-secondary">
                    {t("grounding.verifiedCmdsLabel", { count: activeWorkflow?.verifiedCommands.length ?? 0 })}
                  </div>
                  {activeWorkflow && activeWorkflow.verifiedCommands.length > 0 ? (
                    <div className="flex flex-wrap gap-1.5">
                      {activeWorkflow.verifiedCommands.map((cmd, idx) => (
                        <Badge key={`${cmd}-${idx}`} variant="emerald" className="font-mono">
                          <Terminal className="h-2.5 w-2.5 shrink-0" />
                          <span>{cmd}</span>
                        </Badge>
                      ))}
                    </div>
                  ) : (
                    <div className="text-[11px] text-ink-muted">{t("grounding.noVerifiedCmds")}</div>
                  )}
                </div>
              </div>
            </div>
          )}
        </section>
      </div>
    </EntityDrawer>
  );
}
