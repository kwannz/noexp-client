/**
 * 职责：解析消息正文与 `run_trace` 事件中的结构化子代理委派卡片及证据引用，并构造回复转幻灯片/旁白产物。
 * 边界与依赖：归属 `src/features/chat/` 纯解析层，依赖 `@/core/delegateRoles` 与 `@/core/bindings` 类型。
 * 核心不变量/约束：零证据但声称完成的委派结果强制降级为 `incomplete`；不伪造内部 `verifier` 辅助子运行卡片；零 `as` 断言。
 */
import type { ArtifactPreview } from "@/core/artifacts";
import type { RunTraceEvent } from "@/core/bindings";
import { normalizeDelegateRole } from "@/core/delegateRoles";

export type DelegateStatusKind = "completed" | "incomplete" | "failed" | "cancelled";
export type VerificationStatusKind = "passed" | "reworked_passed" | "failed" | "pending" | null;

export interface DelegateEvidenceItem {
  refId: string;
  label: string | null;
  kind: string | null;
  source: string | null;
  preview: string | null;
}

export interface ParsedDelegateResult {
  id: string;
  role: string;
  status: DelegateStatusKind;
  conclusion: string;
  evidence: DelegateEvidenceItem[];
  reworkCount: number;
  verificationStatus: VerificationStatusKind;
  verifierNote: string | null;
  runId: string | null;
  missingEvidenceDowngraded: boolean;
}

export interface ExtractedDelegateContent {
  cards: ParsedDelegateResult[];
  remainingText: string;
}

const UNTRUSTED_WRAPPER_RE = /<untrusted_(?:tool_output|memory|summary)\b[^>]*>([\s\S]*?)<\/untrusted_(?:tool_output|memory|summary)>/gi;
const JSON_FENCE_RE = /```(?:json)?\s*\n([\s\S]*?)```/gi;
const SUB_RUN_SIGNAL_EVENTS = new Set(["sub_run_start", "sub_tool_done", "sub_run_done", "sub_run_cancelled", "sub_run_loop_limit"]);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function stripUntrustedToolWrapper(raw: string): string {
  const current = raw.trim();
  const singleMatch = /^<untrusted_(?:tool_output|memory|summary)\b[^>]*>([\s\S]*?)<\/untrusted_(?:tool_output|memory|summary)>$/i.exec(current);
  return singleMatch ? singleMatch[1].trim() : current;
}

function nonEmptyStr(value: unknown): string | null {
  return typeof value === "string" && value.trim().length > 0 ? value.trim() : null;
}

function firstStr(rec: Record<string, unknown>, keys: readonly string[]): string | null {
  for (const key of keys) {
    const found = nonEmptyStr(rec[key]);
    if (found) return found;
  }
  return null;
}

function nonNegInt(value: unknown): number {
  if (typeof value === "number" && Number.isFinite(value) && value >= 0) return Math.floor(value);
  return typeof value === "string" && /^\d+$/.test(value.trim()) ? Number.parseInt(value.trim(), 10) : 0;
}

const STATUS_MAP: Record<string, DelegateStatusKind> = {
  completed: "completed", done: "completed", ok: "completed", success: "completed",
  incomplete: "incomplete", partial: "incomplete", unverified: "incomplete", missing_evidence: "incomplete",
  failed: "failed", error: "failed", rejected: "failed",
  cancelled: "cancelled", canceled: "cancelled",
};

const VERIFY_MAP: Record<string, Exclude<VerificationStatusKind, null>> = {
  reworked_passed: "reworked_passed", passed_after_rework: "reworked_passed",
  passed: "passed", approved: "passed", verified: "passed",
  failed: "failed", rejected: "failed",
  pending: "pending", verifying: "pending",
};

function parseStatus(raw: unknown): DelegateStatusKind | null {
  const s = nonEmptyStr(raw)?.toLowerCase();
  return s ? (STATUS_MAP[s] ?? null) : null;
}

function parseVerificationStatus(raw: unknown): VerificationStatusKind {
  const s = nonEmptyStr(raw)?.toLowerCase();
  return s ? (VERIFY_MAP[s] ?? null) : null;
}

