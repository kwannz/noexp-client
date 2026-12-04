import { useEffect, useState } from "react";
import {
  Activity,
  AlertCircle,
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
import type {
  BackgroundTaskInfo,
  BackgroundTaskKind,
  WorkflowPlanStep,
  WorkflowState,
} from "@/core/bindings";
import { parseRoutedTaskId } from "@/core/backgroundTaskId";
import { describeErrorSummary } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { isImeComposing } from "@/ui/ime";
import { Badge, Button, Drawer, Meter } from "@/ui/primitives";
import { Presence } from "@/ui/motion";
import { statusTone } from "@/ui/status";
import { cn } from "@/ui/utils";
import { PlanApprovalCard } from "@/features/workflows/PlanApprovalCard";
import {
  WORKFLOW_PROGRESS_STAGES,
  buildWorkflowPlanPayload,
  createWorkflowStep,
  formatBackgroundJobDuration,
  getWorkflowStageIndex,
  isBackgroundJobActive,
  isWorkflowDraftDirty,
  partitionBackgroundJobs,
  useWorkflowStore,
} from "@/features/workflows/store";

export interface WorkflowDrawerProps {
  open: boolean;
  onClose: () => void;
  embedded?: boolean;
  conversationId: string | null;
  /** CREAO-12: the open conversation's unsent draft, offered as the plan summary. */
  mainDraft: string;
  /** CREAO-12: whether a model gateway is configured, so the approved plan can run. */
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
  const { t: tr } = useI18n();
  const backgroundJobs = useWorkflowStore((s) => s.backgroundJobs);
  const workflowByConversation = useWorkflowStore(
    (s) => s.workflowByConversation,
  );
  const loadingBackgroundJobs = useWorkflowStore((s) => s.loadingBackgroundJobs);
  const loadingWorkflow = useWorkflowStore((s) => s.loadingWorkflow);
  const mutating = useWorkflowStore((s) => s.mutating);
  const cancellingBackgroundJobId = useWorkflowStore((s) => s.cancellingBackgroundJobId);
  const error = useWorkflowStore((s) => s.error);
  const refreshBackgroundJobs = useWorkflowStore((s) => s.refreshBackgroundJobs);
  const cancelBackgroundJob = useWorkflowStore((s) => s.cancelBackgroundJob);
  const refreshWorkflow = useWorkflowStore((s) => s.refreshWorkflow);
  const saveWorkflowPlan = useWorkflowStore((s) => s.saveWorkflowPlan);
  const approveWorkflowPlan = useWorkflowStore((s) => s.approveWorkflowPlan);
  const runApprovedWorkflow = useWorkflowStore((s) => s.runApprovedWorkflow);
  const advanceWorkflowStage = useWorkflowStore((s) => s.advanceWorkflowStage);

  const activeWorkflow = conversationId
    ? (workflowByConversation[conversationId] ?? null)
    : null;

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
    if (conversationId) {
      void refreshWorkflow(conversationId);
    } else {
      setSummaryDraft("");
      setStepsDraft([]);
    }
  }, [open, conversationId, refreshBackgroundJobs, refreshWorkflow]);

  useEffect(() => {
    if (!conversationId) {
      setSummaryDraft("");
      setStepsDraft([]);
      return;
    }
    if (activeWorkflow) {
      setSummaryDraft(activeWorkflow.summary);
      setStepsDraft(activeWorkflow.steps);
    } else {
      setSummaryDraft("");
      setStepsDraft([]);
    }
  }, [conversationId, activeWorkflow]);

  useEffect(() => {
    if (!open) return;
    const timer = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [open]);

  const { active: activeTasks, recent: recentTasks } =
    partitionBackgroundJobs(backgroundJobs);

  // CREAO-12: a reply running in this chat (the plan's run or any other) blocks another run.
  const agentBusy = backgroundJobs.some(
    (job) =>
      job.conversationId === conversationId &&
      job.kind === "agent_run" &&
      isBackgroundJobActive(job.status),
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
    const payload = buildWorkflowPlanPayload(
      activeWorkflow,
      conversationId,
      summaryDraft,
      stepsDraft,
    );
    const saved = await saveWorkflowPlan(payload);
    if (saved) {
      setNotice(tr("wf.planSaved"));
      onWorkflowChanged?.(saved);
    }
  };

  const handleApprove = async () => {
    if (!conversationId || mutating) return;
    setNotice(null);
    // Approve exactly what is on screen: the saved edit, or the stored revision shown.
    let reviewed = activeWorkflow;
    if (draftDirty) {
      const payload = buildWorkflowPlanPayload(
        activeWorkflow,
        conversationId,
        summaryDraft,
        stepsDraft,
      );
      reviewed = await saveWorkflowPlan(payload);
    }
    if (!reviewed) return;
    const updated = await approveWorkflowPlan(reviewed);
    if (updated) {
      setNotice(tr("wf.planApprovedNotice"));
      onWorkflowChanged?.(updated);
    }
  };

  const handleRunApproved = async () => {
    if (!activeWorkflow || mutating) return;
    setNotice(null);
    // No `onWorkflowChanged` here: it reloads the open chat, and doing that while the reply
    // streams would apply its first text twice. The chat loads the reply from the run's events.
    const updated = await runApprovedWorkflow(activeWorkflow);
    if (updated) setNotice(tr("wf.runStarted"));
  };

  const handleAdvance = async (
    nextStage: "awaiting_approval" | "verify" | "completed" | "cancelled",
  ) => {
    if (!conversationId || mutating) return;
    setNotice(null);

    if (
      nextStage !== "cancelled" &&
      isWorkflowDraftDirty(activeWorkflow, summaryDraft, stepsDraft)
    ) {
      const payload = buildWorkflowPlanPayload(
        activeWorkflow,
        conversationId,
        summaryDraft,
        stepsDraft,
      );
      const saved = await saveWorkflowPlan(payload);
      if (!saved) return;
      if (saved.stage === nextStage) {
        onWorkflowChanged?.(saved);
        return;
      }
    }

    const updated = await advanceWorkflowStage(conversationId, nextStage);
    if (updated) {
      onWorkflowChanged?.(updated);
    }
  };

  const body = (
    <div className="space-y-6">
        {error != null && (
          <div className="flex items-center gap-2 rounded-lg border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-3 py-2 text-[12px] text-accent-rose">
            <AlertCircle className="h-4 w-4 shrink-0" />
            <span className="break-all">{describeErrorSummary(error, tr)}</span>
          </div>
        )}

        {notice && (
          <div className="flex items-center gap-2 rounded-lg border border-accent-emerald/35 bg-[var(--accent-emerald-soft)] px-3 py-2 text-[12px] text-accent-emerald">
            <Check className="h-4 w-4 shrink-0" />
            <span>{notice}</span>
          </div>
        )}

        {/* Upper Zone: Live Background Tasks (7 kinds) */}
        <section data-testid="workflow-tasks-section" className="space-y-3">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <Activity className="h-4 w-4 text-accent-cool" />
              <h3 className="text-[13px] font-semibold text-ink-primary">
                {tr("bg.sectionTasks")}
              </h3>
            </div>
            <Button
              type="button"
              variant="ghost"
              size="xs"
              disabled={loadingBackgroundJobs}
              onClick={() => {
                void refreshBackgroundJobs();
              }}
            >
              <RefreshCw
                className={cn("h-3 w-3", loadingBackgroundJobs && "animate-spin")}
              />
              <span>{tr("common.refresh")}</span>
            </Button>
          </div>

          {backgroundJobs.length === 0 ? (
            <div className="rounded-xl border border-hairline bg-elevated/40 px-4 py-6 text-center text-[12px] text-ink-muted">
              {tr("bg.emptyTasks")}
            </div>
          ) : (
            <div className="space-y-3">
              {activeTasks.length > 0 && (
                <div className="space-y-2">
                  <div className="text-[11px] font-semibold uppercase tracking-wide text-accent-cool">
                    {tr("bg.runningGroup", { count: activeTasks.length })}
                  </div>
                  {activeTasks.map((task) => (
                    <BackgroundTaskCard
                      key={task.taskId}
                      task={task}
                      nowMs={nowMs}
                      cancelling={cancellingBackgroundJobId === task.taskId}
                      onCancel={() => {
                        void cancelBackgroundJob(task.taskId);
                      }}
                      onOpenTrace={onOpenTrace}
                    />
                  ))}
                </div>
              )}

              {recentTasks.length > 0 && (
                <div className="space-y-2">
                  <div className="text-[11px] font-semibold uppercase tracking-wide text-ink-muted">
                    {tr("bg.recentGroup", { count: recentTasks.length })}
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

        {/* Lower Zone: Plan-First 5-Stage Workflow + Evidence Ledger */}
        <section data-testid="workflow-plan-section" className="space-y-4">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <ListChecks className="h-4 w-4 text-accent-warm" />
              <h3 className="text-[13px] font-semibold text-ink-primary">
                {tr("wf.sectionTitle")}
              </h3>
            </div>
            {conversationId && (
              <Button
                type="button"
                variant="ghost"
                size="xs"
                disabled={loadingWorkflow}
                onClick={() => {
                  void refreshWorkflow(conversationId);
                }}
              >
                <RefreshCw
                  className={cn("h-3 w-3", loadingWorkflow && "animate-spin")}
                />
                <span>{tr("common.refresh")}</span>
              </Button>
            )}
          </div>

          {!conversationId ? (
            <div className="rounded-xl border border-hairline bg-elevated/40 px-4 py-6 text-center text-[12px] text-ink-muted">
              {tr("wf.noConversation")}
            </div>
          ) : (
            <div className="space-y-4">
              {/* 5-Stage Progress Bar */}
              <div className="grid grid-cols-5 gap-1.5">
                {WORKFLOW_PROGRESS_STAGES.map((stage, idx) => {
                  // A started plan (`dispatched`) shows in the Execute step under its own name.
                  const isCurrent =
                    currentStage === stage ||
                    (stage === "execute" && currentStage === "dispatched");
                  const isCompleted =
                    currentStageIdx > idx || currentStage === "completed";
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
                      {tr(`wf.stage.${isCurrent ? currentStage : stage}`)}
                    </div>
                  );
                })}
              </div>

              {currentStage === "cancelled" && (
                <Badge variant="danger">{tr("wf.stage.cancelled")}</Badge>
              )}

              {/* Embedded Approval Card when awaiting approval */}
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

              {/* Editable Plan Summary */}
              <div className="space-y-1.5">
                <div className="flex items-center justify-between gap-2">
                  <label
                    htmlFor="workflow-summary-input"
                    className="block text-[11.5px] font-medium text-ink-secondary"
                  >
                    {tr("wf.summaryLabel")}
                  </label>
                  {currentStage === "plan" && mainDraft.trim() && !summaryDraft.trim() && (
                    <Button
                      type="button"
                      variant="outline"
                      size="xs"
                      data-testid="workflow-use-draft"
                      onClick={() => setSummaryDraft(mainDraft.trim())}
                    >
                      {tr("wf.useMainDraft")}
                    </Button>
                  )}
                </div>
                <textarea
                  id="workflow-summary-input"
                  rows={3}
                  data-testid="workflow-summary-input"
                  value={summaryDraft}
                  onChange={(e) => setSummaryDraft(e.target.value)}
                  placeholder={tr("wf.summaryPlaceholder")}
                  className="w-full resize-y rounded-lg border border-hairline bg-elevated px-2.5 py-1.5 text-[12.5px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/50 focus:outline-none"
                />
              </div>

              {/* Editable Steps Checklist */}
              <div className="space-y-2">
                <div className="text-[11.5px] font-medium text-ink-secondary">
                  {tr("wf.stepsLabel", {
                    done: doneSteps,
                    total: stepsDraft.length,
                  })}
                </div>

                {stepsDraft.length === 0 ? (
                  <div className="rounded-lg border border-dashed border-hairline px-3 py-3 text-[11.5px] text-ink-muted">
                    {tr("wf.emptyWorkflow")}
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
                              prev.map((item) =>
                                item.id === step.id
                                  ? { ...item, done: !item.done }
                                  : item,
                              ),
                            )
                          }
                          className="flex items-start gap-2 text-left min-w-0 flex-1"
                        >
                          <CheckCircle2
                            className={cn(
                              "h-3.5 w-3.5 mt-0.5 shrink-0",
                              step.done
                                ? "text-accent-emerald"
                                : "text-ink-muted/60",
                            )}
                          />
                          <div className="min-w-0 space-y-0.5">
                            <div
                              className={cn(
                                "text-ink-primary",
                                step.done && "line-through opacity-70",
                              )}
                            >
                              {step.title}
                            </div>
                            {step.verifyCmd && (
                              <div className="font-mono text-[10.5px] text-ink-muted truncate">
                                $ {step.verifyCmd}
                              </div>
                            )}
                          </div>
                        </button>
                        <button
                          type="button"
                          aria-label="Remove step"
                          onClick={() =>
                            setStepsDraft((prev) =>
                              prev.filter((item) => item.id !== step.id),
                            )
                          }
                          className="p-0.5 text-ink-muted hover:text-accent-rose"
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                        </button>
                      </div>
                    ))}
                  </div>
                )}

                {/* Add Step Form */}
                <div className="grid grid-cols-1 sm:grid-cols-[1fr_1fr_auto] gap-1.5">
                  <input
                    type="text"
                    data-testid="workflow-step-title-input"
                    value={newStepTitle}
                    onChange={(e) => setNewStepTitle(e.target.value)}
                    onKeyDown={(e) => {
                      if (isImeComposing(e)) return;
                      if (e.key === "Enter") {
                        e.preventDefault();
                        handleAddStep();
                      }
                    }}
                    placeholder={tr("wf.stepTitlePlaceholder")}
                    className="h-8 rounded-lg border border-hairline bg-surface px-2.5 text-[12px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/50 focus:outline-none"
                  />
                  <input
                    type="text"
                    data-testid="workflow-step-verify-input"
                    value={newStepVerify}
                    onChange={(e) => setNewStepVerify(e.target.value)}
                    onKeyDown={(e) => {
                      if (isImeComposing(e)) return;
                      if (e.key === "Enter") {
                        e.preventDefault();
                        handleAddStep();
                      }
                    }}
                    placeholder={tr("wf.stepVerifyPlaceholder")}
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
                    <span>{tr("wf.addStep")}</span>
                  </Button>
                </div>
              </div>

              {/* Stage Controls */}
              <div className="flex flex-wrap items-center gap-2">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  data-testid="workflow-save-button"
                  disabled={mutating}
                  onClick={() => {
                    void handleSavePlan();
                  }}
                >
                  <Save className="h-3.5 w-3.5" />
                  <span>{tr("wf.savePlan")}</span>
                </Button>

                {currentStage === "plan" && (
                  <Button
                    type="button"
                    variant="accent"
                    size="sm"
                    data-testid="workflow-submit-review-button"
                    disabled={
                      mutating ||
                      (!summaryDraft.trim() && stepsDraft.length === 0)
                    }
                    onClick={() => {
                      void handleAdvance("awaiting_approval");
                    }}
                  >
                    <ArrowRight className="h-3.5 w-3.5" />
                    <span>{tr("wf.submitForReview")}</span>
                  </Button>
                )}

                {currentStage === "execute" && activeWorkflow && (
                  <Button
                    type="button"
                    variant="accent"
                    size="sm"
                    data-testid="workflow-run-approved"
                    disabled={mutating || agentBusy || !gatewayReady || draftDirty}
                    onClick={() => {
                      void handleRunApproved();
                    }}
                  >
                    <Play className="h-3.5 w-3.5" />
                    <span>{tr("wf.runApproved")}</span>
                  </Button>
                )}

                {currentStage === "dispatched" && !agentBusy && (
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    data-testid="workflow-review-again"
                    disabled={mutating}
                    onClick={() => {
                      void handleAdvance("awaiting_approval");
                    }}
                  >
                    <RefreshCw className="h-3.5 w-3.5" />
                    <span>{tr("wf.reviewAgain")}</span>
                  </Button>
                )}

                {(currentStage === "execute" || currentStage === "dispatched") && (
                  <Button
                    type="button"
                    variant="accent"
                    size="sm"
                    disabled={mutating || agentBusy}
                    onClick={() => {
                      void handleAdvance("verify");
                    }}
                  >
                    <ArrowRight className="h-3.5 w-3.5" />
                    <span>{tr("wf.advanceVerify")}</span>
                  </Button>
                )}

                {currentStage === "verify" && (
                  <Button
                    type="button"
                    variant="accent"
                    size="sm"
                    disabled={mutating}
                    onClick={() => {
                      void handleAdvance("completed");
                    }}
                  >
                    <Check className="h-3.5 w-3.5" />
                    <span>{tr("wf.markCompleted")}</span>
                  </Button>
                )}

                {currentStage !== "completed" &&
                  currentStage !== "cancelled" && (
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      disabled={mutating}
                      onClick={() => {
                        void handleAdvance("cancelled");
                      }}
                    >
                      <XCircle className="h-3.5 w-3.5" />
                      <span>{tr("wf.cancelWorkflow")}</span>
                    </Button>
                  )}
              </div>

              {currentStage === "execute" && (!gatewayReady || agentBusy || draftDirty) && (
                <p data-testid="workflow-run-hint" className="text-[11.5px] text-ink-muted">
                  {!gatewayReady
                    ? tr("wf.configureGateway")
                    : agentBusy
                      ? tr("wf.runBusy")
                      : tr("wf.runUnsaved")}
                </p>
              )}

              {/* Grounding Evidence Ledger */}
              <div
                data-testid="workflow-evidence-ledger"
                className="rounded-xl border border-hairline bg-elevated/40 p-3 space-y-3"
              >
                <div className="text-[12px] font-semibold text-ink-primary">
                  {tr("grounding.evidenceTitle")}
                </div>

                {activeWorkflow && activeWorkflow.groundingWarnings.length > 0 && (
                  <div className="rounded-lg border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-3 py-2 space-y-1">
                    <div className="flex items-center gap-1.5 text-[11.5px] font-semibold text-accent-rose">
                      <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                      <span>
                        {tr("grounding.warningsTitle", {
                          count: activeWorkflow.groundingWarnings.length,
                        })}
                      </span>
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
                    {tr("grounding.readFilesLabel", {
                      count: activeWorkflow?.readFiles.length ?? 0,
                    })}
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
                    <div className="text-[11px] text-ink-muted">
                      {tr("grounding.noReadFiles")}
                    </div>
                  )}
                </div>

                <div className="space-y-1">
                  <div className="text-[11px] font-medium text-ink-secondary">
                    {tr("grounding.verifiedCmdsLabel", {
                      count: activeWorkflow?.verifiedCommands.length ?? 0,
                    })}
                  </div>
                  {activeWorkflow &&
                  activeWorkflow.verifiedCommands.length > 0 ? (
                    <div className="flex flex-wrap gap-1.5">
                      {activeWorkflow.verifiedCommands.map((cmd, idx) => (
                        <Badge
                          key={`${cmd}-${idx}`}
                          variant="emerald"
                          className="font-mono"
                        >
                          <Terminal className="h-2.5 w-2.5 shrink-0" />
                          <span>{cmd}</span>
                        </Badge>
                      ))}
                    </div>
                  ) : (
                    <div className="text-[11px] text-ink-muted">
                      {tr("grounding.noVerifiedCmds")}
                    </div>
                  )}
                </div>
              </div>
            </div>
          )}
        </section>
    </div>
  );

  if (embedded) return body;

  return (
    <Drawer
      open={open}
      onClose={onClose}
      title={tr("bg.drawerTitle")}
      subtitle={tr("bg.drawerSubtitle")}
      widthClass="w-full sm:w-[580px]"
    >
      {body}
    </Drawer>
  );
}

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
  const { t: tr } = useI18n();
  const Icon = TASK_KIND_ICON[task.kind] ?? Activity;
  const active = isBackgroundJobActive(task.status);
  const isBackgroundCommand = parseRoutedTaskId(task.taskId)?.kind === "backgroundCommand";

  return (
    <div
      data-testid={`bg-task-card-${task.taskId}`}
      className="rounded-xl border border-hairline bg-elevated/50 p-3 space-y-2"
    >
      <div className="flex items-start justify-between gap-2">
        <div className="flex items-start gap-2 min-w-0">
          <Icon className="h-3.5 w-3.5 mt-0.5 text-accent-cool shrink-0" />
          <div className="min-w-0 space-y-1">
            <div className="text-[12.5px] font-medium text-ink-primary truncate">
              {task.title}
            </div>
            <div className="flex flex-wrap items-center gap-1.5">
              <Badge variant="neutral">
                {isBackgroundCommand
                  ? tr("bg.backgroundCommand")
                  : tr(`bg.kind.${task.kind}`)}
              </Badge>
              <Badge variant={statusTone(task.status)}>
                {tr(`bg.status.${task.status}`)}
              </Badge>
              {task.stage && !isBackgroundCommand && (
                <Badge variant="neutral" className="font-mono">
                  {task.stage}
                </Badge>
              )}
              <span className="font-mono text-[10.5px] text-ink-muted tabular-nums">
                {formatBackgroundJobDuration(
                  task.startedAt,
                  task.updatedAt,
                  nowMs,
                  active,
                )}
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
              <span>{tr("bg.openDiagnostics")}</span>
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
              {cancelling ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : (
                <Square className="h-2.5 w-2.5 fill-current" />
              )}
              <span>{tr("common.stop")}</span>
            </Button>
          )}
        </div>
      </div>

      {typeof task.progressPct === "number" && (
        <Meter segments={[{ pct: task.progressPct, className: "bg-accent-cool" }]} />
      )}

      {task.logSummary && (
        <p className="text-[11px] leading-relaxed text-ink-secondary break-words line-clamp-2">
          {task.logSummary}
        </p>
      )}
    </div>
  );
}
