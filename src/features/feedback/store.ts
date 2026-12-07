/**
 * 职责：本地问题反馈草稿、脱敏诊断预览、账号邮箱同步、一键合并上报与收件箱状态库。
 * 边界与依赖：依赖 `zustand`、`@/core/transport` 与 `@/core/log`，不持有抽屉开关状态。
 * 核心不变量/约束：诊断预览永不包含对话正文或密钥；账号同步不覆盖用户手填邮箱；一键上报不重置草稿。
 */
import { create } from "zustand";
import type { DiagnoseReport, FeedbackReport, FeedbackStatus } from "@/core/bindings";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";

export interface FeedbackErrorPrefill {
  title?: string;
  description?: string;
  errorCode?: string | null;
  sourceFile?: string | null;
  sourceLine?: number | null;
  modulePath?: string | null;
  runId?: string | null;
  conversationId?: string | null;
  tags?: string[];
}

export interface QuickReportInput extends FeedbackErrorPrefill {
  summary?: string | null;
  nextStep?: string | null;
  diagnosticText?: string | null;
  contactEmail?: string | null;
  fallbackTitle?: string;
}

export interface FeedbackDraft {
  title: string;
  description: string;
  errorCode: string | null;
  sourceFile: string | null;
  sourceLine: number | null;
  modulePath: string | null;
  runId: string | null;
  conversationId: string | null;
  tags: string[];
  contactEmail: string;
  uploadToGateway: boolean;
}

export const createEmptyFeedbackDraft = (conversationId: string | null = null): FeedbackDraft => ({
  title: "", description: "", errorCode: null, sourceFile: null, sourceLine: null,
  modulePath: null, runId: null, conversationId, tags: [], contactEmail: "", uploadToGateway: true,
});

export function formatIssueFixBundle(rep: FeedbackReport): string {
  const loc = formatErrorSourceLocation(rep.sourceFile, rep.sourceLine) ?? "(none)";
  return [
    `### ${rep.title}`,
    "",
    `- **Report ID**: \`${rep.id}\`${rep.remoteTicketId ? ` (Support Ticket \`#${rep.remoteTicketId}\`)` : ""}`,
    `- **App Version / Platform**: \`v${rep.appVersion}\` · \`${rep.platform}\``,
    `- **Error Code**: \`${rep.errorCode ?? "N/A"}\``,
    `- **Source Location**: \`${loc}\``,
    `- **Module / Run ID**: \`${rep.modulePath ?? "N/A"}\` / \`${rep.runId ?? "N/A"}\``,
    "",
    "#### Description",
    rep.description || "(none)",
    "",
    "#### Redacted Diagnostics (`noexp.feedback.diagnostics.v1`)",
    "```json",
    rep.diagnosticsJson,
    "```",
  ].join("\n");
}

export function formatErrorSourceLocation(sourceFile?: string | null, sourceLine?: number | null): string | null {
  const clean = sourceFile?.trim();
  if (!clean) return null;
  return typeof sourceLine === "number" && sourceLine > 0 ? `${clean}:${sourceLine}` : clean;
}

export const buildRedactedDiagnosticPreview = (draft: FeedbackDraft): string => JSON.stringify({
  errorCode: draft.errorCode,
  sourceLocation: formatErrorSourceLocation(draft.sourceFile, draft.sourceLine),
  modulePath: draft.modulePath,
  runId: draft.runId,
  tags: draft.tags,
  privacy: { includesMessageBodies: false, includesSecrets: false, includesRedactedTraceSummary: Boolean(draft.runId) },
}, null, 2);

export function normalizeFeedbackTag(raw: string): string | null {
  const cleaned = raw.trim().toLowerCase().replace(/\s+/g, "-").replace(/[^a-z0-9_\u4e00-\u9fff-]/g, "");
  return cleaned.length > 0 ? cleaned.slice(0, 32) : null;
}

const QUICK_REPORT_TIMEOUT_MS = 4000;
const MAX_QUICK_DESCRIPTION_CHARS = 420;
const CONTACT_EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const quickReportInFlight = new Map<string, Promise<FeedbackReport | null>>();

function normalizeAccountEmail(email: string | null): string | null {
  const trimmed = email?.trim();
  return trimmed ? trimmed : null;
}

