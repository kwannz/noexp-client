import type { AppErrorPayload, ErrorClass } from "@/core/bindings";
import type { TranslateFn } from "@/core/i18n";

export interface ParsedAppError {
  code: string;
  class: ErrorClass;
  message: string;
  detail: string;
  causes: string[];
  runId: string | null;
  sourceFile: string | null;
  sourceLine: number | null;
  modulePath: string | null;
  sourceLocation: string | null;
}

export interface ThreePartErrorView {
  summary: string;
  nextStep: string;
  code: string;
  class: ErrorClass;
  runId: string | null;
  sourceFile: string | null;
  sourceLine: number | null;
  modulePath: string | null;
  sourceLocation: string | null;
  diagnosticText: string;
  diagnosticJson: string;
}

export interface FeedbackErrorPrefill {
  title: string;
  errorCode: string;
  sourceFile: string | null;
  sourceLine: number | null;
  modulePath: string | null;
  runId: string | null;
  conversationId: string | null;
  diagnosticJson: string;
}

function isErrorClass(val: unknown): val is ErrorClass {
  return val === "user_fixable" || val === "transient" || val === "bug";
}

export function normalizeSourceFile(file: unknown): string | null {
  if (typeof file !== "string") return null;
  const trimmed = file.trim().replace(/\\/g, "/");
  return trimmed.length > 0 ? trimmed : null;
}

function normalizeSourceLine(line: unknown): number | null {
  if (typeof line === "number" && Number.isInteger(line) && line > 0) {
    return line;
  }
  if (typeof line === "string" && /^\d+$/.test(line.trim())) {
    const parsed = Number.parseInt(line.trim(), 10);
    return parsed > 0 ? parsed : null;
  }
  return null;
}

export function formatSourceLocation(
  sourceFile: string | null,
  sourceLine: number | null,
): string | null {
  if (!sourceFile) return null;
  return sourceLine ? `${sourceFile}:${sourceLine}` : sourceFile;
}

function extractLocationFromText(text: string): {
  sourceFile: string | null;
  sourceLine: number | null;
} {
  const m = /(?:at\s+|\[)((?:[A-Za-z0-9_.-]+[\\/])+[A-Za-z0-9_.-]+\.(?:rs|ts|tsx|mjs|js)):(\d+)\]?/.exec(
    text,
  );
  if (!m) {
    return { sourceFile: null, sourceLine: null };
  }
  return {
    sourceFile: normalizeSourceFile(m[1]),
    sourceLine: normalizeSourceLine(m[2]),
  };
}

function parseRecordObject(
  rec: Partial<AppErrorPayload> & Record<string, unknown>,
): ParsedAppError {
  const nestedErrorMsg =
    rec.error &&
    typeof rec.error === "object" &&
    typeof (rec.error as Record<string, unknown>).message === "string"
      ? String((rec.error as Record<string, unknown>).message).trim()
      : "";
  const detail: string =
    (typeof rec.detail === "string" && rec.detail.trim()) ||
    (typeof rec.message === "string" && rec.message.trim()) ||
    (typeof rec.error === "string" && rec.error.trim()) ||
    nestedErrorMsg ||
    "";
  const message: string =
    (typeof rec.message === "string" && rec.message.trim()) ||
    detail ||
    "Unexpected error";
  const code =
    typeof rec.code === "string" && rec.code.trim()
      ? rec.code.trim()
      : typeof rec.errorCode === "string" && rec.errorCode.trim()
        ? rec.errorCode.trim()
        : "UI-001";
  const errClass: ErrorClass = isErrorClass(rec.class)
    ? rec.class
    : "transient";
  const causes = Array.isArray(rec.causes)
    ? rec.causes.filter((c): c is string => typeof c === "string")
    : [];
  const runId =
    typeof rec.runId === "string" && rec.runId.trim() ? rec.runId.trim() : null;

  let sourceFile = normalizeSourceFile(rec.sourceFile ?? rec.source_file);
  let sourceLine = normalizeSourceLine(rec.sourceLine ?? rec.source_line);
  const modulePath =
    typeof rec.modulePath === "string" && rec.modulePath.trim()
      ? rec.modulePath.trim()
      : typeof rec.module_path === "string" && rec.module_path.trim()
        ? rec.module_path.trim()
        : null;

  if (!sourceFile) {
    for (const candidate of [detail, message, ...causes]) {
      const extracted = extractLocationFromText(candidate);
      if (extracted.sourceFile) {
        sourceFile = extracted.sourceFile;
        sourceLine = sourceLine ?? extracted.sourceLine;
        break;
      }
    }
  }

  return {
    code,
    class: errClass,
    message,
    detail: detail || message,
    causes,
    runId,
    sourceFile,
    sourceLine,
    modulePath,
    sourceLocation: formatSourceLocation(sourceFile, sourceLine),
  };
}

