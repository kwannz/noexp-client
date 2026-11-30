import { useCallback, useMemo, useState } from "react";
import {
  AlertTriangle,
  Bot,
  Check,
  ChevronDown,
  ChevronRight,
  Clock,
  Copy,
  GitBranch,
  Hammer,
  RefreshCw,
  RotateCcw,
  Search,
  ShieldCheck,
  Terminal,
  Wrench,
} from "lucide-react";
import { useI18n } from "@/core/i18n";
import {
  BUILTIN_DELEGATE_ROLES,
  getDelegateRoleBadgeVariant,
  useStage6I18n,
  type Stage6Key,
} from "@/core/i18n/stage6Keys";
import { copyToClipboard } from "@/ui/utils";
import { Badge, Button, Drawer } from "@/ui/primitives";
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

function outcomeBadgeVariant(
  outcome: RunTraceOutcome,
): "emerald" | "danger" | "neutral" | "warm" {
  switch (outcome) {
    case "completed":
      return "emerald";
    case "failed":
      return "danger";
    case "cancelled":
      return "neutral";
    case "running":
    default:
      return "warm";
  }
}

function outcomeKey(outcome: RunTraceOutcome): Stage6Key {
  switch (outcome) {
    case "completed":
      return "diag.status.completed";
    case "failed":
      return "diag.status.failed";
    case "cancelled":
      return "diag.status.cancelled";
    case "running":
    default:
      return "diag.status.running";
  }
}

function formatDuration(
  durationMs: number | null,
  ts: (key: Stage6Key, vars?: Record<string, string | number>) => string,
): string | null {
  if (durationMs === null) return null;
  if (durationMs < 1000) {
    return ts("diag.durationMs", { ms: Math.round(durationMs) });
  }
  return ts("diag.durationSec", { sec: (durationMs / 1000).toFixed(1) });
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
  const { ts, roleLabel } = useStage6I18n();
  const isCollapsed = collapsedIds.has(group.runId);
  const durationLabel = formatDuration(group.durationMs, ts);
  const roleVariant = getDelegateRoleBadgeVariant(group.normalizedRole);

  return (
    <div
      data-run-id={group.runId}
      data-run-depth={group.depth}
      data-run-role={group.normalizedRole}
      className={
        group.depth > 0 ? "mt-2 ml-3 border-l border-hairline pl-3" : ""
      }
    >
      <div className="mb-1.5 rounded-lg border border-hairline bg-surface/80 px-2.5 py-2">
        <div className="flex items-start justify-between gap-2">
          <button
            type="button"
            aria-expanded={!isCollapsed}
            aria-label={ts("diag.toggleBranch")}
            onClick={() => onToggleCollapse(group.runId)}
            className="flex items-center gap-1.5 min-w-0 text-left hover:text-ink-primary transition-colors"
          >
            {isCollapsed ? (
              <ChevronRight className="h-3.5 w-3.5 text-ink-muted shrink-0" />
            ) : (
              <ChevronDown className="h-3.5 w-3.5 text-ink-muted shrink-0" />
            )}
            {group.depth > 0 && (
              <GitBranch className="h-3 w-3 text-accent-cool shrink-0" />
            )}
            <Badge variant={group.isRoot ? "neutral" : "cool"}>
              {group.isRoot
                ? ts("diag.rootRun")
                : `${childLabel} · ${ts("diag.depthLabel", { depth: group.depth })}`}
            </Badge>
            <Badge variant={roleVariant}>
              <RoleIcon role={group.normalizedRole} />
              <span>{roleLabel(group.role, group.isRoot)}</span>
            </Badge>
            {group.isRework && (
              <Badge variant="warm">
                <RotateCcw className="h-2.5 w-2.5" />
                <span>
                  {ts("diag.reworkRound", { round: group.reworkRound })}
                </span>
              </Badge>
            )}
            <Badge variant={outcomeBadgeVariant(group.outcome)}>
              {ts(outcomeKey(group.outcome))}
            </Badge>
          </button>

          <div className="flex items-center gap-1.5 shrink-0 text-[10.5px] font-mono text-ink-muted tabular-nums">
            {durationLabel && (
              <span className="inline-flex items-center gap-0.5">
                <Clock className="h-2.5 w-2.5" />
                {durationLabel}
              </span>
            )}
            <span>
              {ts("diag.eventsSummary", { count: group.events.length })}
            </span>
          </div>
        </div>

        <div className="mt-1 flex flex-wrap items-center gap-1.5 pl-5 text-[10.5px] font-mono text-ink-muted">
          <span className="truncate max-w-[260px]">{group.runId}</span>
          {group.maxAttempt > 1 && !group.isRework && (
            <Badge variant="neutral">
              {ts("diag.attemptBadge", { attempt: group.maxAttempt })}
            </Badge>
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
              <li
                key={`${ev.runId}-${ev.seq}`}
                className="rounded-lg border border-hairline bg-elevated/60 px-3 py-2 text-xs"
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="font-medium text-ink-primary">
                    {ev.phase} · {ev.event}
                  </span>
                  <span className="font-mono text-[11px] text-ink-muted tabular-nums">
                    T{ev.turn}/A{ev.attempt}/S{ev.step}
                  </span>
                </div>
                {ev.summary && (
                  <p className="mt-1 text-ink-secondary break-words">
                    {ev.summary}
                  </p>
                )}
                {ev.errorCode && (
                  <div className="mt-1">
                    <Badge variant="danger">{ev.errorCode}</Badge>
                  </div>
                )}
              </li>
            ))}
          </ul>

          {group.children.map((child) => (
            <RunTraceBranch
              key={child.runId}
              group={child}
              childLabel={childLabel}
              collapsedIds={collapsedIds}
              onToggleCollapse={onToggleCollapse}
            />
          ))}
        </>
      )}
    </div>
  );
}

