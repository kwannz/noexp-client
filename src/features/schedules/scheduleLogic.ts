import { randomUuid } from "@/core/randomId";
import type {
  Conversation,
  ConversationTreeView,
  MessageNode,
  ScheduleJob,
  ScheduleTrigger,
} from "@/core/bindings";
import type { TranslationKey } from "@/core/i18n";

export type IntervalUnit = "seconds" | "minutes" | "hours";

export const CRON_PRESETS: ReadonlyArray<{ label: string; expr: string }> = [
  { label: "Every 15m", expr: "*/15 * * * *" },
  { label: "Hourly", expr: "0 * * * *" },
  { label: "Daily 09:00", expr: "0 9 * * *" },
  { label: "Weekdays 09:00", expr: "0 9 * * 1-5" },
  { label: "Mon 09:00", expr: "0 9 * * 1" },
];

const CRON_FIELD_BOUNDS: ReadonlyArray<{
  name: string;
  min: number;
  max: number;
}> = [
  { name: "minute", min: 0, max: 59 },
  { name: "hour", min: 0, max: 23 },
  { name: "day-of-month", min: 1, max: 31 },
  { name: "month", min: 1, max: 12 },
  { name: "day-of-week", min: 0, max: 7 },
];

function validateCronSegment(
  segment: string,
  min: number,
  max: number,
  fieldName: string,
): string | null {
  const parts = segment.split("/");
  if (parts.length > 2) {
    return `Invalid step syntax in ${fieldName}: "${segment}"`;
  }
  const base = parts[0];
  if (parts.length === 2) {
    if (!/^\d+$/.test(parts[1])) {
      return `Invalid step value in ${fieldName}: "${parts[1]}"`;
    }
    const step = Number.parseInt(parts[1], 10);
    if (step <= 0) {
      return `Step in ${fieldName} must be >= 1`;
    }
  }

  if (base === "*") return null;

  if (base.includes("-")) {
    const rangeParts = base.split("-");
    if (
      rangeParts.length !== 2 ||
      !/^\d+$/.test(rangeParts[0]) ||
      !/^\d+$/.test(rangeParts[1])
    ) {
      return `Invalid range in ${fieldName}: "${base}"`;
    }
    const start = Number.parseInt(rangeParts[0], 10);
    const end = Number.parseInt(rangeParts[1], 10);
    if (start < min || end > max || start > end) {
      return `Range ${start}-${end} out of bounds (${min}-${max}) in ${fieldName}`;
    }
    return null;
  }

  if (!/^\d+$/.test(base)) {
    return `Invalid token "${base}" in ${fieldName}`;
  }
  const value = Number.parseInt(base, 10);
  if (value < min || value > max) {
    return `Value ${value} out of bounds (${min}-${max}) in ${fieldName}`;
  }
  return null;
}

/**
 * Validates standard 5-field Cron expressions (`minute hour dom month dow`),
 * supporting `*`, `a`, `a-b`, `a,b`, and `/step` (with Sunday 0 or 7).
 */
export function validateCronExpr(expr: string): {
  valid: boolean;
  reason?: string;
} {
  const trimmed = expr.trim();
  if (!trimmed) {
    return { valid: false, reason: "Cron expression is required" };
  }
  const fields = trimmed.split(/\s+/);
  if (fields.length !== 5) {
    return {
      valid: false,
      reason: `Expected 5 space-separated fields (got ${fields.length})`,
    };
  }

  for (let i = 0; i < 5; i++) {
    const { name, min, max } = CRON_FIELD_BOUNDS[i];
    const segments = fields[i].split(",");
    for (const seg of segments) {
      if (!seg) {
        return { valid: false, reason: `Empty list entry in ${name}` };
      }
      const err = validateCronSegment(seg, min, max, name);
      if (err) return { valid: false, reason: err };
    }
  }

  return { valid: true };
}

export function toIntervalSeconds(value: number, unit: IntervalUnit): number {
  const safe = Math.max(1, Math.floor(value));
  switch (unit) {
    case "hours":
      return safe * 3600;
    case "minutes":
      return safe * 60;
    case "seconds":
    default:
      return safe;
  }
}