function validContactEmail(email: string | null): string | null {
  const trimmed = email?.trim();
  return trimmed && CONTACT_EMAIL_RE.test(trimmed) ? trimmed : null;
}

function boundText(text: string, maxChars: number): string {
  const chars = Array.from(text);
  if (chars.length <= maxChars) return text;
  return `${chars.slice(0, maxChars - 1).join("")}…`;
}

function uniqueParts(parts: Array<string | null | undefined>): string[] {
  const seen = new Set<string>();
  const result: string[] = [];
  for (const part of parts) {
    const clean = part?.trim();
    if (!clean || seen.has(clean)) continue;
    seen.add(clean);
    result.push(clean);
  }
  return result;
}

function summarizeDiagnose(report: DiagnoseReport): string {
  const details = report.items
    .map((item) => `${item.subsystem}=${item.status}${item.errorCode ? `[${item.errorCode}]` : ""}`)
    .join(", ");
  return `Self-check: ${report.overall}${details ? ` (${details})` : ""}`;
}

async function diagnoseForQuickReport(): Promise<DiagnoseReport | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    const report = await Promise.race([
      ipc.runDiagnose(),
      new Promise<null>((resolve) => {
        timer = setTimeout(() => resolve(null), QUICK_REPORT_TIMEOUT_MS);
      }),
    ]);
    if (!report) logWarn("feedback", "quick_report_diagnose_failed", new Error("Diagnose timed out"));
    return report;
  } catch (err) {
    logWarn("feedback", "quick_report_diagnose_failed", err);
    return null;
  } finally {
    if (timer !== undefined) clearTimeout(timer);
  }
}

interface FeedbackStoreState {
  activeTab: "compose" | "inbox";
  draft: FeedbackDraft;
  syncedAccountEmail: string | null;
  contactEmailEditedByUser: boolean;
  submitting: boolean;
  submitError: unknown;
  lastSubmittedReport: FeedbackReport | null;
  reports: FeedbackReport[];
  loadingReports: boolean;
  listError: unknown;
  statusFilter: "all" | FeedbackStatus;
  tagFilter: string;
  updatingId: string | null;
  retryingId: string | null;
  deletingId: string | null;
  prepareBlank: (conversationId?: string | null) => Promise<void>;
  prepareFromError: (prefill: FeedbackErrorPrefill) => Promise<void>;
  syncAccountEmail: (email: string | null) => void;
  quickReportAndUpload: (input: QuickReportInput) => Promise<FeedbackReport | null>;
  prepareInbox: () => Promise<void>;
  setActiveTab: (tab: "compose" | "inbox") => void;
  updateDraft: (patch: Partial<FeedbackDraft>) => void;
  addDraftTag: (rawTag: string) => void;
  removeDraftTag: (tag: string) => void;
  clearErrorContext: () => void;
  setStatusFilter: (status: "all" | FeedbackStatus) => Promise<void>;
  setTagFilter: (tag: string) => void;
  loadReports: (override?: { status?: "all" | FeedbackStatus; tag?: string }) => Promise<void>;
  submit: () => Promise<FeedbackReport | null>;
  retryUpload: (feedbackId: string) => Promise<void>;
  setReportStatus: (feedbackId: string, status: FeedbackStatus) => Promise<void>;
  removeReport: (feedbackId: string) => Promise<boolean>;
}

let listGen = 0;