export function DiagnosticsDrawer() {
  const { t } = useI18n();
  const { ts, roleLabel } = useStage6I18n();
  const {
    open,
    loading,
    error,
    selectedRunId,
    events,
    close,
    refresh,
    openForRun,
  } = useDiagnosticsStore();
  const [copied, setCopied] = useState(false);
  const [roleFilter, setRoleFilter] = useState<string>("all");
  const [errorsOnly, setErrorsOnly] = useState(false);
  const [reworkOnly, setReworkOnly] = useState(false);
  const [query, setQuery] = useState("");
  const [collapsedIds, setCollapsedIds] = useState<Set<string>>(
    () => new Set(),
  );

  const tree = useMemo(() => buildRunTraceTree(events), [events]);
  const summary = useMemo(() => summarizeRunTraceTree(tree), [tree]);
  const filteredTree = useMemo(
    () =>
      filterRunTraceTree(tree, {
        role: roleFilter,
        errorsOnly,
        reworkOnly,
        query,
      }),
    [tree, roleFilter, errorsOnly, reworkOnly, query],
  );

  const availableRoleTabs = useMemo(() => {
    const ordered = new Set<string>(["all", ...BUILTIN_DELEGATE_ROLES]);
    for (const r of summary.rolesPresent) {
      ordered.add(r);
    }
    return Array.from(ordered).filter(
      (r) =>
        r === "all" ||
        summary.rolesPresent.includes(r) ||
        r === roleFilter,
    );
  }, [summary.rolesPresent, roleFilter]);

  const handleToggleCollapse = useCallback((runId: string) => {
    setCollapsedIds((prev) => {
      const next = new Set(prev);
      if (next.has(runId)) {
        next.delete(runId);
      } else {
        next.add(runId);
      }
      return next;
    });
  }, []);

  const handleExpandAll = useCallback(() => {
    setCollapsedIds(new Set());
  }, []);

  const handleCollapseAll = useCallback(() => {
    setCollapsedIds(new Set(collectAllRunIds(tree)));
  }, [tree]);

  const handleCopyTrace = async () => {
    const payload = JSON.stringify(events, null, 2);
    if (await copyToClipboard(payload)) {
      setCopied(true);
      setTimeout(() => setCopied(false), 1600);
    }
  };

  return (
    <Drawer
      open={open}
      onClose={close}
      title={t("diag.title")}
      subtitle={
        selectedRunId
          ? t("diag.subtitleRun", { runId: selectedRunId })
          : t("diag.subtitle")
      }
      widthClass="w-full sm:w-[560px]"
    >
      <div className="flex flex-col gap-3">
        {/* Top stats + global actions */}
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <div className="flex items-center gap-1.5 flex-wrap">
            <Badge variant="neutral">
              {t("diag.eventCount", { count: events.length })}
            </Badge>
            {summary.subRuns > 0 && (
              <Badge variant="cool">
                <GitBranch className="h-2.5 w-2.5" />
                {ts("diag.delegatedCount", { count: summary.subRuns })}
              </Badge>
            )}
            {summary.errorRuns > 0 && (
              <Badge variant="danger">
                <AlertTriangle className="h-2.5 w-2.5" />
                {ts("diag.errorCount", { count: summary.errorRuns })}
              </Badge>
            )}
            {selectedRunId && (
              <Button
                size="xs"
                variant="ghost"
                onClick={() => void openForRun(null)}
              >
                {t("diag.clearFilter")}
              </Button>
            )}
          </div>
          <div className="flex items-center gap-1.5">
            {events.length > 0 && (
              <Button
                size="xs"
                variant="outline"
                onClick={() => void handleCopyTrace()}
              >
                {copied ? (
                  <Check className="h-3 w-3 text-accent-emerald" />
                ) : (
                  <Copy className="h-3 w-3" />
                )}
                {copied ? t("common.copied") : t("diag.copyTrace")}
              </Button>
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
              {t("diag.refresh")}
            </Button>
          </div>
        </div>

        {/* Filter bar: search + role filter + errors/rework toggles + expand/collapse */}
        {tree.length > 0 && (
          <div className="space-y-2 rounded-xl border border-hairline bg-subtle/40 p-2.5">
            <div className="flex items-center gap-2">
              <div className="relative flex-1 min-w-0">
                <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-ink-muted" />
                <input
                  type="text"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  placeholder={ts("diag.searchPlaceholder")}
                  className="h-7 w-full rounded-lg border border-hairline bg-surface pl-8 pr-2.5 text-xs text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none"
                />
              </div>
              <Button size="xs" variant="ghost" onClick={handleExpandAll}>
                {ts("diag.expandAll")}
              </Button>
              <Button size="xs" variant="ghost" onClick={handleCollapseAll}>
                {ts("diag.collapseAll")}
              </Button>
            </div>

            <div className="flex flex-wrap items-center gap-1.5">
              {availableRoleTabs.map((role) => (
                <button
                  key={role}
                  type="button"
                  onClick={() => setRoleFilter(role)}
                  className={`inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[11px] font-medium transition-colors ${
                    roleFilter === role
                      ? "border-accent-warm/50 bg-[var(--accent-warm-soft)] text-accent-warm"
                      : "border-hairline bg-surface text-ink-secondary hover:text-ink-primary"
                  }`}
                >
                  {role === "all"
                    ? ts("diag.filterAllRoles")
                    : roleLabel(role, role === "root")}
                </button>
              ))}

              <button
                type="button"
                aria-pressed={errorsOnly}
                onClick={() => setErrorsOnly((v) => !v)}
                className={`inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[11px] font-medium transition-colors ${
                  errorsOnly
                    ? "border-accent-rose/50 bg-[var(--accent-rose-soft)] text-accent-rose"
                    : "border-hairline bg-surface text-ink-secondary hover:text-ink-primary"
                }`}
              >
                <AlertTriangle className="h-2.5 w-2.5" />
                {ts("diag.filterErrorsOnly")}
              </button>

              {summary.reworkRuns > 0 && (
                <button
                  type="button"
                  aria-pressed={reworkOnly}
                  onClick={() => setReworkOnly((v) => !v)}
                  className={`inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[11px] font-medium transition-colors ${
                    reworkOnly
                      ? "border-accent-warm/50 bg-[var(--accent-warm-soft)] text-accent-warm"
                      : "border-hairline bg-surface text-ink-secondary hover:text-ink-primary"
                  }`}
                >
                  <RotateCcw className="h-2.5 w-2.5" />
                  {ts("diag.filterReworkOnly")}
                </button>
              )}
            </div>
          </div>
        )}

        {error && (
          <div className="rounded-lg border border-accent-rose/30 bg-[var(--accent-rose-soft)] px-3 py-2 text-xs text-accent-rose">
            {error}
          </div>
        )}

        {tree.length === 0 && !loading ? (
          <div className="rounded-lg border border-dashed border-hairline px-4 py-8 text-center text-xs text-ink-muted">
            {t("diag.empty")}
          </div>
        ) : filteredTree.length === 0 ? (
          <div className="rounded-lg border border-dashed border-hairline px-4 py-8 text-center text-xs text-ink-muted">
            {ts("diag.noMatchingRuns")}
          </div>
        ) : (
          <div className="space-y-3">
            {filteredTree.map((group) => (
              <RunTraceBranch
                key={group.runId}
                group={group}
                childLabel={t("diag.childRun")}
                collapsedIds={collapsedIds}
                onToggleCollapse={handleToggleCollapse}
              />
            ))}
          </div>
        )}
      </div>
    </Drawer>
  );
}
