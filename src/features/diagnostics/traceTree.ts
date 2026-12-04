/**
 * 职责：将扁平 `RunTraceEvent` 序列重构为多层级委派运行树，计算耗时、终态、错误码与返工轮次，并支持保留祖先的树过滤。
 * 边界与依赖：仅依赖 `@/core/bindings` 与 `@/core/delegateRoles` 纯逻辑，零 React 依赖。
 * 核心不变量/约束：树遍历通过 `visited` 集合防环；兄弟节点仅在间隔 `verifier` 后重跑同角色时计为返工（并发同角色不误判）。
 */
import type { RunTraceEvent } from "@/core/bindings";
import { normalizeDelegateRole } from "@/core/delegateRoles";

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

const DELEGATE_ROLE_SET = new Set(["researcher", "operator", "builder", "verifier", "general"]);
const COMPLETED_EVENT_SET = new Set(["run_finished", "run_completed", "delegate_completed", "verifier_passed"]);

function parseTs(ts: string): number | null {
  if (!ts) return null;
  const n = Date.parse(ts);
  return Number.isFinite(n) ? n : null;
}

function extractReworkRound(text: string): number {
  const lower = text.toLowerCase();
  const m =
    lower.match(/rework(?:_round)?[\s_:=#-]*(\d+)/) ??
    lower.match(/返工[\s第:#-]*(\d+)/);
  if (m) {
    const n = Number.parseInt(m[1], 10);
    if (Number.isFinite(n) && n > 0) return n;
  }
  return lower.includes("rework") || lower.includes("返工") || lower.includes("re-run after verification") ? 1 : 0;
}

function computeOutcome(events: RunTraceEvent[], errorCodes: string[]): RunTraceOutcome {
  for (let i = events.length - 1; i >= 0; i -= 1) {
    const phase = events[i].phase.toLowerCase();
    const name = events[i].event.toLowerCase();
    if (phase === "cancelled" || name.includes("cancel")) return "cancelled";
    if (phase === "failed" || name.includes("failed") || name.includes("error") || name.includes("rejected")) {
      return "failed";
    }
    if (phase === "completed" || COMPLETED_EVENT_SET.has(name)) {
      return errorCodes.length > 0 ? "failed" : "completed";
    }
  }
  return errorCodes.length > 0 ? "failed" : "running";
}

function computeDuration(events: RunTraceEvent[]): number | null {
  let minTs: number | null = null;
  let maxTs: number | null = null;
  for (const ev of events) {
    const ms = parseTs(ev.ts);
    if (ms === null) continue;
    if (minTs === null || ms < minTs) minTs = ms;
    if (maxTs === null || ms > maxTs) maxTs = ms;
  }
  return minTs !== null && maxTs !== null && maxTs >= minTs ? maxTs - minTs : null;
}

function earliestTs(group: RunTraceGroup): number {
  for (const ev of group.events) {
    const ms = parseTs(ev.ts);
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
    if (DELEGATE_ROLE_SET.has(normalizeDelegateRole(raw, false))) {
      counts.set(raw, (counts.get(raw) ?? 0) + 1);
    }
  }
  let best: string | null = null;
  let bestCount = 0;
  for (const [role, count] of counts) {
    if (count > bestCount) {
      best = role;
      bestCount = count;
    }
  }
  return best ?? fallback;
}

function finalizeSubtree(group: RunTraceGroup, depth: number, visited: Set<string>): void {
  visited.add(group.runId);
  group.depth = depth;
  group.isRoot = depth === 0 && group.parentRunId === null;
  group.normalizedRole = normalizeDelegateRole(group.role, group.isRoot);
  group.children.sort((a, b) => earliestTs(a) - earliestTs(b) || a.runId.localeCompare(b.runId));

  const seenBeforeVerifier = new Map<string, number>();
  const reworkCount = new Map<string, number>();
  const sawVerifierSince = new Set<string>();

  for (const child of group.children) {
    if (visited.has(child.runId)) continue;
    finalizeSubtree(child, depth + 1, visited);
    if (child.normalizedRole === "verifier") {
      for (const r of seenBeforeVerifier.keys()) sawVerifierSince.add(r);
    } else if (child.normalizedRole !== "root") {
      const prior = seenBeforeVerifier.get(child.normalizedRole) ?? 0;
      if (prior > 0 && sawVerifierSince.has(child.normalizedRole)) {
        const nextRework = (reworkCount.get(child.normalizedRole) ?? 0) + 1;
        reworkCount.set(child.normalizedRole, nextRework);
        if (child.reworkRound < nextRework) {
          child.reworkRound = nextRework;
          child.isRework = true;
        }
        sawVerifierSince.delete(child.normalizedRole);
      }
      seenBeforeVerifier.set(child.normalizedRole, prior + 1);
    }
  }
}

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
    let reworkRound = g.role ? extractReworkRound(g.role) : 0;

    for (const ev of g.events) {
      if (ev.errorCode?.trim()) errorSet.add(ev.errorCode.trim());
      if (typeof ev.attempt === "number" && ev.attempt > maxAttempt) maxAttempt = ev.attempt;
      reworkRound = Math.max(reworkRound, extractReworkRound(ev.event), extractReworkRound(ev.summary));
    }
    if (g.parentRunId && maxAttempt > 1 && reworkRound === 0) reworkRound = maxAttempt - 1;
    g.maxAttempt = maxAttempt;
    g.reworkRound = reworkRound;
    g.isRework = reworkRound > 0;
    g.errorCodes = Array.from(errorSet);
    g.durationMs = computeDuration(g.events);
    g.outcome = computeOutcome(g.events, g.errorCodes);
  }

  const roots: RunTraceGroup[] = [];
  for (const runId of order) {
    const group = map.get(runId);
    if (!group) continue;
    const parent = group.parentRunId ? map.get(group.parentRunId) : undefined;
    if (parent && parent.runId !== group.runId) parent.children.push(group);
    else roots.push(group);
  }

  const visited = new Set<string>();
  for (const root of roots) finalizeSubtree(root, 0, visited);
  return roots;
}

function matchesFilter(g: RunTraceGroup, f: RunTraceFilter): boolean {
  if (f.role && f.role !== "all" && g.normalizedRole !== f.role) return false;
  if (f.errorsOnly && g.errorCodes.length === 0 && g.outcome !== "failed") return false;
  if (f.reworkOnly && !g.isRework) return false;
  const q = f.query?.trim().toLowerCase();
  if (!q) return true;
  const haystacks = [
    g.runId,
    g.role ?? "",
    g.normalizedRole,
    g.outcome,
    ...g.errorCodes,
    ...g.events.flatMap((e) => [e.phase, e.event, e.summary, e.errorCode ?? ""]),
  ];
  return haystacks.some((h) => h.toLowerCase().includes(q));
}

export function filterRunTraceTree(roots: RunTraceGroup[], filter: RunTraceFilter): RunTraceGroup[] {
  const active =
    Boolean(filter.role && filter.role !== "all") ||
    Boolean(filter.errorsOnly) ||
    Boolean(filter.reworkOnly) ||
    Boolean(filter.query?.trim());
  if (!active) return roots;
  const visit = (node: RunTraceGroup): RunTraceGroup | null => {
    const children = node.children.map(visit).filter((c): c is RunTraceGroup => c !== null);
    return matchesFilter(node, filter) || children.length > 0 ? { ...node, children } : null;
  };
  return roots.map(visit).filter((n): n is RunTraceGroup => n !== null);
}

export function summarizeRunTraceTree(roots: RunTraceGroup[]): RunTraceTreeSummary {
  let totalRuns = 0;
  let rootRuns = 0;
  let subRuns = 0;
  let totalEvents = 0;
  let errorRuns = 0;
  let reworkRuns = 0;
  const roles = new Set<string>();
  const walk = (node: RunTraceGroup) => {
    totalRuns += 1;
    if (node.isRoot) rootRuns += 1;
    else subRuns += 1;
    totalEvents += node.events.length;
    if (node.errorCodes.length > 0 || node.outcome === "failed") errorRuns += 1;
    if (node.isRework) reworkRuns += 1;
    roles.add(node.normalizedRole);
    for (const child of node.children) walk(child);
  };
  for (const root of roots) walk(root);
  return { totalRuns, rootRuns, subRuns, totalEvents, errorRuns, reworkRuns, rolesPresent: Array.from(roles) };
}

export function collectAllRunIds(roots: RunTraceGroup[]): string[] {
  const ids: string[] = [];
  const walk = (node: RunTraceGroup) => {
    ids.push(node.runId);
    for (const child of node.children) walk(child);
  };
  for (const root of roots) walk(root);
  return ids;
}
