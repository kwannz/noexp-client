/**
 * 职责：前端统一错误解析、三段式本地化解释（`describeAppError`）、`CommandError` 封装与声明式 `ERROR_MAP` 路由。
 * 边界与依赖：仅依赖 `@/core/bindings` 与 `@/core/i18n` 类型，不依赖传输层或任何 `features/`。
 * 核心不变量/约束：严守 `UI-001` 防御性不变量（后端错误码绝不退化为 `UI-001`）；用户可见摘要剥离内部源码路径，诊断文本完整保留 `sourceFile:sourceLine` 与 `modulePath`。
 */
import type { AppErrorPayload, ErrorClass, FeedbackReport } from "@/core/bindings";
import type { TranslateFn, TranslationKey } from "@/core/i18n";

const FRONTEND_UNEXPECTED_ERROR_CODE = "UI-001";
const BACKEND_CODE_RE = /\b([A-Z]{2,6}-\d{3,4})\b/;
const SOURCE_LOC_RE = /(?:at\s+|\[)((?:[A-Za-z0-9_.-]+[\\/])+[A-Za-z0-9_.-]+\.(?:rs|ts|tsx|mjs|js)):(\d+)\]?/;
const STRIP_SOURCE_LOC_RE =
  /\s*(?:at\s+|\[)(?:[A-Za-z0-9_.-]+[\\/])+[A-Za-z0-9_.-]+\.(?:rs|ts|tsx|mjs|js):\d+\]?/g;

export type ErrorToastAction = "open_settings";
export type ReportContext = Pick<FeedbackReport, "errorCode" | "runId" | "conversationId">;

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

export interface FeedbackPrefill extends FeedbackErrorPrefill {
  description?: string;
}

type ErrorMapEntry = readonly [summary: TranslationKey, next: TranslationKey, action?: ErrorToastAction];

const PRIORITY_ERROR_MAP: Readonly<Record<string, ErrorMapEntry>> = {
  "ACC-001": ["account.error.ACC-001.summary", "account.errorNext.login"],
  "ACC-002": ["account.error.ACC-002.summary", "account.errorNext.limit"],
  "ACC-003": ["account.error.ACC-003.summary", "account.errorNext.login"],
  "ACC-004": ["account.error.ACC-004.summary", "account.errorNext.config"],
  "ACC-005": ["account.error.ACC-005.summary", "account.errorNext.retry"],
  "ACC-006": ["account.error.ACC-006.summary", "account.errorNext.login"],
  "ACC-007": ["account.error.ACC-007.summary", "account.errorNext.login"],
  "ACC-008": ["account.error.ACC-008.summary", "account.errorNext.retry"],
  "ACC-009": ["account.error.ACC-009.summary", "account.errorNext.retry"],
  "ACC-010": ["account.error.ACC-010.summary", "account.errorNext.signOut"],
  "ACC-011": ["account.error.ACC-011.summary", "account.errorNext.checkSignIn"],
  "ACC-020": ["account.error.ACC-020.summary", "account.errorNext.admin"],
  "ACC-021": ["account.error.ACC-021.summary", "account.errorNext.admin"],
  "ACC-022": ["account.error.ACC-022.summary", "account.errorNext.retry"],
  "ACC-023": ["account.error.ACC-023.summary", "account.errorNext.admin"],
  "ACC-024": ["account.error.ACC-024.summary", "account.errorNext.keys"],
  "ACC-025": ["account.error.ACC-025.summary", "account.errorNext.device"],
  "ACC-026": ["account.error.ACC-026.summary", "account.errorNext.retry"],
  "ACC-027": ["account.error.ACC-027.summary", "account.errorNext.retry"],
  "ACC-028": ["account.error.ACC-028.summary", "account.errorNext.retry"],
  "ACC-030": ["account.error.ACC-030.summary", "account.errorNext.config"],
  "ACC-031": ["account.error.ACC-031.summary", "account.errorNext.device"],
  "ACC-032": ["account.error.ACC-032.summary", "account.errorNext.admin"],
  "ACC-033": ["account.error.ACC-033.summary", "account.errorNext.keys"],
  "ACC-034": ["account.error.ACC-034.summary", "account.errorNext.retry"],
  "ACC-035": ["account.error.ACC-035.summary", "account.errorNext.retry"],
  "ACC-037": ["account.error.ACC-037.summary", "account.errorNext.storage"],
  "ACC-039": ["account.error.ACC-039.summary", "account.errorNext.revoke"],
  "ACC-040": ["account.error.ACC-040.summary", "account.errorNext.lan"],
  "ACC-116": ["account.error.ACC-116.summary", "account.error.ACC-116.next"],
  "ACC-117": ["account.error.ACC-117.summary", "account.errorNext.config"],
  "NET-015": ["error.gatewayFallback.summary", "error.gatewayFallback.next"],
  "NET-050": ["error.gatewayKeyMissing.summary", "error.gatewayKeyMissing.next", "open_settings"],
  "NET-051": ["error.gatewayKeyInvalid.summary", "error.gatewayKeyInvalid.next", "open_settings"],
  "NET-052": ["error.gatewayKeyDisabled.summary", "error.gatewayKeyDisabled.next", "open_settings"],
  "NET-053": ["error.gatewayKeyExpired.summary", "error.gatewayKeyExpired.next", "open_settings"],
  "NET-054": ["error.gatewayAccountInactive.summary", "error.gatewayAccountInactive.next"],
  "NET-055": ["error.gatewayBalance.summary", "error.gatewayBalance.next", "open_settings"],
  "NET-056": ["error.gatewayGroup.summary", "error.gatewayGroup.next", "open_settings"],
  "NET-057": ["error.gatewayIpDenied.summary", "error.gatewayIpDenied.next", "open_settings"],
  "NET-058": ["error.gatewayBilling.summary", "error.gatewayBilling.next", "open_settings"],
  "NET-059": ["error.gatewayKeyQuota.summary", "error.gatewayKeyQuota.next", "open_settings"],
  "NET-060": ["error.gatewayRateLimit.summary", "error.gatewayRateLimit.next"],
  "NET-061": ["error.gatewayModel.summary", "error.gatewayModel.next"],
  "NET-062": ["error.gatewayUsageWindow.summary", "error.gatewayUsageWindow.next", "open_settings"],
};

