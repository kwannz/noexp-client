import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { FilePlus2, FolderOpen, FolderPlus, GitBranch, Loader2, Pencil, Quote, RefreshCw, Save, Trash2 } from "lucide-react";
import type { PermissionMode, WorkspaceEntryOp, WorkspaceFileEntry } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { ipc } from "@/core/transport";
import { describeAppError, extractErrorMessage } from "@/core/errors";
import { Button, Dialog, SegmentedControl } from "@/ui/primitives";
import { FileTree } from "./FileTree";
import { formatFileReference } from "./fileReferences";
import { EMPTY_FILE_SESSION, useFilesStore } from "./store";

interface FilesPaneProps {
  conversationId: string | null;
  cwd: string | null;
  isGitRepo: boolean;
  permissionMode: PermissionMode;
  visible: boolean;
  onOpenFolder: () => void;
  onWorkspaceChanged?: () => void;
  /** The app's single "Initialize Git" action (owned by the workspace store); rejects on failure. */
  onInitGit: (conversationId: string) => Promise<void>;
  sideConversationId?: string | null;
  onReference?: (reference: string, owner: string) => void;
}

export function FilesPane({ conversationId, cwd, isGitRepo, permissionMode, visible,
  onOpenFolder, onWorkspaceChanged, onInitGit, sideConversationId, onReference }: FilesPaneProps) {
  const { t } = useI18n();
  const [committed, setCommitted] = useState(false);
  const scope = useMemo(() => ({
    key: JSON.stringify(committed ? [conversationId, cwd, "committed"] : [conversationId, cwd]),
    conversationId: conversationId ?? "", committed,
  }), [conversationId, cwd, committed]);
  const editable = permissionMode !== "plan" && !committed;
  const session = useFilesStore((state) => state.sessions[scope.key] ?? EMPTY_FILE_SESSION);
  const { loadDirectory, toggleDirectory, openFile, edit, save, forgetPath } = useFilesStore();
  const [filter, setFilter] = useState("");
  const [target, setTarget] = useState<WorkspaceFileEntry | null>(null);
  const [operation, setOperation] = useState<{ op: WorkspaceEntryOp; path: string } | null>(null);
  const [pathDraft, setPathDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [reloadConfirm, setReloadConfirm] = useState(false);
  const editorRef = useRef<HTMLTextAreaElement>(null);
  const gutterRef = useRef<HTMLDivElement>(null);
  const selected = session.selected;
  const document = selected ? session.documents[selected] : null;
  const dirtyPaths = Object.entries(session.documents).filter(([, doc]) => doc.draft !== doc.saved.content).map(([path]) => path);
  const readOnly = !editable || Boolean(document?.saved.isBinary || document?.saved.truncated);
  const displayedError = error || session.error;
  const errorView = displayedError ? describeAppError(displayedError, t) : null;

  useEffect(() => { setReloadConfirm(false); }, [selected]);
  useEffect(() => {
    if (visible && conversationId && cwd) void loadDirectory(scope, "");
  }, [visible, conversationId, cwd, scope, loadDirectory]);
  useEffect(() => {
    const beforeUnload = (event: BeforeUnloadEvent) => {
      const dirty = Object.values(useFilesStore.getState().sessions).some((s) =>
        Object.values(s.documents).some((doc) => doc.draft !== doc.saved.content));
      if (dirty) { event.preventDefault(); event.returnValue = ""; }
    };
    window.addEventListener("beforeunload", beforeUnload);
    return () => window.removeEventListener("beforeunload", beforeUnload);
  }, []);

  const saveSelected = useCallback(async () => {
    if (!selected || readOnly || !document || document.draft === document.saved.content) return;
    setNotice(null);
    if (await save(scope, selected)) {
      setNotice(t("files.saved"));
      await loadDirectory(scope, selected.includes("/") ? selected.slice(0, selected.lastIndexOf("/")) : "");
      onWorkspaceChanged?.();
    }
  }, [selected, readOnly, document, save, scope, t, loadDirectory, onWorkspaceChanged]);

  useEffect(() => {
    if (!visible) return;
    const onKey = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "s") {
        event.preventDefault(); void saveSelected();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [visible, saveSelected]);

  const runMutation = async () => {
    if (!operation || busy) return;
    setBusy(true); setError(null); setNotice(null);
    const path = operation.op === "rename" || operation.op === "delete" ? operation.path : pathDraft.trim();
    const ok = await ipc.mutateWorkspaceEntry(scope.conversationId, operation.op, path,
      operation.op === "rename" ? pathDraft.trim() : null, operation.op === "delete").then(
      (result) => result,
      (reason: unknown) => { setError(extractErrorMessage(reason)); return false; },
    );
    if (ok) {
      if (operation.op === "rename" || operation.op === "delete") forgetPath(scope, path);
      setTarget(null); setOperation(null);
      const changedPath = operation.op === "delete" ? path : pathDraft.trim();
      const parent = changedPath.includes("/") ? changedPath.slice(0, changedPath.lastIndexOf("/")) : "";
      await loadDirectory(scope, "");
      if (parent) await loadDirectory(scope, parent);
      if (operation.op === "create_file" || (operation.op === "rename" && !target?.isDir)) await openFile(scope, pathDraft.trim());
      onWorkspaceChanged?.();
    }
    setBusy(false);
  };

  if (!cwd || !conversationId) return <div className="h-full flex flex-col items-center justify-center gap-3 p-6 text-center">
    <FolderOpen className="h-6 w-6 text-ink-muted" />
    <p className="text-[13px] text-ink-secondary">{t("files.chooseFolder")}</p>
    <Button data-testid="files-open-folder" onClick={onOpenFolder}>{t("files.openFolder")}</Button>
  </div>;

  return <section data-testid="files-pane" className="h-full min-h-0 flex flex-col text-ink-primary">
    <div className="flex flex-wrap items-center gap-1 border-b border-hairline px-2 py-1.5">
      <Button size="xs" variant="ghost" onClick={onOpenFolder} title={cwd} className="max-w-full min-w-0">
        <FolderOpen className="h-3.5 w-3.5 shrink-0" /><span className="truncate">{cwd.split(/[\\/]/).filter(Boolean).slice(-1)[0] || cwd}</span>
      </Button>
      {([ ["create_file", FilePlus2, "files.newFile"], ["create_dir", FolderPlus, "files.newFolder"] ] as const).map(([op, Icon, key]) =>
        <Button key={op} variant="ghost" size="icon" aria-label={t(key)} title={t(key)} disabled={!editable || busy}
          onClick={() => { setPathDraft(target?.isDir ? `${target.relPath}/` : ""); setOperation({ op, path: "" }); setError(null); }}>
          <Icon className="h-3.5 w-3.5" />
        </Button>)}
      <Button size="icon" variant="ghost" aria-label={t("files.rename")} title={t("files.rename")}
        disabled={!target || !editable || busy || Boolean(session.saving) || session.loading.length > 0 || dirtyPaths.some((p) => p === target.relPath || p.startsWith(`${target.relPath}/`))}
        onClick={() => { if (target) { setPathDraft(target.relPath); setOperation({ op: "rename", path: target.relPath }); setError(null); } }}><Pencil className="h-3.5 w-3.5" /></Button>
      <Button size="icon" variant="ghost" aria-label={t("files.delete")} title={t("files.delete")}
        disabled={!target || !editable || busy || Boolean(session.saving) || session.loading.length > 0} onClick={() => { if (target) { setOperation({ op: "delete", path: target.relPath }); setError(null); } }}><Trash2 className="h-3.5 w-3.5" /></Button>
      <Button size="icon" variant="ghost" aria-label={t("files.refresh")} title={t("files.refresh")} disabled={session.loading.length > 0}
        onClick={() => { void Promise.all(session.expanded.map((path) => loadDirectory(scope, path))); }}><RefreshCw className="h-3.5 w-3.5" /></Button>
      {isGitRepo && <SegmentedControl size="xs" value={committed ? "committed" : "working"} onChange={(next) => {
        setCommitted(next === "committed"); setTarget(null); setNotice(null); setError(null);
      }} options={[
        { value: "working", label: t("files.workingTree") },
        { value: "committed", label: t("files.lastCommit") },
      ]} />}
      {!isGitRepo && <Button size="xs" variant="outline" data-testid="files-init-git" disabled={permissionMode === "plan" || busy} onClick={() => {
        setBusy(true); setError(null);
        void onInitGit(conversationId).then(() => { setNotice(t("files.gitReady")); onWorkspaceChanged?.(); },
          (reason: unknown) => setError(extractErrorMessage(reason))).finally(() => setBusy(false));
      }}><GitBranch className="h-3 w-3" />{t("files.initGit")}</Button>}
    </div>
    {committed && <p className="px-3 py-2 text-[12px] text-ink-secondary border-b border-hairline">{t("files.lastCommitReadOnly")}</p>}
    {permissionMode === "plan" && !committed && <p className="px-3 py-2 text-[12px] text-ink-secondary border-b border-hairline">{t("files.planReadOnly")}</p>}
    {errorView && <p role="alert" className="px-3 py-2 text-[12px] text-accent-rose break-words">{errorView.summary} {errorView.nextStep}</p>}
    {notice && <p role="status" className="px-3 py-1 text-[12px] text-ink-secondary">{notice}</p>}
    <div className="flex-1 min-h-0 grid grid-cols-[minmax(120px,30%)_minmax(0,1fr)]">
      <div className="min-w-0 min-h-0 flex flex-col border-r border-hairline">
        <input aria-label={t("files.filter")} placeholder={t("files.filter")} value={filter} onChange={(event) => setFilter(event.target.value)}
          className="m-2 w-[calc(100%-16px)] min-w-0 rounded border border-hairline bg-surface p-1.5 text-[12px]" />
        <div className="min-h-0 flex-1 overflow-auto">
          <FileTree directory="" directories={session.directories} expanded={session.expanded} selected={target?.relPath ?? selected} dirtyPaths={dirtyPaths} filter={filter}
            onSelect={(entry) => { setTarget(entry); setNotice(null); if (entry.isDir) void toggleDirectory(scope, entry.relPath); else void openFile(scope, entry.relPath); }} />
          {session.loading.length > 0 && <p role="status" className="p-3 text-[12px] text-ink-muted">{t("files.loading")}</p>}
          {session.directories[""]?.length === 0 && <p className="p-3 text-[12px] text-ink-muted">{t("files.emptyFolder")}</p>}
        </div>
      </div>
      <div className="flex flex-col min-h-0 min-w-0">
        {!selected || !document ? <div className="m-auto p-4 text-center text-[12px] text-ink-muted">{session.loading.includes(`file:${selected}`) ? t("files.loading") : t("files.selectFile")}</div> : <>
          <div className="flex flex-wrap items-center gap-1 border-b border-hairline p-2">
            <span className="text-[12px] truncate flex-1 min-w-[80px]" title={selected}>{selected}</span>
            {dirtyPaths.includes(selected) && <span className="text-[11px] text-accent-warm">{t("files.unsaved")}</span>}
            <Button size="icon" variant="ghost" aria-label={t("files.reload")} title={t("files.reload")} disabled={Boolean(session.saving)}
              onClick={() => { if (dirtyPaths.includes(selected)) setReloadConfirm(true); else void openFile(scope, selected, true); }}><RefreshCw className="h-3.5 w-3.5" /></Button>
            {onReference && ([
              [conversationId, sideConversationId ? "files.referenceMain" : "files.reference"],
              [sideConversationId, "files.referenceSide"],
            ] as const).map(([owner, label]) => owner && (
              <Button key={owner} size="xs" variant="ghost" aria-label={t(label)}
                title={t(dirtyPaths.includes(selected) ? "files.saveBeforeReference" : label)}
                disabled={document.saved.isBinary || document.saved.truncated || dirtyPaths.includes(selected)}
                onClick={() => {
                  const editor = editorRef.current;
                  onReference(formatFileReference(selected, document.draft, editor?.selectionStart ?? 0, editor?.selectionEnd ?? 0,
                    committed ? document.saved.revision ?? undefined : undefined), owner);
                }}>
                <Quote className="h-3.5 w-3.5" />{t(label)}
              </Button>
            ))}
            {committed && document.saved.revision && <code className="text-[11px] text-ink-muted" title={document.saved.revision}>{document.saved.revision.slice(0, 12)}</code>}
            {!committed && <Button size="xs" variant="outline" disabled={readOnly || !dirtyPaths.includes(selected) || Boolean(session.saving) || session.loading.includes(`file:${selected}`)} onClick={() => { void saveSelected(); }}>
              {session.saving === selected ? <Loader2 className="h-3 w-3 animate-spin" /> : <Save className="h-3 w-3" />}{t("files.save")}</Button>}
          </div>
          {document.saved.isBinary ? <p className="p-4 text-[12px] text-ink-secondary">{t("files.binary")}</p> : <>
            {document.saved.truncated && <p className="p-2 text-[12px] text-ink-secondary">{t("files.truncated")}</p>}
            <div className="flex-1 min-h-0 flex overflow-hidden font-mono text-[12px] leading-5">
              <div ref={gutterRef} aria-hidden="true" className="shrink-0 overflow-hidden py-2 px-2 text-right text-ink-muted select-none bg-subtle">
                <pre>{document.draft.split("\n").map((_, index) => index + 1).join("\n")}</pre>
              </div>
              <textarea ref={editorRef} data-testid="files-editor" aria-label={t("files.editor", { path: selected })} value={document.draft} readOnly={readOnly}
                spellCheck={false} wrap="off" onChange={(event) => { edit(scope, selected, event.target.value); setNotice(null); }}
                onScroll={(event) => { if (gutterRef.current) gutterRef.current.scrollTop = event.currentTarget.scrollTop; }}
                className="flex-1 min-w-0 resize-none overflow-auto bg-canvas p-2 text-ink-primary outline-none font-mono text-[12px] leading-5" />
            </div>
          </>}
        </>}
      </div>
    </div>
    <Dialog open={operation !== null} onClose={() => { if (!busy) setOperation(null); }} ariaLabel={t("files.fileAction")}>
      <div className="p-5 space-y-4">
        <h2 className="text-base font-medium">{operation?.op === "delete" ? t("files.deleteConfirm") : t("files.fileAction")}</h2>
        {operation?.op === "delete" ? <><p className="text-[13px] break-all">{operation.path}</p><p className="text-[12px] text-ink-secondary">{t("files.deleteWarning")}</p></> :
          <label className="block text-[12px]">{t("files.relativePath")}<input autoFocus value={pathDraft} onChange={(event) => setPathDraft(event.target.value)} className="mt-2 w-full rounded border border-hairline bg-canvas p-2" /></label>}
        {error && errorView && <p role="alert" className="text-[12px] text-accent-rose break-words">{errorView.summary} {errorView.nextStep}</p>}
        <div className="flex justify-end gap-2"><Button variant="ghost" disabled={busy} onClick={() => setOperation(null)}>{t("files.cancel")}</Button>
          <Button variant={operation?.op === "delete" ? "danger" : "default"} disabled={busy || (operation?.op !== "delete" && !pathDraft.trim())} onClick={() => { void runMutation(); }}>{operation?.op === "delete" ? t("files.delete") : t("files.confirm")}</Button></div>
      </div>
    </Dialog>
    <Dialog open={reloadConfirm} onClose={() => setReloadConfirm(false)} ariaLabel={t("files.discardTitle")}>
      <div className="p-5 space-y-4"><h2 className="font-medium">{t("files.discardTitle")}</h2><p className="text-[13px]">{t("files.discardBody")}</p>
        <div className="flex justify-end gap-2"><Button variant="ghost" onClick={() => setReloadConfirm(false)}>{t("files.cancel")}</Button><Button variant="danger" onClick={() => { setReloadConfirm(false); if (selected) void openFile(scope, selected, true); }}>{t("files.reload")}</Button></div></div>
    </Dialog>
  </section>;
}
