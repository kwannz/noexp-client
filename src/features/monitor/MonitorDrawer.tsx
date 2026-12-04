/**
 * 职责：本地运行监控仪表盘抽屉（KPI 概览、源码级错误热点、用量趋势桶、近期追踪与版本里程碑）。
 * 边界与依赖：依赖 `@/ui/EntityDrawer`、`@/ui/primitives`、`./store` 与 `./VersionTab`，移除开发期专用的 `CodeMetricsTab`。
 * 核心不变量/约束：支持独立抽屉与 `DiagnosticsHubDrawer` 嵌入页签双模式，零 `as` 断言与零跨 `features/` 引用。
 */
import { useMemo, useState } from "react";
import { Activity, BarChart3, Bug, Clock, FileCode2, Flame, Loader2, RefreshCw, Sparkles } from "lucide-react";
import type { ErrorHotspot } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { EntityDrawer } from "@/ui/EntityDrawer";
import { Badge, Button, Meter } from "@/ui/primitives";
import { formatTokens } from "@/ui/utils";
import { VersionTab } from "@/features/monitor/VersionTab";
import {
  computeBucketScale,
  computeMonitorKpis,
  formatHotspotLocation,
  useMonitorStore,
  type MonitorWindowHours,
} from "@/features/monitor/store";

export interface MonitorDrawerProps {
  open: boolean;
  onClose: () => void;
  embedded?: boolean;
  onInspectRun?: (runId: string) => void;
  onInspectHotspot?: (hotspot: ErrorHotspot) => void;
  onReportHotspot?: (hotspot: ErrorHotspot) => void;
  onOpenFeedbackInbox?: () => void;
}

const WINDOW_OPTIONS: ReadonlyArray<{
  hours: MonitorWindowHours;
  key: "monitor.window24h" | "monitor.window7d" | "monitor.window30d";
}> = [
  { hours: 24, key: "monitor.window24h" },
  { hours: 168, key: "monitor.window7d" },
  { hours: 720, key: "monitor.window30d" },
];

type MonitorTab = "overview" | "versions";
const MONITOR_TABS: ReadonlyArray<{ id: MonitorTab; key: "monitorTabs.overview" | "monitorTabs.versions" }> = [
  { id: "overview", key: "monitorTabs.overview" },
  { id: "versions", key: "monitorTabs.versions" },
];

function formatLatency(ms: number): string {
  return ms < 1000 ? `${Math.round(ms)} ms` : `${(ms / 1000).toFixed(1)}s`;
}

