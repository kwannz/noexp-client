/**
 * 职责：5 段式 Cron 语法校验、间隔单位换算、聊天请求转定时任务（CREAO-04）与可移植任务文件（CREAO-10）导入导出纯逻辑。
 * 边界与依赖：仅依赖 `@/core/{bindings,i18n,randomId}`，零副作用、零跨特性依赖。
 * 核心不变量/约束：任务文件仅导出定义而不携带设备私有会话/开关/运行历史；导入后一律处于暂停态，零 `as` 断言。
 */
import type { Conversation, ConversationTreeView, MessageNode, ScheduleJob, ScheduleTrigger } from "@/core/bindings";
import type { TranslationKey } from "@/core/i18n";
import { randomUuid } from "@/core/randomId";

export type IntervalUnit = "seconds" | "minutes" | "hours";

export function isIntervalUnit(raw: unknown): raw is IntervalUnit {
  return raw === "seconds" || raw === "minutes" || raw === "hours";
}

export const CRON_PRESETS: ReadonlyArray<{ label: string; expr: string }> = [
  { label: "Every 15m", expr: "*/15 * * * *" },
  { label: "Hourly", expr: "0 * * * *" },
  { label: "Daily 09:00", expr: "0 9 * * *" },
  { label: "Weekdays 09:00", expr: "0 9 * * 1-5" },
  { label: "Mon 09:00", expr: "0 9 * * 1" },
];

const CRON_FIELD_BOUNDS: ReadonlyArray<{ name: string; min: number; max: number }> = [
  { name: "minute", min: 0, max: 59 },
  { name: "hour", min: 0, max: 23 },
  { name: "day-of-month", min: 1, max: 31 },
  { name: "month", min: 1, max: 12 },
  { name: "day-of-week", min: 0, max: 7 },
];

function validateCronSegment(segment: string, min: number, max: number, fieldName: string): string | null {
  const parts = segment.split("/");
  if (parts.length > 2) return `Invalid step syntax in ${fieldName}: "${segment}"`;
  if (parts.length === 2) {
    if (!/^\d+$/.test(parts[1])) return `Invalid step value in ${fieldName}: "${parts[1]}"`;
    if (Number.parseInt(parts[1], 10) <= 0) return `Step in ${fieldName} must be >= 1`;
  }
  const base = parts[0];
  if (base === "*") return null;
  if (base.includes("-")) {
    const rangeParts = base.split("-");
    if (rangeParts.length !== 2 || !/^\d+$/.test(rangeParts[0]) || !/^\d+$/.test(rangeParts[1])) {
      return `Invalid range in ${fieldName}: "${base}"`;
    }
    const start = Number.parseInt(rangeParts[0], 10);
    const end = Number.parseInt(rangeParts[1], 10);
    return start < min || end > max || start > end
      ? `Range ${start}-${end} out of bounds (${min}-${max}) in ${fieldName}`
      : null;
  }
  if (!/^\d+$/.test(base)) return `Invalid token "${base}" in ${fieldName}`;
  const value = Number.parseInt(base, 10);
  return value < min || value > max ? `Value ${value} out of bounds (${min}-${max}) in ${fieldName}` : null;
}

export function validateCronExpr(expr: string): { valid: boolean; reason?: string } {
  const trimmed = expr.trim();
  if (!trimmed) return { valid: false, reason: "Cron expression is required" };
  const fields = trimmed.split(/\s+/);
  if (fields.length !== 5) return { valid: false, reason: `Expected 5 space-separated fields (got ${fields.length})` };

  for (let i = 0; i < 5; i++) {
    const { name, min, max } = CRON_FIELD_BOUNDS[i];
    for (const seg of fields[i].split(",")) {
      if (!seg) return { valid: false, reason: `Empty list entry in ${name}` };
      const err = validateCronSegment(seg, min, max, name);
      if (err) return { valid: false, reason: err };
    }
  }
  return { valid: true };
}

export function toIntervalSeconds(value: number, unit: IntervalUnit): number {
  const safe = Math.max(1, Math.floor(value));
  return unit === "hours" ? safe * 3600 : unit === "minutes" ? safe * 60 : safe;
}

