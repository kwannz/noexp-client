/**
 * 职责：MCP 插件注册、两阶段安全审批（清单审查启动 -> 工具放行）、篡改提示与逐工具免审开关抽屉。
 * 边界与依赖：依赖 `@/ui/EntityDrawer`、`@/ui/primitives`、`@/core/transport` 与 `./pluginLogic`，零跨 `features/` 引用。
 * 核心不变量/约束：始终展示诚实信任披露（`plugin-trust-disclosure`）；篡改插件阻断直通并强制重新走 Step 1 审批。
 */
import { useCallback, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Loader2,
  Play,
  Plug,
  Plus,
  PowerOff,
  ShieldAlert,
  ShieldCheck,
  Trash2,
  Wrench,
  X,
} from "lucide-react";
import type { ListedPlugin, PluginRecord, PluginStatus } from "@/core/bindings";
import { describeAppError, type ShowToast } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";
import { ConfirmDeleteModal, EntityDrawer } from "@/ui/EntityDrawer";
import { Badge, Button, Switch } from "@/ui/primitives";
import {
  createEmptyManifestDraft,
  formatQualifiedPluginToolName,
  isPluginTampered,
  parseManifestJsonToDraft,
  resolvePluginPrimaryStep,
  validateAndBuildManifest,
  type PluginManifestDraft,
} from "@/features/plugins/pluginLogic";

export interface PluginsDrawerProps {
  open: boolean;
  onClose: () => void;
  onNotice?: ShowToast;
}

const STATUS_BADGE: Record<PluginStatus, "warm" | "cool" | "emerald" | "danger" | "neutral"> = {
  manifest_pending: "warm",
  tools_pending: "cool",
  enabled: "emerald",
  tampered: "danger",
  disabled: "neutral",
};

const INPUT_CLS = "w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary";