export function MonitorDrawer({
  open,
  onClose,
  embedded = false,
  onInspectRun,
  onInspectHotspot,
  onReportHotspot,
  onOpenFeedbackInbox,
}: MonitorDrawerProps) {
  const { t } = useI18n();
  const [activeTab, setActiveTab] = useState<MonitorTab>("overview");
  const { windowHours, loading, error, snapshot, recentTrace, setWindowHours, refresh } = useMonitorStore();

  const kpis = useMemo(() => computeMonitorKpis(snapshot), [snapshot]);
  const buckets = snapshot?.buckets ?? [];
  const hotspots = snapshot?.hotspots ?? [];
  const recentFeedback = snapshot?.recentFeedback ?? [];
  const bucketScale = useMemo(() => computeBucketScale(buckets), [buckets]);

  return (
    <EntityDrawer
      open={open}
      onClose={onClose}
      embedded={embedded}
      title={t("monitor.title")}
      subtitle={t("monitor.subtitle")}
      widthClass="w-full sm:w-[620px]"
      loading={loading}
      error={activeTab === "overview" ? error : null}
      onRefresh={() => void refresh()}
    >
      <div className="flex items-center gap-1.5 border-b border-hairline pb-2.5">
        {MONITOR_TABS.map((tab) => (
          <button
            key={tab.id}
            type="button"
            onClick={() => setActiveTab(tab.id)}
            className={`rounded-lg border px-3 py-1 text-xs font-medium transition-colors ${
              activeTab === tab.id
                ? "border-accent-warm/40 bg-[var(--accent-warm-soft)] text-accent-warm"
                : "border-transparent text-ink-secondary hover:bg-subtle hover:text-ink-primary"
            }`}
          >
            {t(tab.key)}
          </button>
        ))}
      </div>

      {activeTab === "versions" ? (
        <VersionTab />
      ) : (
        <div className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="inline-flex items-center gap-1 rounded-lg border border-hairline bg-subtle/50 p-0.5">
              {WINDOW_OPTIONS.map((opt) => (
                <button
                  key={opt.hours}
                  type="button"
                  onClick={() => void setWindowHours(opt.hours)}
                  className={`rounded-md px-2.5 py-1 text-[11px] font-medium transition-colors ${
                    windowHours === opt.hours ? "bg-surface text-ink-primary shadow-sm" : "text-ink-secondary hover:text-ink-primary"
                  }`}
                >
                  {t(opt.key)}
                </button>
              ))}
            </div>
            <div className="flex items-center gap-2">
              {snapshot?.generatedAt && (
                <span className="font-mono text-[10.5px] text-ink-muted">
                  {t("monitor.updatedAt", { time: snapshot.generatedAt.slice(11, 19) })}
                </span>
              )}
              <Button size="xs" variant="outline" disabled={loading} onClick={() => void refresh()}>
                <RefreshCw className={loading ? "h-3 w-3 animate-spin" : "h-3 w-3"} />
                {t("common.refresh")}
              </Button>
            </div>
          </div>

          {loading && !snapshot ? (
            <div className="flex items-center justify-center gap-2 py-12 text-xs text-ink-muted">
              <Loader2 className="h-4 w-4 animate-spin" />
              <span>{t("common.refresh")}</span>
            </div>
          ) : (
            <>
              <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                {[
                  { icon: <Activity className="h-3 w-3 text-accent-cool" />, label: t("monitor.kpiTotalRuns"), val: String(kpis.totalRuns), sub: t("monitor.kpiFailedRuns", { count: kpis.failedRuns }) },
                  { icon: <Sparkles className="h-3 w-3 text-accent-emerald" />, label: t("monitor.kpiSuccessRate"), val: `${kpis.successRatePct}%`, sub: formatLatency(kpis.avgRunMs) },
                  { icon: <Clock className="h-3 w-3 text-accent-warm" />, label: t("monitor.kpiTotalTokens"), val: formatTokens(kpis.totalTokens), sub: t("monitor.kpiAvgLatency") },
                ].map((kpi, idx) => (
                  <div key={idx} className="rounded-xl border border-hairline bg-surface p-2.5">
                    <div className="flex items-center gap-1 text-[11px] text-ink-muted">{kpi.icon}<span>{kpi.label}</span></div>
                    <div className="mt-1 font-mono text-[18px] font-semibold tabular-nums text-ink-primary">{kpi.val}</div>
                    <div className="text-[10.5px] text-ink-muted">{kpi.sub}</div>
                  </div>
                ))}
                <div className="rounded-xl border border-hairline bg-surface p-2.5">
                  <div className="flex items-center gap-1 text-[11px] text-ink-muted">
                    <Bug className="h-3 w-3 text-accent-rose" />
                    <span>{t("monitor.kpiOpenFeedback")}</span>
                  </div>
                  <div className="mt-1 font-mono text-[18px] font-semibold tabular-nums text-ink-primary">{kpis.openFeedback}</div>
                  {onOpenFeedbackInbox && (
                    <button type="button" onClick={onOpenFeedbackInbox} className="text-[10.5px] text-accent-cool hover:underline">
                      {t("monitor.openFeedbackInbox")}
                    </button>
                  )}
                </div>
              </div>

              <section className="rounded-xl border border-hairline bg-surface p-3 space-y-2">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5 text-xs font-semibold text-ink-primary">
                    <Flame className="h-3.5 w-3.5 text-accent-rose" />
                    <span>{t("monitor.hotspotsTitle")}</span>
                  </div>
                  <Badge variant={hotspots.length > 0 ? "danger" : "emerald"}>{hotspots.length}</Badge>
                </div>
                {hotspots.length === 0 ? (
                  <div className="rounded-lg border border-dashed border-hairline py-4 text-center text-xs text-ink-muted">{t("monitor.hotspotsEmpty")}</div>
                ) : (
                  <ul className="space-y-1.5">
                    {hotspots.map((spot, idx) => {
                      const loc = formatHotspotLocation(spot);
                      return (
                        <li key={`${spot.errorCode}-${loc ?? idx}`} data-hotspot-code={spot.errorCode} className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-hairline bg-elevated/60 px-2.5 py-2 text-xs">
                          <div className="min-w-0 flex-1 space-y-0.5">
                            <div className="flex flex-wrap items-center gap-1.5">
                              <Badge variant="danger">{spot.errorCode}</Badge>
                              <Badge variant="warm">{t("monitor.hotspotCount", { count: spot.count })}</Badge>
                              <span className="font-mono text-[10px] text-ink-muted">{spot.lastSeenAt.slice(0, 16).replace("T", " ")}</span>
                            </div>
                            <div className="flex items-center gap-1 font-mono text-[11px] text-ink-secondary truncate">
                              <FileCode2 className="h-3 w-3 text-accent-warm shrink-0" />
                              <span className="truncate">{loc ?? t("monitor.unknownLocation")}</span>
                            </div>
                          </div>
                          <div className="flex items-center gap-1 shrink-0">
                            {onInspectHotspot && <Button size="xs" variant="outline" onClick={() => onInspectHotspot(spot)}>{t("monitor.inspectTrace")}</Button>}
                            {onReportHotspot && <Button size="xs" variant="ghost" onClick={() => onReportHotspot(spot)}>{t("monitor.reportHotspot")}</Button>}
                          </div>
                        </li>
                      );
                    })}
                  </ul>
                )}
              </section>

              <section className="rounded-xl border border-hairline bg-surface p-3 space-y-2">
                <div className="flex items-center gap-1.5 text-xs font-semibold text-ink-primary">
                  <BarChart3 className="h-3.5 w-3.5 text-accent-cool" />
                  <span>{t("monitor.trendsTitle")}</span>
                </div>
                {buckets.length === 0 ? (
                  <div className="rounded-lg border border-dashed border-hairline py-4 text-center text-xs text-ink-muted">{t("monitor.trendsEmpty")}</div>
                ) : (
                  <div className="space-y-1.5">
                    {buckets.map((bucket) => {
                      const runPct = Math.max(4, Math.round((bucket.runCount / bucketScale.maxRuns) * 100));
                      const errPct = bucket.errorCount > 0 ? Math.max(4, Math.round((bucket.errorCount / bucketScale.maxRuns) * 100)) : 0;
                      return (
                        <div key={bucket.label} className="space-y-0.5 text-[11px]">
                          <div className="flex items-center justify-between gap-2 font-mono text-ink-secondary">
                            <span className="truncate">{bucket.label}</span>
                            <span className="tabular-nums text-[10.5px] text-ink-muted">
                              {t("monitor.trendsRunsLabel", { runs: bucket.runCount, errors: bucket.errorCount })} · {formatTokens(bucket.totalTokens)} tok
                            </span>
                          </div>
                          <Meter
                            className="h-2"
                            segments={[
                              { pct: runPct, className: "bg-accent-cool/80" },
                              ...(errPct > 0 ? [{ pct: errPct, className: "bg-accent-rose" }] : []),
                            ]}
                          />
                        </div>
                      );
                    })}
                  </div>
                )}
              </section>

              <section className="rounded-xl border border-hairline bg-surface p-3 space-y-2">
                <div className="flex items-center gap-1.5 text-xs font-semibold text-ink-primary">
                  <Activity className="h-3.5 w-3.5 text-accent-warm" />
                  <span>{t("monitor.recentTraceTitle")}</span>
                </div>
                {recentTrace.length === 0 ? (
                  <div className="rounded-lg border border-dashed border-hairline py-4 text-center text-xs text-ink-muted">{t("monitor.recentTraceEmpty")}</div>
                ) : (
                  <ul className="max-h-48 overflow-y-auto space-y-1">
                    {recentTrace.slice(0, 15).map((ev) => (
                      <li key={`${ev.runId}-${ev.seq}`} className="flex items-center justify-between gap-2 rounded-lg border border-hairline bg-elevated/50 px-2.5 py-1.5 text-[11px]">
                        <div className="min-w-0 flex items-center gap-1.5">
                          <Badge variant={ev.errorCode ? "danger" : "neutral"}>{ev.errorCode ?? ev.phase}</Badge>
                          <span className="font-medium text-ink-primary truncate">{ev.event}</span>
                          {ev.summary && <span className="text-ink-muted truncate">— {ev.summary}</span>}
                        </div>
                        {onInspectRun && (
                          <button type="button" onClick={() => onInspectRun(ev.runId)} className="shrink-0 font-mono text-[10.5px] text-accent-cool hover:underline">
                            {t("monitor.inspectTrace")}
                          </button>
                        )}
                      </li>
                    ))}
                  </ul>
                )}
              </section>

              {recentFeedback.length > 0 && (
                <section className="rounded-xl border border-hairline bg-surface p-3 space-y-2">
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-1.5 text-xs font-semibold text-ink-primary">
                      <Bug className="h-3.5 w-3.5 text-accent-rose" />
                      <span>{t("monitor.recentFeedbackTitle")}</span>
                    </div>
                    {onOpenFeedbackInbox && (
                      <button type="button" onClick={onOpenFeedbackInbox} className="text-[11px] text-accent-cool hover:underline">
                        {t("monitor.openFeedbackInbox")}
                      </button>
                    )}
                  </div>
                  <ul className="space-y-1">
                    {recentFeedback.slice(0, 5).map((item) => (
                      <li key={item.id} className="flex items-center justify-between gap-2 rounded-lg border border-hairline bg-elevated/50 px-2.5 py-1.5 text-[11px]">
                        <span className="truncate font-medium text-ink-primary">{item.title}</span>
                        <div className="flex items-center gap-1 shrink-0">
                          {item.errorCode && <Badge variant="danger">{item.errorCode}</Badge>}
                          <Badge variant="neutral">{item.status}</Badge>
                        </div>
                      </li>
                    ))}
                  </ul>
                </section>
              )}
            </>
          )}
        </div>
      )}
    </EntityDrawer>
  );
}