function tryParseJsonObject(
  text: string,
): (Partial<AppErrorPayload> & Record<string, unknown>) | null {
  try {
    const decoded: unknown = JSON.parse(text);
    if (decoded && typeof decoded === "object") {
      return decoded as Partial<AppErrorPayload> & Record<string, unknown>;
    }
    return null;
  } catch (err) {
    return err ? null : null;
  }
}

/**
 * Parses an unknown thrown error (IPC AppErrorPayload, structured HTTP Error, Error, or string)
 * into a structured 7.1 error object preserving exact `sourceFile:sourceLine` & `modulePath`.
 */
export function parseAppError(err: unknown): ParsedAppError {
  if (typeof err === "string") {
    const text = err.trim() || "Unknown error";
    if (text.startsWith("{") && text.endsWith("}")) {
      const decoded = tryParseJsonObject(text);
      if (decoded) {
        return parseRecordObject(decoded);
      }
    }
    const codeMatch =
      /\b((?:STO|NET|BRW|SSH|PLG|RUN|PRM|MEM|GRD|TOL|APP|SRV|IPC|CTX|UI)-\d{3})\b/.exec(
        text,
      );
    const loc = extractLocationFromText(text);
    return {
      code: codeMatch?.[1] ?? "UI-001",
      class: "transient",
      message: text,
      detail: text,
      causes: [],
      runId: null,
      sourceFile: loc.sourceFile,
      sourceLine: loc.sourceLine,
      modulePath: null,
      sourceLocation: formatSourceLocation(loc.sourceFile, loc.sourceLine),
    };
  }

  if (err && typeof err === "object") {
    const rec = err as Partial<AppErrorPayload> & Record<string, unknown>;
    if (rec.payload && typeof rec.payload === "object") {
      return parseRecordObject({
        ...rec,
        ...(rec.payload as Record<string, unknown>),
      });
    }
    return parseRecordObject(rec);
  }

  return {
    code: "UI-001",
    class: "transient",
    message: "Unknown error",
    detail: "Unknown error",
    causes: [],
    runId: null,
    sourceFile: null,
    sourceLine: null,
    modulePath: null,
    sourceLocation: null,
  };
}

export function extractErrorMessage(err: unknown): string {
  if (err && typeof err === "object") {
    const rec = err as Record<string, unknown>;
    const keys = Object.keys(rec);
    if (keys.length === 1 && typeof rec[keys[0]] === "string") {
      return `${keys[0]}: ${rec[keys[0]] as string}`;
    }
  }
  return parseAppError(err).message;
}

export function formatDiagnosticText(parsed: ParsedAppError): string {
  const lines = [
    `code: ${parsed.code}`,
    `class: ${parsed.class}`,
    `detail: ${parsed.detail}`,
  ];
  if (parsed.sourceLocation) {
    lines.push(`location: ${parsed.sourceLocation}`);
  }
  if (parsed.modulePath) {
    lines.push(`module: ${parsed.modulePath}`);
  }
  if (parsed.runId) {
    lines.push(`runId: ${parsed.runId}`);
  }
  if (parsed.causes.length > 0) {
    lines.push(`causes:\n  - ${parsed.causes.join("\n  - ")}`);
  }
  return lines.join("\n");
}

export function formatDiagnosticJson(parsed: ParsedAppError): string {
  return JSON.stringify(
    {
      code: parsed.code,
      class: parsed.class,
      detail: parsed.detail,
      sourceFile: parsed.sourceFile,
      sourceLine: parsed.sourceLine,
      modulePath: parsed.modulePath,
      sourceLocation: parsed.sourceLocation,
      runId: parsed.runId,
      causes: parsed.causes,
    },
    null,
    2,
  );
}

export function buildFeedbackPrefill(
  err: unknown,
  overrideRunId?: string | null,
  conversationId?: string | null,
): FeedbackErrorPrefill {
  const parsed = parseAppError(err);
  const runId = overrideRunId ?? parsed.runId;
  const normalized: ParsedAppError = { ...parsed, runId };
  const locSuffix = normalized.sourceLocation
    ? ` (${normalized.sourceLocation})`
    : "";
  return {
    title: `[${normalized.code}]${locSuffix}`,
    errorCode: normalized.code,
    sourceFile: normalized.sourceFile,
    sourceLine: normalized.sourceLine,
    modulePath: normalized.modulePath,
    runId,
    conversationId: conversationId ?? null,
    diagnosticJson: formatDiagnosticJson(normalized),
  };
}

