import { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Loader2,
  Play,
  Plug,
  Plus,
  PowerOff,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Trash2,
  Wrench,
  X,
} from "lucide-react";
import type { PluginRecord, PluginStatus } from "@/core/bindings";
import { useI18n, type TranslationKey, type TranslationParams } from "@/core/i18n";
import { ipc } from "@/core/transport";
import { Badge, Button, Drawer, Switch } from "@/ui/primitives";
import { cn, extractErrorMessage } from "@/ui/utils";
import {
  createEmptyManifestDraft,
  formatQualifiedPluginToolName,
  isPluginTampered,
  parseManifestJsonToDraft,
  resolvePluginPrimaryStep,
  validateAndBuildManifest,
  type PluginManifestDraft,
} from "./pluginLogic";

export interface PluginsDrawerProps {
  open: boolean;
  onClose: () => void;
  onNotice?: (text: string, kind?: "info" | "error") => void;
}

function statusBadgeVariant(
  status: PluginStatus,
): "emerald" | "warm" | "cool" | "danger" | "neutral" {
  switch (status) {
    case "enabled":
      return "emerald";
    case "tools_pending":
      return "cool";
    case "manifest_pending":
      return "warm";
    case "tampered":
      return "danger";
    case "disabled":
      return "neutral";
  }
}

type PluginKeySuffix = Extract<TranslationKey, `plugins.${string}`> extends `plugins.${infer K}` ? K : never;