const ERROR_MAP: Readonly<Record<string, ErrorMapEntry>> = {
  "APP-400": ["error.input.summary", "error.input.next"],
  "BRW-051": ["error.browserOnboarding.summary", "error.browserOnboarding.next"],
  "BRW-052": ["error.browserRuntime.summary", "error.browserRuntime.next"],
  "CFG-002": ["error.apiKeyWhitespace.summary", "error.apiKeyWhitespace.next"],
  "CFG-003": ["error.apiKeyTooLong.summary", "error.apiKeyTooLong.next"],
  "CTX-012": ["error.sideContext.summary", "error.sideContext.next"],
  "CTX-013": ["error.sideReference.summary", "error.sideReference.next"],
  "CTX-019": ["error.contextOverflowRetry.summary", "error.contextOverflowRetry.next"],
  "CTX-020": ["error.contextOverflowFailed.summary", "error.contextOverflowFailed.next"],
  "CTX-021": ["error.contextSilentOverflow.summary", "error.contextSilentOverflow.next"],
  "CTX-022": ["error.runItemNotSaved.summary", "error.runItemNotSaved.next"],
  "CTX-023": ["error.runItemsLeftOut.summary", "error.runItemsLeftOut.next"],
  "CTX-024": ["error.compactionSummaryRefused.summary", "error.compactionSummaryRefused.next"],
  "CTX-025": ["error.compactionNotStopped.summary", "error.compactionNotStopped.next"],
  "CTX-026": ["error.nothingToCompact.summary", "error.nothingToCompact.next"],
  "CTX-029": ["error.replyWhileCompacting.summary", "error.replyWhileCompacting.next"],
  "MDL-001": ["error.modelUnsynced.summary", "error.modelUnsynced.next"],
  "MDL-002": ["error.modelNotOffered.summary", "error.modelNotOffered.next"],
  "NET-018": ["error.contextOverflow.summary", "error.contextOverflow.next"],
  "NET-024": ["error.cacheKeyRejected.summary", "error.cacheKeyRejected.next"],
  "RUN-499": ["error.runCancel.summary", "error.runCancel.next"],
  "RUN-508": ["error.runLoop.summary", "error.runLoop.next"],
  "SSH-033": ["error.sshRemoteMayRun.summary", "error.sshRemoteMayRun.next"],
  "STO-404": ["error.stoNotFound.summary", "error.stoNotFound.next"],
  "UPD-012": ["error.updateStale.summary", "error.updateStale.next"],
  "UPD-013": ["error.updateInstall.summary", "error.updateInstall.next"],
  "WFL-013": ["wf.draftConflict", "wf.loadLatest"],
  "WKS-032": ["error.fileConflict.summary", "error.fileConflict.next"],
  "WKS-033": ["error.folderBinding.summary", "error.folderBinding.next"],
  "WKS-060": ["error.runActive.summary", "error.runActive.next"],
};

