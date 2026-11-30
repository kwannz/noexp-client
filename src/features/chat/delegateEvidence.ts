import type { RunTraceEvent } from "@/core/bindings";
import { normalizeDelegateRole } from "@/core/i18n/stage6Keys";

export type DelegateStatusKind =
  | "completed"
  | "incomplete"
  | "failed"
  | "cancelled";

export type VerificationStatusKind =
  | "passed"
  | "reworked_passed"
  | "failed"
  | "pending"
  | null;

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

const UNTRUSTED_WRAPPER_RE =
  /<untrusted_(?:tool_output|memory|summary)\b[^>]*>([\s\S]*?)<\/untrusted_(?:tool_output|memory|summary)>/gi;

const JSON_FENCE_RE = /```(?:json)?\s*\n([\s\S]*?)```/gi;

export function stripUntrustedToolWrapper(raw: string): string {
  let current = raw.trim();
  const singleMatch = current.match(
    /^<untrusted_(?:tool_output|memory|summary)\b[^>]*>([\s\S]*?)<\/untrusted_(?:tool_output|memory|summary)>$/i,
  );
  if (singleMatch) {
    current = singleMatch[1].trim();
  }
  return current;
}

function asNonEmptyString(value: unknown): string | null {
  if (typeof value !== "string") return null;
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : null;
}

function asNonNegativeInt(value: unknown): number {
  if (typeof value === "number" && Number.isFinite(value) && value >= 0) {
    return Math.floor(value);
  }
  if (typeof value === "string" && /^\d+$/.test(value.trim())) {
    return Number.parseInt(value.trim(), 10);
  }
  return 0;
}

function parseStatus(raw: unknown): DelegateStatusKind | null {
  const s = asNonEmptyString(raw)?.toLowerCase();
  if (!s) return null;
  if (s === "completed" || s === "done" || s === "ok" || s === "success") {
    return "completed";
  }
  if (
    s === "incomplete" ||
    s === "partial" ||
    s === "unverified" ||
    s === "missing_evidence"
  ) {
    return "incomplete";
  }
  if (s === "failed" || s === "error" || s === "rejected") {
    return "failed";
  }
  if (s === "cancelled" || s === "canceled") {
    return "cancelled";
  }
  return null;
}

function parseVerificationStatus(raw: unknown): VerificationStatusKind {
  const s = asNonEmptyString(raw)?.toLowerCase();
  if (!s) return null;
  if (s === "reworked_passed" || s === "passed_after_rework") {
    return "reworked_passed";
  }
  if (s === "passed" || s === "approved" || s === "verified") {
    return "passed";
  }
  if (s === "failed" || s === "rejected") {
    return "failed";
  }
  if (s === "pending" || s === "verifying") {
    return "pending";
  }
  return null;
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
        items.push({
          refId,
          label: null,
          kind: null,
          source: null,
          preview: null,
        });
      }
      continue;
    }
    if (entry && typeof entry === "object") {
      const rec = entry as Record<string, unknown>;
      const refId =
        asNonEmptyString(rec.refId) ??
        asNonEmptyString(rec.ref_id) ??
        asNonEmptyString(rec.id) ??
        asNonEmptyString(rec.artifactId) ??
        asNonEmptyString(rec.artifact_id);
      if (!refId || seen.has(refId)) continue;
      seen.add(refId);
      items.push({
        refId,
        label:
          asNonEmptyString(rec.label) ??
          asNonEmptyString(rec.title) ??
          asNonEmptyString(rec.summary),
        kind: asNonEmptyString(rec.kind) ?? asNonEmptyString(rec.type),
        source: asNonEmptyString(rec.source),
        preview: asNonEmptyString(rec.preview),
      });
    }
  }
  return items;
}

/**
 * Parse a raw JSON object representing a §6.3 `delegate` result:
 * `{ status, conclusion, evidence, role?, reworkCount?, verifierNote? }`
 * Supports both `camelCase` and `snake_case`, and applies the missing-evidence
 * incomplete safeguard when `status === "completed"` without any evidence refs.
 */
