import { useEffect, useMemo, useRef, useState } from "react";
import {
  CalendarClock,
  ChevronDown,
  ChevronRight,
  Clock,
  History,
  Download,
  Loader2,
  Pencil,
  Play,
  Plus,
  RefreshCw,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import type { ConversationTreeView, ModelSpec, ScheduleJob, ScheduleTrigger } from "@/core/bindings";
import { SPECIALIST_ROLE_IDS } from "@/core/delegateRoles";
import { describeErrorSummary } from "@/core/errors";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { normalizeEntityTag } from "@/core/skillHelpers";
import { buildExportFilename, triggerTextDownload } from "@/ui/download";
import { isImeComposing } from "@/ui/ime";
import { Badge, Button, Drawer, Switch, InlineNotice } from "@/ui/primitives";
import {
  createBlankScheduleJob,
  createScheduleFromRequest,
  CRON_PRESETS,
  exportScheduleDefinition,
  formatTriggerSummary,
  importScheduleDefinition,
  SCHEDULE_FILE_REASON_KEYS,
  ScheduleFileError,
  fromIntervalSeconds,
  listReusableRequests,
  toIntervalSeconds,
  validateCronExpr,
  validateScheduleJob,
  type IntervalUnit,
} from "@/features/schedules/scheduleLogic";
import { useSkillsCatalog } from "@/core/skillsCatalog";
import { ScheduleVersions } from "@/features/schedules/ScheduleVersions";
import { useSchedulesStore } from "@/features/schedules/store";

export interface SchedulesDrawerProps {
  open: boolean;
  onClose: () => void;
  embedded?: boolean;
  activeConversationId?: string | null;
  /** The open conversation's tree, whose user requests can become jobs. */
  activeTree?: ConversationTreeView | null;
  /** Models the gateway offers; a job can pin one of them. */
  models?: ModelSpec[];
  onInspectRun?: (runId: string) => void;
}

export function SchedulesDrawer({
  open,
  onClose,
  embedded = false,
  activeConversationId = null,
  activeTree = null,
  models = [],
  onInspectRun,
}: SchedulesDrawerProps) {
  const { t: tp } = useI18n();
  const {
    jobs,
    customRoles,
    runsByJob,
    loading,
    saving,
    runningJobId,
    error,
    notice,
    clearFeedback,
    refresh,
    saveJob,
    deleteJob,
    toggleJob,
    runNow,
    loadRuns,
  } = useSchedulesStore();
  const skills = useSkillsCatalog((s) => s.skills);

  useEffect(() => {
    if (open) {
      clearFeedback();
      void refresh();
    }
  }, [open, clearFeedback, refresh]);

  const [editingJob, setEditingJob] = useState<ScheduleJob | null>(null);
  const [versionsJobId, setVersionsJobId] = useState<string | null>(null);
  const versionsJob = jobs.find((job) => job.id === versionsJobId) ?? null;
  const importInput = useRef<HTMLInputElement>(null);
  const [importPreview, setImportPreview] = useState(false);
  const [runInputs, setRunInputs] = useState<Record<string, string>>({});
  const [intervalVal, setIntervalVal] = useState(1);
  const [intervalUnit, setIntervalUnit] = useState<IntervalUnit>("hours");
  const [cronExpr, setCronExpr] = useState("0 9 * * *");
  const [onceAt, setOnceAt] = useState("");
  const [tagInput, setTagInput] = useState("");
  const [formError, setFormError] = useState<string | null>(null);
  const [expandedHistoryJobId, setExpandedHistoryJobId] = useState<
    string | null
  >(null);

  const cronValidation = useMemo(() => validateCronExpr(cronExpr), [cronExpr]);
  const requests = useMemo(
    () => listReusableRequests(activeTree, activeConversationId),
    [activeTree, activeConversationId],
  );

  const roleOptions = useMemo(() => {
    const builtin = SPECIALIST_ROLE_IDS.map((id) => ({
      id,
      label: tp(`schedules.role.${id}` as TranslationKey),
    }));
    const seen = new Set<string>(SPECIALIST_ROLE_IDS);
    const extras = customRoles
      .filter((r) => !seen.has(r.id))
      .map((r) => ({ id: r.id, label: r.name || r.id }));
    return [...builtin, ...extras];
  }, [customRoles, tp]);

  const openEditor = (job: ScheduleJob, imported = false) => {
    setVersionsJobId(null);
    setImportPreview(imported);
    setEditingJob({ ...job, tags: [...job.tags] });
    if (job.trigger.kind === "interval") {
      const parsed = fromIntervalSeconds(job.trigger.secs);
      setIntervalVal(parsed.value);
      setIntervalUnit(parsed.unit);
    } else if (job.trigger.kind === "cron") {
      setCronExpr(job.trigger.expr);
    } else if (job.trigger.kind === "once") {
      setOnceAt(job.trigger.runAt);
    }
    setTagInput("");
    setFormError(null);
  };

  const setTriggerKind = (kind: ScheduleTrigger["kind"]) => {
    if (!editingJob) return;
    const nextTrigger: ScheduleTrigger =
      kind === "interval"
        ? { kind: "interval", secs: toIntervalSeconds(intervalVal, intervalUnit) }
        : kind === "cron"
          ? { kind: "cron", expr: cronExpr }
          : {
              kind: "once",
              runAt:
                onceAt || new Date(Date.now() + 3600_000).toISOString().slice(0, 19) + "Z",
            };
    if (kind === "once" && !onceAt) {
      setOnceAt(nextTrigger.kind === "once" ? nextTrigger.runAt : "");
    }
    setEditingJob({ ...editingJob, trigger: nextTrigger });
    setFormError(null);
  };

  const handleAddTag = () => {
    if (!editingJob) return;
    const norm = normalizeEntityTag(tagInput);
    if (!norm) return;
    if (!editingJob.tags.includes(norm)) {
      setEditingJob({ ...editingJob, tags: [...editingJob.tags, norm] });
    }
    setTagInput("");
  };

  const handleSaveJob = async () => {
    if (!editingJob) return;
    const trigger: ScheduleTrigger =
      editingJob.trigger.kind === "interval"
        ? { kind: "interval", secs: toIntervalSeconds(intervalVal, intervalUnit) }
        : editingJob.trigger.kind === "cron"
          ? { kind: "cron", expr: cronExpr.trim() }
          : { kind: "once", runAt: onceAt.trim() };

    const candidate: ScheduleJob = {
      ...editingJob,
      name: editingJob.name.trim(),
      prompt: editingJob.prompt.trim(),
      trigger,
    };
    const errMsg = validateScheduleJob(candidate);
    if (errMsg) {
      setFormError(errMsg);
      return;
    }
    // A skill or role this app does not have would be left out of every run without a word, so
    // the job is not saved until another one (or none) is chosen.
    const missing =
      candidate.skillId && !skills.some((s) => s.id === candidate.skillId)
        ? candidate.skillId
        : candidate.roleId && !roleOptions.some((r) => r.id === candidate.roleId)
          ? candidate.roleId
          : null;
    if (missing) {
      setFormError(tp("schedules.missingReferenceSave", { id: missing }));
      return;
    }
    const saved = await saveJob(candidate);
    if (saved) {
      setEditingJob(null);
      setImportPreview(false);
      setFormError(null);
    }
  };

  const readTaskFile = async (file: File | undefined) => {
    if (!file) return;
    try {
      openEditor(importScheduleDefinition(await file.text()), true);
    } catch (err) {
      logWarn("schedules", "import_task_file_failed", err);
      setFormError(
        tp("schedules.invalidFile", {
          reason:
            err instanceof ScheduleFileError
              ? tp(SCHEDULE_FILE_REASON_KEYS[err.reason], { field: err.field ?? "" })
              : (describeErrorSummary(err, tp) ?? ""),
        }),
      );
    }
  };

  const runWithInput = async (jobId: string) => {
    const submitted = runInputs[jobId] ?? "";
    const record = await runNow(jobId, submitted.trim() || undefined);
    // Only a completed run uses the input up; a failed one keeps it for another try.
    if (record?.status === "completed") {
      setRunInputs((inputs) => {
        if (inputs[jobId] !== submitted) return inputs;
        const next = { ...inputs };
        delete next[jobId];
        return next;
      });
    }
  };

  const handleToggleHistory = async (jobId: string) => {
    if (expandedHistoryJobId === jobId) {
      setExpandedHistoryJobId(null);
      return;
    }
    setExpandedHistoryJobId(jobId);
    await loadRuns(jobId);
  };

  const noticeText = notice
    ? notice === "saved"
      ? tp("schedules.savedNotice")
      : notice.startsWith("ran:")
        ? tp("schedules.triggeredNotice", { status: notice.slice(4) })
        : null
    : null;

  const body = (
    <div className="flex flex-col gap-3.5">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-1.5">
            <Button
              size="xs"
              variant="accent"
              onClick={() =>
                openEditor({ ...createBlankScheduleJob(), conversationId: activeConversationId })
              }
            >
              <Plus className="h-3 w-3" />
              {tp("schedules.newJob")}
            </Button>
            <Button
              size="xs"
              variant="outline"
              disabled={editingJob !== null}
              onClick={() => importInput.current?.click()}
            >
              <Upload className="h-3 w-3" />
              {tp("schedules.importFile")}
            </Button>
            <input
              ref={importInput}
              type="file"
              hidden
              accept=".json,application/json"
              aria-label={tp("schedules.importFile")}
              onChange={(e) => {
                const file = e.target.files?.[0];
                e.target.value = "";
                void readTaskFile(file);
              }}
            />
          </div>
          <Button
            size="xs"
            variant="outline"
            disabled={loading}
            onClick={() => void refresh()}
          >
            <RefreshCw
              className={loading ? "h-3 w-3 animate-spin" : "h-3 w-3"}
            />
            {tp("schedules.refresh")}
          </Button>
        </div>

        {activeTree && requests.length > 0 && !editingJob && (
          <label className="block space-y-1 text-xs text-ink-secondary">
            <span>{tp("schedules.reuseRequest")}</span>
            <select
              value=""
              onChange={(e) => {
                const request = requests.find((msg) => msg.id === e.target.value);
                const job = request && createScheduleFromRequest(activeTree.conversation, request);
                if (job) openEditor(job);
              }}
              className="h-8 w-full rounded-lg border border-hairline bg-elevated px-2 text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
            >
              <option value="">{tp("schedules.chooseRequest")}</option>
              {requests.map((msg) => (
                <option key={msg.id} value={msg.id}>
                  {msg.content.trim().slice(0, 140)}
                </option>
              ))}
            </select>
          </label>
        )}

        {noticeText && (
          <InlineNotice tone="success">{noticeText}</InlineNotice>
        )}

        {(error != null || formError) && (
          <InlineNotice tone="error">{formError ?? describeErrorSummary(error, tp)}</InlineNotice>
        )}

        {editingJob ? (
          <div className="rounded-xl border border-accent-warm/35 bg-surface p-3.5 space-y-2.5 text-xs">
            {importPreview && (
              <p role="status" className="text-ink-secondary">
                {tp("schedules.importPreview")}
              </p>
            )}
            <label className="block space-y-1">
              <span className="text-ink-secondary">
                {tp("schedules.fieldName")}
              </span>
              <input
                type="text"
                value={editingJob.name}
                onChange={(e) =>
                  setEditingJob({ ...editingJob, name: e.target.value })
                }
                className="h-8 w-full rounded-lg border border-hairline bg-elevated px-2.5 text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
              />
            </label>

            <label className="block space-y-1">
              <span className="text-ink-secondary">
                {tp("schedules.fieldPrompt")}
              </span>
              <textarea
                rows={3}
                value={editingJob.prompt}
                onChange={(e) =>
                  setEditingJob({ ...editingJob, prompt: e.target.value })
                }
                className="w-full rounded-lg border border-hairline bg-elevated p-2 text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
              />
            </label>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
              <label className="space-y-1">
                <span className="text-ink-secondary">
                  {tp("schedules.fieldSkill")}
                </span>
                <select
                  value={editingJob.skillId ?? ""}
                  onChange={(e) =>
                    setEditingJob({
                      ...editingJob,
                      skillId: e.target.value || null,
                    })
                  }
                  className="h-8 w-full rounded-lg border border-hairline bg-elevated px-2 text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
                >
                  <option value="">{tp("schedules.fieldSkillNone")}</option>
                  {editingJob.skillId && !skills.some((s) => s.id === editingJob.skillId) && (
                    <option value={editingJob.skillId}>
                      {tp("schedules.missingReference", { id: editingJob.skillId })}
                    </option>
                  )}
                  {skills.map((s) => (
                    <option key={s.id} value={s.id}>
                      {s.title}
                    </option>
                  ))}
                </select>
              </label>

              <label className="space-y-1">
                <span className="text-ink-secondary">
                  {tp("schedules.fieldRole")}
                </span>
                <select
                  value={editingJob.roleId ?? ""}
                  onChange={(e) =>
                    setEditingJob({
                      ...editingJob,
                      roleId: e.target.value || null,
                    })
                  }
                  className="h-8 w-full rounded-lg border border-hairline bg-elevated px-2 text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
                >
                  <option value="">{tp("schedules.fieldRoleNone")}</option>
                  {editingJob.roleId && !roleOptions.some((r) => r.id === editingJob.roleId) && (
                    <option value={editingJob.roleId}>
                      {tp("schedules.missingReference", { id: editingJob.roleId })}
                    </option>
                  )}
                  {roleOptions.map((r) => (
                    <option key={r.id} value={r.id}>
                      {r.label}
                    </option>
                  ))}
                </select>
              </label>
            </div>

            <label className="block space-y-1">
              <span className="text-ink-secondary">{tp("schedules.fieldModel")}</span>
              <select
                value={editingJob.model ?? ""}
                onChange={(e) => setEditingJob({ ...editingJob, model: e.target.value || null })}
                className="h-8 w-full rounded-lg border border-hairline bg-elevated px-2 text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
              >
                <option value="">{tp("schedules.fieldModelConversation")}</option>
                {editingJob.model && !models.some((m) => m.id === editingJob.model) && (
                  <option value={editingJob.model}>
                    {tp("schedules.missingReference", { id: editingJob.model })}
                  </option>
                )}
                {models.map((m) => (
                  <option key={m.id} value={m.id}>
                    {m.name || m.id}
                  </option>
                ))}
              </select>
            </label>

            <div className="flex items-center gap-2 text-ink-secondary">
              <Switch
                disabled={importPreview}
                checked={editingJob.enabled}
                onCheckedChange={(enabled) => setEditingJob({ ...editingJob, enabled })}
                label={tp("schedules.enableAutomatic")}
              />
              <span>{tp("schedules.enableAutomatic")}</span>
            </div>

            {/* Trigger Mode Selector */}
            <div className="space-y-2 rounded-lg border border-hairline bg-subtle/40 p-2.5">
              <div className="flex flex-wrap items-center gap-1.5">
                {(["interval", "cron", "once"] as const).map((kind) => (
                  <button
                    key={kind}
                    type="button"
                    onClick={() => setTriggerKind(kind)}
                    className={`rounded-md border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                      editingJob.trigger.kind === kind
                        ? "border-accent-warm/50 bg-[var(--accent-warm-soft)] text-accent-warm"
                        : "border-hairline bg-surface text-ink-secondary"
                    }`}
                  >
                    {tp(`schedules.trigger.${kind}` as TranslationKey)}
                  </button>
                ))}
              </div>

              {editingJob.trigger.kind === "interval" && (
                <div className="flex items-center gap-2">
                  <span className="text-ink-secondary">
                    {tp("schedules.fieldIntervalValue")}
                  </span>
                  <input
                    type="number"
                    min={1}
                    value={intervalVal}
                    onChange={(e) =>
                      setIntervalVal(Math.max(1, Number(e.target.value) || 1))
                    }
                    className="h-7 w-20 rounded-lg border border-hairline bg-surface px-2 font-mono text-xs text-ink-primary"
                  />
                  <select
                    value={intervalUnit}
                    onChange={(e) =>
                      setIntervalUnit(e.target.value as IntervalUnit)
                    }
                    className="h-7 rounded-lg border border-hairline bg-surface px-2 text-xs text-ink-primary"
                  >
                    <option value="seconds">
                      {tp("schedules.unit.seconds")}
                    </option>
                    <option value="minutes">
                      {tp("schedules.unit.minutes")}
                    </option>
                    <option value="hours">{tp("schedules.unit.hours")}</option>
                  </select>
                </div>
              )}

              {editingJob.trigger.kind === "cron" && (
                <div className="space-y-1.5">
                  <label className="block space-y-1">
                    <span className="text-ink-secondary">
                      {tp("schedules.fieldCronExpr")}
                    </span>
                    <input
                      type="text"
                      value={cronExpr}
                      onChange={(e) => setCronExpr(e.target.value)}
                      placeholder="0 9 * * 1-5"
                      className="h-8 w-full rounded-lg border border-hairline bg-surface px-2.5 font-mono text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
                    />
                  </label>
                  {!cronValidation.valid && cronValidation.reason && (
                    <p className="text-[11px] text-accent-rose">
                      {cronValidation.reason}
                    </p>
                  )}
                  <div className="flex flex-wrap items-center gap-1">
                    <span className="text-[10.5px] text-ink-muted">
                      {tp("schedules.cronPresetsLabel")}
                    </span>
                    {CRON_PRESETS.map((preset) => (
                      <button
                        key={preset.expr}
                        type="button"
                        onClick={() => setCronExpr(preset.expr)}
                        className="rounded border border-hairline bg-surface px-1.5 py-0.5 font-mono text-[10px] text-ink-secondary hover:text-ink-primary"
                      >
                        {preset.label}
                      </button>
                    ))}
                  </div>
                </div>
              )}

              {editingJob.trigger.kind === "once" && (
                <label className="block space-y-1">
                  <span className="text-ink-secondary">
                    {tp("schedules.fieldOnceAt")}
                  </span>
                  <input
                    type="text"
                    value={onceAt}
                    onChange={(e) => setOnceAt(e.target.value)}
                    placeholder="2026-12-01T12:00:00Z"
                    className="h-8 w-full rounded-lg border border-hairline bg-surface px-2.5 font-mono text-xs text-ink-primary"
                  />
                </label>
              )}
            </div>

            {/* Tags */}
            <div className="space-y-1">
              <span className="text-ink-secondary">
                {tp("schedules.fieldTags")}
              </span>
              <div className="flex items-center gap-1.5">
                <input
                  type="text"
                  value={tagInput}
                  onChange={(e) => setTagInput(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && !isImeComposing(e)) {
                      e.preventDefault();
                      handleAddTag();
                    }
                  }}
                  placeholder={tp("schedules.fieldTagPlaceholder")}
                  className="h-7 flex-1 rounded-lg border border-hairline bg-elevated px-2.5 text-xs text-ink-primary"
                />
                <Button size="xs" variant="outline" onClick={handleAddTag}>
                  <Plus className="h-3 w-3" />
                </Button>
              </div>
              {editingJob.tags.length > 0 && (
                <div className="flex flex-wrap gap-1 pt-1">
                  {editingJob.tags.map((tag) => (
                    <Badge key={tag} variant="neutral" className="gap-1">
                      <span>#{tag}</span>
                      <button
                        type="button"
                        onClick={() =>
                          setEditingJob({
                            ...editingJob,
                            tags: editingJob.tags.filter((t) => t !== tag),
                          })
                        }
                      >
                        <X className="h-2.5 w-2.5" />
                      </button>
                    </Badge>
                  ))}
                </div>
              )}
            </div>

            <div className="flex justify-end gap-1.5 pt-1">
              <Button
                size="sm"
                variant="ghost"
                onClick={() => {
                  setEditingJob(null);
                  setImportPreview(false);
                  setFormError(null);
                }}
              >
                {tp("schedules.cancel")}
              </Button>
              <Button
                size="sm"
                variant="accent"
                disabled={
                  saving ||
                  (editingJob.trigger.kind === "cron" && !cronValidation.valid)
                }
                onClick={() => void handleSaveJob()}
              >
                {tp("schedules.saveJob")}
              </Button>
            </div>
          </div>
        ) : versionsJob ? (
          <ScheduleVersions
            key={versionsJob.id}
            job={versionsJob}
            skills={skills.map((s) => ({ id: s.id, label: s.title }))}
            roles={roleOptions}
            models={models.map((m) => ({ id: m.id, label: m.name || m.id }))}
            onClose={() => setVersionsJobId(null)}
          />
        ) : jobs.length === 0 && !loading ? (
          <div className="rounded-xl border border-dashed border-hairline py-8 text-center text-xs text-ink-muted">
            {tp("schedules.empty")}
          </div>
        ) : (
          <div className="space-y-2.5">
            {jobs.map((job) => {
              const history = runsByJob[job.id] ?? [];
              const isHistoryOpen = expandedHistoryJobId === job.id;
              const isRunning = runningJobId === job.id;
              return (
                <div
                  key={job.id}
                  data-schedule-id={job.id}
                  className="rounded-xl border border-hairline bg-surface p-3 text-xs space-y-2"
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <CalendarClock className="h-3.5 w-3.5 text-accent-cool shrink-0" />
                        <span className="font-semibold text-ink-primary">
                          {job.name}
                        </span>
                        <Badge variant={job.enabled ? "emerald" : "neutral"}>
                          {job.enabled
                            ? tp("schedules.enabled")
                            : tp("schedules.paused")}
                        </Badge>
                        <Badge variant="cool">
                          {formatTriggerSummary(job.trigger)}
                        </Badge>
                        {job.roleId && (
                          <Badge variant="warm">{job.roleId}</Badge>
                        )}
                      </div>
                      <p className="mt-1 text-ink-secondary line-clamp-2">
                        {job.prompt}
                      </p>
                    </div>
                    <Switch
                      checked={job.enabled}
                      onCheckedChange={(checked) =>
                        void toggleJob(job.id, checked)
                      }
                      label={job.name}
                    />
                  </div>

                  <div className="flex flex-wrap items-center gap-2 font-mono text-[10.5px] text-ink-muted">
                    <span className="inline-flex items-center gap-1">
                      <Clock className="h-3 w-3" />
                      {tp("schedules.runCount", { count: job.runCount })}
                    </span>
                    {job.nextRunAt && (
                      <span>
                        ·{" "}
                        {tp("schedules.nextRun", {
                          time: job.nextRunAt.slice(0, 16).replace("T", " "),
                        })}
                      </span>
                    )}
                    {job.lastRunAt && (
                      <span>
                        ·{" "}
                        {tp("schedules.lastRun", {
                          time: job.lastRunAt.slice(0, 16).replace("T", " "),
                        })}
                      </span>
                    )}
                    {job.lastStatus && (
                      <Badge
                        variant={
                          job.lastStatus === "failed" || job.lastStatus === "timed_out"
                            ? "danger"
                            : "neutral"
                        }
                      >
                        {job.lastStatus}
                      </Badge>
                    )}
                  </div>

                  <details className="text-xs text-ink-secondary">
                    <summary className="cursor-pointer">{tp("schedules.onceInput")}</summary>
                    <textarea
                      rows={2}
                      aria-label={tp("schedules.onceInput")}
                      value={runInputs[job.id] ?? ""}
                      placeholder={tp("schedules.onceHint")}
                      disabled={isRunning}
                      onChange={(e) => {
                        const value = e.target.value;
                        setRunInputs((inputs) => ({ ...inputs, [job.id]: value }));
                      }}
                      className="mt-1.5 w-full rounded-lg border border-hairline bg-elevated p-2 text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
                    />
                  </details>

                  <div className="flex flex-wrap items-center justify-between gap-2 border-t border-hairline pt-2">
                    <div className="flex items-center gap-1.5">
                      <Button
                        size="xs"
                        variant="accent"
                        disabled={isRunning}
                        onClick={() => void runWithInput(job.id)}
                      >
                        {isRunning ? (
                          <Loader2 className="h-3 w-3 animate-spin" />
                        ) : (
                          <Play className="h-3 w-3" />
                        )}
                        {isRunning
                          ? tp("schedules.running")
                          : tp("schedules.runNow")}
                      </Button>
                      <button
                        type="button"
                        onClick={() => void handleToggleHistory(job.id)}
                        className="inline-flex items-center gap-1 rounded px-2 py-0.5 text-[11px] text-ink-secondary hover:bg-subtle hover:text-ink-primary"
                      >
                        {isHistoryOpen ? (
                          <ChevronDown className="h-3 w-3" />
                        ) : (
                          <ChevronRight className="h-3 w-3" />
                        )}
                        {tp("schedules.historyToggle", {
                          count: history.length,
                        })}
                      </button>
                    </div>

                    <div className="flex items-center gap-1">
                      <Button
                        size="xs"
                        variant="ghost"
                        aria-label={tp("schedules.exportFile", { name: job.name })}
                        title={tp("schedules.exportFile", { name: job.name })}
                        onClick={() =>
                          triggerTextDownload(
                            exportScheduleDefinition(job),
                            buildExportFilename(job.name, "json", { fallback: "noexp-task" }),
                            "application/json",
                          )
                        }
                      >
                        <Download className="h-3 w-3" />
                      </Button>
                      <Button
                        size="xs"
                        variant="ghost"
                        aria-label={tp("schedules.versionsOf", { name: job.name })}
                        title={tp("schedules.versionsOf", { name: job.name })}
                        onClick={() => setVersionsJobId(job.id)}
                      >
                        <History className="h-3 w-3" />
                      </Button>
                      <Button
                        size="xs"
                        variant="ghost"
                        onClick={() => openEditor(job)}
                      >
                        <Pencil className="h-3 w-3" />
                        {tp("schedules.edit")}
                      </Button>
                      <Button
                        size="xs"
                        variant="ghost"
                        disabled={saving}
                        onClick={() => void deleteJob(job.id)}
                      >
                        <Trash2 className="h-3 w-3 text-accent-rose" />
                        {tp("schedules.delete")}
                      </Button>
                    </div>
                  </div>

                  {isHistoryOpen && (
                    <div className="rounded-lg border border-hairline bg-elevated/60 p-2 space-y-1.5">
                      {history.length === 0 ? (
                        <div className="py-2 text-center text-[11px] text-ink-muted">
                          {tp("schedules.historyEmpty")}
                        </div>
                      ) : (
                        history.map((run) => (
                          <div
                            key={run.id}
                            className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-hairline bg-surface px-2 py-1.5 text-[11px]"
                          >
                            <div className="min-w-0 flex items-center gap-1.5">
                              <Badge
                                variant={
                                  run.errorCode || run.status === "failed"
                                    ? "danger"
                                    : "emerald"
                                }
                              >
                                {run.errorCode ?? run.status}
                              </Badge>
                              <span className="truncate text-ink-secondary">
                                {run.summary}
                              </span>
                            </div>
                            <div className="flex items-center gap-2 shrink-0 font-mono text-[10px] text-ink-muted">
                              <span>{run.durationMs} ms</span>
                              {run.runId && onInspectRun && (
                                <button
                                  type="button"
                                  onClick={() => onInspectRun(run.runId!)}
                                  className="text-accent-cool hover:underline"
                                >
                                  {tp("schedules.inspectTrace")}
                                </button>
                              )}
                            </div>
                          </div>
                        ))
                      )}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}
    </div>
  );

  if (embedded) return body;

  return (
    <Drawer
      open={open}
      onClose={onClose}
      title={tp("schedules.title")}
      subtitle={tp("schedules.subtitle")}
      widthClass="w-full sm:w-[600px]"
    >
      {body}
    </Drawer>
  );
}
