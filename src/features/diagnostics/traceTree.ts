import type { RunTraceEvent } from "@/core/bindings";
import { normalizeDelegateRole } from "@/core/i18n/stage6Keys";

export type RunTraceOutcome = "completed" | "failed" | "cancelled" | "running";

export interface RunTraceGroup {
  runId: string;
  parentRunId: string | null;
  role: string | null;
  normalizedRole: string;
  isRoot: boolean;
  depth: number;
  isRework: boolean;
  reworkRound: number;
  maxAttempt: number;
  durationMs: number | null;
  outcome: RunTraceOutcome;
  errorCodes: string[];
  events: RunTraceEvent[];
  children: RunTraceGroup[];
}

export interface RunTraceFilter {
  role?: string | null;
  errorsOnly?: boolean;
  reworkOnly?: boolean;
  query?: string;
}

export interface RunTraceTreeSummary {
  totalRuns: number;
  rootRuns: number;
  subRuns: number;
  totalEvents: number;
  errorRuns: number;
  reworkRuns: number;
  rolesPresent: string[];
}

function parseTimestampMs(ts: string): number | null {
  if (!ts) return null;
  const parsed = Date.parse(ts);
  return Number.isFinite(parsed) ? parsed : null;
}

function extractExplicitReworkRound(text: string): number {
  const lower = text.toLowerCase();
  const explicitNum =
    lower.match(/rework[\s_:=#-]*(\d+)/) ??
    lower.match(/返工[\s第:#-]*(\d+)/) ??
    lower.match(/rework_round[\s:=#-]*(\d+)/);
  if (explicitNum) {
    const n = Number.parseInt(explicitNum[1], 10);
    if (Number.isFinite(n) && n > 0) return n;
  }
  if (
    lower.includes("rework") ||
    lower.includes("返工") ||
    lower.includes("re-run after verification")
  ) {
    return 1;
  }
  return 0;
}

function computeRunOutcome(
  events: RunTraceEvent[],
  errorCodes: string[],
): RunTraceOutcome {
  for (let i = events.length - 1; i >= 0; i -= 1) {
    const ev = events[i];
    const phase = ev.phase.toLowerCase();
    const name = ev.event.toLowerCase();
    if (phase === "cancelled" || name.includes("cancel")) {
      return "cancelled";
    }
    if (
      phase === "failed" ||
      name.includes("failed") ||
      name.includes("error") ||
      name.includes("rejected")
    ) {
      return "failed";
    }
    if (
      phase === "completed" ||
      name === "run_finished" ||
      name === "run_completed" ||
      name === "delegate_completed" ||
      name === "verifier_passed"
    ) {
      return errorCodes.length > 0 ? "failed" : "completed";
    }
  }
  return errorCodes.length > 0 ? "failed" : "running";
}

function computeRunDurationMs(events: RunTraceEvent[]): number | null {
  let minTs: number | null = null;
  let maxTs: number | null = null;
  for (const ev of events) {
    const ms = parseTimestampMs(ev.ts);
    if (ms === null) continue;
    if (minTs === null || ms < minTs) minTs = ms;
    if (maxTs === null || ms > maxTs) maxTs = ms;
  }
  if (minTs !== null && maxTs !== null && maxTs >= minTs) {
    return maxTs - minTs;
  }
  return null;
}

function earliestTimestampMs(group: RunTraceGroup): number {
  for (const ev of group.events) {
    const ms = parseTimestampMs(ev.ts);
    if (ms !== null) return ms;
  }
  return Number.MAX_SAFE_INTEGER;
}

function pickPrimaryRole(events: RunTraceEvent[]): string | null {
  const counts = new Map<string, number>();
  let fallback: string | null = null;
  for (const ev of events) {
    const raw = ev.role?.trim();
    if (!raw) continue;
    if (!fallback) fallback = raw;
    const norm = normalizeDelegateRole(raw, false);
    // Prefer specific built-in delegate roles over generic "tool"/"assistant"
    if (
      norm === "researcher" ||
      norm === "operator" ||
      norm === "builder" ||
      norm === "verifier" ||
      norm === "general"
    ) {
      counts.set(raw, (counts.get(raw) ?? 0) + 1);
    }
  }
  let best: string | null = null;
  let bestCount = 0;
  for (const [role, count] of counts.entries()) {
    if (count > bestCount) {
      best = role;
      bestCount = count;
    }
  }
  return best ?? fallback;
}

function finalizeSubtree(
  group: RunTraceGroup,
  depth: number,
  visited: Set<string>,
): void {
  visited.add(group.runId);
  group.depth = depth;
  group.isRoot = depth === 0 && group.parentRunId === null;
  group.normalizedRole = normalizeDelegateRole(group.role, group.isRoot);

  // Sort child sub-runs chronologically while preserving insertion order for ties
  group.children.sort((a, b) => {
    const ta = earliestTimestampMs(a);
    const tb = earliestTimestampMs(b);
    if (ta !== tb) return ta - tb;
    return a.runId.localeCompare(b.runId);
  });

  // Detect rework rounds among sibling children when a verifier runs between two same-role attempts
  // (e.g. builder -> verifier [reject] -> builder [rework #1] -> verifier [pass])
  // without misclassifying concurrent parallel sub-runs of the same role as rework.
  const roleSeenBeforeVerifier = new Map<string, number>();
  const roleReworkCount = new Map<string, number>();
  let sawVerifierSince = new Set<string>();

  for (const child of group.children) {
    if (visited.has(child.runId)) continue;
    finalizeSubtree(child, depth + 1, visited);

    if (child.normalizedRole === "verifier") {
      for (const seenRole of roleSeenBeforeVerifier.keys()) {
        sawVerifierSince.add(seenRole);
      }
    } else if (child.normalizedRole !== "root") {
      const priorCount = roleSeenBeforeVerifier.get(child.normalizedRole) ?? 0;
      if (priorCount > 0 && sawVerifierSince.has(child.normalizedRole)) {
        const nextRework = (roleReworkCount.get(child.normalizedRole) ?? 0) + 1;
        roleReworkCount.set(child.normalizedRole, nextRework);
        if (child.reworkRound < nextRework) {
          child.reworkRound = nextRework;
          child.isRework = true;
        }
        sawVerifierSince.delete(child.normalizedRole);
      }
      roleSeenBeforeVerifier.set(child.normalizedRole, priorCount + 1);
    }
  }
}

/**
 * Build a multi-level delegated run trace tree from flat `RunTraceEvent` rows.
 * Backward-compatible with `tests/stage3-shell-ux.test.mjs` while enriching every
 * node with role, rework round, duration, outcome, and error code metadata.
 */
export function buildRunTraceTree(events: RunTraceEvent[]): RunTraceGroup[] {
  const map = new Map<string, RunTraceGroup>();
  const order: string[] = [];

  for (const ev of events) {
    let group = map.get(ev.runId);
    if (!group) {
      group = {
        runId: ev.runId,
        parentRunId: ev.parentRunId ?? null,
        role: ev.role ?? null,
        normalizedRole: "root",
        isRoot: !ev.parentRunId,
        depth: 0,
        isRework: false,
        reworkRound: 0,
        maxAttempt: ev.attempt ?? 1,
        durationMs: null,
        outcome: "running",
        errorCodes: [],
        events: [],
        children: [],
      };
      map.set(ev.runId, group);
      order.push(ev.runId);
    } else if (!group.parentRunId && ev.parentRunId) {
      group.parentRunId = ev.parentRunId;
    }
    group.events.push(ev);
  }

  for (const g of map.values()) {
    g.events.sort((a, b) => a.seq - b.seq);
    g.role = pickPrimaryRole(g.events);

    const errorSet = new Set<string>();
    let maxAttempt = 1;
    let reworkRound = 0;

    if (g.role) {
      reworkRound = Math.max(reworkRound, extractExplicitReworkRound(g.role));
    }

    for (const ev of g.events) {
      if (ev.errorCode && ev.errorCode.trim()) {
        errorSet.add(ev.errorCode.trim());
      }
      if (typeof ev.attempt === "number" && ev.attempt > maxAttempt) {
        maxAttempt = ev.attempt;
      }
      reworkRound = Math.max(
        reworkRound,
        extractExplicitReworkRound(ev.event),
        extractExplicitReworkRound(ev.summary),
      );
    }

    if (g.parentRunId && maxAttempt > 1 && reworkRound === 0) {
      reworkRound = maxAttempt - 1;
    }

    g.maxAttempt = maxAttempt;
    g.reworkRound = reworkRound;
    g.isRework = reworkRound > 0;
    g.errorCodes = Array.from(errorSet);
    g.durationMs = computeRunDurationMs(g.events);
    g.outcome = computeRunOutcome(g.events, g.errorCodes);
  }

  const roots: RunTraceGroup[] = [];
  for (const runId of order) {
    const group = map.get(runId);
    if (!group) continue;
    const parent = group.parentRunId ? map.get(group.parentRunId) : undefined;
    if (parent && parent.runId !== group.runId) {
      parent.children.push(group);
    } else {
      roots.push(group);
    }
  }

  const visited = new Set<string>();
  for (const root of roots) {
    finalizeSubtree(root, 0, visited);
  }
  return roots;
}

function nodeMatchesFilter(
  group: RunTraceGroup,
  filter: RunTraceFilter,
): boolean {
  if (filter.role && filter.role !== "all") {
    if (group.normalizedRole !== filter.role) return false;
  }
  if (filter.errorsOnly) {
    if (group.errorCodes.length === 0 && group.outcome !== "failed") {
      return false;
    }
  }
  if (filter.reworkOnly) {
    if (!group.isRework) return false;
  }
  const q = filter.query?.trim().toLowerCase();
  if (q) {
    const haystacks = [
      group.runId,
      group.role ?? "",
      group.normalizedRole,
      group.outcome,
      ...group.errorCodes,
      ...group.events.flatMap((e) => [
        e.phase,
        e.event,
        e.summary,
        e.errorCode ?? "",
      ]),
    ];
    if (!haystacks.some((h) => h.toLowerCase().includes(q))) {
      return false;
    }
  }
  return true;
}

/**
 * Filter a trace tree while preserving ancestor branches of any matching descendant.
 */
export function filterRunTraceTree(
  roots: RunTraceGroup[],
  filter: RunTraceFilter,
): RunTraceGroup[] {
  const hasFilter =
    Boolean(filter.role && filter.role !== "all") ||
    Boolean(filter.errorsOnly) ||
    Boolean(filter.reworkOnly) ||
    Boolean(filter.query?.trim());

  if (!hasFilter) return roots;

  const visit = (node: RunTraceGroup): RunTraceGroup | null => {
    const filteredChildren = node.children
      .map(visit)
      .filter((c): c is RunTraceGroup => c !== null);

    if (nodeMatchesFilter(node, filter) || filteredChildren.length > 0) {
      return {
        ...node,
        children: filteredChildren,
      };
    }
    return null;
  };

  return roots
    .map(visit)
    .filter((n): n is RunTraceGroup => n !== null);
}

export function summarizeRunTraceTree(
  roots: RunTraceGroup[],
): RunTraceTreeSummary {
  let totalRuns = 0;
  let rootRuns = 0;
  let subRuns = 0;
  let totalEvents = 0;
  let errorRuns = 0;
  let reworkRuns = 0;
  const roles = new Set<string>();

  const walk = (node: RunTraceGroup) => {
    totalRuns += 1;
    if (node.isRoot) {
      rootRuns += 1;
    } else {
      subRuns += 1;
    }
    totalEvents += node.events.length;
    if (node.errorCodes.length > 0 || node.outcome === "failed") {
      errorRuns += 1;
    }
    if (node.isRework) {
      reworkRuns += 1;
    }
    roles.add(node.normalizedRole);
    for (const child of node.children) {
      walk(child);
    }
  };

  for (const root of roots) {
    walk(root);
  }

  return {
    totalRuns,
    rootRuns,
    subRuns,
    totalEvents,
    errorRuns,
    reworkRuns,
    rolesPresent: Array.from(roles),
  };
}

export function collectAllRunIds(roots: RunTraceGroup[]): string[] {
  const ids: string[] = [];
  const walk = (node: RunTraceGroup) => {
    ids.push(node.runId);
    for (const child of node.children) {
      walk(child);
    }
  };
  for (const root of roots) {
    walk(root);
  }
  return ids;
}
