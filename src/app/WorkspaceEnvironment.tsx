import { useEffect, useRef, useState } from "react";
import { Copy, FolderOpen, X } from "lucide-react";
import { WorkspaceBar } from "@/features/workspace/WorkspaceBar";
import { useWorkspaceStore, useWorkspaceSnapshot } from "@/features/workspace/store";
import { FolderPicker } from "@/features/files/FolderPicker";
import { useSshStore } from "@/features/ssh/store";
import { EnvironmentSwitcher } from "@/app/EnvironmentSwitcher";
import { useI18n } from "@/core/i18n";
import type { SplitPaneTab } from "@/core/layoutModel";
import type { ConversationWorkspaceCreatedPayload } from "@/core/bindings";
import { ipc, isTauriRuntime } from "@/core/transport";
import { describeAppError, describeErrorSummary, LocalizedError } from "@/core/errors";
import { logWarn } from "@/core/log";
import { Button } from "@/ui/primitives";
import { copyToClipboard } from "@/ui/clipboard";

export function WorkspaceEnvironment({ welcome, conversationId, workspaceRoot, folderPickerOpen, onFolderPickerChange, onWorkspaceChanged, onWorkspaceCreated, onOpenPane, onOpenFanout, onRequireConversation, onOpenForwardPreview }: {
  welcome?: boolean;
  conversationId: string | null;
  workspaceRoot: string | null;
  onRequireConversation: (forceNew?: boolean) => Promise<string | null>;
  folderPickerOpen: boolean;
  onFolderPickerChange: (open: boolean) => void;
  onWorkspaceChanged: (conversationId: string) => void;
  onWorkspaceCreated: (event: ConversationWorkspaceCreatedPayload) => void;
  onOpenPane: (tab: SplitPaneTab) => void;
  onOpenFanout: () => void;
  onOpenForwardPreview: (localPort: number) => void;
}) {
  const { t } = useI18n();
  const { status, creation } = useWorkspaceSnapshot(conversationId);
  const remote = useSshStore((state) => Boolean(conversationId && state.bindings[conversationId]));
  const [switcherOpen, setSwitcherOpen] = useState(false);
  const [releaseNotice, setReleaseNotice] = useState<string | null>(null);
  const [warnings, setWarnings] = useState<string[]>([]);
  const current = useRef({ conversationId, onWorkspaceChanged, onOpenPane });
  current.current = { conversationId, onWorkspaceChanged, onOpenPane };
  useEffect(() => { onFolderPickerChange(false); setSwitcherOpen(false); setReleaseNotice(null); setWarnings([]); }, [conversationId, onFolderPickerChange]);
  const bindFailure = (error: unknown) => error ?? new LocalizedError(t("files.bindFailed"));
  /**
   * The one way a local folder is chosen (picker and recent folders). One backend step binds the
   * folder and moves the conversation off its server; a failure throws and changes neither. Once
   * stored, the switch is mirrored here even when a later step (receipt cleanup, disconnecting
   * the server) failed: those failures are shown as warnings, never as a failed switch.
   */
  const bindLocalFolder = async (id: string, path: string) => {
    setReleaseNotice(null);
    setWarnings([]);
    const bound = await useWorkspaceStore.getState().bindWorkspace(id, path);
    if (!bound) throw bindFailure(useWorkspaceStore.getState().byConversation[id]?.error);
    const found: string[] = [];
    if (bound.cleanupError) {
      logWarn("environment", "receipt_cleanup_pending", bound.cleanupError);
      found.push(t("files.cleanupPending", { error: describeAppError(bound.cleanupError, t).summary }));
    }
    if (current.current.conversationId === id) current.current.onWorkspaceChanged(id);
    try {
      const released = await useSshStore.getState().boundLocally(id);
      if (released) setReleaseNotice(t("env.released", { host: released.label }));
    } catch (err) {
      logWarn("environment", "release_server_failed", err);
      found.push(t("env.releaseFailed", { error: describeAppError(err, t).summary }));
    }
    setWarnings(found);
  };
  const boundRoot = status?.rootPath || workspaceRoot;
  const boundPath = status?.worktreePath || boundRoot;
  const activeCreated = !creation?.dismissed && creation?.path === boundRoot ? boundRoot : null;
  const toolbar = <WorkspaceBar key={`bar:${conversationId ?? ""}`} conversationId={conversationId}
    inline={!welcome}
    onWorkspaceChanged={() => {
      if (conversationId && current.current.conversationId === conversationId) current.current.onWorkspaceChanged(conversationId);
    }}
      onOpenFolder={welcome ? () => setSwitcherOpen(true) : undefined}
      onOpenReview={() => onOpenPane("review")} onOpenTerminal={() => onOpenPane("terminal")}
      onOpenFanout={onOpenFanout} />;
  const switcher = <EnvironmentSwitcher conversationId={conversationId} localPath={boundPath} open={switcherOpen}
    onOpenChange={setSwitcherOpen} pill={welcome} localTools={welcome ? toolbar : undefined}
    onRequireConversation={() => onRequireConversation()}
    onBrowseLocal={() => onFolderPickerChange(true)}
    onSelectLocalFolder={bindLocalFolder}
    onRemoteSelected={() => onOpenPane("files")}
    onOpenForwardPreview={onOpenForwardPreview} />;
  return <>
    {welcome ? switcher : <div className="flex flex-wrap items-center gap-x-2 gap-y-1 border-b border-hairline/60 bg-surface/60 px-3 py-1.5 min-w-0">
      {switcher}
      {!remote && toolbar}
    </div>}
    {releaseNotice && <p role="status" className="px-3 py-1 text-[12px] text-ink-secondary">{releaseNotice}</p>}
    {warnings.map((warning) => <p key={warning} role="alert" className="break-words px-3 py-1 text-[12px] text-accent-rose">{warning}</p>)}
    {activeCreated && conversationId && <WorkspaceCreatedNotice key={conversationId + ":" + activeCreated} root={activeCreated} conversationId={conversationId} onDismiss={() => {
      useWorkspaceStore.getState().dismissCreation(conversationId);
    }} />}
    <FolderPicker key={`picker:${conversationId ?? ""}`} open={folderPickerOpen} initialPath={boundPath}
      onClose={() => onFolderPickerChange(false)} onSelect={async (path) => {
        const id = conversationId || await onRequireConversation();
        if (!id) throw new LocalizedError(t("files.createConversation"));
        await bindLocalFolder(id, path);
        if (current.current.conversationId === id) current.current.onOpenPane("files");
        return true;
      }} onCreate={async (name) => {
        let root = boundPath;
        if (conversationId && !root && !status) {
          const fresh = await useWorkspaceStore.getState().refreshStatus(conversationId);
          if (!fresh) throw bindFailure(useWorkspaceStore.getState().byConversation[conversationId]?.error);
          if (current.current.conversationId !== conversationId) return false;
          root = fresh.rootPath;
        }
        const id = conversationId && !root ? conversationId : await onRequireConversation(Boolean(root));
        if (!id) throw new LocalizedError(t("files.createConversation"));
        const workspace = await ipc.createWorkspace(id, name);
        onWorkspaceCreated({ conversationId: id, workspaceRoot: workspace.rootPath });
        if (current.current.conversationId === id) current.current.onOpenPane("files");
        return true;
      }} />
  </>;
}

