/**
 * 职责：多智能体运行追踪树展示、角色/错误/返工筛选与运行环境自检报告抽屉。
 * 边界与依赖：依赖 `@/ui/EntityDrawer`（`EntityDrawer`、`FilterSearchBar`）、`@/ui/primitives`、`./store` 与 `./traceTree`。
 * 核心不变量/约束：保留 `buildRunTraceTree` 导出契约与全部 `data-run-*` 节点标注；问题上报关闭抽屉调用 `onClose()` 而非 `window.close()`。
 */
import { useCallback, useMemo, useState } from "react";
import {
  AlertTriangle,
  Bot,
  Bug,
  Check,
  ChevronDown,
  ChevronRight,
  Clock,
  Copy,
  GitBranch,
  Hammer,
  RotateCcw,
  Search,
  ShieldCheck,
  Terminal,
  Wrench,
} from "lucide-react";
import { describeAppError, describeErrorSummary, type ReportContext } from "@/core/errors";
import { useI18n, type TranslateFn, type TranslationKey } from "@/core/i18n";
import {
  BUILTIN_DELEGATE_ROLES,
  formatDelegateRoleLabel,
  getDelegateRoleBadgeVariant,
} from "@/core/delegateRoles";
import { EntityDrawer, FilterSearchBar } from "@/ui/EntityDrawer";
import { Badge, Button } from "@/ui/primitives";
import { statusTone } from "@/ui/status";
import { copyToClipboard } from "@/ui/utils";
import { useDiagnosticsStore } from "@/features/diagnostics/store";
import {
  buildRunTraceTree,
  collectAllRunIds,
  filterRunTraceTree,
  summarizeRunTraceTree,
  type RunTraceGroup,
  type RunTraceOutcome,
} from "@/features/diagnostics/traceTree";

export { buildRunTraceTree, type RunTraceGroup };

function RoleIcon({ role }: { role: string }) {
  switch (role) {
    case "researcher":
      return <Search className="h-2.5 w-2.5" />;
    case "operator":
      return <Terminal className="h-2.5 w-2.5" />;
    case "builder":
      return <Hammer className="h-2.5 w-2.5" />;
    case "verifier":
      return <ShieldCheck className="h-2.5 w-2.5" />;
    case "general":
      return <Wrench className="h-2.5 w-2.5" />;
    default:
      return <Bot className="h-2.5 w-2.5" />;
  }
}

const OUTCOME_KEY: Record<RunTraceOutcome, TranslationKey> = {
  completed: "diag.status.completed",
  failed: "diag.status.failed",
  cancelled: "diag.status.cancelled",
  running: "diag.status.running",
};

function formatDuration(ms: number | null, t: TranslateFn): string | null {
  if (ms === null) return null;
  return ms < 1000 ? t("diag.durationMs", { ms: Math.round(ms) }) : t("diag.durationSec", { sec: (ms / 1000).toFixed(1) });
}

