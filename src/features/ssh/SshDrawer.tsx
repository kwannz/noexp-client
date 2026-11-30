import { useEffect, useRef, useState } from "react";
import {
  Check,
  FileText,
  Loader2,
  Lock,
  Play,
  Plus,
  Plug,
  PlugZap,
  Save,
  Server,
  ShieldCheck,
  Terminal,
  Trash2,
  Unlock,
  X,
} from "lucide-react";
import type { OffloadedRef, SshExecResult, SshProfile } from "@/core/bindings";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { isImeComposing, type KeyboardEventLike } from "@/ui/ime";
import { cn } from "@/ui/utils";
import { Badge, Button, Drawer, Switch } from "@/ui/primitives";

interface SshDrawerProps {
  open: boolean;
  onClose: () => void;
  profiles: SshProfile[];
  activeProfileId: string | null;
  onSelectProfile: (profileId: string) => void;
  onSaveProfile: (profile: SshProfile) => Promise<void>;
  onDeleteProfile: (profileId: string) => Promise<void>;
  onConnectProfile: (profileId: string, readOnlyMode: boolean) => Promise<void>;
  onDisconnectProfile: (profileId: string) => Promise<void>;
  onExecuteCommand: (
    profileId: string,
    command: string,
  ) => Promise<SshExecResult | null>;
  onFetchOffloadedRef: (refId: string) => Promise<OffloadedRef | null>;
}

const QUICK_COMMANDS: Array<{ labelKey: TranslationKey; cmd: string }> = [
  { labelKey: "ssh.quick.uptime", cmd: "uptime && df -h" },
  { labelKey: "ssh.quick.memory", cmd: "ps aux --sort=-%mem | head -n 10" },
  { labelKey: "ssh.quick.logs", cmd: "journalctl -n 120 --no-pager" },
];

export function createEmptySshProfileDraft(
  now = new Date().toISOString(),
): SshProfile {
  return {
    id: "",
    label: "",
    host: "",
    port: 22,
    username: "",
    identityFile: null,
    readOnlyMode: true,
    status: "disconnected",
    lastError: null,
    updatedAt: now,
  };
}

export function shouldTriggerSshCommandOnKeyDown(
  event: KeyboardEventLike & { key: string; repeat?: boolean },
  isBusy: boolean,
): boolean {
  if (isImeComposing(event)) return false;
  if (event.key !== "Enter") return false;
  if (event.repeat || isBusy) return false;
  return true;
}

export async function executeWithInFlightLock<T>(
  lockRef: { current: boolean },
  fn: () => Promise<T>,
): Promise<{ skipped: true } | { skipped: false; value: T }> {
  if (lockRef.current) {
    return { skipped: true };
  }
  lockRef.current = true;
  try {
    const value = await fn();
    return { skipped: false, value };
  } finally {
    lockRef.current = false;
  }
}