/**
 * Detects when an error represents the user's own confirmation decline (`U-09`),
 * which should be shown as a neutral notice rather than a red error.
 * Strictly matches `GRD-001` (user rejection) — never sandbox/read-before-edit
 * security blocks (`GRD-030`..`GRD-040`).
 */
export function isUserApprovalDecline(err: unknown): boolean {
  const parsed = parseAppError(err);
  const code = parsed.code.toUpperCase();
  if (code === "GRD-001") return true;
  if (code.startsWith("GRD-")) return false;
  const lower = `${parsed.message} ${parsed.detail}`.toLowerCase();
  return (
    lower.includes("approval rejected") ||
    lower.includes("approvalrejected") ||
    lower.includes("rejected by user") ||
    (lower.includes("approval request") && lower.includes("rejected"))
  );
}

export function isAuthUnauthorizedError(
  parsed: Pick<ParsedAppError, "code" | "message" | "detail">,
  rawErr?: unknown,
): boolean {
  const code = parsed.code.toUpperCase();
  if (code === "SRV-401" || code === "SRV-403" || code === "AUTH-401") return true;
  if (
    rawErr &&
    typeof rawErr === "object" &&
    (rawErr as Record<string, unknown>).httpStatus === 401
  ) {
    return true;
  }
  const lower = `${parsed.message} ${parsed.detail}`.toLowerCase();
  return (
    /\b401\b/.test(lower) ||
    lower.includes("unauthorized") ||
    lower.includes("unauthenticated") ||
    lower.includes("invalid session") ||
    lower.includes("session expired") ||
    lower.includes("invalid access code")
  );
}

function sanitizePolicySummary(raw: string, fallback: string): string {
  const stripped = raw
    .replace(/\s*(?:at\s+|\[)(?:[A-Za-z0-9_.-]+[\\/])+[A-Za-z0-9_.-]+\.(?:rs|ts|tsx|mjs|js):\d+\]?/g, "")
    .trim();
  return stripped || fallback;
}

/**
 * Translates any backend/frontend error into the 7.1 three-part UI contract:
 * 1. Human-readable one-line summary keyed by error code (never raw English stack traces)
 * 2. Actionable next step
 * 3. Error code + copyable diagnostic text/JSON preserving exact source location
 */
export function describeAppError(
  err: unknown,
  t: TranslateFn,
  overrideRunId?: string | null,
): ThreePartErrorView {
  const parsed = parseAppError(err);
  const runId = overrideRunId ?? parsed.runId;
  const normalized: ParsedAppError = { ...parsed, runId };
  const code = normalized.code.toUpperCase();

  let summary: string;
  let nextStep: string;

  if (normalized.class === "bug") {
    summary = t("error.bug.summary");
    nextStep = t("error.bug.next");
  } else if (code === "STO-404") {
    summary = t("error.stoNotFound.summary");
    nextStep = t("error.stoNotFound.next");
  } else if (code.startsWith("STO-")) {
    summary = t("error.sto.summary");
    nextStep = t("error.sto.next");
  } else if (code.startsWith("NET-")) {
    summary = t("error.net.summary");
    nextStep = t("error.net.next");
  } else if (code.startsWith("BRW-")) {
    summary = t("error.brw.summary");
    nextStep = t("error.brw.next");
  } else if (code.startsWith("SSH-")) {
    summary = t("error.ssh.summary");
    nextStep = t("error.ssh.next");
  } else if (isUserApprovalDecline(err)) {
    summary = t("error.grd.summary");
    nextStep = t("error.grd.next");
  } else if (code.startsWith("GRD-")) {
    summary = sanitizePolicySummary(
      normalized.message,
      t("error.generic.summary"),
    );
    nextStep = t("error.grd.next");
  } else if (isAuthUnauthorizedError(normalized, err)) {
    summary = t("auth.sessionExpiredNote", {
      code: normalized.code || "SRV-401",
    });
    nextStep = t("auth.unlockSubtitle");
  } else if (code === "RUN-499") {
    summary = t("error.runCancel.summary");
    nextStep = t("error.runCancel.next");
  } else if (code === "RUN-508") {
    summary = t("error.runLoop.summary");
    nextStep = t("error.runLoop.next");
  } else if (code === "APP-400" || normalized.class === "user_fixable") {
    summary = t("error.input.summary");
    nextStep = t("error.input.next");
  } else {
    summary = t("error.generic.summary");
    nextStep = t("error.generic.next");
  }

  return {
    summary,
    nextStep,
    code: normalized.code,
    class: normalized.class,
    runId,
    sourceFile: normalized.sourceFile,
    sourceLine: normalized.sourceLine,
    modulePath: normalized.modulePath,
    sourceLocation: normalized.sourceLocation,
    diagnosticText: formatDiagnosticText(normalized),
    diagnosticJson: formatDiagnosticJson(normalized),
  };
}