export function parseDelegateResultObject(
  raw: unknown,
  idHint = "delegate-0",
): ParsedDelegateResult | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const rec = raw as Record<string, unknown>;

  const rawStatus = parseStatus(rec.status);
  const conclusion =
    asNonEmptyString(rec.conclusion) ??
    asNonEmptyString(rec.summary) ??
    "";
  const evidence = parseEvidenceList(rec.evidence);

  // Must carry delegate shape: valid status + conclusion string + evidence array
  if (!rawStatus || evidence === null) return null;
  if (typeof rec.conclusion !== "string" && typeof rec.summary !== "string") {
    return null;
  }

  const rawRole = asNonEmptyString(rec.role);
  const role = normalizeDelegateRole(rawRole, false);
  const reworkCount = Math.max(
    asNonNegativeInt(rec.reworkCount),
    asNonNegativeInt(rec.rework_count),
    asNonNegativeInt(rec.reworkAttempts),
    asNonNegativeInt(rec.rework_attempts),
    asNonNegativeInt(rec.reworkRound),
    asNonNegativeInt(rec.rework_round),
  );
  const verifierNote =
    asNonEmptyString(rec.verifierNote) ??
    asNonEmptyString(rec.verifier_note) ??
    asNonEmptyString(rec.verifierFeedback) ??
    asNonEmptyString(rec.verifier_feedback) ??
    asNonEmptyString(rec.verificationFeedback) ??
    asNonEmptyString(rec.verification_feedback);
  const runId =
    asNonEmptyString(rec.runId) ??
    asNonEmptyString(rec.run_id) ??
    asNonEmptyString(rec.childRunId) ??
    asNonEmptyString(rec.child_run_id);

  const explicitMissing =
    rec.missingEvidence === true ||
    rec.missing_evidence === true ||
    asNonEmptyString(rec.status)?.toLowerCase() === "missing_evidence";

  let status: DelegateStatusKind = rawStatus;
  let missingEvidenceDowngraded = false;

  if (status === "completed" && evidence.length === 0) {
    status = "incomplete";
    missingEvidenceDowngraded = true;
  } else if (
    status === "incomplete" &&
    evidence.length === 0 &&
    (explicitMissing ||
      /evidence|证据|證據/i.test(conclusion) ||
      /evidence|证据|證據/i.test(verifierNote ?? ""))
  ) {
    missingEvidenceDowngraded = true;
  } else if (explicitMissing) {
    missingEvidenceDowngraded = true;
  }

  let verificationStatus =
    parseVerificationStatus(rec.verificationStatus) ??
    parseVerificationStatus(rec.verification_status);

  if (!verificationStatus && typeof rec.verified === "boolean") {
    verificationStatus = rec.verified
      ? reworkCount > 0
        ? "reworked_passed"
        : "passed"
      : "failed";
  }

  if (!verificationStatus) {
    if (status === "completed" && reworkCount > 0) {
      verificationStatus = "reworked_passed";
    } else if (status === "completed" && verifierNote) {
      verificationStatus = "passed";
    } else if (
      (status === "failed" || status === "incomplete") &&
      verifierNote &&
      !missingEvidenceDowngraded
    ) {
      verificationStatus = "failed";
    }
  }

  return {
    id: runId ?? idHint,
    role,
    status,
    conclusion,
    evidence,
    reworkCount,
    verificationStatus,
    verifierNote,
    runId,
    missingEvidenceDowngraded,
  };
}

function tryParseJsonCandidate(
  candidate: string,
  idHint: string,
): ParsedDelegateResult | null {
  const trimmed = candidate.trim();
  if (!trimmed.startsWith("{") || !trimmed.endsWith("}")) return null;
  try {
    const parsed: unknown = JSON.parse(trimmed);
    return parseDelegateResultObject(parsed, idHint);
  } catch {
    return null;
  }
}

/**
 * Extract one or more structured `delegate` result cards from message text,
 * transparently stripping `<untrusted_tool_output>` wrappers and fenced JSON blocks.
 */
