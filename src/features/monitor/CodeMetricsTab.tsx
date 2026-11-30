import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Code2,
  FileCode2,
  Gauge,
  Layers,
  Loader2,
  RefreshCw,
} from "lucide-react";
import type { CodeMetricsSnapshot } from "@/core/bindings";
import { extractErrorMessage } from "@/core/errors";
import { useGoalP3I18n } from "@/core/i18n/locales/goalP3Keys";
import { ipc } from "@/core/transport";
import { Badge, Button } from "@/ui/primitives";

export const KERNEL_LOC_LIMIT = 1500;
export const MAX_FILE_LOC_LIMIT = 1000;

export function computeLocBreakdown(snapshot: CodeMetricsSnapshot): Array<{
  id: "rust" | "ts" | "test";
  loc: number;
  pct: number;
}> {
  const denom = Math.max(1, snapshot.totalLoc);
  return [
    {
      id: "rust",
      loc: snapshot.rustLoc,
      pct: Math.round((snapshot.rustLoc / denom) * 100),
    },
    {
      id: "ts",
      loc: snapshot.tsLoc,
      pct: Math.round((snapshot.tsLoc / denom) * 100),
    },
    {
      id: "test",
      loc: snapshot.testLoc,
      pct: Math.round((snapshot.testLoc / denom) * 100),
    },
  ];
}

export function evaluateRule10Health(snapshot: CodeMetricsSnapshot): {
  kernelOk: boolean;
  kernelPct: number;
  maxFileOk: boolean;
  maxFilePct: number;
  completenessPct: number;
} {
  const kernelPct = Math.min(
    100,
    Math.round((snapshot.kernelLoc / KERNEL_LOC_LIMIT) * 100),
  );
  const maxFilePct = Math.min(
    100,
    Math.round((snapshot.maxFileLoc / MAX_FILE_LOC_LIMIT) * 100),
  );
  return {
    kernelOk: snapshot.kernelLoc <= KERNEL_LOC_LIMIT,
    kernelPct,
    maxFileOk: snapshot.maxFileLoc <= MAX_FILE_LOC_LIMIT,
    maxFilePct,
    completenessPct: Math.max(
      0,
      Math.min(100, Math.round(snapshot.completenessPct)),
    ),
  };
}

