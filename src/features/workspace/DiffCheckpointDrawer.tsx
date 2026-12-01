import { useEffect, useState } from "react";
import {
  AlertCircle,
  AlertTriangle,
  BookmarkPlus,
  Check,
  FileDiff,
  GitCommitHorizontal,
  History,
  Loader2,
  RefreshCw,
  RotateCcw,
  Webhook,
} from "lucide-react";
import { useI18n } from "@/core/i18n";
import { isImeComposing } from "@/ui/ime";
import { Badge, Button, Drawer, SegmentedControl } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import {
  parseUnifiedDiffStats,
  useWorkspaceStore,
} from "@/features/workspace/store";
import { WorkspaceHooksSection } from "@/features/workspace/WorkspaceHooksSection";

export interface DiffCheckpointDrawerProps {
  open: boolean;
  onClose: () => void;
  conversationId: string | null;
}

type DrawerTab = "diff" | "checkpoints" | "hooks";

export function DiffCheckpointDrawer({
  open,
  onClose,
  conversationId,
}: DiffCheckpointDrawerProps) {
  const { t: tr } = useI18n();
  const status = useWorkspaceStore((s) => s.status);
  const diffText = useWorkspaceStore((s) => s.diffText);
  const hooks = useWorkspaceStore((s) => s.hooks);
  const loadingDiff = useWorkspaceStore((s) => s.loadingDiff);
  const mutating = useWorkspaceStore((s) => s.mutating);
  const error = useWorkspaceStore((s) => s.error);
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

  useEffect(() => {
    if (!open || !conversationId) return;
    setPendingRollbackId(null);
    setActionNotice(null);
    void Promise.all([
      refreshStatus(conversationId),
      refreshDiff(conversationId),
      refreshHooks(conversationId),
    ]);
  }, [open, conversationId, refreshDiff, refreshStatus, refreshHooks]);

  const diffStats = parseUnifiedDiffStats(diffText);
  const checkpoints = status?.checkpoints ?? [];
  const diffLines = diffText ? diffText.split(/\r?\n/) : [];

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

  return (
    <Drawer
      open={open}
      onClose={onClose}
      title={tr("workspace.drawerTitle")}
      subtitle={tr("workspace.drawerSubtitle")}
      widthClass="w-full sm:w-[560px]"
    >
      <div className="space-y-4">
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
            onClick={() => {
              if (!conversationId) return;
              void Promise.all([
                refreshStatus(conversationId),
                refreshDiff(conversationId),
                refreshHooks(conversationId),
              ]);
            }}
          >
            <RefreshCw
              className={cn("h-3.5 w-3.5", loadingDiff && "animate-spin")}
            />
            <span>{tr("workspace.refresh")}</span>
          </Button>
        </div>

        {error && (
          <div className="flex items-center gap-2 rounded-lg border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-3 py-2 text-[12px] text-accent-rose">
            <AlertCircle className="h-4 w-4 shrink-0" />
            <span className="break-all">{error}</span>
          </div>
        )}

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
            ) : diffLines.length === 0 ? (
              <div className="rounded-xl border border-hairline bg-elevated/40 px-4 py-8 text-center text-[12.5px] text-ink-muted">
                {tr("workspace.diffEmpty")}
              </div>
            ) : (
              <div
                data-testid="workspace-diff-viewer"
                className="rounded-xl border border-hairline bg-canvas overflow-x-auto max-h-[58vh] overflow-y-auto font-mono text-[11.5px] leading-relaxed"
              >
                {diffLines.map((line, idx) => {
                  const isAdd =
                    line.startsWith("+") && !line.startsWith("+++");
                  const isDel =
                    line.startsWith("-") && !line.startsWith("---");
                  const isHunk = line.startsWith("@@");
                  const isHeader =
                    line.startsWith("diff --git") ||
                    line.startsWith("+++") ||
                    line.startsWith("---");
                  return (
                    <div
                      key={idx}
                      className={cn(
                        "px-3 py-0.5 whitespace-pre",
                        isAdd &&
                          "bg-[var(--accent-emerald-soft)]/60 text-accent-emerald",
                        isDel &&
                          "bg-[var(--accent-rose-soft)]/60 text-accent-rose",
                        isHunk &&
                          "bg-[var(--accent-cool-soft)]/50 text-accent-cool",
                        isHeader && "font-semibold text-ink-primary bg-subtle/60",
                        !isAdd && !isDel && !isHunk && !isHeader && "text-ink-secondary",
                      )}
                    >
                      {line || " "}
                    </div>
                  );
                })}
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
    </Drawer>
  );
}