export function extractDelegateCardsFromContent(
  content: string,
  idPrefix = "msg",
): ExtractedDelegateContent {
  if (!content || !content.trim()) {
    return { cards: [], remainingText: content };
  }

  // Fast path: entire message (optionally wrapped in <untrusted_tool_output>) is a single delegate JSON object
  const unwrapped = stripUntrustedToolWrapper(content);
  const direct = tryParseJsonCandidate(unwrapped, `${idPrefix}-0`);
  if (direct) {
    return { cards: [direct], remainingText: "" };
  }

  const cards: ParsedDelegateResult[] = [];
  let remaining = content;

  // Extract from embedded <untrusted_tool_output> blocks
  UNTRUSTED_WRAPPER_RE.lastIndex = 0;
  remaining = remaining.replace(UNTRUSTED_WRAPPER_RE, (fullMatch, inner: string) => {
    const parsed = tryParseJsonCandidate(inner, `${idPrefix}-u-${cards.length}`);
    if (parsed) {
      cards.push(parsed);
      return "";
    }
    return fullMatch;
  });

  // Extract from fenced ```json blocks
  JSON_FENCE_RE.lastIndex = 0;
  remaining = remaining.replace(JSON_FENCE_RE, (fullMatch, inner: string) => {
    const parsed = tryParseJsonCandidate(inner, `${idPrefix}-f-${cards.length}`);
    if (parsed) {
      cards.push(parsed);
      return "";
    }
    return fullMatch;
  });

  return {
    cards,
    remainingText: remaining.trim(),
  };
}

/**
 * Extract delegate result cards from conversation `run_trace` events
 * so delegated sub-runs with structured summaries or evidence references
 * remain inspectable from the chat stream.
 */
export function extractDelegateCardsFromTraceEvents(
  events: RunTraceEvent[],
): ParsedDelegateResult[] {
  const byRun = new Map<string, RunTraceEvent[]>();
  for (const ev of events) {
    if (!ev.parentRunId) continue;
    const list = byRun.get(ev.runId);
    if (list) {
      list.push(ev);
    } else {
      byRun.set(ev.runId, [ev]);
    }
  }

  const results: ParsedDelegateResult[] = [];
  for (const [runId, runEvents] of byRun.entries()) {
    runEvents.sort((a, b) => a.seq - b.seq);

    // Prefer an explicit JSON delegate payload inside any event summary
    let foundJson: ParsedDelegateResult | null = null;
    for (let i = runEvents.length - 1; i >= 0; i -= 1) {
      const extracted = extractDelegateCardsFromContent(
        runEvents[i].summary,
        runId,
      );
      if (extracted.cards.length > 0) {
        foundJson = {
          ...extracted.cards[0],
          id: runId,
          runId,
          role:
            extracted.cards[0].role !== "general"
              ? extracted.cards[0].role
              : normalizeDelegateRole(runEvents[i].role, false),
        };
        break;
      }
    }

    if (foundJson) {
      results.push(foundJson);
      continue;
    }

    // Fallback: synthesize a compact card only if events carry explicit delegate/evidence metadata
    const last = runEvents[runEvents.length - 1];
    const hasDelegateSignal = runEvents.some(
      (ev) =>
        ev.event.toLowerCase().includes("delegate") ||
        ev.event.toLowerCase().includes("verifier") ||
        /\bref_[a-zA-Z0-9_-]+\b/.test(ev.summary),
    );
    if (!hasDelegateSignal) continue;

    const evidenceIds = Array.from(
      new Set(
        runEvents.flatMap(
          (ev) => ev.summary.match(/\bref_[a-zA-Z0-9_-]+\b/g) ?? [],
        ),
      ),
    );
    const hasError = runEvents.some(
      (ev) => Boolean(ev.errorCode) || ev.phase.toLowerCase() === "failed",
    );
    const isCancelled = last.phase.toLowerCase() === "cancelled";
    const reworkCount = runEvents.reduce((acc, ev) => {
      const m = `${ev.event} ${ev.summary}`.match(/rework[\s_:=#-]*(\d+)/i);
      if (m) return Math.max(acc, Number.parseInt(m[1], 10));
      if (/rework|返工/i.test(`${ev.event} ${ev.summary}`)) {
        return Math.max(acc, 1);
      }
      return acc;
    }, 0);

    const status: DelegateStatusKind = isCancelled
      ? "cancelled"
      : hasError
        ? "failed"
        : evidenceIds.length > 0
          ? "completed"
          : "incomplete";

    results.push({
      id: runId,
      role: normalizeDelegateRole(last.role, false),
      status,
      conclusion: last.summary,
      evidence: evidenceIds.map((refId) => ({
        refId,
        label: null,
        kind: "stored_output",
        source: null,
        preview: null,
      })),
      reworkCount,
      verificationStatus:
        status === "completed" && reworkCount > 0
          ? "reworked_passed"
          : status === "completed"
            ? "passed"
            : null,
      verifierNote: null,
      runId,
      missingEvidenceDowngraded:
        !hasError && !isCancelled && evidenceIds.length === 0,
    });
  }

  return results;
}