export function SshDrawer({
  open,
  onClose,
  profiles,
  activeProfileId,
  onSelectProfile,
  onSaveProfile,
  onDeleteProfile,
  onConnectProfile,
  onDisconnectProfile,
  onExecuteCommand,
  onFetchOffloadedRef,
}: SshDrawerProps) {
  const { t } = useI18n();
  const selected =
    profiles.find((p) => p.id === activeProfileId) ?? profiles[0] ?? null;

  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState<SshProfile | null>(null);
  const [command, setCommand] = useState("uptime && df -h");
  const [busy, setBusy] = useState(false);
  const runLockRef = useRef(false);
  const [lastResult, setLastResult] = useState<SshExecResult | null>(null);
  const [expandedRef, setExpandedRef] = useState<OffloadedRef | null>(null);
  const [loadingRef, setLoadingRef] = useState(false);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);

  useEffect(() => {
    if (selected && !editing) {
      setDraft({ ...selected });
    }
  }, [selected, editing]);

  useEffect(() => {
    if (!confirmDeleteId) return;
    const t = window.setTimeout(() => setConfirmDeleteId(null), 3200);
    return () => window.clearTimeout(t);
  }, [confirmDeleteId]);

  const startNewProfile = () => {
    setDraft(createEmptySshProfileDraft());
    setEditing(true);
  };

  const handleSave = async () => {
    if (!draft) return;
    const host = draft.host.trim();
    const username = draft.username.trim();
    if (!host || !username) return;
    const label = draft.label.trim() || `${username}@${host}`;
    setBusy(true);
    try {
      await onSaveProfile({ ...draft, host, username, label });
      setEditing(false);
    } finally {
      setBusy(false);
    }
  };

  const handleRun = async (overrideCmd?: string) => {
    if (!selected || runLockRef.current) return;
    const cmd = (overrideCmd ?? command).trim();
    if (!cmd) return;
    await executeWithInFlightLock(runLockRef, async () => {
      setCommand(cmd);
      setBusy(true);
      setExpandedRef(null);
      try {
        const res = await onExecuteCommand(selected.id, cmd);
        if (res) setLastResult(res);
      } finally {
        setBusy(false);
      }
    });
  };

  const handleLoadRef = async (refId: string) => {
    setLoadingRef(true);
    try {
      const ref = await onFetchOffloadedRef(refId);
      setExpandedRef(ref);
    } finally {
      setLoadingRef(false);
    }
  };

  const statusTone = (status: SshProfile["status"]) => {
    if (status === "connected") return "emerald" as const;
    if (status === "readonly") return "cool" as const;
    if (status === "error") return "danger" as const;
    return "neutral" as const;
  };

  const statusLabel = (status: SshProfile["status"]) => {
    if (status === "connected") return t("ssh.status.connected");
    if (status === "readonly") return t("ssh.status.readonly");
    if (status === "error") return t("ssh.status.error");
    return t("ssh.status.disconnected");
  };

  return (
    <Drawer
      open={open}
      onClose={onClose}
      title={t("ssh.title")}
      subtitle={t("ssh.subtitle")}
      widthClass="w-full sm:w-[460px]"
    >
      <div className="space-y-4">
        {/* Profile Selector Strip */}
        {profiles.length > 0 && (
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-1.5 overflow-x-auto pb-1">
              {profiles.map((p) => (
                <button
                  key={p.id}
                  type="button"
                  onClick={() => {
                    setEditing(false);
                    setConfirmDeleteId(null);
                    onSelectProfile(p.id);
                  }}
                  className={cn(
                    "inline-flex items-center gap-1.5 h-7 px-2.5 rounded-lg border text-[12px] shrink-0 transition-all duration-[150ms] ease-spring active:scale-[0.97]",
                    p.id === selected?.id && !editing
                      ? "bg-elevated border-strong text-ink-primary"
                      : "bg-canvas/70 border-hairline text-ink-secondary hover:text-ink-primary",
                  )}
                >
                  <span
                    className={cn(
                      "h-1.5 w-1.5 rounded-full",
                      p.status === "connected"
                        ? "bg-accent-emerald"
                        : p.status === "readonly"
                          ? "bg-accent-cool"
                          : p.status === "error"
                            ? "bg-accent-rose"
                            : "bg-ink-muted",
                    )}
                  />
                  <span className="font-mono">{p.label}</span>
                </button>
              ))}
            </div>
            <Button variant="outline" size="xs" onClick={startNewProfile}>
              <Plus className="h-3 w-3" />
              {t("ssh.addHost")}
            </Button>
          </div>
        )}

        {/* Profile Editor OR Active Connection Card */}
        {editing && draft ? (
          <div className="rounded-xl bg-elevated/80 border border-hairline p-4 space-y-3 animate-surface-enter">
            <div className="text-[12.5px] font-medium text-ink-primary">
              {draft.id ? t("ssh.editHost") : t("ssh.newHost")}
            </div>
            <div className="grid grid-cols-2 gap-2.5">
              <div className="space-y-1">
                <label className="text-[11px] text-ink-secondary">
                  {t("ssh.label")}
                </label>
                <input
                  value={draft.label}
                  onChange={(e) => setDraft({ ...draft, label: e.target.value })}
                  placeholder={t("ssh.label")}
                  className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[12px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60"
                />
              </div>
              <div className="space-y-1">
                <label className="text-[11px] text-ink-secondary">
                  {t("ssh.port")}
                </label>
                <input
                  type="number"
                  value={draft.port}
                  onChange={(e) =>
                    setDraft({ ...draft, port: Number(e.target.value) || 22 })
                  }
                  className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono tabular-nums text-[12px] text-ink-primary focus:outline-none focus:border-accent-warm/60"
                />
              </div>
            </div>
            <div className="grid grid-cols-2 gap-2.5">
              <div className="space-y-1">
                <label className="text-[11px] text-ink-secondary">
                  {t("ssh.host")}
                </label>
                <input
                  value={draft.host}
                  onChange={(e) => setDraft({ ...draft, host: e.target.value })}
                  placeholder={t("ssh.host")}
                  className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[12px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60"
                />
              </div>
              <div className="space-y-1">
                <label className="text-[11px] text-ink-secondary">
                  {t("ssh.username")}
                </label>
                <input
                  value={draft.username}
                  onChange={(e) =>
                    setDraft({ ...draft, username: e.target.value })
                  }
                  placeholder={t("ssh.username")}
                  className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[12px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60"
                />
              </div>
            </div>
            <div className="space-y-1">
              <label className="text-[11px] text-ink-secondary">
                {t("ssh.identityFile")}
              </label>
              <input
                value={draft.identityFile ?? ""}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    identityFile: e.target.value.trim() || null,
                  })
                }
                placeholder="~/.ssh/id_ed25519"
                className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[12px] text-ink-primary focus:outline-none focus:border-accent-warm/60"
              />
            </div>
            <div className="flex items-center justify-between pt-1">
              <span className="text-[12px] text-ink-secondary">
                {t("ssh.startReadOnly")}
              </span>
              <Switch
                checked={draft.readOnlyMode}
                onCheckedChange={(v) => setDraft({ ...draft, readOnlyMode: v })}
                label={t("ssh.startReadOnlyAria")}
              />
            </div>
            <div className="flex items-center justify-end gap-2 pt-2 border-t border-hairline">
              <Button
                variant="ghost"
                size="sm"
                onClick={() => setEditing(false)}
              >
                {t("common.cancel")}
              </Button>
              <Button
                variant="accent"
                size="sm"
                disabled={busy || !draft.host.trim() || !draft.username.trim()}
                onClick={() => void handleSave()}
              >
                <Save className="h-3.5 w-3.5" />
                {t("ssh.saveHost")}
              </Button>
            </div>
          </div>
        ) : selected ? (
          <>
            {/* Connection Card */}
            <div className="rounded-xl bg-elevated/75 border border-hairline p-4 space-y-3">
              <div className="flex items-start justify-between gap-2">
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <Server className="h-3.5 w-3.5 text-accent-cool shrink-0" />
                    <span className="text-[13.5px] font-semibold text-ink-primary truncate">
                      {selected.label}
                    </span>
                    <Badge
                      variant={statusTone(selected.status)}
                      className="uppercase font-mono text-[9.5px]"
                    >
                      {statusLabel(selected.status)}
                    </Badge>
                  </div>
                  <div className="font-mono text-[11.5px] tabular-nums text-ink-muted mt-1">
                    {selected.username}@{selected.host}:{selected.port}
                  </div>
                </div>
                <div className="flex items-center gap-1">
                  <Button
                    variant="ghost"
                    size="xs"
                    onClick={() => {
                      setDraft({ ...selected });
                      setEditing(true);
                    }}
                  >
                    {t("common.edit")}
                  </Button>
                  {profiles.length > 1 &&
                    (confirmDeleteId === selected.id ? (
                      <div className="flex items-center gap-0.5">
                        <Button
                          variant="danger"
                          size="icon"
                          className="h-6 w-6"
                          onClick={() => {
                            setConfirmDeleteId(null);
                            void onDeleteProfile(selected.id);
                          }}
                          title={t("ssh.confirmDeleteHost")}
                          aria-label={t("ssh.confirmDeleteHost")}
                        >
                          <Check className="h-3.5 w-3.5" />
                        </Button>
                        <Button
                          variant="ghost"
                          size="icon"
                          className="h-6 w-6"
                          onClick={() => setConfirmDeleteId(null)}
                          title={t("common.cancel")}
                          aria-label={t("ssh.cancelDeleteHost")}
                        >
                          <X className="h-3.5 w-3.5" />
                        </Button>
                      </div>
                    ) : (
                      <Button
                        variant="ghost"
                        size="icon"
                        className="h-6 w-6 text-ink-muted hover:text-accent-rose"
                        onClick={() => setConfirmDeleteId(selected.id)}
                        title={t("ssh.deleteHost")}
                        aria-label={t("ssh.deleteHost")}
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </Button>
                    ))}
                </div>
              </div>

              {selected.lastError && (
                <div className="rounded-lg bg-[var(--accent-rose-soft)] border border-accent-rose/35 px-2.5 py-1.5 text-[11.5px] text-accent-rose animate-gentle-shake">
                  {selected.lastError}
                </div>
              )}

              <div className="flex items-center justify-between pt-2 border-t border-hairline gap-2">
                <div className="flex items-center gap-2 min-w-0">
                  <Switch
                    checked={selected.readOnlyMode}
                    onCheckedChange={(ro) => {
                      void onSaveProfile({ ...selected, readOnlyMode: ro });
                    }}
                    label={t("ssh.toggleReadOnlyAria")}
                  />
                  <span className="inline-flex items-center gap-1 text-[12px] text-ink-secondary truncate">
                    {selected.readOnlyMode ? (
                      <>
                        <Lock className="h-3 w-3 text-accent-cool shrink-0" />
                        {t("ssh.readOnly")}
                      </>
                    ) : (
                      <>
                        <Unlock className="h-3 w-3 text-accent-warm shrink-0" />
                        {t("ssh.readWrite")}
                      </>
                    )}
                  </span>
                </div>

                {selected.status === "disconnected" ||
                selected.status === "error" ? (
                  <Button
                    variant="accent"
                    size="sm"
                    disabled={busy}
                    onClick={() =>
                      void onConnectProfile(selected.id, selected.readOnlyMode)
                    }
                  >
                    <Plug className="h-3.5 w-3.5" />
                    {t("common.connect")}
                  </Button>
                ) : (
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={busy}
                    onClick={() => void onDisconnectProfile(selected.id)}
                  >
                    <PlugZap className="h-3.5 w-3.5 text-accent-rose" />
                    {t("common.disconnect")}
                  </Button>
                )}
              </div>
            </div>

            {/* Quick Command Runner */}
            <div className="rounded-xl bg-canvas border border-hairline p-3.5 space-y-2.5">
              <div className="flex items-center justify-between">
                <span className="inline-flex items-center gap-1.5 text-[12px] font-medium text-ink-primary">
                  <Terminal className="h-3.5 w-3.5 text-accent-warm" />
                  {t("ssh.runCommand")}
                </span>
                <span className="inline-flex items-center gap-1 text-[10.5px] text-ink-muted">
                  <ShieldCheck className="h-3 w-3 text-accent-emerald" />
                  {t("ssh.approvalProtected")}
                </span>
              </div>

              <div className="flex items-center gap-1.5">
                <input
                  value={command}
                  onChange={(e) => setCommand(e.target.value)}
                  disabled={busy}
                  onKeyDown={(e) => {
                    if (
                      shouldTriggerSshCommandOnKeyDown(
                        e,
                        busy || runLockRef.current,
                      )
                    ) {
                      e.preventDefault();
                      void handleRun();
                    }
                  }}
                  placeholder="uptime && df -h"
                  className="flex-1 h-8 px-2.5 rounded-lg bg-elevated border border-hairline font-mono text-[12px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60 disabled:opacity-60"
                />
                <Button
                  variant="accent"
                  size="sm"
                  className="h-8"
                  disabled={busy || !command.trim()}
                  onClick={() => void handleRun()}
                >
                  {busy ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <Play className="h-3 w-3 fill-current" />
                  )}
                  {t("common.run")}
                </Button>
              </div>

              <div className="flex flex-wrap gap-1.5">
                {QUICK_COMMANDS.map((q) => (
                  <button
                    key={q.labelKey}
                    type="button"
                    disabled={busy}
                    onClick={() => void handleRun(q.cmd)}
                    className="h-6 px-2 rounded-md bg-elevated hover:bg-subtle border border-hairline font-mono text-[10.5px] text-ink-secondary hover:text-ink-primary transition-all duration-[140ms] active:scale-[0.97]"
                  >
                    {t(q.labelKey)}
                  </button>
                ))}
              </div>
            </div>

            {/* Live Output & Saved Output Viewer */}
            {lastResult && (
              <div className="rounded-xl bg-canvas border border-hairline overflow-hidden animate-surface-enter">
                <div className="px-3 py-2 border-b border-hairline flex items-center justify-between text-[11px]">
                  <span className="font-mono text-ink-primary truncate max-w-[220px]">
                    $ {lastResult.command}
                  </span>
                  <div className="flex items-center gap-2 font-mono tabular-nums shrink-0">
                    <Badge
                      variant={lastResult.exitCode === 0 ? "emerald" : "danger"}
                      className="text-[9.5px]"
                    >
                      {t("ssh.exitCode", { code: lastResult.exitCode })}
                    </Badge>
                    <span className="text-ink-muted">
                      {lastResult.durationMs}ms
                    </span>
                  </div>
                </div>

                <pre className="p-3 max-h-[210px] overflow-auto font-mono text-[11.5px] leading-relaxed text-ink-primary whitespace-pre-wrap">
                  {lastResult.stdout || t("ssh.noOutput")}
                  {lastResult.stderr ? `\n[stderr]\n${lastResult.stderr}` : ""}
                </pre>

                {lastResult.offloadedRefId && (
                  <div className="px-3 py-2 border-t border-hairline bg-surface flex items-center justify-between gap-2">
                    <span className="inline-flex items-center gap-1.5 font-mono text-[11px] text-accent-warm truncate">
                      <FileText className="h-3.5 w-3.5 shrink-0" />
                      {t("ssh.savedOutput")}
                    </span>
                    <Button
                      variant="outline"
                      size="xs"
                      disabled={loadingRef}
                      onClick={() =>
                        void handleLoadRef(lastResult.offloadedRefId!)
                      }
                    >
                      {loadingRef
                        ? t("common.loading")
                        : t("ssh.viewFullOutput")}
                    </Button>
                  </div>
                )}

                {expandedRef && (
                  <div className="border-t border-hairline bg-surface p-3 space-y-1.5 animate-surface-enter">
                    <div className="flex items-center justify-between text-[11px]">
                      <span className="font-mono tabular-nums text-accent-cool">
                        {t("ssh.fullOutputChars", {
                          chars: expandedRef.totalChars.toLocaleString(),
                        })}
                      </span>
                      <Button
                        variant="ghost"
                        size="xs"
                        onClick={() => setExpandedRef(null)}
                      >
                        {t("common.collapse")}
                      </Button>
                    </div>
                    <pre className="max-h-[200px] overflow-auto rounded-lg bg-canvas border border-hairline p-2.5 font-mono text-[11px] text-ink-secondary whitespace-pre-wrap">
                      {expandedRef.content}
                    </pre>
                  </div>
                )}
              </div>
            )}
          </>
        ) : (
          <div className="py-12 px-4 flex flex-col items-center text-center space-y-3">
            <div className="h-10 w-10 rounded-xl bg-elevated border border-hairline flex items-center justify-center">
              <Terminal className="h-5 w-5 text-accent-cool" />
            </div>
            <div className="space-y-1">
              <div className="text-[13.5px] font-medium text-ink-primary">
                {t("ssh.emptyTitle")}
              </div>
              <p className="text-[12px] text-ink-muted max-w-[260px]">
                {t("ssh.emptyDesc")}
              </p>
            </div>
            <Button variant="accent" size="sm" onClick={startNewProfile}>
              <Plus className="h-3.5 w-3.5" />
              {t("ssh.addSshHost")}
            </Button>
          </div>
        )}
      </div>
    </Drawer>
  );
}