export function fromIntervalSeconds(secs: number): {
  value: number;
  unit: IntervalUnit;
} {
  if (secs >= 3600 && secs % 3600 === 0) {
    return { value: secs / 3600, unit: "hours" };
  }
  if (secs >= 60 && secs % 60 === 0) {
    return { value: secs / 60, unit: "minutes" };
  }
  return { value: Math.max(10, secs), unit: "seconds" };
}

export function formatTriggerSummary(trigger: ScheduleTrigger): string {
  switch (trigger.kind) {
    case "interval": {
      const { value, unit } = fromIntervalSeconds(trigger.secs);
      const short = unit === "hours" ? "h" : unit === "minutes" ? "m" : "s";
      return `every ${value}${short}`;
    }
    case "cron":
      return `cron: ${trigger.expr}`;
    case "once":
      return `once: ${trigger.runAt.slice(0, 16).replace("T", " ")}`;
  }
}

export function createBlankScheduleJob(): ScheduleJob {
  return {
    // Random, so two jobs created in the same millisecond (two imports) never share an id.
    id: `job-${randomUuid()}`,
    name: "",
    prompt: "",
    skillId: null,
    roleId: null,
    conversationId: null,
    model: null,
    trigger: { kind: "interval", secs: 3600 },
    enabled: true,
    tags: [],
    nextRunAt: null,
    lastRunAt: null,
    lastStatus: null,
    runCount: 0,
    updatedAt: new Date().toISOString(),
  };
}

/** User requests on the active branch of the open conversation, newest first. */
export function listReusableRequests(
  tree: Pick<ConversationTreeView, "conversation" | "activePath"> | null | undefined,
  activeConversationId: string | null,
): MessageNode[] {
  if (!tree || !activeConversationId || tree.conversation.id !== activeConversationId) return [];
  return tree.activePath
    .filter((msg) => msg.role === "user" && msg.content.trim() !== "")
    .reverse();
}

/**
 * A paused job that reruns `message` in its own conversation with the
 * conversation's model and skill. Attachments are not copied.
 */
export function createScheduleFromRequest(
  conversation: Pick<Conversation, "id" | "title" | "skillId" | "activeModel">,
  message: Pick<MessageNode, "role" | "content" | "conversationId">,
): ScheduleJob | null {
  const prompt = message.content.trim();
  if (!prompt || message.role !== "user" || message.conversationId !== conversation.id) {
    return null;
  }
  return {
    ...createBlankScheduleJob(),
    name: conversation.title,
    prompt,
    conversationId: conversation.id,
    skillId: conversation.skillId,
    model: conversation.activeModel,
    enabled: false,
  };
}

export function validateScheduleJob(job: ScheduleJob): string | null {
  if (!job.name.trim()) return "Job name is required";
  if (!job.prompt.trim()) return "Prompt is required";
  if (job.trigger.kind === "interval") {
    if (!Number.isFinite(job.trigger.secs) || job.trigger.secs < 10) {
      return "Interval must be at least 10 seconds";
    }
  } else if (job.trigger.kind === "cron") {
    const check = validateCronExpr(job.trigger.expr);
    if (!check.valid) return check.reason ?? "Invalid Cron expression";
  } else if (job.trigger.kind === "once") {
    if (!job.trigger.runAt.trim() || !Number.isFinite(Date.parse(job.trigger.runAt))) {
      return "Valid ISO timestamp is required for one-shot schedule";
    }
  }
  return null;
}

const TASK_FILE_FORMAT = "noexp.schedule";
const TASK_FILE_VERSION = 1;

/**
 * A task file (CREAO-10): the job's definition only. Its id, conversation, switch, run
 * history and next run belong to this device and are left out.
 */
export function exportScheduleDefinition(job: ScheduleJob): string {
  const { name, prompt, skillId, roleId, model, timeoutSecs, trigger, tags } = job;
  return JSON.stringify(
    {
      format: TASK_FILE_FORMAT,
      version: TASK_FILE_VERSION,
      job: {
        name, prompt, skillId: skillId ?? null, roleId: roleId ?? null, model: model ?? null,
        timeoutSecs: timeoutSecs ?? null, trigger, tags,
      },
    },
    null,
    2,
  );
}