function RunTraceBranch({
  group,
  childLabel,
  collapsedIds,
  onToggleCollapse,
}: {
  group: RunTraceGroup;
  childLabel: string;
  collapsedIds: ReadonlySet<string>;
  onToggleCollapse: (runId: string) => void;
}) {
  const { t } = useI18n();
  const isCollapsed = collapsedIds.has(group.runId);
  const durationLabel = formatDuration(group.durationMs, t);

  return (
    <div
      data-run-id={group.runId}
      data-run-depth={group.depth}
      data-run-role={group.normalizedRole}
      className={group.depth > 0 ? "mt-2 ml-3 border-l border-hairline pl-3" : ""}
    >
      <div className="mb-1.5 rounded-lg border border-hairline bg-surface/80 px-2.5 py-2">
        <div className="flex items-start justify-between gap-2">
          <button
            type="button"
            aria-expanded={!isCollapsed}
            aria-label={t("diag.toggleBranch")}
            onClick={() => onToggleCollapse(group.runId)}
            className="flex items-center gap-1.5 min-w-0 text-left hover:text-ink-primary transition-colors"
          >
            {isCollapsed ? <ChevronRight className="h-3.5 w-3.5 text-ink-muted shrink-0" /> : <ChevronDown className="h-3.5 w-3.5 text-ink-muted shrink-0" />}
            {group.depth > 0 && <GitBranch className="h-3 w-3 text-accent-cool shrink-0" />}
            <Badge variant={group.isRoot ? "neutral" : "cool"}>
              {group.isRoot ? t("diag.rootRun") : `${childLabel} · ${t("diag.depthLabel", { depth: group.depth })}`}
            </Badge>
            <Badge variant={getDelegateRoleBadgeVariant(group.normalizedRole)}>
              <RoleIcon role={group.normalizedRole} />
              <span>{formatDelegateRoleLabel(t, group.role, group.isRoot)}</span>
            </Badge>
            {group.isRework && (
              <Badge variant="warm">
                <RotateCcw className="h-2.5 w-2.5" />
                <span>{t("diag.reworkRound", { round: group.reworkRound })}</span>
              </Badge>
            )}
            <Badge variant={statusTone(group.outcome)}>{t(OUTCOME_KEY[group.outcome])}</Badge>
          </button>
          <div className="flex items-center gap-1.5 shrink-0 text-[10.5px] font-mono text-ink-muted tabular-nums">
            {durationLabel && (
              <span className="inline-flex items-center gap-0.5">
                <Clock className="h-2.5 w-2.5" />
                {durationLabel}
              </span>
            )}
            <span>{t("diag.eventsSummary", { count: group.events.length })}</span>
          </div>
        </div>

        <div className="mt-1 flex flex-wrap items-center gap-1.5 pl-5 text-[10.5px] font-mono text-ink-muted">
          <span className="truncate max-w-[260px]">{group.runId}</span>
          {group.maxAttempt > 1 && !group.isRework && (
            <Badge variant="neutral">{t("diag.attemptBadge", { attempt: group.maxAttempt })}</Badge>
          )}
          {group.errorCodes.map((code) => (
            <Badge key={code} variant="danger">
              <AlertTriangle className="h-2.5 w-2.5" />
              {code}
            </Badge>
          ))}
        </div>
      </div>

      {!isCollapsed && (
        <>
          <ul className="space-y-1.5">
            {group.events.map((ev) => (
              <li key={`${ev.runId}-${ev.seq}`} className="rounded-lg border border-hairline bg-elevated/60 px-3 py-2 text-xs">
                <div className="flex items-center justify-between gap-2">
                  <span className="font-medium text-ink-primary">{ev.phase} · {ev.event}</span>
                  <span className="font-mono text-[11px] text-ink-muted tabular-nums">T{ev.turn}/A{ev.attempt}/S{ev.step}</span>
                </div>
                {ev.summary && <p className="mt-1 text-ink-secondary break-words">{ev.summary}</p>}
                {ev.errorCode && <div className="mt-1"><Badge variant="danger">{ev.errorCode}</Badge></div>}
              </li>
            ))}
          </ul>
          {group.children.map((child) => (
            <RunTraceBranch key={child.runId} group={child} childLabel={childLabel} collapsedIds={collapsedIds} onToggleCollapse={onToggleCollapse} />
          ))}
        </>
      )}
    </div>
  );
}