const PREFIX_ERROR_MAP: ReadonlyArray<readonly [prefix: string, entry: ErrorMapEntry]> = [
  ["STO-", ["error.sto.summary", "error.sto.next"]],
  ["NET-", ["error.net.summary", "error.net.next"]],
  ["BRW-", ["error.brw.summary", "error.brw.next"]],
  ["UPD-", ["error.update.summary", "error.update.next"]],
  ["SPK-", ["error.spk.summary", "error.spk.next"]],
  ["STT-", ["error.stt.summary", "error.stt.next"]],
  ["VID-", ["error.vid.summary", "error.vid.next"]],
  ["SSH-", ["error.ssh.summary", "error.ssh.next"]],
];

function isRecord(val: unknown): val is Record<string, unknown> {
  return typeof val === "object" && val !== null;
}

function isErrorClass(val: unknown): val is ErrorClass {
  return val === "user_fixable" || val === "transient" || val === "bug";
}

function trimStr(val: unknown): string {
  return typeof val === "string" ? val.trim() : "";
}

function normalizeSourceFile(file: unknown): string | null {
  const trimmed = trimStr(file).replace(/\\/g, "/");
  return trimmed || null;
}

function normalizeSourceLine(line: unknown): number | null {
  if (typeof line === "number" && Number.isInteger(line) && line > 0) return line;
  const s = trimStr(line);
  if (/^\d+$/.test(s)) {
    const parsed = Number.parseInt(s, 10);
    return parsed > 0 ? parsed : null;
  }
  return null;
}

function formatSourceLocation(sourceFile: string | null, sourceLine: number | null): string | null {
  return sourceFile ? (sourceLine ? `${sourceFile}:${sourceLine}` : sourceFile) : null;
}

function extractLocationFromText(text: string): { sourceFile: string | null; sourceLine: number | null } {
  const m = SOURCE_LOC_RE.exec(text);
  return m
    ? { sourceFile: normalizeSourceFile(m[1]), sourceLine: normalizeSourceLine(m[2]) }
    : { sourceFile: null, sourceLine: null };
}

function extractCodeFromText(text: string): string | null {
  return BACKEND_CODE_RE.exec(text)?.[1] ?? null;
}

export function assertUiCodeInvariant(hasBackendCode: boolean, resolvedCode: string): void {
  if (hasBackendCode && resolvedCode.trim().toUpperCase() === FRONTEND_UNEXPECTED_ERROR_CODE) {
    throw new Error(
      `[${FRONTEND_UNEXPECTED_ERROR_CODE}] Invariant violated: backend error code fell back to ${FRONTEND_UNEXPECTED_ERROR_CODE}`,
    );
  }
}