/** Why a task file cannot be imported (CREAO-10); the Schedules tab shows it translated. */
export type ScheduleFileReason =
  | "notJson"
  | "notTaskFile"
  | "unsupportedVersion"
  | "noJob"
  | "badTags"
  | "badTimeout"
  | "badTrigger"
  | "badField"
  | "invalidJob";

/** The text shown for each reason; `{field}` is the file's own key for `badField`. */
export const SCHEDULE_FILE_REASON_KEYS: Record<ScheduleFileReason, TranslationKey> = {
  notJson: "schedules.fileReason.notJson",
  notTaskFile: "schedules.fileReason.notTaskFile",
  unsupportedVersion: "schedules.fileReason.unsupportedVersion",
  noJob: "schedules.fileReason.noJob",
  badTags: "schedules.fileReason.badTags",
  badTimeout: "schedules.fileReason.badTimeout",
  badTrigger: "schedules.fileReason.badTrigger",
  badField: "schedules.fileReason.badField",
  invalidJob: "schedules.fileReason.invalidJob",
};

/** A task file that cannot be imported. `message` carries the detail for the log only. */
export class ScheduleFileError extends Error {
  constructor(
    readonly reason: ScheduleFileReason,
    detail: string,
    readonly field?: string,
  ) {
    super(detail);
    this.name = "ScheduleFileError";
  }
}

function isObject(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

function optionalText(value: unknown, field: string): string | null {
  if (value == null) return null;
  if (typeof value !== "string") throw new ScheduleFileError("badField", `${field} must be text`, field);
  return value.trim() || null;
}

function importedTrigger(source: unknown): ScheduleTrigger {
  if (isObject(source)) {
    if (source.kind === "interval" && Number.isInteger(source.secs) && (source.secs as number) <= 0xffffffff) {
      return { kind: "interval", secs: source.secs as number };
    }
    if (source.kind === "cron" && typeof source.expr === "string") {
      return { kind: "cron", expr: source.expr.trim() };
    }
    if (source.kind === "once" && typeof source.runAt === "string") {
      return { kind: "once", runAt: source.runAt.trim() };
    }
  }
  throw new ScheduleFileError("badTrigger", "trigger is not an interval, cron or one-time trigger");
}

/**
 * Reads a task file into a new job for the editor: a fresh id, paused, bound to no
 * conversation, with no history. Throws a ScheduleFileError naming the reason when the file
 * is not a valid task.
 */
export function importScheduleDefinition(text: string): ScheduleJob {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch (err) {
    if (!(err instanceof SyntaxError)) throw err;
    throw new ScheduleFileError("notJson", err.message);
  }
  if (!isObject(parsed) || parsed.format !== TASK_FILE_FORMAT) {
    throw new ScheduleFileError("notTaskFile", `not a ${TASK_FILE_FORMAT} file`);
  }
  if (parsed.version !== TASK_FILE_VERSION) {
    throw new ScheduleFileError("unsupportedVersion", `version ${String(parsed.version)} is not ${TASK_FILE_VERSION}`);
  }
  const job = parsed.job;
  if (!isObject(job)) throw new ScheduleFileError("noJob", "job must be an object");
  if (!Array.isArray(job.tags) || !job.tags.every((tag) => typeof tag === "string")) {
    throw new ScheduleFileError("badTags", "tags must be a list of text");
  }
  let timeoutSecs: number | null = null;
  if (job.timeoutSecs != null) {
    if (!Number.isInteger(job.timeoutSecs) || (job.timeoutSecs as number) < 1 || (job.timeoutSecs as number) > 0xffffffff) {
      throw new ScheduleFileError("badTimeout", "timeoutSecs must be a whole number of seconds, at least 1");
    }
    timeoutSecs = job.timeoutSecs as number;
  }
  const draft: ScheduleJob = {
    ...createBlankScheduleJob(),
    name: optionalText(job.name, "name") ?? "",
    prompt: optionalText(job.prompt, "prompt") ?? "",
    skillId: optionalText(job.skillId, "skillId"),
    roleId: optionalText(job.roleId, "roleId"),
    model: optionalText(job.model, "model"),
    timeoutSecs,
    trigger: importedTrigger(job.trigger),
    tags: [...(job.tags as string[])],
    enabled: false,
  };
  const invalid = validateScheduleJob(draft);
  if (invalid) throw new ScheduleFileError("invalidJob", invalid);
  return draft;
}
