import { useEffect, useRef, useState } from "react";
import {
  AlertCircle,
  ChevronDown,
  ChevronUp,
  FolderGit2,
  GitBranch,
  Loader2,
  Play,
  Server,
  Square,
  Terminal as TerminalIcon,
  Trash2,
} from "lucide-react";
import { describeAppError, describeErrorSummary } from "@/core/errors";
import { useI18n, type TranslateFn } from "@/core/i18n";
import { isImeComposing } from "@/ui/ime";
import { Badge, Button } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import {
  selectConversationTerminalEntries,
  useTerminalStore,
  type TerminalEntry,
} from "@/features/terminal/store";
import { TerminalOutput } from "@/features/terminal/TerminalOutput";

export interface TerminalPaneProps {
  /** Opens an address printed by `owner`'s command in that conversation's browser. */
  onOpenAddress?: (owner: string, url: string) => void;
  conversationId?: string | null;
  cwd?: string | null;
  branch?: string | null;
  className?: string;
  /** Set when the conversation works on an SSH host: commands run there, in its remote folder. */
  remote?: { profileId: string; label: string; dir: string | null } | null;
}

export function TerminalPane({
  onOpenAddress,
  conversationId = null,
  cwd = null,
  branch = null,
  className,
  remote = null,
}: TerminalPaneProps) {
  const { t: tr } = useI18n();
  const entries = useTerminalStore((s) => s.entries);
  const error = useTerminalStore((s) => s.streamError);
  const expandedOutputs = useTerminalStore((s) => s.expandedOutputs);
  const runCommand = useTerminalStore((s) => s.runCommand);
  const cancelActive = useTerminalStore((s) => s.cancelActive);
  const toggleFullOutput = useTerminalStore((s) => s.toggleFullOutput);
  const clearEntries = useTerminalStore((s) => s.clearEntries);
  const subscribeStream = useTerminalStore((s) => s.subscribeStream);

  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const draftKey = conversationId ?? "";
  const commandInput = drafts[draftKey] ?? "";
  const setCommandInput = (value: string) => setDrafts((previous) => ({ ...previous, [draftKey]: value }));
  const scrollRef = useRef<HTMLDivElement>(null);
  const paneRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void subscribeStream().then((fn) => {
      if (disposed) {
        fn();
      } else {
        unlisten = fn;
      }
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [subscribeStream]);

  const visibleEntries = selectConversationTerminalEntries(
    entries,
    conversationId,
  );

  useEffect(() => {
    const el = scrollRef.current;
    if (el) {
      el.scrollTop = el.scrollHeight;
    }
  }, [visibleEntries]);

  const active = visibleEntries.find((entry) => entry.conversationId === conversationId && entry.manualControl);
  const isRunning = Boolean(active);
  const isCancelling = active?.manualControl === "cancelling";

  // Stop disappears when the run ends; keyboard focus that was on it (or lost) goes back to the input.
  const wasRunning = useRef(isRunning);
  useEffect(() => {
    const ended = wasRunning.current && !isRunning;
    wasRunning.current = isRunning;
    const pane = paneRef.current, focused = document.activeElement;
    if (!ended || !pane || pane.closest("[inert]")) return;
    if (!focused || focused === document.body || pane.contains(focused)) inputRef.current?.focus({ preventScroll: true });
  }, [isRunning]);

  const handleRun = async () => {
    const trimmed = commandInput.trim();
    if (!trimmed || isRunning) return;
    setCommandInput("");
    await runCommand(remote ? {
      conversationId,
      cwd: remote.dir ? `${remote.label}:${remote.dir}` : remote.label,
      command: trimmed,
      remoteProfileId: remote.profileId,
    } : {
      conversationId,
      cwd,
      command: trimmed,
    });
  };

  return (
    <div
      ref={paneRef}
      data-testid="terminal-pane"
      className={cn(
        "flex h-full min-h-[260px] flex-col rounded-xl border border-hairline bg-surface overflow-hidden",
        className,
      )}
    >
      {/* Header */}
      <div className="flex items-center justify-between gap-2 px-3.5 py-2.5 border-b border-hairline bg-elevated/60">
        <div className="flex items-center gap-2 min-w-0">
          <TerminalIcon className="h-3.5 w-3.5 text-accent-cool shrink-0" />
          <span className="text-[12.5px] font-semibold text-ink-primary shrink-0">
            {tr("terminal.title")}
          </span>
          {remote ? (
            <Badge variant="cool" className="font-mono max-w-[240px]" data-testid="terminal-remote-host">
              <Server className="h-3 w-3 shrink-0" />
              <span className="truncate">{remote.dir ? `${remote.label}:${remote.dir}` : remote.label}</span>
            </Badge>
          ) : cwd ? (
            <Badge variant="neutral" className="font-mono max-w-[240px]">
              <FolderGit2 className="h-3 w-3 shrink-0" />
              <span className="truncate">{cwd}</span>
            </Badge>
          ) : (
            <span className="text-[11px] text-ink-muted truncate">
              {tr("terminal.noWorkspace")}
            </span>
          )}
          {branch && !remote && (
            <Badge variant="cool" className="font-mono shrink-0">
              <GitBranch className="h-3 w-3 shrink-0" />
              <span>{branch}</span>
            </Badge>
          )}
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          {isRunning && (
            <Badge variant="warm">
              <Loader2 className="h-3 w-3 animate-spin" />
              <span>{tr("terminal.runningBadge")}</span>
            </Badge>
          )}
          <Button
            type="button"
            variant="ghost"
            size="xs"
            disabled={visibleEntries.length === 0}
            onClick={() => clearEntries(conversationId)}
          >
            <Trash2 className="h-3 w-3" />
            <span>{tr("terminal.clearButton")}</span>
          </Button>
        </div>
      </div>

      {remote && (
        <p className="px-3.5 py-1.5 border-b border-hairline text-[11.5px] text-ink-secondary">
          {tr("env.remoteTerminalHint", { host: remote.label })}
        </p>
      )}

      {/* Global error banner */}
      {error != null && (
        <div className="flex items-center gap-2 px-3.5 py-2 border-b border-accent-rose/30 bg-[var(--accent-rose-soft)] text-[11.5px] text-accent-rose">
          <AlertCircle className="h-3.5 w-3.5 shrink-0" />
          <span className="break-all">{describeErrorSummary(error, tr)}</span>
        </div>
      )}

      {/* Output stream */}
      <div
        ref={scrollRef}
        className="flex-1 overflow-y-auto px-3.5 py-3 space-y-3 font-mono text-[12px] bg-canvas/70"
      >
        {visibleEntries.length === 0 ? (
          <div className="flex h-full min-h-[120px] items-center justify-center text-center font-sans text-[12px] text-ink-muted">
            {tr("terminal.empty")}
          </div>
        ) : (
          visibleEntries.map((entry) => (
            <TerminalEntryCard
              key={entry.execId}
              entry={entry}
              activeOwner={conversationId}
              onOpenAddress={onOpenAddress}
              expanded={expandedOutputs[entry.execId]}
              onToggleFullOutput={() => {
                if (entry.storedOutputId) {
                  void toggleFullOutput(entry.execId, entry.storedOutputId);
                }
              }}
            />
          ))
        )}
      </div>

      {/* Command input bar */}
      <div className="flex items-center gap-2 px-3 py-2.5 border-t border-hairline bg-elevated/40">
        <span className="font-mono text-[12px] text-accent-cool select-none">$</span>
        <input
          ref={inputRef}
          type="text"
          data-testid="terminal-command-input"
          value={commandInput}
          onChange={(e) => setCommandInput(e.target.value)}
          onKeyDown={(e) => {
            if (isImeComposing(e)) return;
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              if (!isRunning) {
                void handleRun();
              }
            }
          }}
          // Read-only rather than disabled: keyboard focus stays here so Tab reaches Stop.
          readOnly={isRunning}
          aria-label={tr("terminal.commandPlaceholder")}
          placeholder={tr("terminal.commandPlaceholder")}
          className="flex-1 min-w-0 bg-transparent font-mono text-[12.5px] text-ink-primary placeholder:text-ink-muted focus:outline-none read-only:opacity-50"
        />

        {isRunning ? (
          <Button
            type="button"
            variant="danger"
            size="sm"
            data-testid="terminal-stop-button"
            disabled={isCancelling}
            onClick={() => {
              if (active) void cancelActive(active.execId);
            }}
          >
            {isCancelling ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Square className="h-3 w-3 fill-current" />
            )}
            <span>{tr("terminal.stopButton")}</span>
          </Button>
        ) : (
          <Button
            type="button"
            variant="accent"
            size="sm"
            data-testid="terminal-run-button"
            disabled={!commandInput.trim()}
            onClick={() => {
              void handleRun();
            }}
          >
            <Play className="h-3 w-3 fill-current" />
            <span>{tr("terminal.runButton")}</span>
          </Button>
        )}
      </div>
    </div>
  );
}

