import { useEffect, useState } from "react";
import {
  AlertCircle,
  Check,
  FileDiff,
  FileText,
  FolderGit2,
  GitBranch,
  GitFork,
  Link2Off,
  Loader2,
  RefreshCw,
  Terminal,
  X,
} from "lucide-react";
import { useI18n } from "@/core/i18n";
import { isImeComposing } from "@/ui/ime";
import { Badge, Button } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import {
  isWorkspaceBound,
  useWorkspaceStore,
  validateBranchName,
} from "@/features/workspace/store";
import { DiffCheckpointDrawer } from "@/features/workspace/DiffCheckpointDrawer";

export interface WorkspaceBarProps {
  conversationId: string | null;
  onWorkspaceChanged?: () => void;
  onOpenDiffDrawer?: () => void;
  onOpenTerminal?: () => void;
  className?: string;
}

export function WorkspaceBar({
  conversationId,
  onWorkspaceChanged,
  onOpenDiffDrawer,
  onOpenTerminal,
  className,
}: WorkspaceBarProps) {
  const { t: tr } = useI18n();
  const status = useWorkspaceStore((s) => s.status);
  const externalClis = useWorkspaceStore((s) => s.externalClis);
  const loadingStatus = useWorkspaceStore((s) => s.loadingStatus);
  const mutating = useWorkspaceStore((s) => s.mutating);
  const error = useWorkspaceStore((s) => s.error);
  const drawerOpen = useWorkspaceStore((s) => s.drawerOpen);
  const setDrawerOpen = useWorkspaceStore((s) => s.setDrawerOpen);
  const refreshStatus = useWorkspaceStore((s) => s.refreshStatus);
  const bindWorkspace = useWorkspaceStore((s) => s.bindWorkspace);
  const createWorktree = useWorkspaceStore((s) => s.createWorktree);
  const probeExternalClis = useWorkspaceStore((s) => s.probeExternalClis);

  const [pathDraft, setPathDraft] = useState("");
  const [worktreeOpen, setWorktreeOpen] = useState(false);
  const [branchDraft, setBranchDraft] = useState("");
  const [branchError, setBranchError] = useState<string | null>(null);
  const [barNotice, setBarNotice] = useState<string | null>(null);

  useEffect(() => {
    void probeExternalClis();
  }, [probeExternalClis]);

  useEffect(() => {
    if (conversationId) {
      void refreshStatus(conversationId);
    } else {
      void refreshStatus("");
    }
  }, [conversationId, refreshStatus]);

  const handleBind = async () => {
    if (!conversationId || !pathDraft.trim() || mutating) return;
    setBarNotice(null);
    const ok = await bindWorkspace(conversationId, pathDraft.trim());
    if (ok) {
      setPathDraft("");
      onWorkspaceChanged?.();
    }
  };

  const handleUnbind = async () => {
    if (!conversationId || mutating) return;
    setBarNotice(null);
    const ok = await bindWorkspace(conversationId, null);
    if (ok) {
      setWorktreeOpen(false);
      onWorkspaceChanged?.();
    }
  };

  const handleCreateWorktree = async () => {
    if (!conversationId || mutating) return;
    const trimmed = branchDraft.trim();
    if (!validateBranchName(trimmed)) {
      setBranchError(tr("workspace.worktreeInvalidBranch"));
      return;
    }
    setBranchError(null);
    const ok = await createWorktree(conversationId, trimmed);
    if (ok) {
      setBranchDraft("");
      setWorktreeOpen(false);
      setBarNotice(tr("workspace.worktreeCreated"));
      onWorkspaceChanged?.();
    }
  };

  const isBound = isWorkspaceBound(status);
  const activePath = isBound
    ? status?.worktreePath || status?.rootPath || null
    : null;

  return (
    <div
      data-testid="workspace-bar"
      className={cn(
        "relative flex flex-col gap-1.5 rounded-xl border border-hairline bg-surface/90 px-3 py-2 overflow-hidden min-w-0 max-w-full",
        className,
      )}
    >
      <div className="flex flex-wrap items-center justify-between gap-2 min-w-0">
        {!isBound || !status ? (
          <div className="flex flex-1 flex-wrap items-center gap-2 min-w-0">
            <FolderGit2 className="h-3.5 w-3.5 text-ink-muted shrink-0" />
            <input
              type="text"
              data-testid="workspace-bind-input"
              value={pathDraft}
              onChange={(e) => setPathDraft(e.target.value)}
              onKeyDown={(e) => {
                if (isImeComposing(e)) return;
                if (e.key === "Enter") {
                  e.preventDefault();
                  void handleBind();
                }
              }}
              placeholder={tr("workspace.bindPlaceholder")}
              className="flex-1 min-w-[120px] h-7 rounded-lg border border-hairline bg-elevated px-2.5 font-mono text-[11.5px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/50 focus:outline-none"
            />
            <Button
              type="button"
              variant="outline"
              size="xs"
              data-testid="workspace-bind-button"
              disabled={!conversationId || !pathDraft.trim() || mutating}
              onClick={() => {
                void handleBind();
              }}
            >
              {mutating ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : (
                <span>{tr("workspace.bindButton")}</span>
              )}
            </Button>
          </div>
        ) : (
          <div className="flex flex-wrap items-center gap-1.5 min-w-0 max-w-full">
            <Badge
              variant="neutral"
              title={activePath ?? undefined}
              className="font-mono max-w-[180px] xl:max-w-[240px] min-w-0"
            >
              <FolderGit2 className="h-3 w-3 shrink-0 text-accent-warm" />
              <span className="truncate">{activePath}</span>
            </Badge>

            {status.branch && (
              <Badge variant="cool" className="font-mono">
                <GitBranch className="h-3 w-3 shrink-0" />
                <span>{status.branch}</span>
              </Badge>
            )}

            {status.isGitRepo && (
              <Badge variant={status.dirtyCount > 0 ? "warm" : "emerald"}>
                {status.dirtyCount > 0
                  ? tr("workspace.dirtyCount", { count: status.dirtyCount })
                  : tr("workspace.cleanRepo")}
              </Badge>
            )}

            {status.contextFiles.length > 0 && (
              <Badge variant="neutral">
                <FileText className="h-3 w-3 shrink-0" />
                <span>
                  {tr("workspace.contextFiles", {
                    files: status.contextFiles.join(", "),
                  })}
                </span>
              </Badge>
            )}
          </div>
        )}

        {/* Right badges & controls */}
        <div className="flex flex-wrap items-center gap-1.5 min-w-0 max-w-full">
          {externalClis.map((cli) => (
            <Badge
              key={cli.name}
              variant={cli.available ? "emerald" : "neutral"}
              title={
                cli.available
                  ? `${cli.binaryPath ?? cli.name} ${cli.version ?? ""}`.trim()
                  : tr("workspace.cliMissing", { name: cli.name })
              }
            >
              <Terminal className="h-2.5 w-2.5 shrink-0" />
              <span>
                {cli.available
                  ? tr("workspace.cliAvailable", { name: cli.name })
                  : tr("workspace.cliMissing", { name: cli.name })}
              </span>
            </Badge>
          ))}

          {isBound && status?.isGitRepo && (
            <>
              <Button
                type="button"
                variant="outline"
                size="xs"
                data-testid="workspace-worktree-toggle"
                disabled={mutating}
                onClick={() => {
                  setBranchError(null);
                  setWorktreeOpen((v) => !v);
                }}
              >
                <GitFork className="h-3 w-3" />
                <span>{tr("workspace.worktreeButton")}</span>
              </Button>

              <Button
                type="button"
                variant="outline"
                size="xs"
                data-testid="workspace-diff-button"
                onClick={() =>
                  onOpenDiffDrawer ? onOpenDiffDrawer() : setDrawerOpen(true)
                }
              >
                <FileDiff className="h-3 w-3" />
                <span>{tr("workspace.diffButton")}</span>
              </Button>
            </>
          )}

          {onOpenTerminal && (
            <Button
              type="button"
              variant="outline"
              size="xs"
              data-testid="workspace-terminal-button"
              onClick={onOpenTerminal}
            >
              <Terminal className="h-3 w-3" />
              <span>{tr("terminal.title")}</span>
            </Button>
          )}

          {isBound && (
            <>
              <Button
                type="button"
                variant="ghost"
                size="xs"
                className="h-7 w-7 p-0 shrink-0"
                disabled={!conversationId || loadingStatus}
                onClick={() => {
                  if (conversationId) {
                    void refreshStatus(conversationId);
                  }
                }}
                aria-label={tr("workspace.refresh")}
              >
                <RefreshCw
                  className={cn("h-3.5 w-3.5", loadingStatus && "animate-spin")}
                />
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="xs"
                disabled={mutating}
                onClick={() => {
                  void handleUnbind();
                }}
              >
                <Link2Off className="h-3 w-3" />
                <span>{tr("workspace.unbindButton")}</span>
              </Button>
            </>
          )}
        </div>
      </div>

      {/* Inline Worktree Creator Popover */}
      {worktreeOpen && isBound && status?.isGitRepo && (
        <div
          data-testid="workspace-worktree-popover"
          className="rounded-lg border border-hairline bg-elevated/80 px-3 py-2.5 space-y-2"
        >
          <div className="flex items-center justify-between gap-2">
            <span className="text-[11.5px] font-semibold text-ink-primary">
              {tr("workspace.worktreeTitle")}
            </span>
            <button
              type="button"
              onClick={() => setWorktreeOpen(false)}
              className="text-ink-muted hover:text-ink-primary"
              aria-label="Close"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
          <div className="flex items-center gap-2">
            <input
              type="text"
              data-testid="workspace-worktree-input"
              value={branchDraft}
              onChange={(e) => {
                setBranchDraft(e.target.value);
                setBranchError(null);
              }}
              onKeyDown={(e) => {
                if (isImeComposing(e)) return;
                if (e.key === "Enter") {
                  e.preventDefault();
                  void handleCreateWorktree();
                } else if (e.key === "Escape") {
                  e.preventDefault();
                  setWorktreeOpen(false);
                }
              }}
              placeholder={tr("workspace.worktreePlaceholder")}
              className="flex-1 min-w-0 h-7 rounded-lg border border-hairline bg-surface px-2.5 font-mono text-[11.5px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/50 focus:outline-none"
            />
            <Button
              type="button"
              variant="accent"
              size="xs"
              data-testid="workspace-worktree-create"
              disabled={!branchDraft.trim() || mutating}
              onClick={() => {
                void handleCreateWorktree();
              }}
            >
              {tr("workspace.worktreeCreate")}
            </Button>
          </div>
          {branchError && (
            <div className="text-[11px] text-accent-rose">{branchError}</div>
          )}
        </div>
      )}

      {error && (
        <div className="flex items-center gap-1.5 text-[11px] text-accent-rose">
          <AlertCircle className="h-3.5 w-3.5 shrink-0" />
          <span className="break-all">{error}</span>
        </div>
      )}

      {barNotice && (
        <div className="flex items-center gap-1.5 text-[11px] text-accent-emerald">
          <Check className="h-3.5 w-3.5 shrink-0" />
          <span>{barNotice}</span>
        </div>
      )}

      {!onOpenDiffDrawer && (
        <DiffCheckpointDrawer
          open={drawerOpen}
          onClose={() => setDrawerOpen(false)}
          conversationId={conversationId}
        />
      )}
    </div>
  );
}
