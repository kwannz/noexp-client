import { useEffect, useState } from "react";
import {
  AlertCircle,
  Check,
  FileDiff,
  FileText,
  FolderGit2,
  GitBranch,
  GitFork,
  Layers,
  Link2Off,
  RefreshCw,
  Terminal,
  X,
} from "lucide-react";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { isImeComposing } from "@/ui/ime";
import { Badge, Button } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import {
  isWorkspaceBound,
  useWorkspaceStore,
  useWorkspaceSnapshot,
  validateBranchName,
} from "@/features/workspace/store";

export interface WorkspaceBarProps {
  conversationId: string | null;
  onWorkspaceChanged?: () => void;
  onOpenFolder?: () => void;
  /** Shows the changes in the right tool area (its Review tab). */
  onOpenReview: () => void;
  onOpenTerminal?: () => void;
  onOpenFanout?: () => void;
  /** Inline beside EnvironmentSwitcher in non-welcome local chats: omits duplicate folder path controls. */
  inline?: boolean;
  className?: string;
}

export function WorkspaceBar({
  conversationId,
  onWorkspaceChanged,
  onOpenFolder,
  onOpenReview,
  onOpenTerminal,
  onOpenFanout,
  inline = false,
  className,
}: WorkspaceBarProps) {
  const { t: tr } = useI18n();
  const { status, loadingStatus, mutating, error } = useWorkspaceSnapshot(conversationId);
  const errorView = error ? describeAppError(error, tr) : null;
  const refreshStatus = useWorkspaceStore((s) => s.refreshStatus);
  const bindWorkspace = useWorkspaceStore((s) => s.bindWorkspace);
  const createWorktree = useWorkspaceStore((s) => s.createWorktree);
  const initGit = useWorkspaceStore((s) => s.initGit);

  const [worktreeOpen, setWorktreeOpen] = useState(false);
  const [branchDraft, setBranchDraft] = useState("");
  const [branchError, setBranchError] = useState<string | null>(null);
  const [barNotice, setBarNotice] = useState<string | null>(null);
  const [barWarning, setBarWarning] = useState<string | null>(null);

  useEffect(() => {
    if (!conversationId) return;
    void refreshStatus(conversationId);
  }, [conversationId, refreshStatus]);

  const handleUnbind = async () => {
    if (!conversationId || mutating) return;
    setBarNotice(null);
    setBarWarning(null);
    const bound = await bindWorkspace(conversationId, null);
    if (bound) {
      if (bound.cleanupError) {
        logWarn("workspace", "receipt_cleanup_pending", bound.cleanupError);
        setBarWarning(tr("files.cleanupPending", { error: describeAppError(bound.cleanupError, tr).summary }));
      }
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

  const handleInitGit = async () => {
    if (!conversationId || mutating) return;
    setBarNotice(null);
    if (await initGit(conversationId)) {
      setBarNotice(tr("files.gitReady"));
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
        "relative flex flex-col gap-1.5 overflow-hidden min-w-0 max-w-full",
        inline
          ? "flex-1"
          : "rounded-xl border border-hairline bg-surface/90 px-3 py-2",
        className,
      )}
    >
      <div className={cn("flex flex-wrap items-center gap-1.5 min-w-0", inline ? "justify-between" : "justify-between gap-2")}>
        {!isBound || !status ? (
          !inline && onOpenFolder && (
            <Button variant="outline" size="sm" data-testid="workspace-open-folder" onClick={onOpenFolder}>
              <FolderGit2 className="h-3.5 w-3.5" />{tr("files.openFolder")}
            </Button>
          )
        ) : (
          <div className="flex flex-wrap items-center gap-1.5 min-w-0 max-w-full">
            {!inline && (
              <Button
                variant="ghost"
                size="xs"
                onClick={onOpenFolder}
                aria-label={tr("files.workspace")}
                title={activePath ?? undefined}
                className="font-mono max-w-[180px] xl:max-w-[240px] min-w-0"
              >
                <FolderGit2 className="h-3 w-3 shrink-0 text-accent-warm" />
                <span className="truncate">{activePath}</span>
              </Button>
            )}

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

        <div className={cn("flex flex-wrap items-center gap-1.5 min-w-0 max-w-full", inline && "ml-auto")}>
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
                onClick={onOpenReview}
              >
                <FileDiff className="h-3 w-3" />
                <span>{tr("workspace.diffButton")}</span>
              </Button>

              {onOpenFanout && (
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  data-testid="workspace-fanout-button"
                  onClick={onOpenFanout}
                >
                  <Layers className="h-3 w-3" />
                  <span>{tr("fanout.button")}</span>
                </Button>
              )}
            </>
          )}

          {isBound && status && !status.isGitRepo && (
            <Button
              type="button"
              variant="outline"
              size="xs"
              data-testid="workspace-init-git"
              disabled={mutating}
              onClick={() => {
                void handleInitGit();
              }}
            >
              <GitBranch className="h-3 w-3" />
              <span>{tr("files.initGit")}</span>
            </Button>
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

      {isBound && status && !status.isGitRepo && (
        <div
          data-testid="workspace-no-checkpoints"
          className="flex items-center gap-1.5 text-[11px] text-ink-secondary"
        >
          <AlertCircle className="h-3.5 w-3.5 shrink-0 text-accent-warm" />
          <span>{tr("workspace.noCheckpoints")}</span>
        </div>
      )}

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

      {errorView && (
        <div className="flex items-center gap-1.5 text-[11px] text-accent-rose">
          <AlertCircle className="h-3.5 w-3.5 shrink-0" />
          <span className="break-all">{errorView.summary} {errorView.nextStep}</span>
        </div>
      )}

      {barWarning && (
        <div role="alert" className="flex items-center gap-1.5 text-[11px] text-accent-rose">
          <AlertCircle className="h-3.5 w-3.5 shrink-0" />
          <span className="break-words">{barWarning}</span>
        </div>
      )}

      {barNotice && (
        <div className="flex items-center gap-1.5 text-[11px] text-accent-emerald">
          <Check className="h-3.5 w-3.5 shrink-0" />
          <span>{barNotice}</span>
        </div>
      )}
    </div>
  );
}
