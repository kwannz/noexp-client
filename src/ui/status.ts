import type { BadgeProps } from "@/ui/primitives";

type BadgeVariant = NonNullable<BadgeProps["variant"]>;

// One Badge tone per shared lifecycle word, so the same status reads the same
// in every drawer and card.
const LIFECYCLE_TONE: Readonly<Record<string, BadgeVariant>> = {
  running: "cool",
  completed: "emerald",
  passed: "emerald",
  merged: "emerald",
  failed: "danger",
  cancelled: "neutral",
  queued: "warm",
  pending: "warm",
  awaiting_approval: "warm",
  may_still_be_running: "warm",
};

const own = (table: Readonly<Record<string, BadgeVariant>>, key: string) =>
  Object.prototype.hasOwnProperty.call(table, key) ? table[key] : undefined;

/**
 * Badge tone for a status. Shared lifecycle words always use the shared tone;
 * `extra` maps only a caller's domain-specific states. Anything else is neutral.
 */
export function statusTone(
  status: string,
  extra: Readonly<Record<string, BadgeVariant>> = {},
): BadgeVariant {
  return own(LIFECYCLE_TONE, status) ?? own(extra, status) ?? "neutral";
}
