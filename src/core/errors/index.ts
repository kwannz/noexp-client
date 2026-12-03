import { accountErrorDisplay } from "./account";
import { gatewayRefusalDisplay } from "./gateway";
import type { AppErrorPayload, ErrorClass, FeedbackReport } from "@/core/bindings";
import type { TranslateFn } from "@/core/i18n";

const FRONTEND_UNEXPECTED_ERROR_CODE = "UI-001";

const BACKEND_CODE_RE = /\b([A-Z]{2,6}-\d{3,4})\b/;

export type ErrorToastAction = "open_settings";

export interface ParsedAppError {
  code: string;
  hasBackendCode: boolean;
  class: ErrorClass;
  message: string;
  rawMessage: string;
  detail: string;
  causes: string[];
  runId: string | null;
  sourceFile: string | null;
  sourceLine: number | null;
  modulePath: string | null;
  sourceLocation: string | null;
}

/**
 * Shows a toast (the app shell's `useShowToast`). An info toast takes its text; an error toast
 * takes the raw error and shows the three-part explanation `describeAppError` gives it in the
 * current language (FE-STATE-05).
 */
export interface ShowToast {
  (text: string, kind?: "info"): void;
  (err: unknown, kind: "error", meta?: { runId?: string | null }): void;
}

export interface ResolvedErrorDisplay {
  summary: string;
  nextStep: string;
  action?: ErrorToastAction;
}

export interface ThreePartErrorView {
  summary: string;
  /**
   * The backend's own reason when `summary` is the app's general copy for the error's code (for
   * example APP-400's "input is invalid" with the detail "Missing workspace parent"); null when
   * the summary already is the backend's message or the error carries no backend code.
   */
  detail: string | null;
  nextStep: string;
  code: string;
  class: ErrorClass;
  action?: ErrorToastAction;
  runId: string | null;
  sourceFile: string | null;
  sourceLine: number | null;
  modulePath: string | null;
  sourceLocation: string | null;
  diagnosticText: string;
  diagnosticJson: string;
}

/**
 * Offensive invariant (M4 / Card 1 Item 8): `UI-001` is strictly reserved for
 * frontend's own unexpected exceptions. An error carrying a backend error code
 * must never resolve to `UI-001`.
 */
export function assertUiCodeInvariant(
  hasBackendCode: boolean,
  resolvedCode: string,
): void {
  if (
    hasBackendCode &&
    resolvedCode.trim().toUpperCase() === FRONTEND_UNEXPECTED_ERROR_CODE
  ) {
    throw new Error(
      `[${FRONTEND_UNEXPECTED_ERROR_CODE}] Invariant violated: backend error code fell back to ${FRONTEND_UNEXPECTED_ERROR_CODE}`,
    );
  }
}

export type ReportContext = Pick<FeedbackReport, "errorCode" | "runId" | "conversationId">;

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

