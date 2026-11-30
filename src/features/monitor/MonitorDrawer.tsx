import { useMemo, useState } from "react";
import {
  Activity,
  AlertTriangle,
  BarChart3,
  Bug,
  Clock,
  Eye,
  FileCode2,
  Flame,
  Loader2,
  Radio,
  RefreshCw,
  Send,
  Sparkles,
} from "lucide-react";
import type { ErrorHotspot, TelemetryMode } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { useGoalP3I18n } from "@/core/i18n/locales/goalP3Keys";
import { Badge, Button, Drawer } from "@/ui/primitives";
import { formatTokens } from "@/ui/utils";
import { CodeMetricsTab } from "@/features/monitor/CodeMetricsTab";
import { VersionTab } from "@/features/monitor/VersionTab";
import {
  computeBucketScale,
  computeMonitorKpis,
  formatHotspotLocation,
  useMonitorStore,
  type MonitorWindowHours,
} from "@/features/monitor/store";

export interface MonitorDrawerProps {
  onInspectRun?: (runId: string) => void;
  onInspectHotspot?: (hotspot: ErrorHotspot) => void;
  onReportHotspot?: (hotspot: ErrorHotspot) => void;
  onOpenFeedbackInbox?: () => void;
}

const WINDOW_OPTIONS: Array<{
  hours: MonitorWindowHours;
  key: "monitor.window24h" | "monitor.window7d" | "monitor.window30d";
}> = [
  { hours: 24, key: "monitor.window24h" },
  { hours: 168, key: "monitor.window7d" },
  { hours: 720, key: "monitor.window30d" },
];

const TELEMETRY_MODES: TelemetryMode[] = ["off", "stats", "full_logs"];

function formatLatency(ms: number): string {
  if (ms < 1000) return `${Math.round(ms)} ms`;
  return `${(ms / 1000).toFixed(1)}s`;
}