export function fromIntervalSeconds(secs: number): { value: number; unit: IntervalUnit } {
  if (secs >= 3600 && secs % 3600 === 0) return { value: secs / 3600, unit: "hours" };
  if (secs >= 60 && secs % 60 === 0) return { value: secs / 60, unit: "minutes" };
  return { value: Math.max(10, secs), unit: "seconds" };
}

export function formatTriggerSummary(trigger: ScheduleTrigger): string {
  switch (trigger.kind) {
    case "interval": {
      const { value, unit } = fromIntervalSeconds(trigger.secs);
      return `every ${value}${unit === "hours" ? "h" : unit === "minutes" ? "m" : "s"}`;
    }
    case "cron":
      return `cron: ${trigger.expr}`;
    case "once":
      return `once: ${trigger.runAt.slice(0, 16).replace("T", " ")}`;
  }
}

export function createBlankScheduleJob(): ScheduleJob {
  return {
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

export function listReusableRequests(
  tree: Pick<ConversationTreeView, "conversation" | "activePath"> | null | undefined,
  activeConversationId: string | null,
): MessageNode[] {
  if (!tree || !activeConversationId || tree.conversation.id !== activeConversationId) return [];
  return tree.activePath.filter((msg) => msg.role === "user" && msg.content.trim() !== "").reverse();
}

export function createScheduleFromRequest(
  conversation: Pick<Conversation, "id" | "title" | "skillId" | "activeModel">,
  message: Pick<MessageNode, "role" | "content" | "conversationId">,
): ScheduleJob | null {
  const prompt = message.content.trim();
  if (!prompt || message.role !== "user" || message.conversationId !== conversation.id) return null;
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
    if (!Number.isFinite(job.trigger.secs) || job.trigger.secs < 10) return "Interval must be at least 10 seconds";
  } else if (job.trigger.kind === "cron") {
    const check = validateCronExpr(job.trigger.expr);
    if (!check.valid) return check.reason ?? "Invalid Cron expression";
  } else if (!job.trigger.runAt.trim() || !Number.isFinite(Date.parse(job.trigger.runAt))) {
    return "Valid ISO timestamp is required for one-shot schedule";
  }
  return null;
}

const TASK_FILE_FORMAT = "noexp.schedule";
const TASK_FILE_VERSION = 1;

export function exportScheduleDefinition(job: ScheduleJob): string {
  const { name, prompt, skillId, roleId, model, timeoutSecs, trigger, tags } = job;
  return JSON.stringify(
    {
      format: TASK_FILE_FORMAT,
      version: TASK_FILE_VERSION,
      job: {
        name,
        prompt,
        skillId: skillId ?? null,
        roleId: roleId ?? null,
        model: model ?? null,
        timeoutSecs: timeoutSecs ?? null,
        trigger,
        tags,
      },
    },
    null,
    2,
  );
}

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
    if (source.kind === "interval" && typeof source.secs === "number" && Number.isInteger(source.secs) && source.secs <= 0xffffffff) {
      return { kind: "interval", secs: source.secs };
    }
    if (source.kind === "cron" && typeof source.expr === "string") return { kind: "cron", expr: source.expr.trim() };
    if (source.kind === "once" && typeof source.runAt === "string") return { kind: "once", runAt: source.runAt.trim() };
  }
  throw new ScheduleFileError("badTrigger", "trigger is not an interval, cron or one-time trigger");
}

function stringArrayOrNull(val: unknown): string[] | null {
  if (!Array.isArray(val)) return null;
  const out: string[] = [];
  for (const item of val) {
    if (typeof item !== "string") return null;
    out.push(item);
  }
  return out;
}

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
  const tags = stringArrayOrNull(job.tags);
  if (!tags) throw new ScheduleFileError("badTags", "tags must be a list of text");

  let timeoutSecs: number | null = null;
  if (job.timeoutSecs != null) {
    if (
      typeof job.timeoutSecs !== "number" ||
      !Number.isInteger(job.timeoutSecs) ||
      job.timeoutSecs < 1 ||
      job.timeoutSecs > 0xffffffff
    ) {
      throw new ScheduleFileError("badTimeout", "timeoutSecs must be a whole number of seconds, at least 1");
    }
    timeoutSecs = job.timeoutSecs;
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
    tags,
    enabled: false,
  };
  const invalid = validateScheduleJob(draft);
  if (invalid) throw new ScheduleFileError("invalidJob", invalid);
  return draft;
}