function parseRecordObject(rec: Record<string, unknown>): ParsedAppError {
  const nested = isRecord(rec.error) ? rec.error : null;
  const detail = trimStr(rec.detail) || trimStr(rec.message) || trimStr(rec.error) || trimStr(nested?.message);
  const rawMessage = trimStr(rec.message) || detail;
  const message = rawMessage || "Unexpected error";

  const explicit = trimStr(rec.code) || trimStr(rec.errorCode) || trimStr(nested?.code);
  const candidateCode = explicit || extractCodeFromText(rawMessage) || extractCodeFromText(detail);
  const code = candidateCode || FRONTEND_UNEXPECTED_ERROR_CODE;
  const hasBackendCode = Boolean(candidateCode && candidateCode.toUpperCase() !== FRONTEND_UNEXPECTED_ERROR_CODE);
  assertUiCodeInvariant(hasBackendCode, code);

  const causes = Array.isArray(rec.causes) ? rec.causes.filter((c): c is string => typeof c === "string") : [];
  let sourceFile = normalizeSourceFile(rec.sourceFile ?? rec.source_file);
  let sourceLine = normalizeSourceLine(rec.sourceLine ?? rec.source_line);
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
    class: isErrorClass(rec.class) ? rec.class : "transient",
    message,
    rawMessage,
    detail: detail || message,
    causes,
    runId: trimStr(rec.runId) || null,
    sourceFile,
    sourceLine,
    modulePath: trimStr(rec.modulePath) || trimStr(rec.module_path) || null,
    sourceLocation: formatSourceLocation(sourceFile, sourceLine),
  };
}

function tryParseJsonRecord(text: string): Record<string, unknown> | null {
  try {
    const decoded: unknown = JSON.parse(text);
    return isRecord(decoded) ? decoded : null;
  } catch (err) {
    return err ? null : null;
  }
}