export function DiagnosticsDrawer({
  open,
  onClose,
  embedded = false,
  onReportIssue,
}: {
  open: boolean;
  onClose: () => void;
  embedded?: boolean;
  onReportIssue?: (prefill: ReportContext) => void;
}) {
  const { t } = useI18n();
  const {
    loading,
    error,
    selectedRunId,
    selectedConversationId,
    events,
    diagnoseReport,
    diagnoseLoading,
    diagnoseError,
    refresh,
    loadForRun,
    runDiagnose,
  } = useDiagnosticsStore();

  const [copied, setCopied] = useState(false);
  const [roleFilter, setRoleFilter] = useState<string>("all");
  const [errorsOnly, setErrorsOnly] = useState(false);
  const [reworkOnly, setReworkOnly] = useState(false);
  const [query, setQuery] = useState("");
  const [collapsedIds, setCollapsedIds] = useState<Set<string>>(() => new Set());

  const tree = useMemo(() => buildRunTraceTree(events), [events]);
  const summary = useMemo(() => summarizeRunTraceTree(tree), [tree]);
  const filteredTree = useMemo(
    () => filterRunTraceTree(tree, { role: roleFilter, errorsOnly, reworkOnly, query }),
    [tree, roleFilter, errorsOnly, reworkOnly, query],
  );

  const availableRoleTabs = useMemo(() => {
    const ordered = new Set<string>(["all", ...BUILTIN_DELEGATE_ROLES, ...summary.rolesPresent]);
    return Array.from(ordered).filter((r) => r === "all" || summary.rolesPresent.includes(r) || r === roleFilter);
  }, [summary.rolesPresent, roleFilter]);

  const handleToggleCollapse = useCallback((runId: string) => {
    setCollapsedIds((prev) => {
      const next = new Set(prev);
      if (next.has(runId)) next.delete(runId);
      else next.add(runId);
      return next;
    });
  }, []);

  const handleCopyTrace = async () => {
    if (await copyToClipboard(JSON.stringify(events, null, 2))) {
      setCopied(true);
      setTimeout(() => setCopied(false), 1600);
    }
  };

  return (
    <EntityDrawer
      open={open}
      onClose={onClose}
      embedded={embedded}
      title={t("diag.title")}
      subtitle={selectedRunId ? t("diag.subtitleRun", { runId: selectedRunId }) : t("diag.subtitle")}
      loading={loading}
      error={error}
      onRefresh={() => void refresh()}
      toolbar={
        <>
          <Badge variant="neutral">{t("diag.eventCount", { count: events.length })}</Badge>
          {summary.subRuns > 0 && (
            <Badge variant="cool">
              <GitBranch className="h-2.5 w-2.5" />
              {t("diag.delegatedCount", { count: summary.subRuns })}
            </Badge>
          )}
          {summary.errorRuns > 0 && (
            <Badge variant="danger">
              <AlertTriangle className="h-2.5 w-2.5" />
              {t("diag.errorCount", { count: summary.errorRuns })}
            </Badge>
          )}
          {(selectedRunId || selectedConversationId) && (
            <Button size="xs" variant="ghost" onClick={() => void loadForRun(null)}>
              {t("diag.clearFilter")}
            </Button>
          )}
          {events.length > 0 && (
            <Button size="xs" variant="outline" onClick={() => void handleCopyTrace()}>
              {copied ? <Check className="h-3 w-3 text-accent-emerald" /> : <Copy className="h-3 w-3" />}
              {copied ? t("common.copied") : t("diag.copyTrace")}
            </Button>
          )}
          {onReportIssue && (
            <Button
              size="xs"
              variant="outline"
              onClick={() => {
                const firstErr = events.find((e) => e.errorCode);
                onClose();
                onReportIssue({
                  runId: firstErr?.runId ?? selectedRunId,
                  conversationId:
                    firstErr?.conversationId ??
                    selectedConversationId ??
                    events.find((event) => event.runId === selectedRunId)?.conversationId ??
                    null,
                  errorCode: firstErr?.errorCode ?? null,
                });
              }}
            >
              <Bug className="h-3 w-3 text-accent-rose" />
              {t("toast.reportIssue")}
            </Button>
          )}
          <Button size="xs" variant="outline" disabled={diagnoseLoading} onClick={() => void runDiagnose()}>
            <ShieldCheck className="h-3 w-3 text-accent-emerald" />
            {diagnoseLoading ? t("diagnose.running") : t("diagnose.runCheck")}
          </Button>
        </>
      }
    >
      {(diagnoseReport || diagnoseError != null) && (
        <div className="rounded-xl border border-hairline bg-subtle/40 p-3 space-y-2">
          <div className="flex items-center justify-between gap-2">
            <span className="text-[12px] font-semibold text-ink-primary flex items-center gap-1.5">
              <ShieldCheck className="h-3.5 w-3.5 text-accent-emerald" />
              {t("diagnose.title")}
            </span>
            {diagnoseReport && (
              <Badge variant={diagnoseReport.overall === "ok" ? "emerald" : diagnoseReport.overall === "warn" ? "warm" : "danger"}>
                {t(`diagnose.status.${diagnoseReport.overall}`)}
              </Badge>
            )}
          </div>
          {diagnoseError != null && <div className="text-[11.5px] text-accent-rose">{describeErrorSummary(diagnoseError, t)}</div>}
          {diagnoseReport && (
            <ul className="space-y-1">
              {diagnoseReport.items.map((item) => {
                const failure = item.errorCode ? describeAppError({ code: item.errorCode, message: item.message }, t) : null;
                return (
                  <li key={item.subsystem} className="flex items-start justify-between gap-2 rounded-lg bg-canvas border border-hairline px-2.5 py-1.5 text-[11px]">
                    <div className="min-w-0">
                      <span className="font-mono font-medium text-ink-primary">{item.subsystem}</span>
                      <div className="text-ink-secondary break-words">
                        {failure ? (
                          <>
                            <div>{failure.summary}</div>
                            <div>{failure.nextStep}</div>
                            <details className="mt-1">
                              <summary className="cursor-pointer text-ink-muted">{t("diagnose.details")}</summary>
                              <pre className="mt-1 whitespace-pre-wrap break-words font-mono">{item.message}</pre>
                            </details>
                          </>
                        ) : (
                          item.message
                        )}
                      </div>
                    </div>
                    <div className="flex items-center gap-1 shrink-0">
                      {item.errorCode && <Badge variant="danger" className="font-mono text-[10px]">{item.errorCode}</Badge>}
                      <Badge variant={item.status === "ok" ? "emerald" : item.status === "warn" ? "warm" : "danger"}>
                        {t(`diagnose.status.${item.status}`)}
                      </Badge>
                    </div>
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      )}

      {tree.length > 0 && (
        <div className="space-y-2 rounded-xl border border-hairline bg-subtle/40 p-2.5">
          <FilterSearchBar
            query={query}
            onQueryChange={setQuery}
            placeholder={t("diag.searchPlaceholder")}
            chips={availableRoleTabs.map((role) => ({
              value: role,
              label: role === "all" ? t("common.allRoles") : formatDelegateRoleLabel(t, role, role === "root"),
            }))}
            activeChip={roleFilter}
            onChipChange={setRoleFilter}
            trailing={
              <div className="flex items-center gap-1">
                <Button size="xs" variant="ghost" onClick={() => setCollapsedIds(new Set())}>{t("diag.expandAll")}</Button>
                <Button size="xs" variant="ghost" onClick={() => setCollapsedIds(new Set(collectAllRunIds(tree)))}>{t("diag.collapseAll")}</Button>
              </div>
            }
          />
          <div className="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              aria-pressed={errorsOnly}
              onClick={() => setErrorsOnly((v) => !v)}
              className={`inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[11px] font-medium transition-colors ${
                errorsOnly ? "border-accent-rose/50 bg-[var(--accent-rose-soft)] text-accent-rose" : "border-hairline bg-surface text-ink-secondary hover:text-ink-primary"
              }`}
            >
              <AlertTriangle className="h-2.5 w-2.5" />
              {t("diag.filterErrorsOnly")}
            </button>
            {summary.reworkRuns > 0 && (
              <button
                type="button"
                aria-pressed={reworkOnly}
                onClick={() => setReworkOnly((v) => !v)}
                className={`inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[11px] font-medium transition-colors ${
                  reworkOnly ? "border-accent-warm/50 bg-[var(--accent-warm-soft)] text-accent-warm" : "border-hairline bg-surface text-ink-secondary hover:text-ink-primary"
                }`}
              >
                <RotateCcw className="h-2.5 w-2.5" />
                {t("diag.filterReworkOnly")}
              </button>
            )}
          </div>
        </div>
      )}

      {tree.length === 0 && !loading ? (
        <div className="rounded-lg border border-dashed border-hairline px-4 py-8 text-center text-xs text-ink-muted">{t("diag.empty")}</div>
      ) : filteredTree.length === 0 ? (
        <div className="rounded-lg border border-dashed border-hairline px-4 py-8 text-center text-xs text-ink-muted">{t("diag.noMatchingRuns")}</div>
      ) : (
        <div className="space-y-3">
          {filteredTree.map((group) => (
            <RunTraceBranch key={group.runId} group={group} childLabel={t("diag.childRun")} collapsedIds={collapsedIds} onToggleCollapse={handleToggleCollapse} />
          ))}
        </div>
      )}
    </EntityDrawer>
  );
}
