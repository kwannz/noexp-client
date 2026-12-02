import { useEffect, useRef, useState } from "react";
import { ChevronDown, Copy, FolderOpen, X } from "lucide-react";
import { WorkspaceBar } from "@/features/workspace/WorkspaceBar";
import { useWorkspaceStore, useWorkspaceSnapshot } from "@/features/workspace/store";
import { FolderPicker } from "@/features/files/FolderPicker";
import { useI18n } from "@/core/i18n";
import type { SplitPaneTab } from "@/core/layoutModel";
import type { ConversationWorkspaceCreatedPayload } from "@/core/bindings";
import { ipc, isTauriRuntime } from "@/core/transport";
import { extractErrorMessage } from "@/core/errors";
import { Button } from "@/ui/primitives";
import { copyToClipboard } from "@/ui/clipboard";

export function WorkspaceEnvironment({ welcome, conversationId, workspaceRoot, folderPickerOpen, onFolderPickerChange, onWorkspaceChanged, onWorkspaceCreated, onOpenPane, onOpenFanout, onRequireConversation }: {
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
}) {
  const { t } = useI18n();
  const { status, creation } = useWorkspaceSnapshot(conversationId);
  const current = useRef({ conversationId, onWorkspaceChanged, onOpenPane });
  current.current = { conversationId, onWorkspaceChanged, onOpenPane };
  useEffect(() => { onFolderPickerChange(false); }, [conversationId, onFolderPickerChange]);
  const bindFailure = (error: unknown) => (error ? extractErrorMessage(error) : t("files.bindFailed"));
  const boundRoot = status?.rootPath || workspaceRoot;
  const boundPath = status?.worktreePath || boundRoot;
  const activeCreated = !creation?.dismissed && creation?.path === boundRoot ? boundRoot : null;
  const toolbar = <WorkspaceBar key={`bar:${conversationId ?? ""}`} conversationId={conversationId} onWorkspaceChanged={() => {
      if (conversationId && current.current.conversationId === conversationId) current.current.onWorkspaceChanged(conversationId);
    }}
      onOpenFolder={() => onFolderPickerChange(true)}
      onOpenDiffDrawer={() => onOpenPane("review")} onOpenTerminal={() => onOpenPane("terminal")}
      onOpenFanout={onOpenFanout} />;
  return <>
    {welcome ? <details className="workspace-home-scope">
      <summary title={boundPath || t("home.localWorkspace")}><FolderOpen size={15} aria-hidden="true" />
        <span>{boundPath?.split(/[/\\]/).filter(Boolean).pop() || t("home.localWorkspace")}</span>
        <ChevronDown size={13} aria-hidden="true" /></summary>
      <div className="workspace-home-scope-menu">{toolbar}</div>
    </details> : toolbar}
    {activeCreated && conversationId && <WorkspaceCreatedNotice key={conversationId + ":" + activeCreated} root={activeCreated} conversationId={conversationId} onDismiss={() => {
      useWorkspaceStore.getState().dismissCreation(conversationId);
    }} />}
    <FolderPicker key={`picker:${conversationId ?? ""}`} open={folderPickerOpen} initialPath={boundPath}
      onClose={() => onFolderPickerChange(false)} onSelect={async (path) => {
        const id = conversationId || await onRequireConversation();
        if (!id) throw new Error(t("files.createConversation"));
        const store = useWorkspaceStore.getState();
        const ok = await store.bindWorkspace(id, path);
        if (!ok) throw new Error(bindFailure(useWorkspaceStore.getState().byConversation[id]?.error));
        if (current.current.conversationId === id) {
          current.current.onWorkspaceChanged(id);
          current.current.onOpenPane("files");
        }
        return true;
      }} onCreate={async (name) => {
        let root = boundPath;
        if (conversationId && !root && !status) {
          const fresh = await useWorkspaceStore.getState().refreshStatus(conversationId);
          if (!fresh) throw new Error(bindFailure(useWorkspaceStore.getState().byConversation[conversationId]?.error));
          if (current.current.conversationId !== conversationId) return false;
          root = fresh.rootPath;
        }
        const id = conversationId && !root ? conversationId : await onRequireConversation(Boolean(root));
        if (!id) throw new Error(t("files.createConversation"));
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
  const [error, setError] = useState<string | null>(null);
  return <><div role="status" className="flex flex-wrap items-center gap-2 px-3 py-2 text-[12px] text-ink-secondary">
      <span className="min-w-0 flex-1 break-all select-text">{notice || t("files.workspaceCreated", { path: root })}</span>
      <Button size="xs" variant="ghost" onClick={() => {
        setError(null);
        void copyToClipboard(root).then((ok) => {
          if (ok) setNotice(t("files.pathCopied")); else setError(t("files.pathCopyFailed"));
        });
      }}><Copy className="h-3 w-3" />{t("files.copyFolderPath")}</Button>
      {isTauriRuntime() && <Button size="xs" variant="ghost" onClick={() => {
        setError(null);
        void ipc.revealWorkspace(conversationId).catch((reason: unknown) => setError(extractErrorMessage(reason)));
      }}><FolderOpen className="h-3 w-3" />{t("files.revealWorkspace")}</Button>}
      <Button size="icon" variant="ghost" aria-label={t("common.close")} onClick={onDismiss}><X className="h-3 w-3" /></Button>
    </div>
    {error && <p role="alert" className="px-3 py-1 text-[12px] text-accent-rose break-words">{error}</p>}
  </>;
}
