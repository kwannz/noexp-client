/**
 * 职责：本地监控仪表盘快照、时间窗口切换、KPI 聚合与错误热点格式化状态库。
 * 边界与依赖：基于 `@/core/createResourceStore` 构建，通过 `@/core/transport` 拉取监控统计与近期追踪。
 * 核心不变量/约束：窗口切换（24h/7d/30d）走单调代际守卫，慢速大窗口响应绝不覆盖新选短窗口。
 */
import type { ErrorHotspot, MetricBucket, MonitorDashboardSnapshot, RunTraceEvent } from "@/core/bindings";
import { createResourceStore } from "@/core/createResourceStore";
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

export function computeMonitorKpis(snapshot: MonitorDashboardSnapshot | null): MonitorKpiSummary {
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
  return {
    totalRuns,
    failedRuns,
    succeededRuns,
    successRatePct: totalRuns === 0 ? 100 : Math.round((succeededRuns / totalRuns) * 1000) / 10,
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
  return hotspot.modulePath?.trim() || null;
}

export function computeBucketScale(buckets: ReadonlyArray<MetricBucket>): { maxRuns: number; maxErrors: number } {
  let maxRuns = 1;
  let maxErrors = 1;
  for (const b of buckets) {
    if (b.runCount > maxRuns) maxRuns = b.runCount;
    if (b.errorCount > maxErrors) maxErrors = b.errorCount;
  }
  return { maxRuns, maxErrors };
}

interface MonitorFields {
  windowHours: MonitorWindowHours;
  snapshot: MonitorDashboardSnapshot | null;
  recentTrace: RunTraceEvent[];
  setWindowHours: (hours: MonitorWindowHours) => Promise<void>;
  refresh: () => Promise<void>;
}

export const useMonitorStore = createResourceStore<MonitorFields>(({ set, get, runLoad }) => ({
  windowHours: 24,
  snapshot: null,
  recentTrace: [],
  setWindowHours: async (windowHours) => {
    set((prev) => ({ ...prev, windowHours }));
    await get().refresh();
  },
  refresh: () =>
    runLoad(async () => {
      const [snapshot, recentTrace] = await Promise.all([
        ipc.getMonitorDashboard(get().windowHours),
        ipc.getRunTrace({ limit: 40 }),
      ]);
      return { snapshot, recentTrace };
    }),
}));
