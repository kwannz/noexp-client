import { useMemo, useState } from "react";
import { Check, Copy, GitBranch, RefreshCw } from "lucide-react";
import type { RunTraceEvent } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { copyToClipboard } from "@/ui/utils";
import { Badge, Button, Drawer } from "@/ui/primitives";
import { useDiagnosticsStore } from "@/features/diagnostics/store";

export interface RunTraceGroup {
  runId: string;
  parentRunId: string | null;
  events: RunTraceEvent[];
  children: RunTraceGroup[];
}

export function buildRunTraceTree(events: RunTraceEvent[]): RunTraceGroup[] {
  const map = new Map<string, RunTraceGroup>();
  const order: string[] = [];

  for (const ev of events) {
    let group = map.get(ev.runId);
    if (!group) {
      group = {
        runId: ev.runId,
        parentRunId: ev.parentRunId ?? null,
        events: [],
        children: [],
      };
      map.set(ev.runId, group);
      order.push(ev.runId);
    } else if (!group.parentRunId && ev.parentRunId) {
      group.parentRunId = ev.parentRunId;
    }
    group.events.push(ev);
  }

  for (const g of map.values()) {
    g.events.sort((a, b) => a.seq - b.seq);
  }

  const roots: RunTraceGroup[] = [];
  for (const runId of order) {
    const group = map.get(runId)!;
    const parent = group.parentRunId ? map.get(group.parentRunId) : undefined;
    if (parent && parent.runId !== group.runId) {
      parent.children.push(group);
    } else {
      roots.push(group);
    }
  }
  return roots;
}

function RunTraceBranch({
  group,
  depth = 0,
  childLabel,
}: {
  group: RunTraceGroup;
  depth?: number;
  childLabel: string;
}) {
  return (
    <div
      className={depth > 0 ? "mt-2 ml-3 border-l border-hairline pl-3" : ""}
    >
      <div className="mb-1.5 flex items-center gap-1.5 text-[11px] font-mono text-ink-muted">
        {depth > 0 && <GitBranch className="h-3 w-3 text-accent-cool" />}
        {depth > 0 && <Badge variant="cool">{childLabel}</Badge>}
        <span className="truncate">{group.runId}</span>
      </div>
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
              <p className="mt-1 text-ink-secondary break-words">{ev.summary}</p>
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
          depth={depth + 1}
          childLabel={childLabel}
        />
      ))}
    </div>
  );
}

export function DiagnosticsDrawer() {
  const { t } = useI18n();
  const { open, loading, error, selectedRunId, events, close, refresh, openForRun } =
    useDiagnosticsStore();
  const [copied, setCopied] = useState(false);

  const tree = useMemo(() => buildRunTraceTree(events), [events]);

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
      widthClass="w-full sm:w-[520px]"
    >
      <div className="flex flex-col gap-3">
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <div className="flex items-center gap-1.5">
            <Badge variant="neutral">
              {t("diag.eventCount", { count: events.length })}
            </Badge>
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

        {error && (
          <div className="rounded-lg border border-accent-rose/30 bg-[var(--accent-rose-soft)] px-3 py-2 text-xs text-accent-rose">
            {error}
          </div>
        )}

        {tree.length === 0 && !loading ? (
          <div className="rounded-lg border border-dashed border-hairline px-4 py-8 text-center text-xs text-ink-muted">
            {t("diag.empty")}
          </div>
        ) : (
          <div className="space-y-3">
            {tree.map((group) => (
              <RunTraceBranch
                key={group.runId}
                group={group}
                childLabel={t("diag.childRun")}
              />
            ))}
          </div>
        )}
      </div>
    </Drawer>
  );
}