/**
 * A stopped command already carries the Cancelled badge, so its failure line gives what the
 * backend said about the stop: for an SSH command, whether the remote process is gone or may
 * still be running. The general copy for a cancellation describes a stopped model reply.
 */
function describeEntryFailure(entry: TerminalEntry, tr: TranslateFn): string | null {
  if (entry.status !== "cancelled") return describeErrorSummary(entry.failure, tr);
  const view = describeAppError(entry.failure, tr);
  return view.detail ?? view.summary;
}

function TerminalEntryCard({
  entry,
  activeOwner,
  onOpenAddress,
  expanded,
  onToggleFullOutput,
}: {
  entry: TerminalEntry;
  activeOwner: string | null;
  onOpenAddress?: TerminalPaneProps["onOpenAddress"];
  expanded?: {
    open: boolean;
    loading: boolean;
    content: string | null;
    error: unknown;
  };
  onToggleFullOutput: () => void;
}) {
  const { t: tr } = useI18n();
  // A loopback address printed on an SSH host is that host's, not this machine's: forward it first.
  const addressProps = { entryOwner: entry.conversationId, activeOwner, onOpen: entry.remoteProfileId ? undefined : onOpenAddress };
  // ToolSelectionQuote names this command when its output is added to the owning task's draft.
  const quoteOrigin = [`$ ${(entry.command || entry.execId).split("\n", 1)[0]}`, entry.cwd].filter(Boolean).join(" · ");
  const exitVariant =
    entry.status === "running"
      ? "warm"
      : entry.status === "cancelled"
        ? "neutral"
        : entry.exitCode === 0
          ? "emerald"
          : "danger";

  return (
    <div className="rounded-lg border border-hairline bg-surface/90 p-2.5 space-y-1.5">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-1.5 min-w-0">
          <span className="text-accent-cool select-none">$</span>
          <span className="text-ink-primary font-medium truncate">
            {entry.command || entry.execId}
          </span>
        </div>

        <div className="flex items-center gap-1.5 shrink-0 font-sans">
          {entry.durationMs !== null && (
            <span className="font-mono text-[10.5px] text-ink-muted tabular-nums">
              {entry.durationMs}ms
            </span>
          )}
          <Badge variant={exitVariant}>
            {entry.status === "running"
              ? tr("terminal.runningBadge")
              : entry.status === "cancelled"
                ? tr("terminal.cancelledBadge")
                : entry.exitCode !== null
                  ? tr("terminal.exitCode", { code: entry.exitCode })
                  : "ERR"}
          </Badge>
        </div>
      </div>

      {entry.stdout && (
        <pre data-quote-owner={entry.conversationId ?? undefined} data-quote-origin={quoteOrigin} className="whitespace-pre-wrap break-words text-[11.5px] leading-relaxed text-ink-primary bg-canvas/60 rounded-md px-2.5 py-2 border border-hairline/60 max-h-[260px] overflow-y-auto">
          <TerminalOutput {...addressProps} text={entry.stdout} />
        </pre>
      )}

      {entry.stderr && (
        <pre data-quote-owner={entry.conversationId ?? undefined} data-quote-origin={quoteOrigin} className="whitespace-pre-wrap break-words text-[11.5px] leading-relaxed text-accent-rose bg-[var(--accent-rose-soft)]/50 rounded-md px-2.5 py-2 border border-accent-rose/25 max-h-[220px] overflow-y-auto">
          <TerminalOutput {...addressProps} text={entry.stderr} />
        </pre>
      )}

      {entry.stopFoundNothing && (
        <div role="alert" data-testid="terminal-stop-found-nothing" className="flex items-center gap-1.5 font-sans text-[11.5px] text-accent-rose">
          <AlertCircle className="h-3.5 w-3.5 shrink-0" />
          <span>{tr("terminal.stopFoundNothing")}</span>
        </div>
      )}

      {entry.errorMessage && (
        <div className="flex items-center gap-1.5 font-sans text-[11.5px] text-accent-rose">
          <AlertCircle className="h-3.5 w-3.5 shrink-0" />
          <span className="break-all">{entry.errorMessage}</span>
        </div>
      )}
      {entry.failure != null && (
        <div className="flex items-center gap-1.5 font-sans text-[11.5px] text-accent-rose">
          <AlertCircle className="h-3.5 w-3.5 shrink-0" />
          <span className="break-all">{describeEntryFailure(entry, tr)}</span>
        </div>
      )}

      {entry.storedOutputId && (
        <div className="pt-1 font-sans space-y-1.5">
          <Button
            type="button"
            variant="outline"
            size="xs"
            data-testid="terminal-view-full-output"
            onClick={onToggleFullOutput}
          >
            {expanded?.loading ? (
              <Loader2 className="h-3 w-3 animate-spin" />
            ) : expanded?.open ? (
              <ChevronUp className="h-3 w-3" />
            ) : (
              <ChevronDown className="h-3 w-3" />
            )}
            <span>
              {expanded?.loading
                ? tr("terminal.loadingOutput")
                : expanded?.open
                  ? tr("terminal.hideFullOutput")
                  : tr("terminal.viewFullOutput")}
            </span>
          </Button>

          {expanded?.open && expanded.error != null && (
            <div className="text-[11px] text-accent-rose">{describeErrorSummary(expanded.error, tr)}</div>
          )}

          {expanded?.open && expanded.content !== null && (
            <pre data-quote-owner={entry.conversationId ?? undefined} data-quote-origin={quoteOrigin} className="whitespace-pre-wrap break-words font-mono text-[11px] leading-relaxed text-ink-primary bg-canvas rounded-md px-2.5 py-2 border border-hairline max-h-[360px] overflow-y-auto">
              <TerminalOutput {...addressProps} text={expanded.content} />
            </pre>
          )}
        </div>
      )}
    </div>
  );
}