export function CodeMetricsTab() {
  const { t3 } = useGoalP3I18n();
  const [metrics, setMetrics] = useState<CodeMetricsSnapshot | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadMetrics = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const snap = await ipc.getCodeMetrics();
      setMetrics(snap);
    } catch (err) {
      setError(extractErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadMetrics();
  }, [loadMetrics]);

  const breakdown = useMemo(
    () => (metrics ? computeLocBreakdown(metrics) : []),
    [metrics],
  );
  const health = useMemo(
    () => (metrics ? evaluateRule10Health(metrics) : null),
    [metrics],
  );
  const maxReuseImports = useMemo(() => {
    if (!metrics || metrics.topReused.length === 0) return 1;
    return Math.max(1, ...metrics.topReused.map((r) => r.importCount));
  }, [metrics]);

  return (
    <div data-testid="monitor-code-metrics-tab" className="space-y-3.5">
      <div className="flex items-center justify-between gap-2">
        <span className="font-mono text-[10.5px] text-ink-muted">
          {metrics?.generatedAt
            ? metrics.generatedAt.slice(0, 19).replace("T", " ")
            : ""}
        </span>
        <Button
          size="xs"
          variant="outline"
          disabled={loading}
          onClick={() => void loadMetrics()}
        >
          <RefreshCw
            className={loading ? "h-3 w-3 animate-spin" : "h-3 w-3"}
          />
          {t3("codeMetrics.refresh")}
        </Button>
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

      {loading && !metrics ? (
        <div className="flex items-center justify-center gap-2 py-10 text-xs text-ink-muted">
          <Loader2 className="h-4 w-4 animate-spin" />
          <span>{t3("codeMetrics.refresh")}</span>
        </div>
      ) : metrics && health ? (
        <>
          {/* KPI Summary Grid */}
          <div className="grid grid-cols-2 sm:grid-cols-3 gap-2">
            <div className="rounded-xl border border-hairline bg-surface p-2.5">
              <div className="flex items-center gap-1 text-[11px] text-ink-muted">
                <Code2 className="h-3 w-3 text-accent-cool" />
                <span>{t3("codeMetrics.totalLoc")}</span>
              </div>
              <div className="mt-1 font-mono text-[17px] font-semibold tabular-nums text-ink-primary">
                {metrics.totalLoc.toLocaleString()}
              </div>
              <div className="text-[10.5px] text-ink-muted">
                {t3("codeMetrics.totalFiles", { count: metrics.totalFiles })}
              </div>
            </div>

            <div className="rounded-xl border border-hairline bg-surface p-2.5">
              <div className="flex items-center gap-1 text-[11px] text-ink-muted">
                <Layers className="h-3 w-3 text-accent-warm" />
                <span>{t3("codeMetrics.kernelBudget")}</span>
              </div>
              <div className="mt-1 flex items-center gap-1.5">
                <span className="font-mono text-[15px] font-semibold tabular-nums text-ink-primary">
                  {metrics.kernelLoc}
                </span>
                <Badge variant={health.kernelOk ? "emerald" : "danger"}>
                  {health.kernelPct}%
                </Badge>
              </div>
              <div className="text-[10.5px] text-ink-muted">
                {t3("codeMetrics.kernelLimit", { loc: metrics.kernelLoc })}
              </div>
            </div>

            <div className="rounded-xl border border-hairline bg-surface p-2.5 col-span-2 sm:col-span-1">
              <div className="flex items-center gap-1 text-[11px] text-ink-muted">
                <Gauge className="h-3 w-3 text-accent-emerald" />
                <span>{t3("codeMetrics.completeness")}</span>
              </div>
              <div className="mt-1 font-mono text-[17px] font-semibold tabular-nums text-accent-emerald">
                {health.completenessPct}%
              </div>
              <div className="mt-1 h-1.5 w-full overflow-hidden rounded-full bg-subtle">
                <div
                  className="h-full bg-accent-emerald transition-all"
                  style={{ width: `${health.completenessPct}%` }}
                />
              </div>
            </div>
          </div>

          {/* Max File Ceiling Card */}
          <div className="rounded-xl border border-hairline bg-surface p-3 space-y-1.5 text-xs">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5 font-medium text-ink-primary">
                <FileCode2 className="h-3.5 w-3.5 text-accent-warm" />
                <span>{t3("codeMetrics.maxFile")}</span>
              </div>
              <Badge variant={health.maxFileOk ? "emerald" : "danger"}>
                {t3("codeMetrics.maxFileLimit", { loc: metrics.maxFileLoc })}
              </Badge>
            </div>
            <div className="font-mono text-[11px] text-ink-secondary truncate">
              {metrics.maxFilePath}
            </div>
            <div className="h-1.5 w-full overflow-hidden rounded-full bg-subtle">
              <div
                className={
                  health.maxFileOk
                    ? "h-full bg-accent-cool transition-all"
                    : "h-full bg-accent-rose transition-all"
                }
                style={{ width: `${health.maxFilePct}%` }}
              />
            </div>
          </div>

          {/* LOC Distribution Bars */}
          <section className="rounded-xl border border-hairline bg-surface p-3 space-y-2 text-xs">
            <div className="font-semibold text-ink-primary">
              {t3("codeMetrics.locBreakdown")}
            </div>
            <div className="space-y-1.5">
              {breakdown.map((row) => (
                <div key={row.id} className="space-y-0.5 text-[11px]">
                  <div className="flex items-center justify-between font-mono text-ink-secondary">
                    <span>
                      {row.id === "rust"
                        ? t3("codeMetrics.rustLoc")
                        : row.id === "ts"
                          ? t3("codeMetrics.tsLoc")
                          : t3("codeMetrics.testLoc")}
                    </span>
                    <span className="tabular-nums text-ink-muted">
                      {row.loc.toLocaleString()} ({row.pct}%)
                    </span>
                  </div>
                  <div className="h-2 w-full overflow-hidden rounded-full bg-subtle">
                    <div
                      className={
                        row.id === "rust"
                          ? "h-full bg-accent-warm"
                          : row.id === "ts"
                            ? "h-full bg-accent-cool"
                            : "h-full bg-accent-emerald"
                      }
                      style={{ width: `${Math.max(3, row.pct)}%` }}
                    />
                  </div>
                </div>
              ))}
            </div>
          </section>

          {/* Top Reused Shared Modules Heat Table */}
          <section className="rounded-xl border border-hairline bg-surface p-3 space-y-2 text-xs">
            <div className="flex items-center justify-between">
              <span className="font-semibold text-ink-primary">
                {t3("codeMetrics.reuseTitle")}
              </span>
              <Badge variant="cool">{metrics.topReused.length}</Badge>
            </div>
            {metrics.topReused.length === 0 ? (
              <div className="rounded-lg border border-dashed border-hairline py-4 text-center text-ink-muted">
                {t3("codeMetrics.reuseEmpty")}
              </div>
            ) : (
              <ul className="space-y-1.5">
                {metrics.topReused.map((item) => {
                  const heatPct = Math.max(
                    6,
                    Math.round((item.importCount / maxReuseImports) * 100),
                  );
                  return (
                    <li
                      key={item.modulePath}
                      className="rounded-lg border border-hairline bg-elevated/50 p-2 space-y-1"
                    >
                      <div className="flex items-center justify-between gap-2 font-mono text-[11px]">
                        <span className="truncate text-ink-primary">
                          {item.modulePath}
                        </span>
                        <div className="flex items-center gap-1.5 shrink-0">
                          <Badge variant="cool">
                            {t3("codeMetrics.reuseImports", {
                              count: item.importCount,
                            })}
                          </Badge>
                          <span className="text-[10px] text-ink-muted">
                            {t3("codeMetrics.reuseLines", {
                              lines: item.lines,
                            })}
                          </span>
                        </div>
                      </div>
                      <div className="h-1.5 w-full overflow-hidden rounded-full bg-subtle">
                        <div
                          className="h-full bg-accent-cool/80"
                          style={{ width: `${heatPct}%` }}
                        />
                      </div>
                    </li>
                  );
                })}
              </ul>
            )}
          </section>
        </>
      ) : null}
    </div>
  );
}