function parseEvidenceList(raw: unknown): DelegateEvidenceItem[] | null {
  if (!Array.isArray(raw)) return null;
  const items: DelegateEvidenceItem[] = [];
  const seen = new Set<string>();
  for (const entry of raw) {
    if (typeof entry === "string") {
      const refId = entry.trim();
      if (refId && !seen.has(refId)) {
        seen.add(refId);
        items.push({ refId, label: null, kind: null, source: null, preview: null });
      }
    } else if (isRecord(entry)) {
      const refId = firstStr(entry, ["refId", "ref_id", "id", "artifactId", "artifact_id"]);
      if (!refId || seen.has(refId)) continue;
      seen.add(refId);
      items.push({
        refId,
        label: firstStr(entry, ["label", "title", "summary"]),
        kind: firstStr(entry, ["kind", "type"]),
        source: nonEmptyStr(entry.source),
        preview: nonEmptyStr(entry.preview),
      });
    }
  }
  return items;
}

export function parseDelegateResultObject(raw: unknown, idHint = "delegate-0"): ParsedDelegateResult | null {
  if (!isRecord(raw)) return null;
  const rawStatus = parseStatus(raw.status);
  const evidence = parseEvidenceList(raw.evidence);
  if (!rawStatus || evidence === null || (typeof raw.conclusion !== "string" && typeof raw.summary !== "string")) return null;

  const conclusion = firstStr(raw, ["conclusion", "summary"]) ?? "";
  const role = normalizeDelegateRole(nonEmptyStr(raw.role), false);
  const reworkCount = Math.max(
    ...["reworkCount", "rework_count", "reworkAttempts", "rework_attempts", "reworkRound", "rework_round"].map((k) => nonNegInt(raw[k])),
  );
  const verifierNote = firstStr(raw, ["verifierNote", "verifier_note", "verifierFeedback", "verifier_feedback", "verificationFeedback", "verification_feedback"]);
  const runId = firstStr(raw, ["runId", "run_id", "childRunId", "child_run_id", "subRunId", "sub_run_id"]);
  const explicitMissing = raw.missingEvidence === true || raw.missing_evidence === true || nonEmptyStr(raw.status)?.toLowerCase() === "missing_evidence";

  let status: DelegateStatusKind = rawStatus;
  let missingEvidenceDowngraded = false;
  if (status === "completed" && evidence.length === 0) {
    status = "incomplete";
    missingEvidenceDowngraded = true;
  } else if (status === "incomplete" && evidence.length === 0 && (explicitMissing || /evidence|证据|證據/i.test(`${conclusion} ${verifierNote ?? ""}`))) {
    missingEvidenceDowngraded = true;
  } else if (explicitMissing) {
    missingEvidenceDowngraded = true;
  }

  let verificationStatus = parseVerificationStatus(raw.verificationStatus) ?? parseVerificationStatus(raw.verification_status);
  if (!verificationStatus && typeof raw.verified === "boolean") {
    verificationStatus = raw.verified ? (reworkCount > 0 ? "reworked_passed" : "passed") : "failed";
  }
  if (!verificationStatus) {
    if (status === "completed" && reworkCount > 0) verificationStatus = "reworked_passed";
    else if (status === "completed" && verifierNote) verificationStatus = "passed";
    else if ((status === "failed" || status === "incomplete") && verifierNote && !missingEvidenceDowngraded) verificationStatus = "failed";
  }

  return { id: runId ?? idHint, role, status, conclusion, evidence, reworkCount, verificationStatus, verifierNote, runId, missingEvidenceDowngraded };
}

function tryParseJsonCandidate(candidate: string, idHint: string): ParsedDelegateResult | null {
  const trimmed = candidate.trim();
  if (!trimmed.startsWith("{") || !trimmed.endsWith("}")) return null;
  try {
    return parseDelegateResultObject(JSON.parse(trimmed), idHint);
  } catch {
    return null;
  }
}

export function extractDelegateCardsFromContent(content: string, idPrefix = "msg"): ExtractedDelegateContent {
  if (!content || !content.trim()) return { cards: [], remainingText: content };
  const direct = tryParseJsonCandidate(stripUntrustedToolWrapper(content), `${idPrefix}-0`);
  if (direct) return { cards: [direct], remainingText: "" };

  const cards: ParsedDelegateResult[] = [];
  const stripMatches = (src: string, re: RegExp, tag: string): string => {
    re.lastIndex = 0;
    return src.replace(re, (fullMatch, inner: string) => {
      const parsed = tryParseJsonCandidate(inner, `${idPrefix}-${tag}-${cards.length}`);
      if (!parsed) return fullMatch;
      cards.push(parsed);
      return "";
    });
  };
  const remaining = stripMatches(stripMatches(content, UNTRUSTED_WRAPPER_RE, "u"), JSON_FENCE_RE, "f");
  return { cards, remainingText: remaining.trim() };
}

