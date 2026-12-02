/**
 * Single Source of Truth (M12 #6):
 * Sole owner of local feedback compose draft, filter state, and persisted
 * feedback reports (`draft`, `reports`, `activeTab`). Drawer visibility is
 * owned by `useLayoutStore`.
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
}

export function createEmptyFeedbackDraft(
  conversationId: string | null = null,
): FeedbackDraft {
  return {
    title: "",
    description: "",
    errorCode: null,
    sourceFile: null,
    sourceLine: null,
    modulePath: null,
    runId: null,
    conversationId,
    tags: [],
  };
}

export function formatErrorSourceLocation(
  sourceFile?: string | null,
  sourceLine?: number | null,
): string | null {
  if (!sourceFile || !sourceFile.trim()) return null;
  return typeof sourceLine === "number" && sourceLine > 0
    ? `${sourceFile.trim()}:${sourceLine}`
    : sourceFile.trim();
}

/**
 * Builds the transparent redacted diagnostics JSON preview shown to the user
 * before submission. Never includes message bodies or secrets.
 */
export function buildRedactedDiagnosticPreview(draft: FeedbackDraft): string {
  const payload = {
    errorCode: draft.errorCode,
    sourceLocation: formatErrorSourceLocation(draft.sourceFile, draft.sourceLine),
    modulePath: draft.modulePath,
    runId: draft.runId,
    tags: draft.tags,
    privacy: {
      includesMessageBodies: false,
      includesSecrets: false,
      includesRedactedTraceSummary: Boolean(draft.runId),
    },
  };
  return JSON.stringify(payload, null, 2);
}

export function normalizeFeedbackTag(raw: string): string | null {
  const cleaned = raw
    .trim()
    .toLowerCase()
    .replace(/\s+/g, "-")
    .replace(/[^a-z0-9_\u4e00-\u9fff-]/g, "");
  return cleaned.length > 0 ? cleaned.slice(0, 32) : null;
}

interface FeedbackStoreState {
  activeTab: "compose" | "inbox";
  draft: FeedbackDraft;
  submitting: boolean;
  /** The raw failure, shown through `describeAppError`; null when there is none. */
  submitError: unknown;
  lastSubmittedId: string | null;
  reports: FeedbackReport[];
  loadingReports: boolean;
  /** The raw failure, shown through `describeAppError`; null when there is none. */
  listError: unknown;
  statusFilter: "all" | FeedbackStatus;
  tagFilter: string;
  updatingId: string | null;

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
  loadReports: (override?: {
    status?: "all" | FeedbackStatus;
    tag?: string;
  }) => Promise<void>;
  submit: () => Promise<FeedbackReport | null>;
  setReportStatus: (
    feedbackId: string,
    status: FeedbackStatus,
  ) => Promise<void>;
}

export const useFeedbackStore = create<FeedbackStoreState>((set, get) => ({
  activeTab: "compose",
  draft: createEmptyFeedbackDraft(),
  submitting: false,
  submitError: null,
  lastSubmittedId: null,
  reports: [],
  loadingReports: false,
  listError: null,
  statusFilter: "all",
  tagFilter: "",
  updatingId: null,

  prepareBlank: async (conversationId = null) => {
    set({
      activeTab: "compose",
      draft: createEmptyFeedbackDraft(conversationId),
      submitError: null,
      lastSubmittedId: null,
    });
    await get().loadReports();
  },

  prepareFromError: async (prefill) => {
    const loc = formatErrorSourceLocation(
      prefill.sourceFile,
      prefill.sourceLine,
    );
    const defaultTitle =
      prefill.title?.trim() ||
      (prefill.errorCode
        ? `[${prefill.errorCode}] ${loc ?? prefill.modulePath ?? "Error report"}`
        : "Error report");
    const autoTags = new Set<string>(
      (prefill.tags ?? [])
        .map(normalizeFeedbackTag)
        .filter((t): t is string => t !== null),
    );
    if (prefill.errorCode) {
      const prefix = prefill.errorCode.split("-")[0]?.toLowerCase();
      if (prefix) autoTags.add(prefix);
    }
    set({
      activeTab: "compose",
      draft: {
        title: defaultTitle,
        description: prefill.description?.trim() ?? "",
        errorCode: prefill.errorCode ?? null,
        sourceFile: prefill.sourceFile ?? null,
        sourceLine: prefill.sourceLine ?? null,
        modulePath: prefill.modulePath ?? null,
        runId: prefill.runId ?? null,
        conversationId: prefill.conversationId ?? null,
        tags: Array.from(autoTags),
      },
      submitError: null,
      lastSubmittedId: null,
    });
    await get().loadReports();
  },

  prepareInbox: async () => {
    set({ activeTab: "inbox" });
    await get().loadReports();
  },

  setActiveTab: (tab) => set({ activeTab: tab }),

  updateDraft: (patch) =>
    set((state) => ({
      draft: { ...state.draft, ...patch },
      submitError: null,
    })),

  addDraftTag: (rawTag) => {
    const tag = normalizeFeedbackTag(rawTag);
    if (!tag) return;
    set((state) => {
      if (state.draft.tags.includes(tag)) return state;
      return {
        draft: { ...state.draft, tags: [...state.draft.tags, tag] },
      };
    });
  },

  removeDraftTag: (tag) =>
    set((state) => ({
      draft: {
        ...state.draft,
        tags: state.draft.tags.filter((t) => t !== tag),
      },
    })),

  clearErrorContext: () =>
    set((state) => ({
      draft: {
        ...state.draft,
        errorCode: null,
        sourceFile: null,
        sourceLine: null,
        modulePath: null,
        runId: null,
      },
    })),

  setStatusFilter: async (status) => {
    set({ statusFilter: status });
    await get().loadReports({ status });
  },

  setTagFilter: (tag) => set({ tagFilter: tag }),

  loadReports: async (override) => {
    const status = override?.status ?? get().statusFilter;
    const tag = (override?.tag ?? get().tagFilter).trim();
    set({ loadingReports: true, listError: null });
    try {
      const reports = await ipc.listFeedback({
        status: status === "all" ? null : status,
        tag: tag || null,
        limit: 100,
      });
      set({ reports, loadingReports: false });
    } catch (err) {
      set({ listError: err, loadingReports: false });
    }
  },

  submit: async () => {
    const { draft } = get();
    set({ submitting: true, submitError: null });
    try {
      const created = await ipc.submitFeedback({
        title: draft.title.trim(),
        description: draft.description.trim(),
        errorCode: draft.errorCode,
        sourceFile: draft.sourceFile,
        sourceLine: draft.sourceLine,
        modulePath: draft.modulePath,
        runId: draft.runId,
        conversationId: draft.conversationId,
        tags: draft.tags,
      });
      set((state) => ({
        submitting: false,
        lastSubmittedId: created.id,
        draft: createEmptyFeedbackDraft(state.draft.conversationId),
        reports: [
          created,
          ...state.reports.filter((r) => r.id !== created.id),
        ],
      }));
      return created;
    } catch (err) {
      set({ submitting: false, submitError: err });
      return null;
    }
  },

  setReportStatus: async (feedbackId, status) => {
    set({ updatingId: feedbackId, listError: null });
    try {
      const updated = await ipc.updateFeedbackStatus(feedbackId, status);
      set((state) => ({
        updatingId: null,
        reports: state.reports.map((r) =>
          r.id === updated.id ? updated : r,
        ),
      }));
    } catch (err) {
      set({ updatingId: null, listError: err });
    }
  },
}));
