/**
 * 职责：定时任务（Interval / Cron / Once）编排、会话消息复用、任务文件导入导出、单次临时入参执行与运行历史检视视图。
 * 边界与依赖：复用 `@/ui/EntityDrawer`、`TagListInput`，组合 `./ScheduleVersions`，数据源自 `@/core/skillsCatalog` 与 `./store`，零跨 `features/` 依赖。
 * 核心不变量/约束：零 `as` 类型断言；保存前拦截缺失的本地技能/角色引用；单次执行仅在 `completed` 时清空临时输入。
 */
import { useEffect, useMemo, useRef, useState } from "react";
import { CalendarClock, ChevronDown, ChevronRight, Clock, Download, History, Loader2, Pencil, Play, Plus, Trash2, Upload } from "lucide-react";
import type { ConversationTreeView, ModelSpec, ScheduleJob, ScheduleTrigger } from "@/core/bindings";
import { SPECIALIST_ROLE_IDS } from "@/core/delegateRoles";
import { describeErrorSummary } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { normalizeEntityTag } from "@/core/skillHelpers";
import { useSkillsCatalog } from "@/core/skillsCatalog";
import { buildExportFilename, triggerTextDownload } from "@/ui/download";
import { EntityDrawer, TagListInput } from "@/ui/EntityDrawer";
import { Badge, Button, Switch } from "@/ui/primitives";
import {
  createBlankScheduleJob,
  createScheduleFromRequest,
  CRON_PRESETS,
  exportScheduleDefinition,
  formatTriggerSummary,
  fromIntervalSeconds,
  importScheduleDefinition,
  isIntervalUnit,
  listReusableRequests,
  SCHEDULE_FILE_REASON_KEYS,
  ScheduleFileError,
  toIntervalSeconds,
  validateCronExpr,
  validateScheduleJob,
  type IntervalUnit,
} from "@/features/schedules/scheduleLogic";
import { ScheduleVersions } from "@/features/schedules/ScheduleVersions";
import { useSchedulesStore } from "@/features/schedules/store";

export interface SchedulesDrawerProps {
  open: boolean;
  onClose: () => void;
  embedded?: boolean;
  activeConversationId?: string | null;
  activeTree?: ConversationTreeView | null;
  models?: ModelSpec[];
  onInspectRun?: (runId: string) => void;
}

const INPUT =
  "h-8 w-full rounded-lg border border-hairline bg-elevated px-2.5 text-xs text-ink-primary focus:border-accent-warm focus:outline-none";

