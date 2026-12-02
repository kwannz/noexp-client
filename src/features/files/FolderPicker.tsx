import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowUp, Folder, FolderOpen, FolderPlus, GitBranch, Loader2 } from "lucide-react";
import type { BrowseLocalDirsResult } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { ipc, isTauriRuntime } from "@/core/transport";
import { extractErrorMessage } from "@/core/errors";
import { isImeComposing } from "@/ui/ime";
import { Button, Dialog } from "@/ui/primitives";

export function FolderPicker({ open, initialPath, onClose, onSelect, onCreate }: {
  open: boolean;
  initialPath: string | null;
  onClose: () => void;
  onSelect: (path: string) => Promise<boolean>;
  onCreate: (name: string) => Promise<boolean>;
}) {
  const { t } = useI18n();
  const [listing, setListing] = useState<BrowseLocalDirsResult | null>(null);
  const [path, setPath] = useState("");
  const [loading, setLoading] = useState(false);
  const [selecting, setSelecting] = useState(false);
  const selectionInFlight = useRef(false);
  const mounted = useRef(true);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  const [error, setError] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [name, setName] = useState("");
  // Each browse gets a generation; only the latest one may update the picker. `editedDuring` is the
  // generation that was current when the user last typed a path: a listing that answers after the
  // user replaced the field keeps the typed path instead of writing its own folder over it.
  const generation = useRef(0);
  const editedDuring = useRef(-1);
  const browse = useCallback(async (nextPath: string | null) => {
    const current = ++generation.current;
    setLoading(true); setError(null);
    await ipc.browseLocalDirectories(nextPath).then((value) => {
      if (generation.current !== current) return;
      setListing(value);
      if (editedDuring.current !== current) setPath(value.currentPath);
    }, (reason: unknown) => {
      if (generation.current === current) setError(extractErrorMessage(reason));
    });
    if (generation.current === current) setLoading(false);
  }, []);
  useEffect(() => {
    if (open && !creating) void browse(initialPath);
    return () => { generation.current += 1; };
  }, [open, initialPath, browse, creating]);
  useEffect(() => { if (open) { setCreating(false); setName(""); } }, [open]);
  const select = async (action: () => Promise<boolean>) => {
    if (selectionInFlight.current) return;
    selectionInFlight.current = true;
    setSelecting(true); setError(null);
    try {
      if (await action() && mounted.current) onClose();
    } catch (reason) {
      if (mounted.current) setError(extractErrorMessage(reason));
    } finally {
      selectionInFlight.current = false;
      if (mounted.current) setSelecting(false);
    }
  };
  return <Dialog open={open} onClose={() => { if (!selecting) onClose(); }} ariaLabel={t("files.workspace")} className="max-w-xl">
    <div className="p-4 sm:p-5 space-y-3">
      <h2 className="text-base font-medium">{t("files.workspace")}</h2>
      <div className="flex flex-wrap gap-2">
        <Button size="sm" variant={creating ? "ghost" : "outline"} aria-pressed={!creating} disabled={selecting} onClick={() => { setCreating(false); setError(null); }}>{t("files.openFolder")}</Button>
        <Button size="sm" variant={creating ? "outline" : "ghost"} aria-pressed={creating} disabled={selecting} onClick={() => { setCreating(true); setError(null); }}>{t("files.newWorkspace")}</Button>
      </div>
      <p className="text-[12px] text-ink-secondary">{t("files.serverFolders")}</p>
      {creating && <div className="space-y-3 py-3">
        <label className="block text-[12px]">{t("files.projectName")}
          <input autoFocus value={name} maxLength={80} disabled={selecting} onChange={(event) => setName(event.target.value)}
            onKeyDown={(event) => { if (event.key === "Enter" && !isImeComposing(event) && name.trim()) { event.preventDefault(); void select(() => onCreate(name.trim())); } }}
            className="mt-2 w-full rounded border border-hairline bg-canvas p-2 text-[13px]" />
        </label>
        <p className="text-[12px] text-ink-secondary">{t("files.newWorkspaceLocation")}</p>
      </div>}
      <div hidden={creating} className="space-y-3">
      <form className="flex gap-2" onSubmit={(event) => { event.preventDefault(); if (path.trim()) void browse(path.trim()); }}>
        <Button type="button" size="icon" variant="outline" aria-label={t("files.parentFolder")} disabled={!listing?.parentPath || loading || selecting} onClick={() => { if (listing?.parentPath) void browse(listing.parentPath); }}><ArrowUp className="h-4 w-4" /></Button>
        <input aria-label={t("files.folderPath")} value={path} onChange={(event) => { editedDuring.current = generation.current; setPath(event.target.value); }} onKeyDown={(event) => { if (isImeComposing(event) && event.key === "Enter") event.preventDefault(); }}
          className="flex-1 min-w-0 rounded border border-hairline bg-canvas px-2 font-mono text-[12px]" />
        <Button type="submit" size="sm" variant="outline" disabled={selecting || !path.trim()}>{t("files.browse")}</Button>
      </form>
      <div className="max-h-[45vh] min-h-[160px] overflow-auto rounded border border-hairline">
        {loading ? <p role="status" className="p-4 text-[12px] text-ink-secondary">{t("files.loading")}</p> : listing && <>
          {listing.recentFolders.length > 0 && <div className="p-2 border-b border-hairline">
            <p className="px-2 py-1 text-[11px] text-ink-muted">{t("files.recent")}</p>
            {listing.recentFolders.map((recent) => <button key={recent} type="button" disabled={selecting} onClick={() => { void browse(recent); }}
              className="block w-full rounded px-2 py-1.5 text-left text-[12px] truncate hover:bg-subtle" title={recent}>{recent}</button>)}
          </div>}
          {listing.directories.length === 0 && <p className="p-4 text-[12px] text-ink-muted">{t("files.noSubfolders")}</p>}
          {listing.directories.map((directory) => <button key={directory.path} type="button" disabled={selecting} onClick={() => { void browse(directory.path); }}
            className="flex w-full items-center gap-2 px-3 py-2 text-left text-[13px] hover:bg-subtle">
            <Folder className="h-4 w-4 shrink-0 text-ink-muted" /><span className="truncate">{directory.name}</span>{directory.isGitRepo && <GitBranch className="h-3 w-3 ml-auto text-ink-muted" />}
          </button>)}
        </>}
      </div>
      </div>
      {error && <p role="alert" className="text-[12px] text-accent-rose break-words">{error}</p>}
      <div className="flex flex-wrap justify-end gap-2">
        {!creating && isTauriRuntime() && <Button size="sm" variant="ghost" disabled={selecting || loading} onClick={() => {
          void select(async () => {
            const chosen = await ipc.pickNativeFolder();
            if (chosen && mounted.current) await browse(chosen);
            return false;
          });
        }}>{t("files.nativePicker")}</Button>}
        <Button size="sm" variant="ghost" disabled={selecting} onClick={onClose}>{t("files.cancel")}</Button>
        {creating ? <Button size="sm" disabled={selecting || !name.trim()} onClick={() => { void select(() => onCreate(name.trim())); }}>
          {selecting ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <FolderPlus className="h-3.5 w-3.5" />}{t("files.newWorkspace")}
        </Button> : <Button size="sm" disabled={loading || selecting || !listing || Boolean(error) || path.trim() !== listing.currentPath} onClick={() => { if (listing) void select(() => onSelect(listing.currentPath)); }}>
          {selecting ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <FolderOpen className="h-3.5 w-3.5" />}{t("files.useFolder")}</Button>
        }
      </div>
    </div>
  </Dialog>;
}
