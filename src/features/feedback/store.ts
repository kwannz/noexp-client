/**
 * 职责：本地问题反馈草稿、脱敏诊断预览构造、收件箱筛选与状态流转状态库。
 * 边界与依赖：依赖 `zustand` 与 `@/core/transport`，不持有抽屉开关状态。
 * 核心不变量/约束：诊断预览永不包含对话正文或密钥；列表读取通过单调代际计数器避免乱序覆写。
 */
import { create } from "zustand";
import type { FeedbackReport, FeedbackStatus } from "@/core/bindings";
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

interface FeedbackStoreState {
  activeTab: "compose" | "inbox";
  draft: FeedbackDraft;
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
    set({ activeTab: "compose", draft: createEmptyFeedbackDraft(conversationId), submitError: null, lastSubmittedReport: null });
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
  updateDraft: (patch) => set((s) => ({ draft: { ...s.draft, ...patch }, submitError: null })),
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
