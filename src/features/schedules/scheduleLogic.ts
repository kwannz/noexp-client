import type {
  Conversation,
  ConversationTreeView,
  MessageNode,
  ScheduleJob,
  ScheduleTrigger,
} from "@/core/bindings";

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
    id: `job-${Date.now().toString(36)}`,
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
