import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertCircle,
  AlertTriangle,
  BookmarkPlus,
  Check,
  FileDiff,
  GitCommitHorizontal,
  History,
  Loader2,
  Quote,
  RefreshCw,
  RotateCcw,
  Webhook,
} from "lucide-react";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { formatQuote } from "@/core/quote";
import { isImeComposing } from "@/ui/ime";
import { Badge, Button, Drawer, SegmentedControl } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import {
  isWorkspaceBound,
  useWorkspaceStore,
  useWorkspaceSnapshot,
} from "@/features/workspace/store";
import { WorkspaceHooksSection } from "@/features/workspace/WorkspaceHooksSection";
import { parseWorkspaceDiff } from "@/features/workspace/diff";

export interface WorkspaceDiffPanelProps {
  conversationId: string | null;
  active: boolean;
  mode?: "drawer" | "split";
  /** Adds a quoted changed line to the draft of the task that owns this workspace. */
  onQuote?: (quote: string) => void;
}

export interface DiffCheckpointDrawerProps {
  open: boolean;
  onClose: () => void;
  conversationId: string | null;
}

type DrawerTab = "diff" | "checkpoints" | "hooks";

export function WorkspaceDiffPanel({
  conversationId,
  active,
  mode = "drawer",
  onQuote,
}: WorkspaceDiffPanelProps) {
  const { t: tr } = useI18n();
  const { status, diffText, hooks, loadingDiff, loadingStatus, mutating, error } = useWorkspaceSnapshot(conversationId);
  const refreshDiff = useWorkspaceStore((s) => s.refreshDiff);
  const refreshStatus = useWorkspaceStore((s) => s.refreshStatus);
  const refreshHooks = useWorkspaceStore((s) => s.refreshHooks);
  const createCheckpoint = useWorkspaceStore((s) => s.createCheckpoint);
  const rollbackCheckpoint = useWorkspaceStore((s) => s.rollbackCheckpoint);

  const [tab, setTab] = useState<DrawerTab>("diff");
  const [checkpointLabel, setCheckpointLabel] = useState("");
  const [pendingRollbackId, setPendingRollbackId] = useState<string | null>(
    null,
  );
  const [actionNotice, setActionNotice] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    if (!conversationId) return;
    const current = await refreshStatus(conversationId);
    if (isWorkspaceBound(current)) {
      await Promise.all([refreshDiff(conversationId), refreshHooks(conversationId)]);
    }
  }, [conversationId, refreshDiff, refreshStatus, refreshHooks]);

  useEffect(() => {
    if (!active) return;
    setPendingRollbackId(null);
    setActionNotice(null);
    void refresh();
  }, [active, refresh]);

  const { rows, stats: diffStats } = useMemo(() => parseWorkspaceDiff(diffText), [diffText]);
  const [selection, setSelection] = useState<{ owner: string; row: (typeof rows)[number] } | null>(null);
  // A selection belongs to one task and one diff read; a refresh or task switch drops it.
  const selected = selection && selection.owner === conversationId && rows.includes(selection.row) ? selection.row : null;
  const anchor = selected?.anchor;
  const location = anchor && tr(selected.kind === "addition" ? "workspace.addedLine" : "workspace.removedLine", {
    path: /[\u0000-\u001f\u007f]/.test(anchor.path) ? JSON.stringify(anchor.path) : anchor.path,
    line: anchor.line,
  });
  const source = location && (anchor.revision ? `${location} · Git ${anchor.revision}` : location);
  const checkpoints = status?.checkpoints ?? [];

  const handleCreateCheckpoint = async () => {
    if (!conversationId || !checkpointLabel.trim() || mutating) return;
    setActionNotice(null);
    const created = await createCheckpoint(conversationId, checkpointLabel);
    if (created) {
      setCheckpointLabel("");
      setActionNotice(tr("workspace.checkpointCreated"));
    }
  };

  const handleConfirmRollback = async (checkpointId: string) => {
    if (!conversationId || mutating) return;
    setActionNotice(null);
    const ok = await rollbackCheckpoint(conversationId, checkpointId);
    if (ok) {
      setPendingRollbackId(null);
      setActionNotice(tr("workspace.rollbackDone"));
    }
  };

  if (loadingStatus || !isWorkspaceBound(status) || error) {
    return (
      <div className="flex min-h-40 flex-col items-center justify-center gap-3 p-6 text-center text-[12.5px] text-ink-muted">
        {loadingStatus ? (
          <div role="status" aria-label={tr("common.loading")}>
            <Loader2 className="h-5 w-5 animate-spin" />
          </div>
        ) : error ? (
          <>
            <div role="alert" className="flex items-center gap-2 text-accent-rose">
              <AlertCircle className="h-4 w-4 shrink-0" />
              <span className="break-words">{describeAppError(error, tr).summary} {describeAppError(error, tr).nextStep}</span>
            </div>
            <Button variant="ghost" size="sm" onClick={() => void refresh()}>
              <RefreshCw className="h-3.5 w-3.5" />
              {tr("workspace.refresh")}
            </Button>
          </>
        ) : (
          <>
            <FileDiff className="h-5 w-5" />
            <p>{tr("review.noWorkspaceBody")}</p>
          </>
        )}
      </div>
    );
  }

  return (
    <div
      className={cn(
        "space-y-4",
        mode === "split" && "h-full flex flex-col p-3.5 overflow-y-auto",
      )}
    >
        <div className="flex items-center justify-between gap-2">
          <SegmentedControl<DrawerTab>
            value={tab}
            onChange={(next) => {
              setTab(next);
              setPendingRollbackId(null);
            }}
            options={[
              {
                value: "diff",
                label: tr("workspace.tabDiff"),
                icon: <FileDiff className="h-3.5 w-3.5" />,
              },
              {
                value: "checkpoints",
                label: tr("workspace.tabCheckpoints", {
                  count: checkpoints.length,
                }),
                icon: <History className="h-3.5 w-3.5" />,
              },
              {
                value: "hooks",
                label: tr("workspace.tabHooks", {
                  count: hooks.length,
                }),
                icon: <Webhook className="h-3.5 w-3.5" />,
              },
            ]}
          />

          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={!conversationId || loadingDiff || mutating}
            onClick={() => void refresh()}
          >
            <RefreshCw
              className={cn("h-3.5 w-3.5", loadingDiff && "animate-spin")}
            />
            <span>{tr("workspace.refresh")}</span>
          </Button>
        </div>

        {actionNotice && (
          <div className="flex items-center gap-2 rounded-lg border border-accent-emerald/35 bg-[var(--accent-emerald-soft)] px-3 py-2 text-[12px] text-accent-emerald">
            <Check className="h-4 w-4 shrink-0" />
            <span>{actionNotice}</span>
          </div>
        )}

        {tab === "hooks" ? (
          <WorkspaceHooksSection
            conversationId={conversationId}
            onApproved={() => setActionNotice(tr("workspace.hooksApprovedNotice"))}
          />
        ) : tab === "diff" ? (
          <div className="space-y-3">
            <div className="flex flex-wrap items-center gap-2">
              <Badge variant="neutral">
                {tr("workspace.changedFiles", {
                  count:
                    status?.changedFiles.length ?? diffStats.filesChanged,
                })}
              </Badge>
              <Badge variant="emerald" className="font-mono">
                +{diffStats.additions}
              </Badge>
              <Badge variant="danger" className="font-mono">
                -{diffStats.deletions}
              </Badge>
            </div>

            {status && status.changedFiles.length > 0 && (
              <div className="flex flex-wrap gap-1.5">
                {status.changedFiles.map((file) => (
                  <span
                    key={file}
                    className="rounded-md border border-hairline bg-elevated px-2 py-0.5 font-mono text-[11px] text-ink-secondary"
                  >
                    {file}
                  </span>
                ))}
              </div>
            )}

            {loadingDiff ? (
              <div className="flex items-center justify-center py-10 text-ink-muted">
                <Loader2 className="h-5 w-5 animate-spin" />
              </div>
            ) : rows.length === 0 ? (
              <div className="rounded-xl border border-hairline bg-elevated/40 px-4 py-8 text-center text-[12.5px] text-ink-muted">
                {tr("workspace.diffEmpty")}
              </div>
            ) : (
              <div
                data-testid="workspace-diff-viewer"
                className="rounded-xl border border-hairline bg-canvas overflow-x-auto max-h-[58vh] overflow-y-auto font-mono text-[11.5px] leading-relaxed"
              >
                {rows.map((row, idx) => {
                  const style = cn(
                    "block min-w-full px-3 py-0.5 whitespace-pre text-left",
                    row.kind === "addition" && "bg-[var(--accent-emerald-soft)]/60 text-accent-emerald",
                    row.kind === "deletion" && "bg-[var(--accent-rose-soft)]/60 text-accent-rose",
                    row.kind === "hunk" && "bg-[var(--accent-cool-soft)]/50 text-accent-cool",
                    row.kind === "header" && "font-semibold text-ink-primary bg-subtle/60",
                    row.kind === "plain" && "text-ink-secondary",
                    row === selected && "ring-1 ring-inset ring-accent-cool",
                  );
                  if (!row.anchor || !onQuote || !conversationId || mutating) {
                    return <div key={idx} className={style}>{row.text || " "}</div>;
                  }
                  return (
                    <button key={idx} type="button" aria-pressed={row === selected} className={style}
                      onClick={() => {
                        setSelection(row === selected ? null : { owner: conversationId, row });
                        setActionNotice(null);
                      }}>
                      <span className="mr-3 inline-block min-w-[3ch] text-right opacity-70">{row.anchor.line}</span>
                      {row.text}
                    </button>
                  );
                })}
              </div>
            )}
            {source && selected && onQuote && !loadingDiff && !mutating && (
              <div className="flex flex-wrap items-center gap-2 rounded-lg bg-elevated px-3 py-2">
                <span className="min-w-0 flex-1 break-words text-xs text-ink-secondary" title={source}>
                  {location}{anchor?.revision && ` · Git ${anchor.revision.slice(0, 12)}`}
                </span>
                <Button type="button" size="sm" variant="accent" onClick={() => {
                  onQuote(formatQuote(source, selected.text));
                  setSelection(null);
                  setActionNotice(tr("workspace.quoteAdded"));
                }}>
                  <Quote className="h-3.5 w-3.5" />
                  {tr("workspace.quoteLine")}
                </Button>
              </div>
            )}
          </div>
        ) : (
          <div className="space-y-4">
            {/* Save new checkpoint */}
            <div className="flex items-center gap-2">
              <input
                type="text"
                data-testid="checkpoint-label-input"
                value={checkpointLabel}
                onChange={(e) => setCheckpointLabel(e.target.value)}
                onKeyDown={(e) => {
                  if (isImeComposing(e)) return;
                  if (e.key === "Enter") {
                    e.preventDefault();
                    void handleCreateCheckpoint();
                  }
                }}
                placeholder={tr("workspace.checkpointLabelPlaceholder")}
                className="flex-1 min-w-0 h-8 rounded-lg border border-hairline bg-elevated px-2.5 text-[12.5px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/50 focus:outline-none"
              />
              <Button
                type="button"
                variant="accent"
                size="sm"
                data-testid="checkpoint-create-button"
                disabled={!conversationId || !checkpointLabel.trim() || mutating}
                onClick={() => {
                  void handleCreateCheckpoint();
                }}
              >
                <BookmarkPlus className="h-3.5 w-3.5" />
                <span>{tr("workspace.checkpointCreate")}</span>
              </Button>
            </div>

            {checkpoints.length === 0 ? (
              <div className="rounded-xl border border-hairline bg-elevated/40 px-4 py-8 text-center text-[12.5px] text-ink-muted">
                {tr("workspace.checkpointEmpty")}
              </div>
            ) : (
              <div className="space-y-2.5">
                {checkpoints.map((cp) => {
                  const isConfirming = pendingRollbackId === cp.id;
                  return (
                    <div
                      key={cp.id}
                      data-testid={`checkpoint-item-${cp.id}`}
                      className="rounded-xl border border-hairline bg-elevated/50 p-3 space-y-2.5"
                    >
                      <div className="flex items-start justify-between gap-2">
                        <div className="min-w-0 space-y-1">
                          <div className="flex items-center gap-1.5">
                            <GitCommitHorizontal className="h-3.5 w-3.5 text-accent-cool shrink-0" />
                            <span className="text-[13px] font-medium text-ink-primary truncate">
                              {cp.label}
                            </span>
                          </div>
                          <div className="flex flex-wrap items-center gap-2 text-[11px] text-ink-muted">
                            <span className="font-mono">
                              {cp.snapshotRef.slice(0, 10)}
                            </span>
                            <span>
                              {tr("workspace.changedFiles", {
                                count: cp.filesChanged,
                              })}
                            </span>
                            <span>{cp.createdAt}</span>
                          </div>
                        </div>

                        {!isConfirming && (
                          <Button
                            type="button"
                            variant="outline"
                            size="xs"
                            data-testid="checkpoint-rollback-trigger"
                            disabled={mutating}
                            onClick={() => setPendingRollbackId(cp.id)}
                          >
                            <RotateCcw className="h-3 w-3" />
                            <span>{tr("workspace.rollbackButton")}</span>
                          </Button>
                        )}
                      </div>

                      {/* Mandatory two-step rollback confirmation */}
                      {isConfirming && (
                        <div
                          data-testid="checkpoint-rollback-confirm-box"
                          className="rounded-lg border border-accent-rose/40 bg-[var(--accent-rose-soft)] px-3 py-2.5 space-y-2"
                        >
                          <div className="flex items-center gap-1.5 text-[12px] font-medium text-accent-rose">
                            <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                            <span>{tr("workspace.rollbackConfirmTitle")}</span>
                          </div>
                          <div className="flex items-center justify-end gap-1.5">
                            <Button
                              type="button"
                              variant="ghost"
                              size="xs"
                              data-testid="checkpoint-rollback-cancel"
                              disabled={mutating}
                              onClick={() => setPendingRollbackId(null)}
                            >
                              {tr("workspace.rollbackCancel")}
                            </Button>
                            <Button
                              type="button"
                              variant="danger"
                              size="xs"
                              data-testid="checkpoint-rollback-confirm"
                              disabled={mutating}
                              onClick={() => {
                                void handleConfirmRollback(cp.id);
                              }}
                            >
                              {mutating ? (
                                <Loader2 className="h-3 w-3 animate-spin" />
                              ) : (
                                <RotateCcw className="h-3 w-3" />
                              )}
                              <span>{tr("workspace.rollbackConfirmAction")}</span>
                            </Button>
                          </div>
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        )}
      </div>
  );
}

export function DiffCheckpointDrawer({
  open,
  onClose,
  conversationId,
}: DiffCheckpointDrawerProps) {
  const { t: tr } = useI18n();
  return (
    <Drawer
      open={open}
      onClose={onClose}
      title={tr("workspace.drawerTitle")}
      subtitle={tr("workspace.drawerSubtitle")}
      widthClass="w-full sm:w-[560px]"
    >
      <WorkspaceDiffPanel
        conversationId={conversationId}
        active={open}
        mode="drawer"
      />
    </Drawer>
  );
}