export function PluginsDrawer({ open, onClose, onNotice }: PluginsDrawerProps) {
  const { t } = useI18n();
  const t7 = useCallback(
    (key: PluginKeySuffix, params?: TranslationParams) =>
      t(`plugins.${key}` as TranslationKey, params),
    [t],
  );
  const [plugins, setPlugins] = useState<PluginRecord[]>([]);
  const [loading, setLoading] = useState(false);
  const [busyPluginId, setBusyPluginId] = useState<string | null>(null);
  const [errorBanner, setErrorBanner] = useState<string | null>(null);

  const [showRegister, setShowRegister] = useState(false);
  const [registering, setRegistering] = useState(false);
  const [draft, setDraft] = useState<PluginManifestDraft>(() =>
    createEmptyManifestDraft(),
  );
  const [rawJsonInput, setRawJsonInput] = useState("");

  const loadPlugins = useCallback(async () => {
    setLoading(true);
    setErrorBanner(null);
    try {
      const list = await ipc.listPlugins();
      setPlugins(list);
    } catch (err) {
      const detail = extractErrorMessage(err);
      console.warn("[noexp/plugins] failed to list plugins:", err);
      setErrorBanner(detail);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (!open) return;
    void loadPlugins();
  }, [open, loadPlugins]);

  const upsertLocalRecord = (updated: PluginRecord) => {
    setPlugins((prev) => {
      const idx = prev.findIndex((p) => p.manifest.id === updated.manifest.id);
      if (idx === -1) return [updated, ...prev];
      const next = [...prev];
      next[idx] = updated;
      return next;
    });
  };

  const handleImportJson = () => {
    const parsed = parseManifestJsonToDraft(rawJsonInput);
    if (!parsed.ok) {
      setErrorBanner(t7("validationInvalidJson"));
      return;
    }
    setErrorBanner(null);
    setDraft(parsed.draft);
  };

  const handleRegister = async () => {
    const validated = validateAndBuildManifest(draft);
    if (!validated.ok) {
      setErrorBanner(
        validated.code === "invalid_id"
          ? t7("validationInvalidId")
          : t7("validationMissingFields"),
      );
      return;
    }
    setRegistering(true);
    setErrorBanner(null);
    try {
      const saved = await ipc.registerPluginManifest(validated.manifest);
      upsertLocalRecord(saved);
      setDraft(createEmptyManifestDraft());
      setRawJsonInput("");
      setShowRegister(false);
    } catch (err) {
      const detail = extractErrorMessage(err);
      console.warn("[noexp/plugins] registerPluginManifest failed:", err);
      setErrorBanner(detail);
      onNotice?.(detail, "error");
    } finally {
      setRegistering(false);
    }
  };

  const handleApproveStart = async (pluginId: string) => {
    setBusyPluginId(pluginId);
    setErrorBanner(null);
    try {
      const updated = await ipc.approvePluginStart(pluginId);
      upsertLocalRecord(updated);
    } catch (err) {
      const detail = extractErrorMessage(err);
      console.warn("[noexp/plugins] approvePluginStart failed:", err);
      setErrorBanner(detail);
      onNotice?.(detail, "error");
    } finally {
      setBusyPluginId(null);
    }
  };

  const handleEnableTools = async (pluginId: string) => {
    setBusyPluginId(pluginId);
    setErrorBanner(null);
    try {
      const updated = await ipc.enablePluginTools(pluginId);
      upsertLocalRecord(updated);
    } catch (err) {
      const detail = extractErrorMessage(err);
      console.warn("[noexp/plugins] enablePluginTools failed:", err);
      setErrorBanner(detail);
      onNotice?.(detail, "error");
    } finally {
      setBusyPluginId(null);
    }
  };

  const handleDisable = async (pluginId: string) => {
    setBusyPluginId(pluginId);
    setErrorBanner(null);
    try {
      const updated = await ipc.disablePlugin(pluginId);
      upsertLocalRecord(updated);
    } catch (err) {
      const detail = extractErrorMessage(err);
      console.warn("[noexp/plugins] disablePlugin failed:", err);
      setErrorBanner(detail);
      onNotice?.(detail, "error");
    } finally {
      setBusyPluginId(null);
    }
  };

  const handleDelete = async (pluginId: string) => {
    setBusyPluginId(pluginId);
    setErrorBanner(null);
    try {
      const deleted = await ipc.deletePlugin(pluginId);
      if (deleted) {
        setPlugins((prev) => prev.filter((p) => p.manifest.id !== pluginId));
      }
    } catch (err) {
      const detail = extractErrorMessage(err);
      console.warn("[noexp/plugins] deletePlugin failed:", err);
      setErrorBanner(detail);
      onNotice?.(detail, "error");
    } finally {
      setBusyPluginId(null);
    }
  };

  const handleToggleAutoApprove = async (
    pluginId: string,
    toolName: string,
    autoApprove: boolean,
  ) => {
    setBusyPluginId(pluginId);
    setErrorBanner(null);
    try {
      const updated = await ipc.setPluginToolAutoApprove({
        pluginId,
        toolName,
        autoApprove,
      });
      upsertLocalRecord(updated);
    } catch (err) {
      const detail = extractErrorMessage(err);
      console.warn("[noexp/plugins] setPluginToolAutoApprove failed:", err);
      setErrorBanner(detail);
      onNotice?.(detail, "error");
    } finally {
      setBusyPluginId(null);
    }
  };

  const statusLabel = (status: PluginStatus): string => {
    switch (status) {
      case "manifest_pending":
        return t7("step1Badge");
      case "tools_pending":
        return t7("step2Badge");
      case "enabled":
        return t7("statusEnabled");
      case "disabled":
        return t7("statusDisabled");
      case "tampered":
        return t7("statusTampered");
    }
  };

  return (
    <Drawer
      open={open}
      onClose={onClose}
      title={t7("drawerTitle")}
      subtitle={t7("drawerSubtitle")}
      widthClass="w-full sm:w-[540px]"
    >
      <div className="p-4 space-y-4">
        {/* Honest Section 6.9 Trust Disclosure — always visible, never claims OS sandbox */}
        <div
          data-testid="plugin-trust-disclosure"
          className="rounded-xl bg-[var(--accent-warm-soft)] border border-accent-warm/40 p-3.5 flex items-start gap-2.5 text-[12px]"
        >
          <ShieldAlert className="h-4 w-4 text-accent-warm shrink-0 mt-0.5" />
          <div className="space-y-1">
            <div className="font-semibold text-ink-primary">
              {t7("trustWarningTitle")}
            </div>
            <p className="text-ink-secondary leading-relaxed">
              {t7("trustWarningBody")}
            </p>
          </div>
        </div>

        {/* Action Toolbar */}
        <div className="flex items-center justify-between gap-2">
          <Button
            variant={showRegister ? "default" : "accent"}
            size="sm"
            onClick={() => setShowRegister((s) => !s)}
          >
            {showRegister ? (
              <X className="h-3.5 w-3.5" />
            ) : (
              <Plus className="h-3.5 w-3.5" />
            )}
            {showRegister ? t7("cancelRegister") : t7("registerToggle")}
          </Button>
          <Button
            variant="ghost"
            size="sm"
            disabled={loading}
            onClick={() => void loadPlugins()}
          >
            <RefreshCw className={cn("h-3.5 w-3.5", loading && "animate-spin")} />
            {t7("refreshButton")}
          </Button>
        </div>

        {errorBanner && (
          <div className="rounded-xl bg-[var(--accent-rose-soft)] border border-accent-rose/35 px-3 py-2 text-[12px] text-accent-rose flex items-center justify-between gap-2">
            <span className="break-all">
              <strong>{t7("errorPrefix")}:</strong> {errorBanner}
            </span>
            <button
              type="button"
              onClick={() => setErrorBanner(null)}
              className="opacity-75 hover:opacity-100 shrink-0"
              aria-label="Dismiss"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        )}

        {/* Register Plugin Manifest Form */}
        {showRegister && (
          <div className="rounded-xl bg-elevated border border-hairline p-3.5 space-y-3 text-[12px]">
            <div className="space-y-1.5">
              <div className="flex items-center justify-between">
                <label className="text-[11px] font-medium text-ink-secondary">
                  {t7("importJsonLabel")}
                </label>
                <Button
                  variant="outline"
                  size="xs"
                  disabled={!rawJsonInput.trim()}
                  onClick={handleImportJson}
                >
                  {t7("importJsonButton")}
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

            <div className="grid grid-cols-2 gap-2">
              <label className="space-y-1">
                <span className="text-[11px] text-ink-secondary">
                  {t7("fieldId")}
                </span>
                <input
                  value={draft.id}
                  onChange={(e) => setDraft({ ...draft, id: e.target.value })}
                  placeholder="mcp-demo"
                  className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[12px] text-ink-primary"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[11px] text-ink-secondary">
                  {t7("fieldName")}
                </span>
                <input
                  value={draft.name}
                  onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                  placeholder="MCP Demo Plugin"
                  className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[11px] text-ink-secondary">
                  {t7("fieldVersion")}
                </span>
                <input
                  value={draft.version}
                  onChange={(e) =>
                    setDraft({ ...draft, version: e.target.value })
                  }
                  className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[12px] text-ink-primary"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[11px] text-ink-secondary">
                  {t7("fieldCommand")}
                </span>
                <input
                  value={draft.command}
                  onChange={(e) =>
                    setDraft({ ...draft, command: e.target.value })
                  }
                  placeholder="node"
                  className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[12px] text-ink-primary"
                />
              </label>
            </div>

            <label className="block space-y-1">
              <span className="text-[11px] text-ink-secondary">
                {t7("fieldDescription")}
              </span>
              <input
                value={draft.description}
                onChange={(e) =>
                  setDraft({ ...draft, description: e.target.value })
                }
                className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary"
              />
            </label>

            <label className="block space-y-1">
              <span className="text-[11px] text-ink-secondary">
                {t7("fieldEntryPath")}
              </span>
              <input
                value={draft.entryPath}
                onChange={(e) =>
                  setDraft({ ...draft, entryPath: e.target.value })
                }
                placeholder="examples/mcp-demo-plugin/server.mjs"
                className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[12px] text-ink-primary"
              />
            </label>

            <div className="grid grid-cols-2 gap-2">
              <label className="space-y-1">
                <span className="text-[11px] text-ink-secondary">
                  {t7("fieldArgs")}
                </span>
                <textarea
                  value={draft.argsText}
                  onChange={(e) =>
                    setDraft({ ...draft, argsText: e.target.value })
                  }
                  rows={2}
                  className="w-full p-2 rounded-lg bg-canvas border border-hairline font-mono text-[11px] text-ink-primary"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[11px] text-ink-secondary">
                  {t7("fieldEnvAllowlist")}
                </span>
                <textarea
                  value={draft.envAllowlistText}
                  onChange={(e) =>
                    setDraft({ ...draft, envAllowlistText: e.target.value })
                  }
                  rows={2}
                  placeholder="DEMO_ALLOWED_VAR"
                  className="w-full p-2 rounded-lg bg-canvas border border-hairline font-mono text-[11px] text-ink-primary"
                />
              </label>
            </div>

            <div className="flex justify-end">
              <Button
                variant="accent"
                size="sm"
                disabled={registering}
                onClick={() => void handleRegister()}
              >
                {registering && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                {registering ? t7("registering") : t7("registerSubmit")}
              </Button>
            </div>
          </div>
        )}

        {/* Plugin List & Two-Step Confirmation Cards */}
        {plugins.length === 0 ? (
          <div className="rounded-xl border border-dashed border-hairline p-8 text-center space-y-2">
            <Plug className="h-6 w-6 text-ink-muted mx-auto" />
            <div className="text-[13px] font-medium text-ink-primary">
              {t7("emptyTitle")}
            </div>
            <p className="text-[12px] text-ink-muted max-w-[360px] mx-auto leading-relaxed">
              {t7("emptyBody")}
            </p>
          </div>
        ) : (
          <div className="space-y-3">
            {plugins.map((record) => {
              const id = record.manifest.id;
              const isBusy = busyPluginId === id;
              const primaryStep = resolvePluginPrimaryStep(record.status);
              const tampered = isPluginTampered(record);

              return (
                <div
                  key={id}
                  className="rounded-xl bg-elevated border border-hairline p-3.5 space-y-3 text-[12px]"
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="space-y-0.5 min-w-0">
                      <div className="flex items-center gap-2 flex-wrap">
                        <span className="font-semibold text-ink-primary">
                          {record.manifest.name}
                        </span>
                        <span className="font-mono text-[11px] text-ink-muted">
                          {id} · v{record.manifest.version}
                        </span>
                      </div>
                      {record.manifest.description && (
                        <p className="text-ink-secondary leading-snug">
                          {record.manifest.description}
                        </p>
                      )}
                    </div>
                    <Badge variant={statusBadgeVariant(record.status)}>
                      {statusLabel(record.status)}
                    </Badge>
                  </div>

                  {tampered && (
                    <div className="rounded-lg bg-[var(--accent-rose-soft)] border border-accent-rose/35 p-2.5 flex items-start gap-2 text-[11.5px] text-accent-rose">
                      <AlertTriangle className="h-4 w-4 shrink-0 mt-0.5" />
                      <div className="space-y-0.5">
                        <p>{t7("tamperedBanner")}</p>
                        {record.lastError && (
                          <p className="font-mono text-[10.5px] opacity-90 break-all">
                            {record.lastError}
                          </p>
                        )}
                      </div>
                    </div>
                  )}

                  {/* Step 1 Manifest Inspection Details */}
                  <div className="rounded-lg bg-canvas border border-hairline p-2.5 space-y-1 font-mono text-[11px] text-ink-secondary">
                    <div>
                      <span className="text-ink-muted font-sans mr-1.5">
                        {t7("commandLabel")}:
                      </span>
                      {record.manifest.command}{" "}
                      {record.manifest.args.join(" ")}
                    </div>
                    <div className="break-all">
                      <span className="text-ink-muted font-sans mr-1.5">
                        {t7("entryPathLabel")}:
                      </span>
                      {record.manifest.entryPath}
                    </div>
                    <div>
                      <span className="text-ink-muted font-sans mr-1.5">
                        {t7("envAllowlistLabel")}:
                      </span>
                      {record.manifest.envAllowlist.length > 0
                        ? record.manifest.envAllowlist.join(", ")
                        : t7("envDefaultOnly")}
                    </div>
                    {(record.manifest.manifestHash ||
                      record.manifest.entryHash) && (
                      <div className="text-[10px] text-ink-muted truncate">
                        <span className="font-sans mr-1.5">
                          {t7("hashesLabel")}:
                        </span>
                        m:{record.manifest.manifestHash.slice(0, 12)} · e:
                        {record.manifest.entryHash.slice(0, 12)}
                      </div>
                    )}
                  </div>

                  {/* Step 2 Discovered Tools + Per-Tool Auto-Approve Controls */}
                  {(record.status === "tools_pending" ||
                    record.status === "enabled" ||
                    record.tools.length > 0) && (
                    <div className="space-y-2">
                      <div className="flex items-center justify-between text-[11.5px] text-ink-secondary font-medium">
                        <span className="inline-flex items-center gap-1.5">
                          <Wrench className="h-3.5 w-3.5 text-accent-cool" />
                          {t7("discoveredToolsTitle", {
                            count: record.tools.length,
                          })}
                        </span>
                      </div>
                      {record.tools.length === 0 ? (
                        <p className="text-[11px] text-ink-muted">
                          {t7("noToolsDiscovered")}
                        </p>
                      ) : (
                        <div className="space-y-1.5">
                          {record.tools.map((tool) => (
                            <div
                              key={tool.name}
                              className="rounded-lg bg-canvas border border-hairline p-2.5 flex items-start justify-between gap-2.5"
                            >
                              <div className="min-w-0 space-y-0.5">
                                <div className="font-mono text-[11.5px] text-ink-primary truncate">
                                  {formatQualifiedPluginToolName(id, tool.name)}
                                </div>
                                <p className="text-[11px] text-ink-muted leading-snug">
                                  {tool.description}
                                </p>
                              </div>
                              {record.status === "enabled" && (
                                <div className="flex items-center gap-1.5 shrink-0 pt-0.5">
                                  <Switch
                                    checked={tool.autoApprove}
                                    disabled={isBusy}
                                    onCheckedChange={(checked) =>
                                      void handleToggleAutoApprove(
                                        id,
                                        tool.name,
                                        checked,
                                      )
                                    }
                                    label={`${t7("autoApproveLabel")}: ${tool.name}`}
                                  />
                                  <span className="text-[10.5px] text-ink-secondary">
                                    {t7("autoApproveLabel")}
                                  </span>
                                </div>
                              )}
                            </div>
                          ))}
                          {record.status === "enabled" && (
                            <p className="text-[10.5px] text-ink-muted leading-snug">
                              {t7("autoApproveHint")}
                            </p>
                          )}
                        </div>
                      )}
                    </div>
                  )}

                  {/* Footer Controls */}
                  <div className="flex items-center justify-between gap-2 pt-1 border-t border-hairline">
                    <div className="flex items-center gap-2">
                      {primaryStep === "approve_start" && (
                        <Button
                          variant="accent"
                          size="xs"
                          disabled={isBusy}
                          onClick={() => void handleApproveStart(id)}
                        >
                          {isBusy ? (
                            <Loader2 className="h-3 w-3 animate-spin" />
                          ) : (
                            <Play className="h-3 w-3 fill-current" />
                          )}
                          {t7("step1ApproveButton")}
                        </Button>
                      )}
                      {primaryStep === "enable_tools" && (
                        <Button
                          variant="accent"
                          size="xs"
                          disabled={isBusy}
                          onClick={() => void handleEnableTools(id)}
                        >
                          {isBusy ? (
                            <Loader2 className="h-3 w-3 animate-spin" />
                          ) : (
                            <CheckCircle2 className="h-3 w-3" />
                          )}
                          {t7("step2EnableButton")}
                        </Button>
                      )}
                      {primaryStep === "disable" && (
                        <Button
                          variant="outline"
                          size="xs"
                          disabled={isBusy}
                          onClick={() => void handleDisable(id)}
                        >
                          <PowerOff className="h-3 w-3" />
                          {t7("disableButton")}
                        </Button>
                      )}
                    </div>

                    <Button
                      variant="ghost"
                      size="xs"
                      disabled={isBusy}
                      onClick={() => void handleDelete(id)}
                      className="text-ink-muted hover:text-accent-rose"
                    >
                      <Trash2 className="h-3 w-3" />
                      {t7("deleteButton")}
                    </Button>
                  </div>
                </div>
              );
            })}
          </div>
        )}

        <div className="flex items-center gap-1.5 text-[11px] text-ink-muted pt-1">
          <ShieldCheck className="h-3.5 w-3.5 text-accent-emerald shrink-0" />
          <span>{t7("noexpGuardrailHint")}</span>
        </div>
      </div>
    </Drawer>
  );
}