function normalizeSourceFile(file: unknown): string | null {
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

function formatSourceLocation(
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

function extractCodeFromText(text: string): string | null {
  const match = BACKEND_CODE_RE.exec(text);
  return match ? match[1] : null;
}

function resolveCodeFields(
  rec: Partial<AppErrorPayload> & Record<string, unknown>,
  rawMessage: string,
  detail: string,
): { code: string; hasBackendCode: boolean } {
  const nestedCode =
    rec.error &&
    typeof rec.error === "object" &&
    typeof (rec.error as Record<string, unknown>).code === "string"
      ? String((rec.error as Record<string, unknown>).code).trim()
      : "";
  const explicit =
    (typeof rec.code === "string" && rec.code.trim()) ||
    (typeof rec.errorCode === "string" && rec.errorCode.trim()) ||
    nestedCode ||
    "";
  if (explicit) {
    const isFrontendOnly =
      explicit.toUpperCase() === FRONTEND_UNEXPECTED_ERROR_CODE;
    return { code: explicit, hasBackendCode: !isFrontendOnly };
  }
  const embedded =
    extractCodeFromText(rawMessage) ?? extractCodeFromText(detail);
  if (embedded) {
    const isFrontendOnly =
      embedded.toUpperCase() === FRONTEND_UNEXPECTED_ERROR_CODE;
    return { code: embedded, hasBackendCode: !isFrontendOnly };
  }
  return { code: FRONTEND_UNEXPECTED_ERROR_CODE, hasBackendCode: false };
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
  const rawMessage: string =
    (typeof rec.message === "string" && rec.message.trim()) || detail || "";
  const message: string = rawMessage || "Unexpected error";
  const { code, hasBackendCode } = resolveCodeFields(rec, rawMessage, detail);
  assertUiCodeInvariant(hasBackendCode, code);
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
    hasBackendCode,
    class: errClass,
    message,
    rawMessage,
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
    const trimmed = err.trim();
    const text = trimmed || "Unknown error";
    if (text.startsWith("{") && text.endsWith("}")) {
      const decoded = tryParseJsonObject(text);
      if (decoded) {
        return parseRecordObject(decoded);
      }
    }
    const extractedCode = extractCodeFromText(text);
    const code = extractedCode ?? FRONTEND_UNEXPECTED_ERROR_CODE;
    const hasBackendCode =
      extractedCode !== null &&
      extractedCode.toUpperCase() !== FRONTEND_UNEXPECTED_ERROR_CODE;
    assertUiCodeInvariant(hasBackendCode, code);
    const loc = extractLocationFromText(text);
    return {
      code,
      hasBackendCode,
      class: "transient",
      message: text,
      rawMessage: trimmed,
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
    code: FRONTEND_UNEXPECTED_ERROR_CODE,
    hasBackendCode: false,
    class: "transient",
    message: "Unknown error",
    rawMessage: "",
    detail: "Unknown error",
    causes: [],
    runId: null,
    sourceFile: null,
    sourceLine: null,
    modulePath: null,
    sourceLocation: null,
  };
}

/**
 * FE-STATE-05: the one shape a failed command rejects with, on both shells. The desktop shell's
 * Tauri `invoke` rejects with the backend's plain serialized `AppErrorPayload`, the Web shell's
 * HTTP client reads the same payload from the response body; `callCommand` turns either (and any
 * transport failure) into this class, so stores keep it as is and the UI presents it through
 * `describeAppError`. Being an `Error`, it never stringifies to `[object Object]`.
 */
export class CommandError extends Error implements AppErrorPayload {
  readonly code: string;
  readonly class: ErrorClass;
  readonly detail: string;
  readonly causes: string[];
  readonly runId: string | null;
  readonly sourceFile: string | null;
  readonly sourceLine: number | null;
  readonly modulePath: string | null;
  /** The HTTP status of the Web shell's response; null on the desktop shell. */
  readonly httpStatus: number | null;

  constructor(payload: AppErrorPayload, httpStatus: number | null = null) {
    super(payload.message);
    this.name = "CommandError";
    this.code = payload.code;
    this.class = payload.class;
    this.detail = payload.detail;
    this.causes = payload.causes;
    this.runId = payload.runId ?? null;
    this.sourceFile = payload.sourceFile ?? null;
    this.sourceLine = payload.sourceLine ?? null;
    this.modulePath = payload.modulePath ?? null;
    this.httpStatus = httpStatus;
  }
}

/**
 * A failure the frontend explains itself, its message already in the current language (for
 * example "create a conversation first"). `describeAppError` shows the message as the summary
 * instead of the generic copy it gives an unexpected exception.
 */
export class LocalizedError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "LocalizedError";
  }
}

/** Converts whatever a command rejected with into a `CommandError`, keeping every field it carried. */
export function toCommandError(rejection: unknown): CommandError {
  if (rejection instanceof CommandError) return rejection;
  const parsed = parseAppError(rejection);
  return new CommandError({
    code: parsed.code,
    class: parsed.class,
    message: parsed.message,
    detail: parsed.detail,
    causes: parsed.causes,
    runId: parsed.runId,
    sourceFile: parsed.sourceFile,
    sourceLine: parsed.sourceLine,
    modulePath: parsed.modulePath,
  });
}