export function extractDelegateCardsFromTraceEvents(events: RunTraceEvent[]): ParsedDelegateResult[] {
  const results: ParsedDelegateResult[] = [];
  const seenRunIds = new Set<string>();

  for (const ev of events) {
    if (ev.parentRunId || (!ev.event.toLowerCase().includes("delegate") && !ev.summary.includes("{"))) continue;
    for (const card of extractDelegateCardsFromContent(ev.summary, `${ev.runId}-${ev.seq}`).cards) {
      const dedupeKey = card.runId ?? card.id;
      if (!seenRunIds.has(dedupeKey)) {
        seenRunIds.add(dedupeKey);
        results.push({ ...card, id: dedupeKey });
      }
    }
  }

  const byRun = new Map<string, RunTraceEvent[]>();
  for (const ev of events) {
    if (!ev.parentRunId) continue;
    const list = byRun.get(ev.runId);
    if (list) list.push(ev);
    else byRun.set(ev.runId, [ev]);
  }

  for (const [runId, runEvents] of byRun.entries()) {
    if (seenRunIds.has(runId)) continue;
    runEvents.sort((a, b) => a.seq - b.seq);

    let foundJson: ParsedDelegateResult | null = null;
    for (let i = runEvents.length - 1; i >= 0; i -= 1) {
      const { cards } = extractDelegateCardsFromContent(runEvents[i].summary, runId);
      if (cards.length > 0) {
        foundJson = {
          ...cards[0], id: runId, runId,
          role: cards[0].role !== "general" ? cards[0].role : normalizeDelegateRole(runEvents[i].role, false),
        };
        break;
      }
    }
    if (foundJson) {
      seenRunIds.add(runId);
      results.push(foundJson);
      continue;
    }

    const last = runEvents[runEvents.length - 1];
    const normalizedRole = normalizeDelegateRole(runEvents.find((e) => e.role)?.role ?? last.role, false);
    if (normalizedRole === "verifier") continue;

    const hasDelegateSignal = runEvents.some((ev) => {
      const lower = ev.event.toLowerCase();
      return SUB_RUN_SIGNAL_EVENTS.has(lower) || lower.startsWith("sub_run_") || lower.startsWith("sub_tool_") || lower.includes("delegate") || /\bref_[a-zA-Z0-9_-]+\b/.test(ev.summary);
    });
    if (!hasDelegateSignal) continue;

    const evidenceIds = Array.from(new Set(runEvents.flatMap((ev) => ev.summary.match(/\bref_[a-zA-Z0-9_-]+\b/g) ?? [])));
    const hasError = runEvents.some((ev) => Boolean(ev.errorCode) || ev.phase.toLowerCase() === "failed");
    const isCancelled = runEvents.some((ev) => ev.phase.toLowerCase() === "cancelled" || ev.event.toLowerCase() === "sub_run_cancelled");
    const isLoopLimit = runEvents.some((ev) => ev.event.toLowerCase() === "sub_run_loop_limit");
    const reworkCount = runEvents.reduce((acc, ev) => {
      const text = `${ev.event} ${ev.summary}`;
      const m = /rework[\s_:=#-]*(\d+)/i.exec(text);
      return m ? Math.max(acc, Number.parseInt(m[1], 10)) : /rework|返工/i.test(text) ? Math.max(acc, 1) : acc;
    }, 0);
    const status: DelegateStatusKind = isCancelled ? "cancelled" : hasError ? "failed" : isLoopLimit || evidenceIds.length === 0 ? "incomplete" : "completed";

    seenRunIds.add(runId);
    results.push({
      id: runId, role: normalizedRole, status, conclusion: last.summary,
      evidence: evidenceIds.map((refId) => ({ refId, label: null, kind: "stored_output", source: null, preview: null })),
      reworkCount,
      verificationStatus: status === "completed" ? (reworkCount > 0 ? "reworked_passed" : "passed") : null,
      verifierNote: null, runId,
      missingEvidenceDowngraded: !hasError && !isCancelled && !isLoopLimit && evidenceIds.length === 0,
    });
  }

  return results;
}

export function replyDeckArtifact(msg: { id: string; conversationId: string }, visibleText: string, title: string): ArtifactPreview {
  return { id: `${msg.id}-deck`, messageId: msg.id, conversationId: msg.conversationId, title, language: "slides", code: visibleText, wholeReply: true };
}

export function replyNarrationArtifact(msg: { id: string; conversationId: string }, visibleText: string, title: string): ArtifactPreview {
  return { id: `${msg.id}-narration`, messageId: msg.id, conversationId: msg.conversationId, title, language: "narration", code: visibleText, wholeReply: true };
}
