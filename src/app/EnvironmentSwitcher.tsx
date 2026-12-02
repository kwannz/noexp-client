import { useEffect, useRef, useState, type ReactNode } from "react";
import { AlertTriangle, ChevronDown, FolderOpen, Laptop, Plus, RotateCw, Server } from "lucide-react";
import type { SshHostSummary } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { ipc } from "@/core/transport";
import { describeErrorSummary, LocalizedError } from "@/core/errors";
import { logWarn } from "@/core/log";
import { cn } from "@/ui/utils";
import { ConnectServerForm } from "@/features/ssh/ConnectServerForm";
import { RemoteHostPanel } from "@/features/ssh/RemoteHostPanel";
import { formatSshAliasOption, getSshStatePresentation, sshStateDotClass } from "@/features/ssh/sshLogic";
import { useSshStore } from "@/features/ssh/store";

const baseName = (path: string | null | undefined) => path?.split(/[/\\]/).filter(Boolean).pop() || null;
const ROW = "flex w-full min-w-0 items-center gap-2 rounded-md px-2 py-1.5 text-left text-[12px] hover:bg-subtle disabled:opacity-60";

export interface EnvironmentSwitcherProps {
  conversationId: string | null;
  /** The conversation's local folder, when it has one. */
  localPath: string | null;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Centered pill on the empty conversation home; a compact button above the conversation otherwise. */
  pill?: boolean;
  /** Local workspace controls (branch, worktree, review) shown in the Local group. */
  localTools?: ReactNode;
  onRequireConversation: () => Promise<string | null>;
  onBrowseLocal: () => void;
  /** Binds a local folder and moves the conversation off its server; reports its own outcome. */
  onSelectLocalFolder: (conversationId: string, path: string) => Promise<void>;
  onRemoteSelected: () => void;
  onOpenForwardPreview: (localPort: number) => void;
}

/**
 * The one place a conversation chooses where it works: a local folder or an SSH server.
 * The trigger always shows the current environment, its state and its folder name.
 */