export function parseAppError(err: unknown): ParsedAppError {
  if (typeof err === "string") {
    const trimmed = err.trim();
    const text = trimmed || "Unknown error";
    if (text.startsWith("{") && text.endsWith("}")) {
      const decoded = tryParseJsonRecord(text);
      if (decoded) return parseRecordObject(decoded);
    }
    const extractedCode = extractCodeFromText(text);
    const code = extractedCode ?? FRONTEND_UNEXPECTED_ERROR_CODE;
    const hasBackendCode = extractedCode !== null && extractedCode.toUpperCase() !== FRONTEND_UNEXPECTED_ERROR_CODE;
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
  if (isRecord(err)) {
    const extra: Record<string, unknown> = { ...err };
    if (err instanceof Error && !extra.message) extra.message = err.message;
    return isRecord(err.payload) ? parseRecordObject({ ...extra, ...err.payload }) : parseRecordObject(extra);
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

export class CommandError extends Error implements AppErrorPayload {
  readonly code: string;
  readonly class: ErrorClass;
  readonly detail: string;
  readonly causes: string[];
  readonly runId: string | null;
  readonly sourceFile: string | null;
  readonly sourceLine: number | null;
  readonly modulePath: string | null;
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

export class LocalizedError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "LocalizedError";
  }
}

export function toCommandError(rejection: unknown): CommandError {
  if (rejection instanceof CommandError) return rejection;
  const p = parseAppError(rejection);
  return new CommandError({
    code: p.code,
    class: p.class,
    message: p.message,
    detail: p.detail,
    causes: p.causes,
    runId: p.runId,
    sourceFile: p.sourceFile,
    sourceLine: p.sourceLine,
    modulePath: p.modulePath,
  });
}

function formatDiagnosticText(p: ParsedAppError): string {
  const lines = [`code: ${p.code}`, `class: ${p.class}`, `detail: ${p.detail}`];
  if (p.sourceLocation) lines.push(`location: ${p.sourceLocation}`);
  if (p.modulePath) lines.push(`module: ${p.modulePath}`);
  if (p.runId) lines.push(`runId: ${p.runId}`);
  if (p.causes.length > 0) lines.push(`causes:\n  - ${p.causes.join("\n  - ")}`);
  return lines.join("\n");
}

function formatDiagnosticJson(p: ParsedAppError): string {
  return JSON.stringify(
    {
      code: p.code,
      class: p.class,
      detail: p.detail,
      sourceFile: p.sourceFile,
      sourceLine: p.sourceLine,
      modulePath: p.modulePath,
      sourceLocation: p.sourceLocation,
      runId: p.runId,
      causes: p.causes,
    },
    null,
    2,
  );
}

function threePartErrorView(value: unknown): ThreePartErrorView | null {
  if (!isRecord(value) || typeof value.code !== "string"
    || typeof value.summary !== "string" || typeof value.nextStep !== "string") return null;
  const sourceFile = normalizeSourceFile(value.sourceFile);
  const sourceLine = normalizeSourceLine(value.sourceLine);
  return {
    summary: value.summary,
    detail: typeof value.detail === "string" ? value.detail : null,
    nextStep: value.nextStep,
    code: value.code,
    class: isErrorClass(value.class) ? value.class : "transient",
    action: value.action === "open_settings" ? "open_settings" : undefined,
    runId: trimStr(value.runId) || null,
    sourceFile,
    sourceLine,
    modulePath: trimStr(value.modulePath) || null,
    sourceLocation: typeof value.sourceLocation === "string" && value.sourceLocation.trim()
      ? value.sourceLocation
      : formatSourceLocation(sourceFile, sourceLine),
    diagnosticText: typeof value.diagnosticText === "string" ? value.diagnosticText : "",
    diagnosticJson: typeof value.diagnosticJson === "string" ? value.diagnosticJson : "",
  };
}

function uniqueDescriptionLines(lines: Array<string | null | undefined>): string {
  const seen = new Set<string>();
  const result: string[] = [];
  for (const line of lines) {
    const clean = line?.trim();
    if (!clean || seen.has(clean)) continue;
    seen.add(clean);
    result.push(clean);
  }
  return result.join("\n");
}

export function buildFeedbackPrefill(
  err: unknown,
  overrideRunId?: string | null,
  conversationId?: string | null,
): FeedbackPrefill {
  const view = threePartErrorView(err);
  if (view) {
    const runId = overrideRunId ?? view.runId;
    const code = view.code.trim() || FRONTEND_UNEXPECTED_ERROR_CODE;
    const description = uniqueDescriptionLines([view.summary, view.detail, view.nextStep]);
    const normalized: ParsedAppError = {
      code,
      hasBackendCode: code !== FRONTEND_UNEXPECTED_ERROR_CODE,
      class: view.class,
      message: view.summary.trim() || view.detail?.trim() || "Unexpected error",
      rawMessage: view.summary,
      detail: view.detail?.trim() || view.summary.trim() || view.nextStep.trim(),
      causes: [],
      runId,
      sourceFile: view.sourceFile,
      sourceLine: view.sourceLine,
      modulePath: view.modulePath,
      sourceLocation: view.sourceLocation,
    };
    const locSuffix = normalized.sourceLocation ? ` (${normalized.sourceLocation})` : "";
    return {
      title: `[${normalized.code}]${locSuffix}`,
      description: description || normalized.message,
      errorCode: normalized.code,
      sourceFile: normalized.sourceFile,
      sourceLine: normalized.sourceLine,
      modulePath: normalized.modulePath,
      runId,
      conversationId: conversationId ?? null,
      diagnosticJson: view.diagnosticJson.trim() || formatDiagnosticJson(normalized),
    };
  }
  const parsed = parseAppError(err);
  const runId = overrideRunId ?? parsed.runId;
  const normalized: ParsedAppError = { ...parsed, runId };
  const locSuffix = normalized.sourceLocation ? ` (${normalized.sourceLocation})` : "";
  return {
    title: `[${normalized.code}]${locSuffix}`,
    description: uniqueDescriptionLines([normalized.message, normalized.detail]),
    errorCode: normalized.code,
    sourceFile: normalized.sourceFile,
    sourceLine: normalized.sourceLine,
    modulePath: normalized.modulePath,
    runId,
    conversationId: conversationId ?? null,
    diagnosticJson: formatDiagnosticJson(normalized),
  };
}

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
  if (isRecord(rawErr) && rawErr.httpStatus === 401) return true;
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
  if (code === "SRV-401" || code === "SRV-403" || code === "AUTH-401") return false;
  if (code === "NET-401" || code === "NET-403") return true;
  const rec = isRecord(rawErr) ? rawErr : null;
  const rawStatus =
    typeof rec?.status === "number" ? rec.status : typeof rec?.httpStatus === "number" ? rec.httpStatus : null;
  const combined = `${parsed.message} ${parsed.detail} ${parsed.causes.join(" ")}`.toLowerCase();
  const has401Or403 = /\b(?:http\s*)?(?:401|403)\b/.test(combined);
  const hasApiKeyRejected =
    /invalid[\s_-]?api[\s_-]?key|incorrect\s+api\s+key|invalid\s+x-api-key|authentication[_\s]?error|api\s*key.*(?:rejected|invalid|expired)|unauthorized|forbidden/.test(
      combined,
    );
  if (code.startsWith("NET-")) return rawStatus === 401 || rawStatus === 403 || has401Or403 || hasApiKeyRejected;
  if (parsed.hasBackendCode && (code.endsWith("-401") || code.endsWith("-403"))) return true;
  const isLocalShellHttp401 = rec?.httpStatus === 401 && !code.startsWith("NET-");
  return (
    !isLocalShellHttp401 &&
    /gateway.*(?:401|403)|(?:401|403).*gateway|invalid[\s_-]?api[\s_-]?key|incorrect\s+api\s+key/.test(combined)
  );
}

function renderEntry(entry: ErrorMapEntry, t: TranslateFn): ResolvedErrorDisplay {
  const [summaryKey, nextKey, action] = entry;
  return action
    ? { summary: t(summaryKey), nextStep: t(nextKey), action }
    : { summary: t(summaryKey), nextStep: t(nextKey) };
}

export function resolveErrorDisplay(
  parsed: ParsedAppError,
  t: TranslateFn,
  rawErr?: unknown,
): ResolvedErrorDisplay {
  assertUiCodeInvariant(parsed.hasBackendCode, parsed.code);
  const code = parsed.code.toUpperCase();

  const priority = PRIORITY_ERROR_MAP[code];
  if (priority) return renderEntry(priority, t);
  if (isGatewayCredentialError(parsed, rawErr)) {
    return { summary: t("error.gatewayAuth.summary"), nextStep: t("error.gatewayAuth.next"), action: "open_settings" };
  }
  if (isAuthUnauthorizedError(parsed, rawErr)) {
    return { summary: t("auth.sessionExpiredNote", { code: parsed.code || "SRV-401" }), nextStep: t("auth.sessionRenewHint") };
  }
  if (parsed.class === "bug") return { summary: t("error.bug.summary"), nextStep: t("error.bug.next") };

  const exact = ERROR_MAP[code];
  if (exact) return renderEntry(exact, t);

  for (const [prefix, entry] of PREFIX_ERROR_MAP) {
    if (code.startsWith(prefix)) return renderEntry(entry, t);
  }

  if (isUserApprovalDecline(rawErr ?? parsed)) {
    return { summary: t("error.grd.summary"), nextStep: t("error.grd.next") };
  }

  const fallbackNext = code.startsWith("GRD-") ? t("error.grd.next") : t("error.generic.next");
  if (parsed.hasBackendCode) {
    const backendMessage = parsed.rawMessage.replace(STRIP_SOURCE_LOC_RE, "").trim();
    if (backendMessage) return { summary: backendMessage, nextStep: fallbackNext };
  }
  return { summary: t("error.generic.summary"), nextStep: fallbackNext };
}

export function describeAppError(
  err: unknown,
  t: TranslateFn,
  overrideRunId?: string | null,
): ThreePartErrorView {
  const parsed = parseAppError(err);
  const runId = overrideRunId ?? parsed.runId;
  const normalized: ParsedAppError = { ...parsed, runId };
  const resolved =
    err instanceof LocalizedError
      ? { summary: err.message, nextStep: t("error.generic.next"), action: undefined }
      : resolveErrorDisplay(normalized, t, err);
  const backendDetail = normalized.hasBackendCode
    ? normalized.detail.replace(STRIP_SOURCE_LOC_RE, "").trim()
    : "";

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

export function describeErrorSummary(err: unknown, t: TranslateFn): string | null {
  if (err === null || err === undefined) return null;
  const view = describeAppError(err, t);
  return view.detail ? t("error.withDetail", { summary: view.summary, detail: view.detail }) : view.summary;
}