function WorkspaceCreatedNotice({ root, conversationId, onDismiss }: {
  root: string; conversationId: string; onDismiss: () => void;
}) {
  const { t } = useI18n();
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<unknown>(null);
  return <><div role="status" className="flex flex-wrap items-center gap-2 px-3 py-2 text-[12px] text-ink-secondary">
      <span className="min-w-0 flex-1 break-all select-text">{notice || t("files.workspaceCreated", { path: root })}</span>
      <Button size="xs" variant="ghost" onClick={() => {
        setError(null);
        void copyToClipboard(root).then((ok) => {
          if (ok) setNotice(t("files.pathCopied")); else setError(new LocalizedError(t("files.pathCopyFailed")));
        });
      }}><Copy className="h-3 w-3" />{t("files.copyFolderPath")}</Button>
      {isTauriRuntime() && <Button size="xs" variant="ghost" onClick={() => {
        setError(null);
        void ipc.revealWorkspace(conversationId).catch((reason: unknown) => setError(reason));
      }}><FolderOpen className="h-3 w-3" />{t("files.revealWorkspace")}</Button>}
      <Button size="icon" variant="ghost" aria-label={t("common.close")} onClick={onDismiss}><X className="h-3 w-3" /></Button>
    </div>
    {error != null && <p role="alert" className="px-3 py-1 text-[12px] text-accent-rose break-words">{describeErrorSummary(error, t)}</p>}
  </>;
}
