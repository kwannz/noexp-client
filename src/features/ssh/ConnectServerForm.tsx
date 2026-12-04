/**
 * 职责：连接新 SSH 远端主机表单（支持 `~/.ssh/config` 别名或 `user@host[:port]`、默认远端目录与只读模式）。
 * 边界与依赖：依赖 `./sshLogic`、`./store` 与 `@/ui/primitives`，零密码字段（仅信任系统 OpenSSH 密钥与指纹确认）。
 * 核心不变量/约束：提交前经 `parseSshDestination` 本地校验；连接失败经 `describeAppError` 如实展示。
 */
import { useState } from "react";
import { Loader2, Plug } from "lucide-react";
import type { SshHostSummary } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { describeAppError } from "@/core/errors";
import { logWarn } from "@/core/log";
import { Button, Switch } from "@/ui/primitives";
import { parseSshDestination } from "./sshLogic";
import { useSshStore } from "./store";

const INPUT = "h-8 w-full min-w-0 rounded-lg border border-hairline bg-canvas px-2 font-mono text-[12px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-cool/60";

/**
 * "Connect remote server": an `~/.ssh/config` alias or `user@host[:port]`, an optional default
 * remote folder and read-only. A first connection or a changed host key stops at the host
 * fingerprint question before anything is trusted. No password field: OpenSSH keys only.
 */
export function ConnectServerForm({ initialDestination = "", onConnected }: {
  initialDestination?: string;
  onConnected: (host: SshHostSummary) => void;
}) {
  const { t } = useI18n();
  const connectServer = useSshStore((s) => s.connectServer);
  const [destination, setDestination] = useState(initialDestination);
  const [remoteDir, setRemoteDir] = useState("");
  const [readOnlyMode, setReadOnlyMode] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const parsed = parseSshDestination(destination);
  const invalid = !parsed.ok && parsed.reason !== "empty"
    ? t(parsed.reason === "spaces" ? "env.destinationSpaces" : "env.destinationPort") : null;

  const submit = async () => {
    if (!parsed.ok || busy) return;
    setBusy(true); setError(null);
    try {
      onConnected(await connectServer({ alias: parsed.alias, label: destination.trim(), readOnlyMode, remoteDir }));
    } catch (err) {
      logWarn("ssh", "connect_server_failed", err);
      setError(describeAppError(err, t).summary);
    } finally {
      setBusy(false);
    }
  };

  return <form data-testid="ssh-connect-form" className="space-y-2 text-[12px]" onSubmit={(event) => { event.preventDefault(); void submit(); }}>
    <label className="block space-y-1">
      <span className="text-ink-secondary">{t("env.destination")}</span>
      <input className={INPUT} value={destination} autoComplete="off" spellCheck={false}
        placeholder="user@host:22" onChange={(event) => setDestination(event.target.value)} />
    </label>
    {invalid && <p role="alert" className="text-accent-rose">{invalid}</p>}
    <label className="block space-y-1">
      <span className="text-ink-secondary">{t("env.remoteDir")}</span>
      <input className={INPUT} value={remoteDir} autoComplete="off" spellCheck={false}
        placeholder={t("env.remoteDirPlaceholder")} onChange={(event) => setRemoteDir(event.target.value)} />
    </label>
    <div className="flex items-center gap-2">
      <Switch checked={readOnlyMode} onCheckedChange={setReadOnlyMode} label={t("ssh.startReadOnlyAria")} />
      <span className="text-ink-secondary">{t("ssh.startReadOnly")}</span>
    </div>
    <p className="text-ink-muted leading-snug">{t("env.keysFromConfig")}</p>
    {busy && <p role="status" className="text-ink-secondary">{t("env.connecting")}</p>}
    {error && <p role="alert" className="break-words text-accent-rose">{error}</p>}
    <div className="flex justify-end">
      <Button type="submit" size="sm" variant="accent" disabled={!parsed.ok || busy}>
        {busy ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Plug className="h-3.5 w-3.5" />}{t("common.connect")}
      </Button>
    </div>
  </form>;
}