export function EnvironmentSwitcher(props: EnvironmentSwitcherProps) {
  const { conversationId, localPath, open, onOpenChange, pill = false } = props;
  const { t } = useI18n();
  const ssh = useSshStore();
  const host: SshHostSummary | null = conversationId
    ? ssh.profiles.find((p) => p.id === ssh.bindings[conversationId]) ?? null : null;
  const [recent, setRecent] = useState<string[]>([]);
  const [connecting, setConnecting] = useState<string | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const loadAliases = ssh.loadAliases;

  useEffect(() => {
    if (!open) return;
    setError(null);
    void loadAliases();
    void ipc.browseLocalDirectories(null).then((result) => setRecent(result.recentFolders), (err: unknown) => {
      logWarn("environment", "recent_folders_failed", err);
      setError(err);
    });
    const onPointer = (event: PointerEvent) => {
      const target = event.target as Node;
      // A dialog opened from the popover's folder tools sits on top of it; working in that dialog
      // keeps the popover, so closing the dialog can return focus to the control that opened it.
      if (target instanceof Element && target.closest('[aria-modal="true"]')) return;
      if (rootRef.current && !rootRef.current.contains(target)) onOpenChange(false);
    };
    const onKey = (event: KeyboardEvent) => { if (event.key === "Escape") onOpenChange(false); };
    window.addEventListener("pointerdown", onPointer);
    window.addEventListener("keydown", onKey);
    return () => { window.removeEventListener("pointerdown", onPointer); window.removeEventListener("keydown", onKey); };
  }, [open, loadAliases, onOpenChange]);

  const step = async (event: string, action: (conversation: string) => Promise<void>) => {
    setError(null); setNotice(null);
    try {
      const id = conversationId || await props.onRequireConversation();
      if (!id) throw new LocalizedError(t("files.createConversation"));
      await action(id);
    } catch (err) {
      logWarn("environment", event, err);
      setError(err);
    }
  };
  const bind = async (id: string, profileId: string | null) => {
    const released = await ssh.bind(id, profileId);
    if (released) setNotice(t("env.released", { host: released.label }));
  };
  const chooseHost = (target: SshHostSummary) => step("use_server_failed", async (id) => {
    await bind(id, target.id);
    props.onRemoteSelected();
    if (getSshStatePresentation(target.state).showConnectButton) {
      setConnecting(target.id);
      try { await ssh.connect(target.id, target.readOnlyMode); } finally { setConnecting(null); }
    }
  });
  const unsavedAliases = ssh.aliases.filter((entry) => !ssh.profiles.some((p) => p.alias === entry.alias));

  // A binding to a server that is not listed, or bindings that could not be read: the environment is unknown, not local.
  const unknown = Boolean(ssh.bindingsError) || Boolean(conversationId && ssh.bindings[conversationId] && !host);
  const loadProblem = describeErrorSummary(ssh.bindingsError ?? ssh.loadError, t);
  const current = unknown
    ? { icon: <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-accent-rose" />, name: t("env.loadFailed"), dir: null, dot: null, status: null }
    : host
    ? { icon: <Server className="h-3.5 w-3.5 shrink-0" />, name: host.label, dir: baseName(host.remoteDir), dot: sshStateDotClass(host.state),
        status: t(getSshStatePresentation(host.state).labelKey) }
    : { icon: <Laptop className="h-3.5 w-3.5 shrink-0" />, name: baseName(localPath) || t("home.localWorkspace"), dir: null, dot: null, status: null };

  return <div ref={rootRef} className={cn("relative min-w-0", pill ? "workspace-home-scope" : "max-w-full")}>
    <div className="flex min-w-0 max-w-full items-center gap-1">
    <button type="button" data-testid="environment-switcher" aria-haspopup="dialog" aria-expanded={open}
      title={loadProblem ?? (host ? `${host.alias}${host.remoteDir ? `:${host.remoteDir}` : ""}` : localPath ?? undefined)}
      onClick={() => onOpenChange(!open)}
      className={cn("flex min-w-0 max-w-full items-center gap-1.5 text-ink-secondary hover:text-ink-primary",
        pill ? "h-10 gap-2 rounded-full border border-hairline bg-surface pl-1.5 pr-3 text-sm text-ink-primary hover:bg-sidebar-hover transition-colors"
          : "text-[12px] rounded-md px-1.5 py-1 hover:bg-subtle")}>
      {pill ? <span className="grid h-7 w-7 shrink-0 place-items-center rounded-full bg-elevated text-ink-secondary">{current.icon}</span> : current.icon}
      <span className="min-w-0 truncate max-w-[min(220px,50vw)]">{current.name}</span>
      {current.dot && <span className={cn("h-1.5 w-1.5 shrink-0 rounded-full", current.dot)} aria-label={current.status ?? undefined} />}
      {current.dir && <span className="min-w-0 truncate max-w-[30vw] font-mono text-ink-muted">{current.dir}</span>}
      {loadProblem && !unknown && <AlertTriangle className="h-3 w-3 shrink-0 text-accent-rose" aria-label={t("env.loadFailed")} />}
      <ChevronDown className="h-3 w-3 shrink-0" aria-hidden="true" />
    </button>
    {loadProblem && <button type="button" data-testid="environment-retry" title={loadProblem}
      className="flex shrink-0 items-center gap-1 rounded-md px-1.5 py-1 text-[12px] text-accent-rose hover:bg-subtle"
      onClick={() => void ssh.load()}>
      <RotateCw className="h-3 w-3" aria-hidden="true" /><span>{t("env.retryLoad")}</span>
    </button>}
    </div>
    {open && <div role="dialog" aria-label={t("env.title")} data-testid="environment-popover"
      className={cn("z-30 max-h-[70vh] overflow-y-auto rounded-xl border border-hairline bg-surface p-2 shadow-popover space-y-2",
        pill ? "workspace-home-scope-menu" : "absolute left-0 top-[calc(100%+4px)] w-[min(380px,calc(100vw-24px))]")}>
      {host && <section className="rounded-lg border border-hairline p-2">
        <p className="mb-2 truncate font-mono text-[11.5px] text-ink-muted" title={host.alias}>{host.alias}{host.remoteDir ? `:${host.remoteDir}` : ""}</p>
        <RemoteHostPanel key={host.id} host={host} onOpenPreview={props.onOpenForwardPreview} />
      </section>}

      <section aria-label={t("env.local")}>
        <h3 className="px-2 py-1 text-[11px] text-ink-muted">{t("env.local")}</h3>
        {host && localPath && <button type="button" className={ROW} title={localPath}
          onClick={() => void step("use_local_failed", (id) => bind(id, null))}>
          <Laptop className="h-3.5 w-3.5 shrink-0" /><span className="truncate">{baseName(localPath)}</span>
        </button>}
        <button type="button" className={ROW} data-testid="environment-open-folder"
          onClick={() => { onOpenChange(false); props.onBrowseLocal(); }}>
          <FolderOpen className="h-3.5 w-3.5 shrink-0" /><span>{t("files.openFolder")}</span>
        </button>
        {/* The folder tools sit above the recent folders, which load after the popover opens; rows
            arriving above them would move the tools out from under a click aimed at them. */}
        {!host && localPath && props.localTools && <div className="my-1">{props.localTools}</div>}
        {recent.filter((path) => host || path !== localPath).slice(0, 5).map((path) => <button key={path} type="button" className={ROW} title={path}
          onClick={() => void step("use_recent_folder_failed", (id) => props.onSelectLocalFolder(id, path))}>
          <span className="w-3.5 shrink-0" /><span className="truncate">{path}</span>
        </button>)}
      </section>

      <section aria-label={t("env.remote")}>
        <h3 className="px-2 py-1 text-[11px] text-ink-muted">{t("env.remote")}</h3>
        {ssh.bindingsError != null && <p role="alert" className="px-2 text-[12px] text-accent-rose">{describeErrorSummary(ssh.bindingsError, t)}</p>}
        {ssh.loadError != null && <p role="alert" className="px-2 text-[12px] text-accent-rose">{describeErrorSummary(ssh.loadError, t)}</p>}
        {ssh.profiles.map((profile) => <button key={profile.id} type="button" className={ROW} disabled={connecting !== null}
          aria-current={profile.id === host?.id || undefined} onClick={() => void chooseHost(profile)}>
          <span className={cn("h-1.5 w-1.5 shrink-0 rounded-full", sshStateDotClass(profile.state))} />
          <span className="min-w-0 flex-1 truncate">{profile.label}</span>
          <span className="shrink-0 text-ink-muted">{connecting === profile.id ? t("env.connecting") : t(getSshStatePresentation(profile.state).labelKey)}</span>
        </button>)}
        {unsavedAliases.map((entry) => <button key={entry.alias} type="button" className={ROW} disabled={connecting !== null}
          onClick={() => void step("connect_alias_failed", async (id) => {
            setConnecting(entry.alias);
            try {
              const saved = await ssh.connectServer({ alias: entry.alias, label: entry.alias, readOnlyMode: true, remoteDir: "" });
              await bind(id, saved.id);
              props.onRemoteSelected();
            } finally { setConnecting(null); }
          })}>
          <Server className="h-3.5 w-3.5 shrink-0 text-ink-muted" />
          <span className="min-w-0 flex-1 truncate font-mono">{formatSshAliasOption(entry)}</span>
          {connecting === entry.alias && <span className="shrink-0 text-ink-muted">{t("env.connecting")}</span>}
        </button>)}
        {ssh.aliasError != null && <p role="alert" className="px-2 text-[12px] text-accent-rose">{describeErrorSummary(ssh.aliasError, t)}</p>}
        <details className="mt-1 rounded-lg px-2">
          <summary className="flex cursor-pointer items-center gap-2 py-1.5 text-[12px] text-ink-secondary"><Plus className="h-3.5 w-3.5" />{t("env.connectServer")}</summary>
          <div className="pb-2">
            <ConnectServerForm onConnected={(saved) => void step("bind_server_failed", async (id) => {
              await bind(id, saved.id);
              props.onRemoteSelected();
            })} />
          </div>
        </details>
      </section>
      {notice && <p role="status" className="px-2 text-[12px] text-ink-secondary">{notice}</p>}
      {error != null && <p role="alert" className="break-words px-2 text-[12px] text-accent-rose">{describeErrorSummary(error, t)}</p>}
    </div>}
  </div>;
}
