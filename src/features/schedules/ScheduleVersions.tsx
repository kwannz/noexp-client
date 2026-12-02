import { useCallback, useEffect, useState, type ReactNode } from "react";
import { History, Loader2, RotateCcw } from "lucide-react";
import type { ScheduleJob, ScheduleVersion, ScheduleVersionHistory } from "@/core/bindings";
import { describeErrorSummary, parseAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";
import { Badge, Button, InlineNotice } from "@/ui/primitives";
import { formatTriggerSummary } from "@/features/schedules/scheduleLogic";
import { useSchedulesStore } from "@/features/schedules/store";

/** The history changed after it was loaded (another window saved or restored the job). */
const STALE_HISTORY = "SCH-013";

interface Option {
  id: string;
  label: string;
}

export interface ScheduleVersionsProps {
  job: ScheduleJob;
  skills: Option[];
  roles: Option[];
  models: Option[];
  onClose: () => void;
}

type Feedback = { tone: "success" | "error"; text: string } | null;

/**
 * CREAO-16: a job's kept configurations. Choosing a version shows it read-only; restoring it saves
 * it as the job's newest version and leaves the switch, the linked chat and the run history alone.
 */
export function ScheduleVersions({ job, skills, roles, models, onClose }: ScheduleVersionsProps) {
  const { t } = useI18n();
  const restoreVersion = useSchedulesStore((s) => s.restoreVersion);
  const [history, setHistory] = useState<ScheduleVersionHistory | null>(null);
  const [loadError, setLoadError] = useState<unknown>(null);
  const [selected, setSelected] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState<Feedback>(null);

  const load = useCallback(async () => {
    setHistory(null);
    setLoadError(null);
    try {
      const next = await ipc.listScheduleVersions(job.id);
      setHistory(next);
      setSelected(next.versions[0]?.revision ?? null);
    } catch (err) {
      logWarn("schedules", "list_schedule_versions_failed", err);
      setLoadError(err);
    }
  }, [job.id]);

  useEffect(() => {
    void load();
  }, [load]);

  const current = history?.versions[0];
  const version = history?.versions.find((v) => v.revision === selected) ?? null;
  const missing = version ? missingReference(version, skills, roles) : null;

  const restore = async () => {
    if (!version || !current || version.revision === current.revision) return;
    setBusy(true);
    setFeedback(null);
    try {
      const restored = await restoreVersion(job.id, version.revision, current.revision);
      await load();
      setFeedback({
        tone: "success",
        text: t("schedules.versionRestored", { version: version.revision, name: restored.name }),
      });
    } catch (err) {
      logWarn("schedules", "restore_schedule_version_failed", err);
      if (parseAppError(err).code === STALE_HISTORY) {
        await load();
        setFeedback({ tone: "error", text: t("schedules.versionStale") });
      } else {
        setFeedback({ tone: "error", text: describeErrorSummary(err, t) ?? "" });
      }
    } finally {
      setBusy(false);
    }
  };

  const label = (options: Option[], id: string | null | undefined, none: string) =>
    !id ? none : (options.find((o) => o.id === id)?.label ?? t("schedules.missingReference", { id }));

  return (
    <section
      aria-label={t("schedules.versionsTitle", { name: job.name })}
      className="rounded-xl border border-accent-warm/35 bg-surface p-3.5 space-y-2.5 text-xs"
    >
      <div className="flex items-center gap-1.5 font-semibold text-ink-primary">
        <History className="h-3.5 w-3.5 text-accent-cool" />
        {t("schedules.versionsTitle", { name: job.name })}
      </div>
      {history && <p className="text-ink-secondary">{t("schedules.versionsHint", { limit: history.limit })}</p>}
      {feedback && <InlineNotice tone={feedback.tone}>{feedback.text}</InlineNotice>}

      {!history && !loadError && (
        <p role="status" className="inline-flex items-center gap-1.5 text-ink-secondary">
          <Loader2 className="h-3 w-3 animate-spin" />
          {t("schedules.versionsLoading")}
        </p>
      )}
      {loadError != null && (
        <div role="alert" className="space-y-1.5">
          <InlineNotice tone="error">
            {t("schedules.versionsFailed", { reason: describeErrorSummary(loadError, t) ?? "" })}
          </InlineNotice>
          <Button size="xs" variant="outline" onClick={() => void load()}>
            {t("common.retry")}
          </Button>
        </div>
      )}

      {history && (
        <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-[minmax(0,12rem)_minmax(0,1fr)]">
          <div role="listbox" aria-label={t("schedules.versions")} className="space-y-1">
            {history.versions.map((v) => (
              <button
                key={v.revision}
                type="button"
                role="option"
                aria-selected={v.revision === selected}
                disabled={busy}
                onClick={() => {
                  setSelected(v.revision);
                  setFeedback(null);
                }}
                className={`flex w-full items-start justify-between gap-1.5 rounded-md border px-2 py-1 text-left ${
                  v.revision === selected
                    ? "border-accent-warm/50 bg-[var(--accent-warm-soft)] text-ink-primary"
                    : "border-hairline bg-elevated text-ink-secondary"
                }`}
              >
                <span className="min-w-0 break-words">
                  {t("schedules.versionOption", {
                    version: v.revision,
                    date: new Date(v.savedAt).toLocaleString(),
                  })}
                </span>
                {v.revision === current?.revision && (
                  <Badge variant="emerald">{t("schedules.versionCurrent")}</Badge>
                )}
              </button>
            ))}
          </div>

          {version && (
            <dl className="min-w-0 space-y-1.5 rounded-lg border border-hairline bg-elevated/60 p-2.5">
              <Field term={t("schedules.fieldName")}>{version.definition.name}</Field>
              <Field term={t("schedules.fieldPrompt")}>
                <span className="whitespace-pre-wrap">{version.definition.prompt}</span>
              </Field>
              <Field term={t("schedules.fieldSkill")}>
                {label(skills, version.definition.skillId, t("schedules.fieldSkillNone"))}
              </Field>
              <Field term={t("schedules.fieldRole")}>
                {label(roles, version.definition.roleId, t("schedules.fieldRoleNone"))}
              </Field>
              <Field term={t("schedules.fieldModel")}>
                {label(models, version.definition.model, t("schedules.fieldModelConversation"))}
              </Field>
              <Field term={t("schedules.fieldTrigger")}>
                <span className="font-mono">{formatTriggerSummary(version.definition.trigger)}</span>
                {version.definition.timeoutSecs != null && (
                  <span className="text-ink-muted">
                    {" · "}
                    {t("schedules.versionTimeout", { secs: version.definition.timeoutSecs })}
                  </span>
                )}
              </Field>
              {version.definition.tags.length > 0 && (
                <Field term={t("schedules.fieldTags")}>
                  {version.definition.tags.map((tag) => `#${tag}`).join(" ")}
                </Field>
              )}
            </dl>
          )}
        </div>
      )}

      {missing && version?.revision !== current?.revision && (
        <p role="note" className="text-accent-rose">
          {t("schedules.missingReferenceRestore", { id: missing })}
        </p>
      )}

      <div className="flex justify-end gap-1.5 pt-1">
        <Button size="sm" variant="ghost" onClick={onClose}>
          {t("common.close")}
        </Button>
        <Button
          size="sm"
          variant="accent"
          disabled={busy || !version || version.revision === current?.revision || missing !== null}
          onClick={() => void restore()}
        >
          {busy ? <Loader2 className="h-3 w-3 animate-spin" /> : <RotateCcw className="h-3 w-3" />}
          {t("schedules.restoreVersion")}
        </Button>
      </div>
    </section>
  );
}

function Field({ term, children }: { term: string; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <dt className="text-ink-muted">{term}</dt>
      <dd className="break-words text-ink-primary">{children}</dd>
    </div>
  );
}

/**
 * A skill or role the version names that this app does not have: the job would run without it and
 * say nothing, so such a version is not restored (the same rule as saving, CREAO-10). A model the
 * gateway no longer offers is refused by the backend (MDL-002).
 */
function missingReference(version: ScheduleVersion, skills: Option[], roles: Option[]): string | null {
  const { skillId, roleId } = version.definition;
  if (skillId && !skills.some((s) => s.id === skillId)) return skillId;
  if (roleId && !roles.some((r) => r.id === roleId)) return roleId;
  return null;
}