export function SchedulesDrawer({
  open,
  onClose,
  embedded = false,
  activeConversationId = null,
  activeTree = null,
  models = [],
  onInspectRun,
}: SchedulesDrawerProps) {
  const { t } = useI18n();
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
    if (open) clearFeedback();
  }, [open, clearFeedback]);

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
  const [formError, setFormError] = useState<string | null>(null);
  const [expandedHistoryJobId, setExpandedHistoryJobId] = useState<string | null>(null);

  const cronValidation = useMemo(() => validateCronExpr(cronExpr), [cronExpr]);
  const requests = useMemo(() => listReusableRequests(activeTree, activeConversationId), [activeTree, activeConversationId]);
  const roleOptions = useMemo(() => {
    const builtin = SPECIALIST_ROLE_IDS.map((id) => ({ id, label: t(`schedules.role.${id}`) }));
    const seen = new Set<string>(SPECIALIST_ROLE_IDS);
    const extras = customRoles.filter((r) => !seen.has(r.id)).map((r) => ({ id: r.id, label: r.name || r.id }));
    return [...builtin, ...extras];
  }, [customRoles, t]);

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
    } else {
      setOnceAt(job.trigger.runAt);
    }
    setFormError(null);
  };

  const setTriggerKind = (kind: ScheduleTrigger["kind"]) => {
    if (!editingJob) return;
    const defaultOnce = onceAt || `${new Date(Date.now() + 3600_000).toISOString().slice(0, 19)}Z`;
    if (kind === "once" && !onceAt) setOnceAt(defaultOnce);
    const trigger: ScheduleTrigger =
      kind === "interval"
        ? { kind: "interval", secs: toIntervalSeconds(intervalVal, intervalUnit) }
        : kind === "cron"
          ? { kind: "cron", expr: cronExpr }
          : { kind: "once", runAt: defaultOnce };
    setEditingJob({ ...editingJob, trigger });
    setFormError(null);
  };

  const handleSaveJob = async () => {
    if (!editingJob) return;
    const trigger: ScheduleTrigger =
      editingJob.trigger.kind === "interval"
        ? { kind: "interval", secs: toIntervalSeconds(intervalVal, intervalUnit) }
        : editingJob.trigger.kind === "cron"
          ? { kind: "cron", expr: cronExpr.trim() }
          : { kind: "once", runAt: onceAt.trim() };

    const candidate: ScheduleJob = { ...editingJob, name: editingJob.name.trim(), prompt: editingJob.prompt.trim(), trigger };
    const errMsg = validateScheduleJob(candidate);
    if (errMsg) {
      setFormError(errMsg);
      return;
    }
    const missing =
      candidate.skillId && !skills.some((s) => s.id === candidate.skillId)
        ? candidate.skillId
        : candidate.roleId && !roleOptions.some((r) => r.id === candidate.roleId)
          ? candidate.roleId
          : null;
    if (missing) {
      setFormError(t("schedules.missingReferenceSave", { id: missing }));
      return;
    }
    if (await saveJob(candidate)) {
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
        t("schedules.invalidFile", {
          reason:
            err instanceof ScheduleFileError
              ? t(SCHEDULE_FILE_REASON_KEYS[err.reason], { field: err.field ?? "" })
              : (describeErrorSummary(err, t) ?? ""),
        }),
      );
    }
  };

  const runWithInput = async (jobId: string) => {
    const submitted = runInputs[jobId] ?? "";
    const record = await runNow(jobId, submitted.trim() || undefined);
    if (record?.status === "completed") {
      setRunInputs((inputs) => {
        if (inputs[jobId] !== submitted) return inputs;
        const next = { ...inputs };
        delete next[jobId];
        return next;
      });
    }
  };

  const noticeText =
    notice === "saved"
      ? t("schedules.savedNotice")
      : notice?.startsWith("ran:")
        ? t("schedules.triggeredNotice", { status: notice.slice(4) })
        : null;

  return (
    <EntityDrawer
      open={open}
      onClose={onClose}
      embedded={embedded}
      title={t("schedules.title")}
      subtitle={t("schedules.subtitle")}
      widthClass="w-full sm:w-[600px]"
      loading={loading}
      error={formError ?? error}
      notice={noticeText}
      onRefresh={refresh}
      toolbar={
        <>
          <Button
            size="xs"
            variant="accent"
            onClick={() => openEditor({ ...createBlankScheduleJob(), conversationId: activeConversationId })}
          >
            <Plus className="h-3 w-3" />
            {t("schedules.newJob")}
          </Button>
          <Button size="xs" variant="outline" disabled={editingJob !== null} onClick={() => importInput.current?.click()}>
            <Upload className="h-3 w-3" />
            {t("schedules.importFile")}
          </Button>
          <input
            ref={importInput}
            type="file"
            hidden
            accept=".json,application/json"
            aria-label={t("schedules.importFile")}
            onChange={(e) => {
              const file = e.target.files?.[0];
              e.target.value = "";
              void readTaskFile(file);
            }}
          />
        </>
      }
    >
      {activeTree && requests.length > 0 && !editingJob && (
        <label className="block space-y-1 text-xs text-ink-secondary">
          <span>{t("schedules.reuseRequest")}</span>
          <select
            value=""
            onChange={(e) => {
              const request = requests.find((msg) => msg.id === e.target.value);
              const job = request && createScheduleFromRequest(activeTree.conversation, request);
              if (job) openEditor(job);
            }}
            className={INPUT}
          >
            <option value="">{t("schedules.chooseRequest")}</option>
            {requests.map((msg) => (
              <option key={msg.id} value={msg.id}>
                {msg.content.trim().slice(0, 140)}
              </option>
            ))}
          </select>
        </label>
      )}

      {editingJob ? (
        <div className="rounded-xl border border-accent-warm/35 bg-surface p-3.5 space-y-2.5 text-xs">
          {importPreview && (
            <p role="status" className="text-ink-secondary">
              {t("schedules.importPreview")}
            </p>
          )}
          <label className="block space-y-1">
            <span className="text-ink-secondary">{t("schedules.fieldName")}</span>
            <input
              type="text"
              value={editingJob.name}
              onChange={(e) => setEditingJob({ ...editingJob, name: e.target.value })}
              className={INPUT}
            />
          </label>
          <label className="block space-y-1">
            <span className="text-ink-secondary">{t("schedules.fieldPrompt")}</span>
            <textarea
              rows={3}
              value={editingJob.prompt}
              onChange={(e) => setEditingJob({ ...editingJob, prompt: e.target.value })}
              className="w-full rounded-lg border border-hairline bg-elevated p-2 text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
            />
          </label>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            <label className="space-y-1">
              <span className="text-ink-secondary">{t("schedules.fieldSkill")}</span>
              <select
                value={editingJob.skillId ?? ""}
                onChange={(e) => setEditingJob({ ...editingJob, skillId: e.target.value || null })}
                className={INPUT}
              >
                <option value="">{t("schedules.fieldSkillNone")}</option>
                {editingJob.skillId && !skills.some((s) => s.id === editingJob.skillId) && (
                  <option value={editingJob.skillId}>
                    {t("schedules.missingReference", { id: editingJob.skillId })}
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
              <span className="text-ink-secondary">{t("schedules.fieldRole")}</span>
              <select
                value={editingJob.roleId ?? ""}
                onChange={(e) => setEditingJob({ ...editingJob, roleId: e.target.value || null })}
                className={INPUT}
              >
                <option value="">{t("schedules.fieldRoleNone")}</option>
                {editingJob.roleId && !roleOptions.some((r) => r.id === editingJob.roleId) && (
                  <option value={editingJob.roleId}>
                    {t("schedules.missingReference", { id: editingJob.roleId })}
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
            <span className="text-ink-secondary">{t("schedules.fieldModel")}</span>
            <select
              value={editingJob.model ?? ""}
              onChange={(e) => setEditingJob({ ...editingJob, model: e.target.value || null })}
              className={INPUT}
            >
              <option value="">{t("schedules.fieldModelConversation")}</option>
              {editingJob.model && !models.some((m) => m.id === editingJob.model) && (
                <option value={editingJob.model}>
                  {t("schedules.missingReference", { id: editingJob.model })}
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
              label={t("schedules.enableAutomatic")}
            />
            <span>{t("schedules.enableAutomatic")}</span>
          </div>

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
                  {t(`schedules.trigger.${kind}`)}
                </button>
              ))}
            </div>

            {editingJob.trigger.kind === "interval" && (
              <div className="flex items-center gap-2">
                <span className="text-ink-secondary">{t("schedules.fieldIntervalValue")}</span>
                <input
                  type="number"
                  min={1}
                  value={intervalVal}
                  onChange={(e) => setIntervalVal(Math.max(1, Number(e.target.value) || 1))}
                  className="h-7 w-20 rounded-lg border border-hairline bg-surface px-2 font-mono text-xs text-ink-primary"
                />
                <select
                  value={intervalUnit}
                  onChange={(e) => {
                    if (isIntervalUnit(e.target.value)) setIntervalUnit(e.target.value);
                  }}
                  className="h-7 rounded-lg border border-hairline bg-surface px-2 text-xs text-ink-primary"
                >
                  <option value="seconds">{t("schedules.unit.seconds")}</option>
                  <option value="minutes">{t("schedules.unit.minutes")}</option>
                  <option value="hours">{t("schedules.unit.hours")}</option>
                </select>
              </div>
            )}

            {editingJob.trigger.kind === "cron" && (
              <div className="space-y-1.5">
                <label className="block space-y-1">
                  <span className="text-ink-secondary">{t("schedules.fieldCronExpr")}</span>
                  <input
                    type="text"
                    value={cronExpr}
                    onChange={(e) => setCronExpr(e.target.value)}
                    placeholder="0 9 * * 1-5"
                    className="h-8 w-full rounded-lg border border-hairline bg-surface px-2.5 font-mono text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
                  />
                </label>
                {!cronValidation.valid && cronValidation.reason && (
                  <p className="text-[11px] text-accent-rose">{cronValidation.reason}</p>
                )}
                <div className="flex flex-wrap items-center gap-1">
                  <span className="text-[10.5px] text-ink-muted">{t("schedules.cronPresetsLabel")}</span>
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
                <span className="text-ink-secondary">{t("schedules.fieldOnceAt")}</span>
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

          <div className="space-y-1">
            <span className="text-ink-secondary">{t("common.tags")}</span>
            <TagListInput
              tags={editingJob.tags}
              normalize={normalizeEntityTag}
              onChange={(tags) => setEditingJob({ ...editingJob, tags })}
            />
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
              {t("common.cancel")}
            </Button>
            <Button
              size="sm"
              variant="accent"
              disabled={saving || (editingJob.trigger.kind === "cron" && !cronValidation.valid)}
              onClick={() => void handleSaveJob()}
            >
              {t("schedules.saveJob")}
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
          {t("schedules.empty")}
        </div>
      ) : (
        <div className="space-y-2.5">
          {jobs.map((job) => {
            const history = runsByJob[job.id] ?? [];
            const isHistoryOpen = expandedHistoryJobId === job.id;
            const isRunning = runningJobId === job.id;
            return (
              <div key={job.id} data-schedule-id={job.id} className="rounded-xl border border-hairline bg-surface p-3 text-xs space-y-2">
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <CalendarClock className="h-3.5 w-3.5 text-accent-cool shrink-0" />
                      <span className="font-semibold text-ink-primary">{job.name}</span>
                      <Badge variant={job.enabled ? "emerald" : "neutral"}>
                        {job.enabled ? t("schedules.enabled") : t("schedules.paused")}
                      </Badge>
                      <Badge variant="cool">{formatTriggerSummary(job.trigger)}</Badge>
                      {job.roleId && <Badge variant="warm">{job.roleId}</Badge>}
                    </div>
                    <p className="mt-1 text-ink-secondary line-clamp-2">{job.prompt}</p>
                  </div>
                  <Switch checked={job.enabled} onCheckedChange={(checked) => void toggleJob(job.id, checked)} label={job.name} />
                </div>

                <div className="flex flex-wrap items-center gap-2 font-mono text-[10.5px] text-ink-muted">
                  <span className="inline-flex items-center gap-1">
                    <Clock className="h-3 w-3" />
                    {t("schedules.runCount", { count: job.runCount })}
                  </span>
                  {job.nextRunAt && (
                    <span>· {t("schedules.nextRun", { time: job.nextRunAt.slice(0, 16).replace("T", " ") })}</span>
                  )}
                  {job.lastRunAt && (
                    <span>· {t("schedules.lastRun", { time: job.lastRunAt.slice(0, 16).replace("T", " ") })}</span>
                  )}
                  {job.lastStatus && (
                    <Badge variant={job.lastStatus === "failed" || job.lastStatus === "timed_out" ? "danger" : "neutral"}>
                      {job.lastStatus}
                    </Badge>
                  )}
                </div>

                <details className="text-xs text-ink-secondary">
                  <summary className="cursor-pointer">{t("schedules.onceInput")}</summary>
                  <textarea
                    rows={2}
                    aria-label={t("schedules.onceInput")}
                    value={runInputs[job.id] ?? ""}
                    placeholder={t("schedules.onceHint")}
                    disabled={isRunning}
                    onChange={(e) => setRunInputs((inputs) => ({ ...inputs, [job.id]: e.target.value }))}
                    className="mt-1.5 w-full rounded-lg border border-hairline bg-elevated p-2 text-xs text-ink-primary focus:border-accent-warm focus:outline-none"
                  />
                </details>

                <div className="flex flex-wrap items-center justify-between gap-2 border-t border-hairline pt-2">
                  <div className="flex items-center gap-1.5">
                    <Button size="xs" variant="accent" disabled={isRunning} onClick={() => void runWithInput(job.id)}>
                      {isRunning ? <Loader2 className="h-3 w-3 animate-spin" /> : <Play className="h-3 w-3" />}
                      {isRunning ? t("schedules.running") : t("schedules.runNow")}
                    </Button>
                    <button
                      type="button"
                      onClick={() => {
                        if (isHistoryOpen) setExpandedHistoryJobId(null);
                        else {
                          setExpandedHistoryJobId(job.id);
                          void loadRuns(job.id);
                        }
                      }}
                      className="inline-flex items-center gap-1 rounded px-2 py-0.5 text-[11px] text-ink-secondary hover:bg-subtle hover:text-ink-primary"
                    >
                      {isHistoryOpen ? <ChevronDown className="h-3 w-3" /> : <ChevronRight className="h-3 w-3" />}
                      {t("schedules.historyToggle", { count: history.length })}
                    </button>
                  </div>

                  <div className="flex items-center gap-1">
                    <Button
                      size="xs"
                      variant="ghost"
                      aria-label={t("schedules.exportFile", { name: job.name })}
                      title={t("schedules.exportFile", { name: job.name })}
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
                      aria-label={t("schedules.versionsOf", { name: job.name })}
                      title={t("schedules.versionsOf", { name: job.name })}
                      onClick={() => setVersionsJobId(job.id)}
                    >
                      <History className="h-3 w-3" />
                    </Button>
                    <Button size="xs" variant="ghost" onClick={() => openEditor(job)}>
                      <Pencil className="h-3 w-3" />
                      {t("common.edit")}
                    </Button>
                    <Button size="xs" variant="ghost" disabled={saving} onClick={() => void deleteJob(job.id)}>
                      <Trash2 className="h-3 w-3 text-accent-rose" />
                      {t("common.delete")}
                    </Button>
                  </div>
                </div>

                {isHistoryOpen && (
                  <div className="rounded-lg border border-hairline bg-elevated/60 p-2 space-y-1.5">
                    {history.length === 0 ? (
                      <div className="py-2 text-center text-[11px] text-ink-muted">{t("schedules.historyEmpty")}</div>
                    ) : (
                      history.map((run) => (
                        <div
                          key={run.id}
                          className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-hairline bg-surface px-2 py-1.5 text-[11px]"
                        >
                          <div className="min-w-0 flex items-center gap-1.5">
                            <Badge variant={run.errorCode || run.status === "failed" ? "danger" : "emerald"}>
                              {run.errorCode ?? run.status}
                            </Badge>
                            <span className="truncate text-ink-secondary">{run.summary}</span>
                          </div>
                          <div className="flex items-center gap-2 shrink-0 font-mono text-[10px] text-ink-muted">
                            <span>{run.durationMs} ms</span>
                            {run.runId && onInspectRun && (
                              <button
                                type="button"
                                onClick={() => {
                                  if (run.runId) onInspectRun(run.runId);
                                }}
                                className="text-accent-cool hover:underline"
                              >
                                {t("schedules.inspectTrace")}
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
    </EntityDrawer>
  );
}
