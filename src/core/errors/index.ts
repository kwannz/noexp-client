import type { AppErrorPayload, ErrorClass } from "@/core/bindings";
import type { TranslateFn } from "@/core/i18n";

export interface ParsedAppError {
  code: string;
  class: ErrorClass;
  message: string;
  detail: string;
  causes: string[];
  runId: string | null;
}

export interface ThreePartErrorView {
  summary: string;
  nextStep: string;
  code: string;
  class: ErrorClass;
  runId: string | null;
  diagnosticText: string;
}

function isErrorClass(val: unknown): val is ErrorClass {
  return val === "user_fixable" || val === "transient" || val === "bug";
}

/**
 * Parses an unknown thrown error (IPC AppErrorPayload, Error, or string)
 * into a structured 7.1 error object.
 */
export function parseAppError(err: unknown): ParsedAppError {
  if (typeof err === "string") {
    const text = err.trim() || "Unknown error";
    const codeMatch = /\b((?:STO|NET|BRW|SSH|PLG|RUN|PRM|MEM|GRD|TOL|APP|SRV|IPC|CTX|UI)-\d{3})\b/.exec(
      text,
    );
    return {
      code: codeMatch?.[1] ?? "UI-001",
      class: "transient",
      message: text,
      detail: text,
      causes: [],
      runId: null,
    };
  }

  if (err && typeof err === "object") {
    const rec = err as Partial<AppErrorPayload> & Record<string, unknown>;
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
        : "UI-001";
    const errClass: ErrorClass = isErrorClass(rec.class)
      ? rec.class
      : "transient";
    const causes = Array.isArray(rec.causes)
      ? rec.causes.filter((c): c is string => typeof c === "string")
      : [];
    const runId =
      typeof rec.runId === "string" && rec.runId.trim()
        ? rec.runId.trim()
        : null;

    return {
      code,
      class: errClass,
      message,
      detail: detail || message,
      causes,
      runId,
    };
  }

  return {
    code: "UI-001",
    class: "transient",
    message: "Unknown error",
    detail: "Unknown error",
    causes: [],
    runId: null,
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
  if (parsed.runId) {
    lines.push(`runId: ${parsed.runId}`);
  }
  if (parsed.causes.length > 0) {
    lines.push(`causes:\n  - ${parsed.causes.join("\n  - ")}`);
  }
  return lines.join("\n");
}

/**
 * Detects when an error represents the user's own confirmation decline (`U-09`),
 * which should be shown as a neutral notice rather than a red error.
 */
export function isUserApprovalDecline(err: unknown): boolean {
  const parsed = parseAppError(err);
  if (parsed.code.startsWith("GRD-")) return true;
  const lower = `${parsed.message} ${parsed.detail}`.toLowerCase();
  return (
    lower.includes("approval rejected") ||
    lower.includes("approvalrejected") ||
    lower.includes("rejected by user") ||
    (lower.includes("approval request") && lower.includes("rejected"))
  );
}

/**
 * Translates any backend/frontend error into the 7.1 three-part UI contract:
 * 1. Human-readable one-line summary keyed by error code (never raw English stack traces)
 * 2. Actionable next step
 * 3. Error code + copyable diagnostic text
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
  } else if (code.startsWith("GRD-") || isUserApprovalDecline(err)) {
    summary = t("error.grd.summary");
    nextStep = t("error.grd.next");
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
    diagnosticText: formatDiagnosticText(normalized),
  };
}
