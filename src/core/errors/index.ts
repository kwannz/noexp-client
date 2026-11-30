import type { AppErrorPayload, ErrorClass } from "@/core/bindings";

export interface ParsedAppError {
  code: string;
  class: ErrorClass;
  message: string;
  detail: string;
  causes: string[];
  runId: string | null;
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
    return {
      code: "UI-001",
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