export function MonitorDrawer({
  onInspectRun,
  onInspectHotspot,
  onReportHotspot,
  onOpenFeedbackInbox,
}: MonitorDrawerProps) {
  const { t: tg } = useI18n();
  const { t3 } = useGoalP3I18n();
  const [activeTab, setActiveTab] = useState<"overview" | "code" | "versions">(
    "overview",
  );
  const {
    open,
    windowHours,
    loading,
    error,
    snapshot,
    recentTrace,
    telemetryConfig,
    telemetryPreview,
    loadingPreview,
    savingTelemetry,
    flushingTelemetry,
    telemetryNotice,
    close,
    setWindowHours,
    refresh,
    setTelemetryMode,
    loadTelemetryPreview,
    clearTelemetryPreview,
    flushTelemetry,
  } = useMonitorStore();
  const [pendingFullLogsConfirm, setPendingFullLogsConfirm] = useState(false);

  const handleSelectTelemetryMode = (mode: TelemetryMode) => {
    const currentMode = telemetryConfig?.mode ?? "off";
    if (mode === "full_logs" && currentMode !== "full_logs") {
      setPendingFullLogsConfirm(true);
      clearTelemetryPreview();
      return;
    }
    setPendingFullLogsConfirm(false);
    clearTelemetryPreview();
    void setTelemetryMode(mode);
  };

  const handleConfirmFullLogs = async () => {
    await setTelemetryMode("full_logs");
    setPendingFullLogsConfirm(false);
  };

  const kpis = useMemo(() => computeMonitorKpis(snapshot), [snapshot]);
  const buckets = snapshot?.buckets ?? [];
  const hotspots = snapshot?.hotspots ?? [];
  const recentFeedback = snapshot?.recentFeedback ?? [];
  const bucketScale = useMemo(() => computeBucketScale(buckets), [buckets]);

  return (
    <Drawer
      open={open}
      onClose={close}
      title={tg("monitor.title")}
      subtitle={tg("monitor.subtitle")}
      widthClass="w-full sm:w-[620px]"
    >
      <div className="flex flex-col gap-4">
        {/* Monitor Section Tabs: Overview | Code & Reuse | Versions */}
        <div className="flex items-center gap-1.5 border-b border-hairline pb-2.5">
          {(["overview", "code", "versions"] as const).map((tab) => (
            <button
              key={tab}
              type="button"
              onClick={() => setActiveTab(tab)}
              className={`rounded-lg border px-3 py-1 text-xs font-medium transition-colors ${
                activeTab === tab
                  ? "border-accent-warm/40 bg-[var(--accent-warm-soft)] text-accent-warm"
                  : "border-transparent text-ink-secondary hover:bg-subtle hover:text-ink-primary"
              }`}
            >
              {t3(`monitorTabs.${tab}`)}
            </button>
          ))}
        </div>

        {activeTab === "code" ? (
          <CodeMetricsTab />
        ) : activeTab === "versions" ? (
          <VersionTab />
        ) : (
          <>
        {/* Top bar: time window selector + refresh */}
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="inline-flex items-center gap-1 rounded-lg border border-hairline bg-subtle/50 p-0.5">
            {WINDOW_OPTIONS.map((opt) => (
              <button
                key={opt.hours}
                type="button"
                onClick={() => void setWindowHours(opt.hours)}
                className={`rounded-md px-2.5 py-1 text-[11px] font-medium transition-colors ${
                  windowHours === opt.hours
                    ? "bg-surface text-ink-primary shadow-sm"
                    : "text-ink-secondary hover:text-ink-primary"
                }`}
              >
                {tg(opt.key)}
              </button>
            ))}
          </div>

          <div className="flex items-center gap-2">
            {snapshot?.generatedAt && (
              <span className="font-mono text-[10.5px] text-ink-muted">
                {tg("monitor.updatedAt", {
                  time: snapshot.generatedAt.slice(11, 19),
                })}
              </span>
            )}
            <Button
              size="xs"
              variant="outline"
              disabled={loading}
              onClick={() => void refresh()}
            >
              <RefreshCw
                className={loading ? "h-3 w-3 animate-spin" : "h-3 w-3"}
              />
              {tg("monitor.refresh")}
            </Button>
          </div>
        </div>

        {error && (
          <div
            role="alert"
            className="flex items-start gap-2 rounded-xl border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-3 py-2 text-xs text-accent-rose"
          >
            <AlertTriangle className="h-3.5 w-3.5 mt-0.5 shrink-0" />
            <span>{error}</span>
          </div>
        )}

        {loading && !snapshot ? (
          <div className="flex items-center justify-center gap-2 py-12 text-xs text-ink-muted">
            <Loader2 className="h-4 w-4 animate-spin" />
            <span>{tg("monitor.refresh")}</span>
          </div>
        ) : (
          <>
            {/* KPI Overview Cards */}
            <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
              <div className="rounded-xl border border-hairline bg-surface p-2.5">
                <div className="flex items-center gap-1 text-[11px] text-ink-muted">
                  <Activity className="h-3 w-3 text-accent-cool" />
                  <span>{tg("monitor.kpiTotalRuns")}</span>
                </div>
                <div className="mt-1 font-mono text-[18px] font-semibold tabular-nums text-ink-primary">
                  {kpis.totalRuns}
                </div>
                <div className="text-[10.5px] text-ink-muted">
                  {tg("monitor.kpiFailedRuns", { count: kpis.failedRuns })}
                </div>
              </div>

              <div className="rounded-xl border border-hairline bg-surface p-2.5">
                <div className="flex items-center gap-1 text-[11px] text-ink-muted">
                  <Sparkles className="h-3 w-3 text-accent-emerald" />
                  <span>{tg("monitor.kpiSuccessRate")}</span>
                </div>
                <div className="mt-1 font-mono text-[18px] font-semibold tabular-nums text-ink-primary">
                  {kpis.successRatePct}%
                </div>
                <div className="text-[10.5px] text-ink-muted">
                  {formatLatency(kpis.avgRunMs)}
                </div>
              </div>

              <div className="rounded-xl border border-hairline bg-surface p-2.5">
                <div className="flex items-center gap-1 text-[11px] text-ink-muted">
                  <Clock className="h-3 w-3 text-accent-warm" />
                  <span>{tg("monitor.kpiTotalTokens")}</span>
                </div>
                <div className="mt-1 font-mono text-[18px] font-semibold tabular-nums text-ink-primary">
                  {formatTokens(kpis.totalTokens)}
                </div>
                <div className="text-[10.5px] text-ink-muted">
                  {tg("monitor.kpiAvgLatency")}
                </div>
              </div>

              <div className="rounded-xl border border-hairline bg-surface p-2.5">
                <div className="flex items-center gap-1 text-[11px] text-ink-muted">
                  <Bug className="h-3 w-3 text-accent-rose" />
                  <span>{tg("monitor.kpiOpenFeedback")}</span>
                </div>
                <div className="mt-1 font-mono text-[18px] font-semibold tabular-nums text-ink-primary">
                  {kpis.openFeedback}
                </div>
                {onOpenFeedbackInbox && (
                  <button
                    type="button"
                    onClick={onOpenFeedbackInbox}
                    className="text-[10.5px] text-accent-cool hover:underline"
                  >
                    {tg("monitor.openFeedbackInbox")}
                  </button>
                )}
              </div>
            </div>

            {/* Source-Accurate Error Hotspots (file:line) */}
            <section className="rounded-xl border border-hairline bg-surface p-3 space-y-2">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-1.5 text-xs font-semibold text-ink-primary">
                  <Flame className="h-3.5 w-3.5 text-accent-rose" />
                  <span>{tg("monitor.hotspotsTitle")}</span>
                </div>
                <Badge variant={hotspots.length > 0 ? "danger" : "emerald"}>
                  {hotspots.length}
                </Badge>
              </div>

              {hotspots.length === 0 ? (
                <div className="rounded-lg border border-dashed border-hairline py-4 text-center text-xs text-ink-muted">
                  {tg("monitor.hotspotsEmpty")}
                </div>
              ) : (
                <ul className="space-y-1.5">
                  {hotspots.map((spot, idx) => {
                    const loc = formatHotspotLocation(spot);
                    return (
                      <li
                        key={`${spot.errorCode}-${loc ?? idx}`}
                        data-hotspot-code={spot.errorCode}
                        className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-hairline bg-elevated/60 px-2.5 py-2 text-xs"
                      >
                        <div className="min-w-0 flex-1 space-y-0.5">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <Badge variant="danger">{spot.errorCode}</Badge>
                            <Badge variant="warm">
                              {tg("monitor.hotspotCount", {
                                count: spot.count,
                              })}
                            </Badge>
                            <span className="font-mono text-[10px] text-ink-muted">
                              {spot.lastSeenAt.slice(0, 16).replace("T", " ")}
                            </span>
                          </div>
                          <div className="flex items-center gap-1 font-mono text-[11px] text-ink-secondary truncate">
                            <FileCode2 className="h-3 w-3 text-accent-warm shrink-0" />
                            <span className="truncate">
                              {loc ?? tg("monitor.unknownLocation")}
                            </span>
                          </div>
                        </div>

                        <div className="flex items-center gap-1 shrink-0">
                          {onInspectHotspot && (
                            <Button
                              size="xs"
                              variant="outline"
                              onClick={() => onInspectHotspot(spot)}
                            >
                              {tg("monitor.inspectTrace")}
                            </Button>
                          )}
                          {onReportHotspot && (
                            <Button
                              size="xs"
                              variant="ghost"
                              onClick={() => onReportHotspot(spot)}
                            >
                              {tg("monitor.reportHotspot")}
                            </Button>
                          )}
                        </div>
                      </li>
                    );
                  })}
                </ul>
              )}
            </section>

            {/* Usage & Error Trend Buckets */}
            <section className="rounded-xl border border-hairline bg-surface p-3 space-y-2">
              <div className="flex items-center gap-1.5 text-xs font-semibold text-ink-primary">
                <BarChart3 className="h-3.5 w-3.5 text-accent-cool" />
                <span>{tg("monitor.trendsTitle")}</span>
              </div>

              {buckets.length === 0 ? (
                <div className="rounded-lg border border-dashed border-hairline py-4 text-center text-xs text-ink-muted">
                  {tg("monitor.trendsEmpty")}
                </div>
              ) : (
                <div className="space-y-1.5">
                  {buckets.map((bucket) => {
                    const runPct = Math.max(
                      4,
                      Math.round((bucket.runCount / bucketScale.maxRuns) * 100),
                    );
                    const errPct =
                      bucket.errorCount > 0
                        ? Math.max(
                            4,
                            Math.round(
                              (bucket.errorCount / bucketScale.maxRuns) * 100,
                            ),
                          )
                        : 0;
                    return (
                      <div key={bucket.label} className="space-y-0.5 text-[11px]">
                        <div className="flex items-center justify-between gap-2 font-mono text-ink-secondary">
                          <span className="truncate">{bucket.label}</span>
                          <span className="tabular-nums text-[10.5px] text-ink-muted">
                            {tg("monitor.trendsRunsLabel", {
                              runs: bucket.runCount,
                              errors: bucket.errorCount,
                            })}{" "}
                            · {formatTokens(bucket.totalTokens)} tok
                          </span>
                        </div>
                        <div className="h-2 w-full overflow-hidden rounded-full bg-subtle flex">
                          <div
                            className="h-full bg-accent-cool/80 transition-all"
                            style={{ width: `${runPct}%` }}
                          />
                          {errPct > 0 && (
                            <div
                              className="h-full bg-accent-rose transition-all"
                              style={{ width: `${Math.min(errPct, 100 - runPct)}%` }}
                            />
                          )}
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </section>

            {/* Recent Run Trace Timeline */}
            <section className="rounded-xl border border-hairline bg-surface p-3 space-y-2">
              <div className="flex items-center gap-1.5 text-xs font-semibold text-ink-primary">
                <Activity className="h-3.5 w-3.5 text-accent-warm" />
                <span>{tg("monitor.recentTraceTitle")}</span>
              </div>

              {recentTrace.length === 0 ? (
                <div className="rounded-lg border border-dashed border-hairline py-4 text-center text-xs text-ink-muted">
                  {tg("monitor.recentTraceEmpty")}
                </div>
              ) : (
                <ul className="max-h-48 overflow-y-auto space-y-1">
                  {recentTrace.slice(0, 15).map((ev) => (
                    <li
                      key={`${ev.runId}-${ev.seq}`}
                      className="flex items-center justify-between gap-2 rounded-lg border border-hairline bg-elevated/50 px-2.5 py-1.5 text-[11px]"
                    >
                      <div className="min-w-0 flex items-center gap-1.5">
                        <Badge variant={ev.errorCode ? "danger" : "neutral"}>
                          {ev.errorCode ?? ev.phase}
                        </Badge>
                        <span className="font-medium text-ink-primary truncate">
                          {ev.event}
                        </span>
                        {ev.summary && (
                          <span className="text-ink-muted truncate">
                            — {ev.summary}
                          </span>
                        )}
                      </div>
                      {onInspectRun && (
                        <button
                          type="button"
                          onClick={() => onInspectRun(ev.runId)}
                          className="shrink-0 font-mono text-[10.5px] text-accent-cool hover:underline"
                        >
                          {tg("monitor.inspectTrace")}
                        </button>
                      )}
                    </li>
                  ))}
                </ul>
              )}
            </section>

            {/* Recent Feedback Summary */}
            {recentFeedback.length > 0 && (
              <section className="rounded-xl border border-hairline bg-surface p-3 space-y-2">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5 text-xs font-semibold text-ink-primary">
                    <Bug className="h-3.5 w-3.5 text-accent-rose" />
                    <span>{tg("monitor.recentFeedbackTitle")}</span>
                  </div>
                  {onOpenFeedbackInbox && (
                    <button
                      type="button"
                      onClick={onOpenFeedbackInbox}
                      className="text-[11px] text-accent-cool hover:underline"
                    >
                      {tg("monitor.openFeedbackInbox")}
                    </button>
                  )}
                </div>
                <ul className="space-y-1">
                  {recentFeedback.slice(0, 5).map((item) => (
                    <li
                      key={item.id}
                      className="flex items-center justify-between gap-2 rounded-lg border border-hairline bg-elevated/50 px-2.5 py-1.5 text-[11px]"
                    >
                      <span className="truncate font-medium text-ink-primary">
                        {item.title}
                      </span>
                      <div className="flex items-center gap-1 shrink-0">
                        {item.errorCode && (
                          <Badge variant="danger">{item.errorCode}</Badge>
                        )}
                        <Badge variant="neutral">{item.status}</Badge>
                      </div>
                    </li>
                  ))}
                </ul>
              </section>
            )}

            {/* Telemetry Quick Switcher */}
            <section className="rounded-xl border border-hairline bg-subtle/40 p-3 space-y-2 text-xs">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-1.5 font-semibold text-ink-primary">
                  <Radio className="h-3.5 w-3.5 text-accent-cool" />
                  <span>{tg("monitor.telemetryTitle")}</span>
                </div>
                <Button
                  size="xs"
                  variant="outline"
                  disabled={
                    flushingTelemetry ||
                    !telemetryConfig ||
                    telemetryConfig.mode === "off"
                  }
                  onClick={() => void flushTelemetry()}
                >
                  <Send className="h-3 w-3" />
                  {tg("monitor.telemetryFlush")}
                </Button>
              </div>

              <div className="flex flex-wrap items-center gap-1.5">
                {TELEMETRY_MODES.map((mode) => {
                  const active = (telemetryConfig?.mode ?? "off") === mode;
                  return (
                    <button
                      key={mode}
                      type="button"
                      disabled={savingTelemetry}
                      onClick={() => handleSelectTelemetryMode(mode)}
                      className={`rounded-md border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                        active
                          ? "border-accent-warm/50 bg-[var(--accent-warm-soft)] text-accent-warm"
                          : "border-hairline bg-surface text-ink-secondary hover:text-ink-primary"
                      }`}
                    >
                      {tg(`monitor.telemetry.${mode}`)}
                    </button>
                  );
                })}
                <Button
                  size="xs"
                  variant="ghost"
                  disabled={loadingPreview}
                  onClick={() =>
                    void loadTelemetryPreview(
                      pendingFullLogsConfirm
                        ? "full_logs"
                        : (telemetryConfig?.mode ?? "stats"),
                    )
                  }
                >
                  <Eye className="h-3 w-3" />
                  {tg("monitor.telemetryPreview")}
                </Button>
              </div>

              {pendingFullLogsConfirm && (
                <div
                  role="alertdialog"
                  data-testid="monitor-full-logs-confirm"
                  className="rounded-lg border border-accent-warm/40 bg-[var(--accent-warm-soft)] p-2.5 space-y-2"
                >
                  <p className="text-[11px] text-accent-warm leading-relaxed">
                    {tg("monitor.telemetryFullWarning")}
                  </p>
                  <div className="flex flex-wrap items-center gap-1.5">
                    <Button
                      size="xs"
                      variant="outline"
                      disabled={loadingPreview}
                      onClick={() => void loadTelemetryPreview("full_logs")}
                    >
                      <Eye className="h-3 w-3" />
                      {tg("monitor.telemetryPreview")}
                    </Button>
                    <Button
                      size="xs"
                      variant="accent"
                      disabled={savingTelemetry}
                      onClick={() => void handleConfirmFullLogs()}
                    >
                      {tg("monitor.telemetryConfirmEnable")}
                    </Button>
                    <Button
                      size="xs"
                      variant="ghost"
                      onClick={() => {
                        setPendingFullLogsConfirm(false);
                        clearTelemetryPreview();
                      }}
                    >
                      {tg("monitor.telemetryCancel")}
                    </Button>
                  </div>
                </div>
              )}

              {telemetryConfig?.mode === "full_logs" &&
                !pendingFullLogsConfirm && (
                  <p className="text-[11px] text-accent-warm">
                    {tg("monitor.telemetryFullWarning")}
                  </p>
                )}

              {telemetryPreview && (
                <pre className="max-h-40 overflow-auto rounded-lg border border-hairline bg-surface p-2 font-mono text-[10.5px] text-ink-secondary">
                  {telemetryPreview.payloadJson}
                </pre>
              )}

              {telemetryNotice && (
                <p
                  className={`text-[11px] ${
                    telemetryNotice === "skipped"
                      ? "text-accent-warm"
                      : "text-accent-emerald"
                  }`}
                >
                  {telemetryNotice === "flushed"
                    ? tg("monitor.telemetryFlushed")
                    : telemetryNotice === "skipped"
                      ? tg("monitor.telemetrySkipped")
                      : tg("monitor.telemetrySaved")}
                </p>
              )}
            </section>
          </>
        )}
          </>
        )}
      </div>
    </Drawer>
  );
}
