import { create } from "zustand";
import type {
  ErrorHotspot,
  MetricBucket,
  MonitorDashboardSnapshot,
  RunTraceEvent,
  TelemetryConfig,
  TelemetryMode,
  TelemetryPreview,
} from "@/core/bindings";
import { extractErrorMessage } from "@/core/errors";
import { ipc } from "@/core/transport";

export type MonitorWindowHours = 24 | 168 | 720;

export interface MonitorKpiSummary {
  totalRuns: number;
  failedRuns: number;
  succeededRuns: number;
  successRatePct: number;
  totalTokens: number;
  avgRunMs: number;
  openFeedback: number;
}

export function computeMonitorKpis(
  snapshot: MonitorDashboardSnapshot | null,
): MonitorKpiSummary {
  if (!snapshot) {
    return {
      totalRuns: 0,
      failedRuns: 0,
      succeededRuns: 0,
      successRatePct: 100,
      totalTokens: 0,
      avgRunMs: 0,
      openFeedback: 0,
    };
  }
  const totalRuns = Math.max(0, snapshot.totalRuns);
  const failedRuns = Math.max(0, Math.min(snapshot.failedRuns, totalRuns));
  const succeededRuns = Math.max(0, totalRuns - failedRuns);
  const successRatePct =
    totalRuns === 0
      ? 100
      : Math.round((succeededRuns / totalRuns) * 1000) / 10;

  return {
    totalRuns,
    failedRuns,
    succeededRuns,
    successRatePct,
    totalTokens: Math.max(0, snapshot.totalTokens),
    avgRunMs: Math.max(0, snapshot.avgRunMs),
    openFeedback: Math.max(0, snapshot.openFeedback),
  };
}

export function formatHotspotLocation(
  hotspot: Pick<ErrorHotspot, "sourceFile" | "sourceLine" | "modulePath">,
): string | null {
  const file = hotspot.sourceFile?.trim();
  if (file) {
    return typeof hotspot.sourceLine === "number" && hotspot.sourceLine > 0
      ? `${file}:${hotspot.sourceLine}`
      : file;
  }
  const mod = hotspot.modulePath?.trim();
  return mod || null;
}

export function computeBucketScale(buckets: ReadonlyArray<MetricBucket>): {
  maxRuns: number;
  maxErrors: number;
} {
  let maxRuns = 1;
  let maxErrors = 1;
  for (const b of buckets) {
    if (b.runCount > maxRuns) maxRuns = b.runCount;
    if (b.errorCount > maxErrors) maxErrors = b.errorCount;
  }
  return { maxRuns, maxErrors };
}

interface MonitorStoreState {
  open: boolean;
  windowHours: MonitorWindowHours;
  loading: boolean;
  error: string | null;
  snapshot: MonitorDashboardSnapshot | null;
  recentTrace: RunTraceEvent[];
  telemetryConfig: TelemetryConfig | null;
  telemetryPreview: TelemetryPreview | null;
  loadingPreview: boolean;
  savingTelemetry: boolean;
  flushingTelemetry: boolean;
  telemetryNotice: "saved" | "flushed" | "skipped" | null;

  openDrawer: () => Promise<void>;
  close: () => void;
  setWindowHours: (hours: MonitorWindowHours) => Promise<void>;
  refresh: () => Promise<void>;
  setTelemetryMode: (mode: TelemetryMode) => Promise<void>;
  loadTelemetryPreview: (mode: TelemetryMode) => Promise<void>;
  clearTelemetryPreview: () => void;
  flushTelemetry: () => Promise<void>;
}

export const useMonitorStore = create<MonitorStoreState>((set, get) => ({
  open: false,
  windowHours: 24,
  loading: false,
  error: null,
  snapshot: null,
  recentTrace: [],
  telemetryConfig: null,
  telemetryPreview: null,
  loadingPreview: false,
  savingTelemetry: false,
  flushingTelemetry: false,
  telemetryNotice: null,

  openDrawer: async () => {
    set({ open: true, telemetryNotice: null, telemetryPreview: null });
    await get().refresh();
  },

  close: () => set({ open: false, telemetryPreview: null }),

  setWindowHours: async (hours) => {
    set({ windowHours: hours });
    await get().refresh();
  },

  refresh: async () => {
    const { windowHours } = get();
    set({ loading: true, error: null });
    try {
      const [snapshot, recentTrace, telemetryConfig] = await Promise.all([
        ipc.getMonitorDashboard(windowHours),
        ipc.getRunTrace({ limit: 40 }),
        ipc.getTelemetryConfig(),
      ]);
      set({
        snapshot,
        recentTrace,
        telemetryConfig,
        loading: false,
      });
    } catch (err) {
      set({
        error: extractErrorMessage(err),
        loading: false,
      });
    }
  },

  setTelemetryMode: async (mode) => {
    const current = get().telemetryConfig;
    set({ savingTelemetry: true, error: null, telemetryNotice: null });
    try {
      const saved = await ipc.saveTelemetryConfig({
        mode,
        endpoint: current?.endpoint ?? "",
        updatedAt: new Date().toISOString(),
      });
      set({
        telemetryConfig: saved,
        savingTelemetry: false,
        telemetryNotice: "saved",
      });
    } catch (err) {
      set({
        savingTelemetry: false,
        error: extractErrorMessage(err),
      });
    }
  },

  loadTelemetryPreview: async (mode) => {
    set({ loadingPreview: true, error: null });
    try {
      const preview = await ipc.previewTelemetryPayload(mode);
      set({ telemetryPreview: preview, loadingPreview: false });
    } catch (err) {
      set({
        loadingPreview: false,
        error: extractErrorMessage(err),
      });
    }
  },

  clearTelemetryPreview: () => set({ telemetryPreview: null }),

  flushTelemetry: async () => {
    set({ flushingTelemetry: true, error: null, telemetryNotice: null });
    try {
      const sent = await ipc.flushTelemetryNow();
      set({
        flushingTelemetry: false,
        telemetryNotice: sent ? "flushed" : "skipped",
      });
    } catch (err) {
      set({
        flushingTelemetry: false,
        error: extractErrorMessage(err),
      });
    }
  },
}));