export const useFeedbackStore = create<FeedbackStoreState>((set, get) => ({
  activeTab: "compose",
  draft: createEmptyFeedbackDraft(),
  syncedAccountEmail: null,
  contactEmailEditedByUser: false,
  submitting: false,
  submitError: null,
  lastSubmittedReport: null,
  reports: [],
  loadingReports: false,
  listError: null,
  statusFilter: "all",
  tagFilter: "",
  updatingId: null,
  retryingId: null,
  deletingId: null,

  prepareBlank: async (conversationId = null) => {
    const email = get().syncedAccountEmail ?? "";
    set({
      activeTab: "compose",
      draft: { ...createEmptyFeedbackDraft(conversationId), contactEmail: email },
      contactEmailEditedByUser: false,
      submitError: null,
      lastSubmittedReport: null,
    });
    await get().loadReports();
  },

  prepareFromError: async (prefill) => {
    const loc = formatErrorSourceLocation(prefill.sourceFile, prefill.sourceLine);
    const defaultTitle = prefill.title?.trim()
      || (prefill.errorCode ? `[${prefill.errorCode}] ${loc ?? prefill.modulePath ?? "Error report"}` : "Error report");
    const autoTags = new Set<string>((prefill.tags ?? []).map(normalizeFeedbackTag).filter((t): t is string => t !== null));
    const prefix = prefill.errorCode?.split("-")[0]?.toLowerCase();
    if (prefix) autoTags.add(prefix);
    set({
      activeTab: "compose",
      draft: {
        title: defaultTitle, description: prefill.description?.trim() ?? "",
        errorCode: prefill.errorCode ?? null, sourceFile: prefill.sourceFile ?? null,
        sourceLine: prefill.sourceLine ?? null, modulePath: prefill.modulePath ?? null,
        runId: prefill.runId ?? null, conversationId: prefill.conversationId ?? null,
        tags: Array.from(autoTags), contactEmail: get().draft.contactEmail, uploadToGateway: true,
      },
      submitError: null,
      lastSubmittedReport: null,
    });
    await get().loadReports();
  },

  prepareInbox: async () => { set({ activeTab: "inbox" }); await get().loadReports(); },
  setActiveTab: (activeTab) => set({ activeTab }),
  syncAccountEmail: (email) => {
    const normalized = normalizeAccountEmail(email);
    set((s) => ({
      syncedAccountEmail: normalized,
      ...(s.contactEmailEditedByUser ? {} : { draft: { ...s.draft, contactEmail: normalized ?? "" } }),
    }));
  },
  updateDraft: (patch) => set((s) => ({
    draft: { ...s.draft, ...patch },
    submitError: null,
    ...(Object.prototype.hasOwnProperty.call(patch, "contactEmail") ? { contactEmailEditedByUser: true } : {}),
  })),
  quickReportAndUpload: async (input) => {
    const key = [
      input.errorCode ?? "", input.runId ?? "", input.conversationId ?? "",
      input.sourceFile ?? "", input.sourceLine ?? "", input.title ?? "",
      input.fallbackTitle ?? "", input.summary ?? "", input.nextStep ?? "",
      input.description ?? "", input.diagnosticText ?? "", input.contactEmail ?? "",
      (input.tags ?? []).join(","),
    ].join("|||");
    const existing = quickReportInFlight.get(key);
    if (existing) return existing;
    if (get().submitting) return null;

    const task = (async () => {
      set({ activeTab: "compose", submitting: true, submitError: null });
      try {
        const diagnose = await diagnoseForQuickReport();
        const draft = get().draft;
        const merged = uniqueParts([
          input.description, input.summary, input.nextStep, input.diagnosticText,
          diagnose ? summarizeDiagnose(diagnose) : null,
        ]);
        const code = input.errorCode?.trim() ?? "";
        const summary = input.summary?.trim() ?? "";
        const sourceLine = typeof input.sourceLine === "number"
          && Number.isInteger(input.sourceLine) && input.sourceLine > 0
          ? input.sourceLine
          : null;
        const rawTitle = input.title?.trim()
          || input.fallbackTitle?.trim()
          || (code ? `[${code}]${summary ? ` ${summary}` : ""}` : summary)
          || "Issue report";
        const title = boundText(rawTitle, 500);
        const description = boundText(merged.join("\n") || title, MAX_QUICK_DESCRIPTION_CHARS);
        const mergedTags = Array.from(new Set([
          ...(input.tags ?? []).map(normalizeFeedbackTag).filter((tag): tag is string => tag !== null),
          "one-click",
        ]));
        const tags = mergedTags.length <= 32
          ? mergedTags
          : Array.from(new Set([...mergedTags.slice(0, 31), "one-click"]));
        const explicitEmail = normalizeAccountEmail(input.contactEmail ?? null);
        const draftEmail = normalizeAccountEmail(draft.contactEmail);
        const syncedEmail = normalizeAccountEmail(get().syncedAccountEmail);
        const candidateEmail = explicitEmail
          ?? draftEmail
          ?? (get().contactEmailEditedByUser ? null : syncedEmail);
        const contactEmail = validContactEmail(candidateEmail);
        const created = await ipc.submitFeedback({
          title,
          description,
          errorCode: code || null,
          sourceFile: input.sourceFile?.trim() || null,
          sourceLine,
          modulePath: input.modulePath?.trim() || null,
          runId: input.runId?.trim() || null,
          conversationId: input.conversationId?.trim() || null,
          tags,
          contactEmail,
          uploadToGateway: true,
        });
        set((s) => ({
          lastSubmittedReport: created,
          submitError: null,
          reports: [created, ...s.reports.filter((r) => r.id !== created.id)],
        }));
        return created;
      } catch (err) {
        set({ submitError: err });
        return null;
      } finally {
        set({ submitting: false });
      }
    })();

    quickReportInFlight.set(key, task);
    try {
      return await task;
    } finally {
      quickReportInFlight.delete(key);
    }
  },
  addDraftTag: (rawTag) => {
    const tag = normalizeFeedbackTag(rawTag);
    if (tag) set((s) => (s.draft.tags.includes(tag) ? s : { draft: { ...s.draft, tags: [...s.draft.tags, tag] } }));
  },
  removeDraftTag: (tag) => set((s) => ({ draft: { ...s.draft, tags: s.draft.tags.filter((t) => t !== tag) } })),
  clearErrorContext: () => set((s) => ({ draft: { ...s.draft, errorCode: null, sourceFile: null, sourceLine: null, modulePath: null, runId: null } })),
  setStatusFilter: async (status) => { set({ statusFilter: status }); await get().loadReports({ status }); },
  setTagFilter: (tagFilter) => set({ tagFilter }),

  loadReports: async (override) => {
    const gen = ++listGen;
    const status = override?.status ?? get().statusFilter;
    const tag = (override?.tag ?? get().tagFilter).trim();
    set({ loadingReports: true, listError: null });
    try {
      const reports = await ipc.listFeedback({ status: status === "all" ? null : status, tag: tag || null, limit: 100 });
      if (gen === listGen) set({ reports, loadingReports: false });
    } catch (err) {
      if (gen === listGen) set({ listError: err, loadingReports: false });
    }
  },

  submit: async () => {
    const { draft } = get();
    set({ submitting: true, submitError: null });
    try {
      const created = await ipc.submitFeedback({
        title: draft.title.trim(), description: draft.description.trim(), errorCode: draft.errorCode,
        sourceFile: draft.sourceFile, sourceLine: draft.sourceLine, modulePath: draft.modulePath,
        runId: draft.runId, conversationId: draft.conversationId, tags: draft.tags,
        contactEmail: draft.contactEmail.trim() || null, uploadToGateway: draft.uploadToGateway,
      });
      set((s) => ({
        submitting: false, lastSubmittedReport: created,
        draft: { ...createEmptyFeedbackDraft(s.draft.conversationId), contactEmail: s.draft.contactEmail, uploadToGateway: s.draft.uploadToGateway },
        reports: [created, ...s.reports.filter((r) => r.id !== created.id)],
      }));
      return created;
    } catch (err) {
      set({ submitting: false, submitError: err });
      return null;
    }
  },

  retryUpload: async (feedbackId) => {
    set({ retryingId: feedbackId, listError: null });
    try {
      const updated = await ipc.retryFeedbackUpload(feedbackId, null);
      set((s) => ({
        retryingId: null,
        reports: s.reports.map((r) => (r.id === updated.id ? updated : r)),
        lastSubmittedReport: s.lastSubmittedReport?.id === updated.id ? updated : s.lastSubmittedReport,
      }));
    } catch (err) {
      set({ retryingId: null, listError: err });
    }
  },

  setReportStatus: async (feedbackId, status) => {
    set({ updatingId: feedbackId, listError: null });
    try {
      const updated = await ipc.updateFeedbackStatus(feedbackId, status);
      set((s) => ({ updatingId: null, reports: s.reports.map((r) => (r.id === updated.id ? updated : r)) }));
    } catch (err) {
      set({ updatingId: null, listError: err });
    }
  },

  removeReport: async (feedbackId) => {
    set({ deletingId: feedbackId, listError: null });
    try {
      const removed = await ipc.deleteFeedbackReport(feedbackId);
      set((s) => ({
        deletingId: null,
        reports: removed ? s.reports.filter((r) => r.id !== feedbackId) : s.reports,
        lastSubmittedReport: removed && s.lastSubmittedReport?.id === feedbackId ? null : s.lastSubmittedReport,
      }));
      return removed;
    } catch (err) {
      set({ deletingId: null, listError: err });
      return false;
    }
  },
}));