export function PluginsDrawer({ open, onClose, onNotice }: PluginsDrawerProps) {
  const { t } = useI18n();
  const [plugins, setPlugins] = useState<Array<ListedPlugin | PluginRecord>>([]);
  const [loading, setLoading] = useState(false);
  const [busyPluginId, setBusyPluginId] = useState<string | null>(null);
  const [errorBanner, setErrorBanner] = useState<string | null>(null);
  const [showRegister, setShowRegister] = useState(false);
  const [registering, setRegistering] = useState(false);
  const [draft, setDraft] = useState<PluginManifestDraft>(createEmptyManifestDraft);
  const [rawJsonInput, setRawJsonInput] = useState("");
  const [pendingDeleteId, setPendingDeleteId] = useState<string | null>(null);

  const loadPlugins = useCallback(async () => {
    setLoading(true);
    setErrorBanner(null);
    try {
      setPlugins(await ipc.listPlugins());
    } catch (err) {
      logWarn("plugins", "list_plugins_failed", err);
      setErrorBanner(describeAppError(err, t).summary);
    } finally {
      setLoading(false);
    }
  }, [t]);

  const upsertLocalRecord = (updated: PluginRecord) => {
    setPlugins((prev) => {
      const idx = prev.findIndex((p) => p.manifest.id === updated.manifest.id);
      if (idx === -1) return [updated, ...prev];
      const next = [...prev];
      next[idx] = updated;
      return next;
    });
  };

  const runPluginOp = async (pluginId: string, event: string, task: () => Promise<void>) => {
    setBusyPluginId(pluginId);
    setErrorBanner(null);
    try {
      await task();
    } catch (err) {
      logWarn("plugins", event, err);
      setErrorBanner(describeAppError(err, t).summary);
      onNotice?.(err, "error");
    } finally {
      setBusyPluginId(null);
    }
  };

  const handleRegister = async () => {
    const validated = validateAndBuildManifest(draft);
    if (!validated.ok) {
      setErrorBanner(
        validated.code === "invalid_id" ? t("plugins.validationInvalidId") : t("plugins.validationMissingFields"),
      );
      return;
    }
    setRegistering(true);
    setErrorBanner(null);
    try {
      upsertLocalRecord(await ipc.registerPluginManifest(validated.manifest));
      setDraft(createEmptyManifestDraft());
      setRawJsonInput("");
      setShowRegister(false);
    } catch (err) {
      logWarn("plugins", "register_manifest_failed", err);
      setErrorBanner(describeAppError(err, t).summary);
      onNotice?.(err, "error");
    } finally {
      setRegistering(false);
    }
  };

  const statusLabel = (status: PluginStatus): string => {
    switch (status) {
      case "manifest_pending":
        return t("plugins.step1Badge");
      case "tools_pending":
        return t("plugins.step2Badge");
      case "enabled":
        return t("plugins.statusEnabled");
      case "disabled":
        return t("plugins.statusDisabled");
      case "tampered":
        return t("plugins.statusTampered");
    }
  };

  return (
    <EntityDrawer
      open={open}
      onClose={onClose}
      title={t("plugins.drawerTitle")}
      subtitle={t("plugins.drawerSubtitle")}
      widthClass="w-full sm:w-[540px]"
      loading={loading}
      onRefresh={() => void loadPlugins()}
      toolbar={
        <Button variant={showRegister ? "default" : "accent"} size="xs" onClick={() => setShowRegister((s) => !s)}>
          {showRegister ? <X className="h-3.5 w-3.5" /> : <Plus className="h-3.5 w-3.5" />}
          {showRegister ? t("common.cancel") : t("plugins.registerToggle")}
        </Button>
      }
    >
      <div
        data-testid="plugin-trust-disclosure"
        className="rounded-xl bg-[var(--accent-warm-soft)] border border-accent-warm/40 p-3.5 flex items-start gap-2.5 text-[12px]"
      >
        <ShieldAlert className="h-4 w-4 text-accent-warm shrink-0 mt-0.5" />
        <div className="space-y-1">
          <div className="font-semibold text-ink-primary">{t("plugins.trustWarningTitle")}</div>
          <p className="text-ink-secondary leading-relaxed">{t("plugins.trustWarningBody")}</p>
        </div>
      </div>

      {errorBanner && (
        <div className="rounded-xl bg-[var(--accent-rose-soft)] border border-accent-rose/35 px-3 py-2 text-[12px] text-accent-rose flex items-center justify-between gap-2">
          <span className="break-all">
            <strong>{t("plugins.errorPrefix")}:</strong> {errorBanner}
          </span>
          <button type="button" onClick={() => setErrorBanner(null)} className="opacity-75 hover:opacity-100 shrink-0" aria-label={t("common.close")}>
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      )}

      {showRegister && (
        <div className="rounded-xl bg-elevated border border-hairline p-3.5 space-y-3 text-[12px]">
          <div className="space-y-1.5">
            <div className="flex items-center justify-between">
              <label className="text-[11px] font-medium text-ink-secondary">{t("plugins.importJsonLabel")}</label>
              <Button
                variant="outline"
                size="xs"
                disabled={!rawJsonInput.trim()}
                onClick={() => {
                  const parsed = parseManifestJsonToDraft(rawJsonInput);
                  if (!parsed.ok) setErrorBanner(t("plugins.validationInvalidJson"));
                  else {
                    setErrorBanner(null);
                    setDraft(parsed.draft);
                  }
                }}
              >
                {t("plugins.importJsonButton")}
              </Button>
            </div>
            <textarea
              value={rawJsonInput}
              onChange={(e) => setRawJsonInput(e.target.value)}
              rows={3}
              placeholder='{"id":"mcp-demo","name":"MCP Demo","command":"node",...}'
              className="w-full p-2 rounded-lg bg-canvas border border-hairline font-mono text-[11px] text-ink-primary focus:outline-none focus:border-strong"
            />
          </div>
          <div className="grid grid-cols-2 gap-2 text-[11px] text-ink-secondary">
            <label className="space-y-1">
              <span>{t("plugins.fieldId")}</span>
              <input value={draft.id} onChange={(e) => setDraft({ ...draft, id: e.target.value })} placeholder="mcp-demo" className={`${INPUT_CLS} font-mono`} />
            </label>
            <label className="space-y-1">
              <span>{t("plugins.fieldName")}</span>
              <input value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} placeholder="MCP Demo Plugin" className={INPUT_CLS} />
            </label>
            <label className="space-y-1">
              <span>{t("plugins.fieldVersion")}</span>
              <input value={draft.version} onChange={(e) => setDraft({ ...draft, version: e.target.value })} className={`${INPUT_CLS} font-mono`} />
            </label>
            <label className="space-y-1">
              <span>{t("plugins.fieldCommand")}</span>
              <input value={draft.command} onChange={(e) => setDraft({ ...draft, command: e.target.value })} placeholder="node" className={`${INPUT_CLS} font-mono`} />
            </label>
          </div>
          <label className="block space-y-1 text-[11px] text-ink-secondary">
            <span>{t("plugins.fieldDescription")}</span>
            <input value={draft.description} onChange={(e) => setDraft({ ...draft, description: e.target.value })} className={INPUT_CLS} />
          </label>
          <label className="block space-y-1 text-[11px] text-ink-secondary">
            <span>{t("plugins.fieldEntryPath")}</span>
            <input value={draft.entryPath} onChange={(e) => setDraft({ ...draft, entryPath: e.target.value })} placeholder="examples/mcp-demo-plugin/server.mjs" className={`${INPUT_CLS} font-mono`} />
          </label>
          <div className="grid grid-cols-2 gap-2 text-[11px] text-ink-secondary">
            <label className="space-y-1">
              <span>{t("plugins.fieldArgs")}</span>
              <textarea value={draft.argsText} onChange={(e) => setDraft({ ...draft, argsText: e.target.value })} rows={2} className="w-full p-2 rounded-lg bg-canvas border border-hairline font-mono text-[11px] text-ink-primary" />
            </label>
            <label className="space-y-1">
              <span>{t("plugins.fieldEnvAllowlist")}</span>
              <textarea value={draft.envAllowlistText} onChange={(e) => setDraft({ ...draft, envAllowlistText: e.target.value })} rows={2} placeholder="DEMO_ALLOWED_VAR" className="w-full p-2 rounded-lg bg-canvas border border-hairline font-mono text-[11px] text-ink-primary" />
            </label>
          </div>
          <div className="flex justify-end">
            <Button variant="accent" size="sm" disabled={registering} onClick={() => void handleRegister()}>
              {registering && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              {registering ? t("plugins.registering") : t("plugins.registerSubmit")}
            </Button>
          </div>
        </div>
      )}

      {plugins.length === 0 ? (
        <div className="rounded-xl border border-dashed border-hairline p-8 text-center space-y-2">
          <Plug className="h-6 w-6 text-ink-muted mx-auto" />
          <div className="text-[13px] font-medium text-ink-primary">{t("plugins.emptyTitle")}</div>
          <p className="text-[12px] text-ink-muted max-w-[360px] mx-auto leading-relaxed">{t("plugins.emptyBody")}</p>
        </div>
      ) : (
        <div className="space-y-3">
          {plugins.map((record) => {
            const id = record.manifest.id;
            const isBusy = busyPluginId === id;
            const primaryStep = resolvePluginPrimaryStep(record.status);
            const tampered = isPluginTampered(record);

            return (
              <div key={id} className="rounded-xl bg-elevated border border-hairline p-3.5 space-y-3 text-[12px]">
                <div className="flex items-start justify-between gap-2">
                  <div className="space-y-0.5 min-w-0">
                    <div className="flex items-center gap-2 flex-wrap">
                      <span className="font-semibold text-ink-primary">{record.manifest.name}</span>
                      <span className="font-mono text-[11px] text-ink-muted">{id} · v{record.manifest.version}</span>
                    </div>
                    {record.manifest.description && <p className="text-ink-secondary leading-snug">{record.manifest.description}</p>}
                  </div>
                  <Badge variant={STATUS_BADGE[record.status]}>{statusLabel(record.status)}</Badge>
                </div>

                {tampered && (
                  <div className="rounded-lg bg-[var(--accent-rose-soft)] border border-accent-rose/35 p-2.5 flex items-start gap-2 text-[11.5px] text-accent-rose">
                    <AlertTriangle className="h-4 w-4 shrink-0 mt-0.5" />
                    <div className="space-y-0.5">
                      <p>{t("plugins.tamperedBanner")}</p>
                      {record.lastError && <p className="font-mono text-[10.5px] opacity-90 break-all">{record.lastError}</p>}
                    </div>
                  </div>
                )}

                <div className="rounded-lg bg-canvas border border-hairline p-2.5 space-y-1 font-mono text-[11px] text-ink-secondary">
                  <div>
                    <span className="text-ink-muted font-sans mr-1.5">{t("plugins.commandLabel")}:</span>
                    {record.manifest.command} {record.manifest.args.join(" ")}
                  </div>
                  <div className="break-all">
                    <span className="text-ink-muted font-sans mr-1.5">{t("plugins.entryPathLabel")}:</span>
                    {record.manifest.entryPath}
                  </div>
                  <div>
                    <span className="text-ink-muted font-sans mr-1.5">{t("plugins.envAllowlistLabel")}:</span>
                    {record.manifest.envAllowlist.length > 0 ? record.manifest.envAllowlist.join(", ") : t("plugins.envDefaultOnly")}
                  </div>
                  {(record.manifest.manifestHash || record.manifest.entryHash) && (
                    <div className="text-[10px] text-ink-muted truncate">
                      <span className="font-sans mr-1.5">{t("plugins.hashesLabel")}:</span>
                      m:{record.manifest.manifestHash.slice(0, 12)} · e:{record.manifest.entryHash.slice(0, 12)}
                    </div>
                  )}
                </div>

                {(record.status === "tools_pending" || record.status === "enabled" || record.tools.length > 0) && (
                  <div className="space-y-2">
                    <div className="inline-flex items-center gap-1.5 text-[11.5px] text-ink-secondary font-medium">
                      <Wrench className="h-3.5 w-3.5 text-accent-cool" />
                      {t("plugins.discoveredToolsTitle", { count: record.tools.length })}
                    </div>
                    {record.tools.length === 0 ? (
                      <p className="text-[11px] text-ink-muted">{t("plugins.noToolsDiscovered")}</p>
                    ) : (
                      <div className="space-y-1.5">
                        {record.tools.map((tool) => (
                          <div key={tool.name} className="rounded-lg bg-canvas border border-hairline p-2.5 flex items-start justify-between gap-2.5">
                            <div className="min-w-0 space-y-0.5">
                              <div className="font-mono text-[11.5px] text-ink-primary truncate">
                                {formatQualifiedPluginToolName(id, tool.name)}
                              </div>
                              <p className="text-[11px] text-ink-muted leading-snug">{tool.description}</p>
                            </div>
                            {record.status === "enabled" && (
                              <div className="flex items-center gap-1.5 shrink-0 pt-0.5">
                                <Switch
                                  checked={tool.autoApprove}
                                  disabled={isBusy}
                                  onCheckedChange={(autoApprove) =>
                                    void runPluginOp(id, "set_tool_auto_approve_failed", async () =>
                                      upsertLocalRecord(await ipc.setPluginToolAutoApprove({ pluginId: id, toolName: tool.name, autoApprove })),
                                    )
                                  }
                                  label={`${t("plugins.autoApproveLabel")}: ${tool.name}`}
                                />
                                <span className="text-[10.5px] text-ink-secondary">{t("plugins.autoApproveLabel")}</span>
                              </div>
                            )}
                          </div>
                        ))}
                        {record.status === "enabled" && (
                          <p className="text-[10.5px] text-ink-muted leading-snug">{t("plugins.autoApproveHint")}</p>
                        )}
                      </div>
                    )}
                  </div>
                )}

                <div className="flex items-center justify-between gap-2 pt-1 border-t border-hairline">
                  <div className="flex items-center gap-2">
                    {primaryStep === "approve_start" && (
                      <Button
                        variant="accent"
                        size="xs"
                        disabled={isBusy}
                        onClick={() =>
                          void runPluginOp(id, "approve_start_failed", async () =>
                            upsertLocalRecord(await ipc.approvePluginStart(id)),
                          )
                        }
                      >
                        {isBusy ? <Loader2 className="h-3 w-3 animate-spin" /> : <Play className="h-3 w-3 fill-current" />}
                        {t("plugins.step1ApproveButton")}
                      </Button>
                    )}
                    {primaryStep === "enable_tools" && (
                      <Button
                        variant="accent"
                        size="xs"
                        disabled={isBusy}
                        onClick={() =>
                          void runPluginOp(id, "enable_tools_failed", async () =>
                            upsertLocalRecord(await ipc.enablePluginTools(id)),
                          )
                        }
                      >
                        {isBusy ? <Loader2 className="h-3 w-3 animate-spin" /> : <CheckCircle2 className="h-3 w-3" />}
                        {t("plugins.step2EnableButton")}
                      </Button>
                    )}
                    {primaryStep === "disable" && (
                      <Button
                        variant="outline"
                        size="xs"
                        disabled={isBusy}
                        onClick={() =>
                          void runPluginOp(id, "disable_failed", async () =>
                            upsertLocalRecord(await ipc.disablePlugin(id)),
                          )
                        }
                      >
                        <PowerOff className="h-3 w-3" />
                        {t("plugins.disableButton")}
                      </Button>
                    )}
                  </div>
                  <Button
                    variant="ghost"
                    size="xs"
                    disabled={isBusy}
                    onClick={() => setPendingDeleteId(id)}
                    className="text-ink-muted hover:text-accent-rose"
                  >
                    <Trash2 className="h-3 w-3" />
                    {t("common.delete")}
                  </Button>
                </div>
              </div>
            );
          })}
        </div>
      )}

      <div className="flex items-center gap-1.5 text-[11px] text-ink-muted pt-1">
        <ShieldCheck className="h-3.5 w-3.5 text-accent-emerald shrink-0" />
        <span>{t("plugins.noexpGuardrailHint")}</span>
      </div>

      <ConfirmDeleteModal
        open={pendingDeleteId !== null}
        title={t("common.delete")}
        busy={busyPluginId !== null}
        onCancel={() => setPendingDeleteId(null)}
        onConfirm={() => {
          if (!pendingDeleteId) return;
          const id = pendingDeleteId;
          setPendingDeleteId(null);
          void runPluginOp(id, "delete_failed", async () => {
            if (await ipc.deletePlugin(id)) {
              setPlugins((prev) => prev.filter((p) => p.manifest.id !== id));
            }
          });
        }}
      />
    </EntityDrawer>
  );
}
