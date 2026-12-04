/**
 * 职责：单台已保存 SSH 主机的实时状态、读写锁切换、远端工作目录与本地端口转发控制面板。
 * 边界与依赖：依赖 `./sshLogic`、`./store` 与 `@/ui/primitives`；预览跳转通过 `onOpenPreview` 回调交由上层路由。
 * 核心不变量/约束：端口转发仅在 `connected`/`direct_available` 态可增改；所有异常统一记录 `logWarn` 并经 `describeAppError` 呈现。
 */
import { useState } from "react";
import { ExternalLink, Lock, Plug, PlugZap, Plus, Trash2, X } from "lucide-react";
import type { SshHostSummary } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { describeAppError } from "@/core/errors";
import { logWarn } from "@/core/log";
import { Button, Switch } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import { getSshStatePresentation, sshStateDotClass } from "./sshLogic";
import { sshHostConfigOf, useSshStore } from "./store";

const INPUT = "h-8 min-w-0 rounded-lg border border-hairline bg-canvas px-2 font-mono text-[12px] text-ink-primary focus:outline-none focus:border-accent-cool/60";

function validPort(text: string): number | null {
  const value = Number(text);
  return Number.isInteger(value) && value >= 1 && value <= 65535 ? value : null;
}

/** State, retry, remote folder and port forwards of one SSH host. */
export function RemoteHostPanel({ host, onOpenPreview }: {
  host: SshHostSummary;
  onOpenPreview: (localPort: number) => void;
}) {
  const { t } = useI18n();
  const store = useSshStore();
  const meta = getSshStatePresentation(host.state);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [dirDraft, setDirDraft] = useState<string | null>(null);
  const [localPort, setLocalPort] = useState("");
  const [remotePort, setRemotePort] = useState("");
  const [confirmDelete, setConfirmDelete] = useState(false);
  const run = async (event: string, action: () => Promise<unknown>) => {
    if (busy) return;
    setBusy(true); setError(null); setNotice(null);
    try {
      await action();
    } catch (err) {
      logWarn("ssh", event, err);
      setError(describeAppError(err, t).summary);
    } finally {
      setBusy(false);
    }
  };
  const connected = host.state === "connected" || host.state === "direct_available";
  const forwardLocal = validPort(localPort.trim() || remotePort);
  const forwardRemote = validPort(remotePort);
  const forwards = host.forwards ?? [];

  return <div data-testid="ssh-host-panel" className="space-y-3 text-[12px]">
    <div className="flex flex-wrap items-center gap-2">
      <span className={cn("h-2 w-2 shrink-0 rounded-full", sshStateDotClass(host.state))} aria-hidden="true" />
      <span data-testid="ssh-host-state" className="text-ink-primary">{t(meta.labelKey)}</span>
      {host.state === "reconnecting" && typeof host.reconnectAttempt === "number" &&
        <span className="text-ink-muted">{t("ssh.reconnectingAttempt", { attempt: host.reconnectAttempt })}</span>}
      <span className="ml-auto flex items-center gap-1">
        {meta.showConnectButton && <Button size="xs" variant="outline" disabled={busy}
          onClick={() => void run("connect_failed", () => store.connect(host.id, host.readOnlyMode))}>
          <Plug className="h-3 w-3" />{host.state === "disconnected" ? t("common.connect") : t("ssh.retryConnect")}
        </Button>}
        {meta.showDisconnectButton && <Button size="xs" variant="ghost" disabled={busy}
          onClick={() => void run("disconnect_failed", () => store.disconnect(host.id))}>
          <PlugZap className="h-3 w-3" />{t("common.disconnect")}
        </Button>}
      </span>
    </div>
    {host.state === "failed" && <p className="text-ink-muted">{t("env.failedHint")}</p>}
    {host.state === "stopped" && <p className="text-ink-muted">{t("env.stoppedHint")}</p>}
    {meta.isDirectAvailable && <p className="text-ink-muted">{t("ssh.directAvailableHint")}</p>}
    {host.lastError && <p className="break-words text-accent-rose">{host.lastError}</p>}

    <div className="flex items-center gap-2">
      <Switch checked={host.readOnlyMode} disabled={busy} label={t("ssh.toggleReadOnlyAria")}
        onCheckedChange={(readOnlyMode) => void run("save_failed", () => store.save(sshHostConfigOf(host, { readOnlyMode })))} />
      <span className="inline-flex items-center gap-1 text-ink-secondary">
        {host.readOnlyMode && <Lock className="h-3 w-3" />}{host.readOnlyMode ? t("ssh.readOnly") : t("ssh.readWrite")}
      </span>
    </div>

    <label className="block space-y-1">
      <span className="text-ink-secondary">{t("env.remoteDir")}</span>
      <span className="flex gap-1.5">
        <input className={cn(INPUT, "flex-1")} value={dirDraft ?? host.remoteDir ?? ""} placeholder={t("env.remoteDirPlaceholder")}
          onChange={(event) => setDirDraft(event.target.value)} />
        <Button size="xs" variant="outline" className="h-8" disabled={busy || !connected || dirDraft === null}
          onClick={() => void run("set_remote_dir_failed", async () => {
            await store.setRemoteDir(host.id, dirDraft?.trim() || null);
            setDirDraft(null);
          })}>{t("env.setRemoteDir")}</Button>
      </span>
    </label>

    <section data-testid="ssh-port-forwards" className="space-y-1.5">
      <h4 className="text-ink-primary font-medium">{t("ssh.portForwards.title")}</h4>
      <p className="text-ink-muted">{t("ssh.portForwards.sessionOnly")}</p>
      {forwards.length === 0 ? <p className="text-ink-muted">{t("ssh.portForwards.empty")}</p> :
        <ul className="space-y-1">{forwards.map((fwd) => <li key={`${fwd.localPort}-${fwd.remotePort}`} className="rounded-lg border border-hairline px-2 py-1.5">
          <div className="flex items-center gap-1">
            <span className="flex-1 truncate font-mono">127.0.0.1:{fwd.localPort} → {fwd.remotePort}</span>
            <Button size="xs" variant="ghost" onClick={() => onOpenPreview(fwd.localPort)}>
              <ExternalLink className="h-3 w-3" />{t("ssh.portForwards.openPreview")}
            </Button>
            <Button size="icon" variant="ghost" className="h-6 w-6" disabled={busy} aria-label={t("ssh.portForwards.cancel")} title={t("ssh.portForwards.cancel")}
              onClick={() => void run("cancel_forward_failed", () => store.cancelForward(host.id, fwd.localPort, fwd.remotePort))}>
              <X className="h-3 w-3" />
            </Button>
          </div>
          {fwd.notice && <p className="text-accent-warm">{fwd.notice}</p>}
        </li>)}</ul>}
      <div className="grid grid-cols-[1fr_1fr_auto] gap-1.5">
        <input className={INPUT} inputMode="numeric" value={remotePort} onChange={(event) => setRemotePort(event.target.value)}
          placeholder={t("ssh.portForwards.remotePort")} aria-label={t("ssh.portForwards.remotePort")} />
        <input className={INPUT} inputMode="numeric" value={localPort} onChange={(event) => setLocalPort(event.target.value)}
          placeholder={t("env.localPortSame")} aria-label={t("ssh.portForwards.localPort")} />
        <Button size="xs" variant="outline" className="h-8" disabled={busy || !connected || !forwardLocal || !forwardRemote}
          onClick={() => {
            if (!forwardLocal || !forwardRemote) return;
            void run("add_forward_failed", async () => {
              const updated = await store.addForward(host.id, forwardLocal, forwardRemote);
              const made = updated.forwards.find((f) => f.remotePort === forwardRemote && f.requestedLocalPort === forwardLocal);
              setLocalPort(""); setRemotePort("");
              setNotice(made?.notice ?? (made ? t("ssh.portForwards.forwardedToast", { localPort: made.localPort, remotePort: forwardRemote }) : null));
            });
          }}><Plus className="h-3 w-3" />{t("ssh.portForwards.add")}</Button>
      </div>
    </section>

    {notice && <p role="status" className="text-ink-secondary">{notice}</p>}
    {error && <p role="alert" className="break-words text-accent-rose">{error}</p>}

    <div className="flex justify-end">
      {confirmDelete ? <span className="flex items-center gap-1">
        <span className="text-ink-secondary">{t("env.deleteServerConfirm")}</span>
        <Button size="xs" variant="danger" disabled={busy} onClick={() => void run("delete_failed", () => store.remove(host.id))}>{t("ssh.deleteHost")}</Button>
        <Button size="xs" variant="ghost" onClick={() => setConfirmDelete(false)}>{t("common.cancel")}</Button>
      </span> : <Button size="xs" variant="ghost" disabled={busy} onClick={() => setConfirmDelete(true)}>
        <Trash2 className="h-3 w-3" />{t("ssh.deleteHost")}
      </Button>}
    </div>
  </div>;
}
