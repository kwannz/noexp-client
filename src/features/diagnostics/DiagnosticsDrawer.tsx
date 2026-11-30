import { RefreshCw } from "lucide-react";
import { Badge, Button, Drawer } from "@/ui/primitives";
import { useDiagnosticsStore } from "@/features/diagnostics/store";

export function DiagnosticsDrawer() {
  const { open, loading, error, selectedRunId, events, close, refresh } =
    useDiagnosticsStore();

  return (
    <Drawer
      open={open}
      onClose={close}
      title="Diagnostics"
      subtitle={selectedRunId ? `Run ${selectedRunId}` : "Recent run timeline"}
      widthClass="w-[520px]"
    >
      <div className="flex flex-col gap-3">
        <div className="flex items-center justify-between">
          <Badge variant="neutral">{events.length} events</Badge>
          <Button
            size="sm"
            variant="outline"
            disabled={loading}
            onClick={() => void refresh()}
          >
            <RefreshCw className="h-3.5 w-3.5" />
            Refresh
          </Button>
        </div>

        {error && (
          <div className="rounded-lg border border-rose-500/30 bg-rose-500/10 px-3 py-2 text-xs text-rose-400">
            {error}
          </div>
        )}

        {events.length === 0 && !loading ? (
          <div className="rounded-lg border border-dashed border-[var(--border-subtle)] px-4 py-8 text-center text-xs text-[var(--text-muted)]">
            No trace events recorded yet.
          </div>
        ) : (
          <ul className="space-y-2">
            {events.map((ev) => (
              <li
                key={`${ev.runId}-${ev.seq}`}
                className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-3 py-2 text-xs"
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="font-medium text-[var(--text-primary)]">
                    {ev.phase} · {ev.event}
                  </span>
                  <span className="font-mono text-[11px] text-[var(--text-muted)]">
                    T{ev.turn}/A{ev.attempt}/S{ev.step}
                  </span>
                </div>
                {ev.summary && (
                  <p className="mt-1 text-[var(--text-secondary)]">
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
        )}
      </div>
    </Drawer>
  );
}