function formatDiagnosticText(parsed: ParsedAppError): string {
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

function formatDiagnosticJson(parsed: ParsedAppError): string {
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

function isAuthUnauthorizedError(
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
    lower.includes("session expired")
  );
}

function isGatewayCredentialError(
  parsed: Pick<ParsedAppError, "code" | "hasBackendCode" | "message" | "detail" | "causes">,
  rawErr?: unknown,
): boolean {
  const code = parsed.code.toUpperCase();
  if (code === "SRV-401" || code === "SRV-403" || code === "AUTH-401") {
    return false;
  }
  if (code === "NET-401" || code === "NET-403") {
    return true;
  }
  const rec =
    rawErr && typeof rawErr === "object"
      ? (rawErr as Record<string, unknown>)
      : null;
  const rawStatus =
    typeof rec?.status === "number"
      ? rec.status
      : typeof rec?.httpStatus === "number"
        ? rec.httpStatus
        : null;
  const combined = `${parsed.message} ${parsed.detail} ${parsed.causes.join(" ")}`.toLowerCase();
  const has401Or403 = /\b(?:http\s*)?(?:401|403)\b/.test(combined);
  const hasApiKeyRejected =
    /invalid[\s_-]?api[\s_-]?key|incorrect\s+api\s+key|invalid\s+x-api-key|authentication[_\s]?error|api\s*key.*(?:rejected|invalid|expired)|unauthorized|forbidden/.test(
      combined,
    );

  if (code.startsWith("NET-")) {
    if (rawStatus === 401 || rawStatus === 403) return true;
    return has401Or403 || hasApiKeyRejected;
  }
  if (parsed.hasBackendCode && (code.endsWith("-401") || code.endsWith("-403"))) {
    return true;
  }
  const isLocalShellHttp401 = rec?.httpStatus === 401 && !code.startsWith("NET-");
  if (!isLocalShellHttp401) {
    if (
      /gateway.*(?:401|403)|(?:401|403).*gateway|invalid[\s_-]?api[\s_-]?key|incorrect\s+api\s+key/.test(
        combined,
      )
    ) {
      return true;
    }
  }
  return false;
}

function sanitizePolicySummary(raw: string, fallback: string): string {
  const stripped = raw
    .replace(/\s*(?:at\s+|\[)(?:[A-Za-z0-9_.-]+[\\/])+[A-Za-z0-9_.-]+\.(?:rs|ts|tsx|mjs|js):\d+\]?/g, "")
    .trim();
  return stripped || fallback;
}

/**
 * Centralized M4 error display resolver (Card 1 Item 8).
 * Strict priority:
 *   1. i18n translation for the backend error code / classification (incl. 401/403 gateway credentials)
 *   2. Backend's non-empty `message` (sanitized of internal source file paths)
 *   3. Generic fallback copy ONLY when neither a translation nor a backend message exists
 */
export function resolveErrorDisplay(
  parsed: ParsedAppError,
  t: TranslateFn,
  rawErr?: unknown,
): ResolvedErrorDisplay {
  assertUiCodeInvariant(parsed.hasBackendCode, parsed.code);
  const code = parsed.code.toUpperCase();

  const accountCopy = accountErrorDisplay(code, t);
  if (accountCopy) return accountCopy;
  const refusalCopy = gatewayRefusalDisplay(code, t);
  if (refusalCopy) return refusalCopy;

  // Priority 1: explicit i18n translation for known error codes & classes
  if (isGatewayCredentialError(parsed, rawErr)) {
    return {
      summary: t("error.gatewayAuth.summary"),
      nextStep: t("error.gatewayAuth.next"),
      action: "open_settings",
    };
  }
  if (isAuthUnauthorizedError(parsed, rawErr)) {
    return {
      summary: t("auth.sessionExpiredNote", {
        code: parsed.code || "SRV-401",
      }),
      nextStep: t("auth.sessionRenewHint"),
    };
  }
  if (parsed.class === "bug") {
    return {
      summary: t("error.bug.summary"),
      nextStep: t("error.bug.next"),
    };
  }
  if (code === "STO-404") {
    return {
      summary: t("error.stoNotFound.summary"),
      nextStep: t("error.stoNotFound.next"),
    };
  }
  if (code === "WKS-032") {
    return {
      summary: t("error.fileConflict.summary"),
      nextStep: t("error.fileConflict.next"),
    };
  }
  if (code === "WKS-033") {
    return {
      summary: t("error.folderBinding.summary"),
      nextStep: t("error.folderBinding.next"),
    };
  }
  if (code === "WKS-060") {
    return {
      summary: t("error.runActive.summary"),
      nextStep: t("error.runActive.next"),
    };
  }
  if (code === "CTX-012") {
    return {
      summary: t("error.sideContext.summary"),
      nextStep: t("error.sideContext.next"),
    };
  }
  if (code === "NET-018") {
    return {
      summary: t("error.contextOverflow.summary"),
      nextStep: t("error.contextOverflow.next"),
    };
  }
  if (code === "CTX-019") {
    return {
      summary: t("error.contextOverflowRetry.summary"),
      nextStep: t("error.contextOverflowRetry.next"),
    };
  }
  if (code === "CTX-020") {
    return {
      summary: t("error.contextOverflowFailed.summary"),
      nextStep: t("error.contextOverflowFailed.next"),
    };
  }
  if (code === "NET-024") {
    return {
      summary: t("error.cacheKeyRejected.summary"),
      nextStep: t("error.cacheKeyRejected.next"),
    };
  }
  if (code === "CTX-022") {
    return {
      summary: t("error.runItemNotSaved.summary"),
      nextStep: t("error.runItemNotSaved.next"),
    };
  }
  if (code === "CTX-023") {
    return {
      summary: t("error.runItemsLeftOut.summary"),
      nextStep: t("error.runItemsLeftOut.next"),
    };
  }
  if (code === "CTX-025") {
    return {
      summary: t("error.compactionNotStopped.summary"),
      nextStep: t("error.compactionNotStopped.next"),
    };
  }
  if (code === "APP-016") {
    return {
      summary: t("error.deleteNotStopped.summary"),
      nextStep: t("error.deleteNotStopped.next"),
    };
  }
  if (code === "CTX-029") {
    return {
      summary: t("error.replyWhileCompacting.summary"),
      nextStep: t("error.replyWhileCompacting.next"),
    };
  }
  if (code === "CTX-026") {
    return {
      summary: t("error.nothingToCompact.summary"),
      nextStep: t("error.nothingToCompact.next"),
    };
  }
  if (code === "CTX-024") {
    return {
      summary: t("error.compactionSummaryRefused.summary"),
      nextStep: t("error.compactionSummaryRefused.next"),
    };
  }
  if (code === "CTX-021") {
    return {
      summary: t("error.contextSilentOverflow.summary"),
      nextStep: t("error.contextSilentOverflow.next"),
    };
  }
  if (code === "CTX-013") {
    return {
      summary: t("error.sideReference.summary"),
      nextStep: t("error.sideReference.next"),
    };
  }
  if (code.startsWith("STO-")) {
    return {
      summary: t("error.sto.summary"),
      nextStep: t("error.sto.next"),
    };
  }
  if (code.startsWith("NET-")) {
    return {
      summary: t("error.net.summary"),
      nextStep: t("error.net.next"),
    };
  }
  if (code === "BRW-051") {
    return { summary: t("error.browserOnboarding.summary"), nextStep: t("error.browserOnboarding.next") };
  }
  if (code === "BRW-052") {
    return { summary: t("error.browserRuntime.summary"), nextStep: t("error.browserRuntime.next") };
  }
  if (code.startsWith("BRW-")) {
    return {
      summary: t("error.brw.summary"),
      nextStep: t("error.brw.next"),
    };
  }
  if (code === "SSH-033") {
    return {
      summary: t("error.sshRemoteMayRun.summary"),
      nextStep: t("error.sshRemoteMayRun.next"),
    };
  }
  if (code === "UPD-012") {
    return {
      summary: t("error.updateStale.summary"),
      nextStep: t("error.updateStale.next"),
    };
  }
  if (code === "UPD-013") {
    return {
      summary: t("error.updateInstall.summary"),
      nextStep: t("error.updateInstall.next"),
    };
  }
  if (code.startsWith("UPD-")) {
    return {
      summary: t("error.update.summary"),
      nextStep: t("error.update.next"),
    };
  }
  if (code.startsWith("SPK-")) {
    return {
      summary: t("error.spk.summary"),
      nextStep: t("error.spk.next"),
    };
  }
  if (code.startsWith("STT-")) {
    return {
      summary: t("error.stt.summary"),
      nextStep: t("error.stt.next"),
    };
  }
  if (code.startsWith("VID-")) {
    return {
      summary: t("error.vid.summary"),
      nextStep: t("error.vid.next"),
    };
  }
  if (code.startsWith("SSH-")) {
    return {
      summary: t("error.ssh.summary"),
      nextStep: t("error.ssh.next"),
    };
  }
  if (isUserApprovalDecline(rawErr ?? parsed)) {
    return {
      summary: t("error.grd.summary"),
      nextStep: t("error.grd.next"),
    };
  }
  if (code === "RUN-499") {
    return {
      summary: t("error.runCancel.summary"),
      nextStep: t("error.runCancel.next"),
    };
  }
  if (code === "RUN-508") {
    return {
      summary: t("error.runLoop.summary"),
      nextStep: t("error.runLoop.next"),
    };
  }
  if (code === "CFG-002") {
    return {
      summary: t("error.apiKeyWhitespace.summary"),
      nextStep: t("error.apiKeyWhitespace.next"),
    };
  }
  if (code === "CFG-003") {
    return {
      summary: t("error.apiKeyTooLong.summary"),
      nextStep: t("error.apiKeyTooLong.next"),
    };
  }
  if (code === "MDL-001") {
    return {
      summary: t("error.modelUnsynced.summary"),
      nextStep: t("error.modelUnsynced.next"),
    };
  }
  if (code === "MDL-002") {
    return {
      summary: t("error.modelNotOffered.summary"),
      nextStep: t("error.modelNotOffered.next"),
    };
  }
  if (code === "APP-400") {
    return {
      summary: t("error.input.summary"),
      nextStep: t("error.input.next"),
    };
  }

  // Priority 2: backend's own non-empty message for backend-coded errors without a dedicated translation
  if (parsed.hasBackendCode) {
    const backendMessage = sanitizePolicySummary(parsed.rawMessage, "");
    if (backendMessage) {
      return {
        summary: backendMessage,
        nextStep: code.startsWith("GRD-")
          ? t("error.grd.next")
          : t("error.generic.next"),
      };
    }
  }

  // Priority 3: generic fallback copy (no translation & no backend message, or pure frontend UI-001 exception)
  return {
    summary: t("error.generic.summary"),
    nextStep: code.startsWith("GRD-")
      ? t("error.grd.next")
      : t("error.generic.next"),
  };
}

/**
 * Translates any backend/frontend error into the 7.1 three-part UI contract:
 * 1. Human-readable one-line summary resolved through `resolveErrorDisplay`
 * 2. Actionable next step (plus optional quick action such as `open_settings`)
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
  const resolved = err instanceof LocalizedError
    ? { summary: err.message, nextStep: t("error.generic.next"), action: undefined }
    : resolveErrorDisplay(normalized, t, err);
  const backendDetail = normalized.hasBackendCode ? sanitizePolicySummary(normalized.detail, "") : "";

  return {
    summary: resolved.summary,
    detail: backendDetail && backendDetail !== resolved.summary ? backendDetail : null,
    nextStep: resolved.nextStep,
    action: resolved.action,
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

/**
 * The inline text for a stored failure, or null when there is none, so stores keep the raw error
 * and views stay null-safe: the summary `describeAppError` gives it, followed by the backend's own
 * reason whenever the summary is only the app's general copy for the error's code.
 */
export function describeErrorSummary(err: unknown, t: TranslateFn): string | null {
  if (err === null || err === undefined) return null;
  const view = describeAppError(err, t);
  return view.detail ? t("error.withDetail", { summary: view.summary, detail: view.detail }) : view.summary;
}
