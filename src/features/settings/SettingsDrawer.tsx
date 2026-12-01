import { useEffect, useRef, useState } from "react";
import {
  AlertCircle,
  AlertTriangle,
  Check,
  CheckCircle2,
  ChevronRight,
  Copy,
  Eye,
  EyeOff,
  KeyRound,
  Loader2,
  Monitor,
  Moon,
  RefreshCw,
  Save,
  Server,
  Shield,
  Sun,
  Wifi,
} from "lucide-react";
import type { GlobalConfig, ModelSpec } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import type { ThemePreference } from "@/core/theme";
import { isTauriRuntime, type GatewayTestResult } from "@/core/transport";
import { extractGatewayHost, type ModelCatalogStatus } from "@/core/models";
import { cn, copyToClipboard } from "@/ui/utils";
import {
  Badge,
  Button,
  Drawer,
  SegmentedControl,
} from "@/ui/primitives";
import { PermissionsSection } from "@/features/settings/PermissionsSection";
import { ModelRoutingSection } from "@/features/settings/ModelRoutingSection";

interface SettingsDrawerProps {
  open: boolean;
  onClose: () => void;
  config: GlobalConfig | null;
  models: ModelSpec[];
  modelCatalogStatus?: ModelCatalogStatus;
  modelCatalogError?: string | null;
  theme: ThemePreference;
  onThemeChange: (next: ThemePreference) => void;
  onSaveConfig: (next: GlobalConfig) => Promise<boolean>;
  onSyncModels: () => Promise<void>;
  onTestConnection: (draftConfig: GlobalConfig) => Promise<GatewayTestResult>;
  isSyncingModels: boolean;
  onOpenRules?: () => void;
  onOpenRoles?: () => void;
  onOpenPlugins?: () => void;
  focusApiKeyNonce?: number;
  showGatewaySendGuide?: boolean;
}

const PROVIDER_QUICK_PRESETS = [
  { label: "OpenAI", url: "https://api.openai.com/v1" },
  { label: "Anthropic", url: "https://api.anthropic.com/v1" },
  { label: "OpenRouter", url: "https://openrouter.ai/api/v1" },
  { label: "Ollama Local", url: "http://localhost:11434/v1" },
];

export function isSettingsDraftDirty(
  draft: GlobalConfig | null,
  config: GlobalConfig | null,
): boolean {
  if (!draft || !config) return false;
  return (
    draft.gatewayBaseUrl !== config.gatewayBaseUrl ||
    draft.apiKey !== config.apiKey ||
    draft.hasApiKey !== config.hasApiKey ||
    draft.defaultModel !== config.defaultModel ||
    draft.globalUserRules !== config.globalUserRules ||
    draft.maxSelfHealRetries !== config.maxSelfHealRetries ||
    draft.defaultPermissionMode !== config.defaultPermissionMode ||
    draft.strictGrounding !== config.strictGrounding ||
    (draft.auxiliaryModel ?? null) !== (config.auxiliaryModel ?? null) ||
    (draft.commitModel ?? null) !== (config.commitModel ?? null) ||
    (draft.defaultReasoningEffort ?? "default") !==
      (config.defaultReasoningEffort ?? "default") ||
    (draft.commitStyle || "repo_conventions") !==
      (config.commitStyle || "repo_conventions") ||
    JSON.stringify(draft.commandAllowPrefixes) !==
      JSON.stringify(config.commandAllowPrefixes) ||
    JSON.stringify(draft.commandDenyPrefixes) !==
      JSON.stringify(config.commandDenyPrefixes)
  );
}

export function SettingsDrawer({
  open,
  onClose,
  config,
  models,
  modelCatalogStatus = "idle",
  modelCatalogError = null,
  theme,
  onThemeChange,
  onSaveConfig,
  onSyncModels,
  onTestConnection,
  isSyncingModels,
  onOpenRules,
  onOpenRoles,
  onOpenPlugins,
  focusApiKeyNonce = 0,
  showGatewaySendGuide = false,
}: SettingsDrawerProps) {
  const { t } = useI18n();
  const [draft, setDraft] = useState<GlobalConfig | null>(config);
  const [showKey, setShowKey] = useState(false);
  const [copied, setCopied] = useState(false);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<GatewayTestResult | null>(null);
  const [confirmDiscard, setConfirmDiscard] = useState(false);
  const wasOpenRef = useRef(false);
  const apiKeyInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open && (!wasOpenRef.current || !draft) && config) {
      setDraft({ ...config });
      setShowKey(false);
      setTestResult(null);
      setConfirmDiscard(false);
    }
    wasOpenRef.current = open;
  }, [open, config, draft]);

  useEffect(() => {
    if (!open || focusApiKeyNonce <= 0) return;
    const rafId = requestAnimationFrame(() => {
      apiKeyInputRef.current?.focus();
    });
    return () => cancelAnimationFrame(rafId);
  }, [open, focusApiKeyNonce]);

  const liveBalanceUsd = config?.balanceUsd ?? draft?.balanceUsd ?? 0;

  if (!draft) return null;

  const isDirty = isSettingsDraftDirty(draft, config);
  const hasDraftDefaultInList = models.some((m) => m.id === draft.defaultModel);
  const isNativeTauri = isTauriRuntime();

  const requestClose = () => {
    if (isDirty && !confirmDiscard) {
      setConfirmDiscard(true);
      return;
    }
    setConfirmDiscard(false);
    onClose();
  };

  const handleCopy = async () => {
    if (!draft.apiKey) return;
    if (await copyToClipboard(draft.apiKey)) {
      setCopied(true);
      setTimeout(() => setCopied(false), 1600);
    }
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      const ok = await onSaveConfig({ ...draft, balanceUsd: liveBalanceUsd });
      if (ok) {
        setConfirmDiscard(false);
        onClose();
      }
    } finally {
      setSaving(false);
    }
  };

  const handleTest = async () => {
    setTesting(true);
    setTestResult(null);
    try {
      const res = await onTestConnection({
        ...draft,
        balanceUsd: liveBalanceUsd,
      });
      setTestResult(res);
      if (
        res.ok &&
        res.models.length > 0 &&
        !res.models.some((m) => m.id === draft.defaultModel)
      ) {
        setDraft((prev) =>
          prev ? { ...prev, defaultModel: res.models[0].id } : prev,
        );
      }
    } finally {
      setTesting(false);
    }
  };

  // U-06: Single click saves modified gateway URL/key AND immediately syncs models
  const handleSyncClick = async () => {
    if (
      config &&
      (draft.gatewayBaseUrl !== config.gatewayBaseUrl ||
        draft.apiKey !== config.apiKey ||
        draft.hasApiKey !== config.hasApiKey)
    ) {
      const saved = await onSaveConfig({ ...draft, balanceUsd: liveBalanceUsd });
      if (!saved) return;
      setConfirmDiscard(false);
    }
    await onSyncModels();
  };

  return (
    <Drawer
      open={open}
      onClose={requestClose}
      title={t("settings.title")}
      subtitle={t("settings.subtitle")}
      widthClass="w-full sm:w-[450px]"
    >
      <div className="space-y-5">
        {/* M4 Unconfigured Gateway Send Guide Banner */}
        {showGatewaySendGuide && (
          <div
            role="status"
            aria-live="polite"
            className="rounded-xl border border-accent-warm/40 bg-[var(--accent-warm-soft)] px-3.5 py-2.5 text-[12px] text-ink-primary flex items-start gap-2 animate-surface-enter"
          >
            <KeyRound className="h-4 w-4 text-accent-warm shrink-0 mt-0.5" />
            <span>{t("settings.gatewaySendGuide")}</span>
          </div>
        )}

        {/* D-04: Unsaved changes confirmation guard */}
        {confirmDiscard && (
          <div
            role="alert"
            className="rounded-xl border border-accent-warm/45 bg-[var(--accent-warm-soft)] p-3.5 space-y-2.5 animate-surface-enter"
          >
            <div className="flex items-start gap-2">
              <AlertTriangle className="h-4 w-4 text-accent-warm shrink-0 mt-0.5" />
              <div className="min-w-0">
                <div className="text-[12.5px] font-semibold text-ink-primary">
                  {t("settings.unsavedTitle")}
                </div>
                <div className="text-[11.5px] text-ink-secondary mt-0.5">
                  {t("settings.unsavedDesc")}
                </div>
              </div>
            </div>
            <div className="flex items-center justify-end gap-2">
              <Button
                variant="ghost"
                size="xs"
                onClick={() => setConfirmDiscard(false)}
              >
                {t("settings.keepEditing")}
              </Button>
              <Button
                variant="outline"
                size="xs"
                onClick={() => {
                  setConfirmDiscard(false);
                  onClose();
                }}
              >
                {t("settings.discard")}
              </Button>
              <Button
                variant="accent"
                size="xs"
                disabled={saving}
                onClick={() => void handleSave()}
              >
                {t("common.save")}
              </Button>
            </div>
          </div>
        )}

        {/* Appearance Theme Switcher */}
        <div className="flex items-center justify-between gap-3 rounded-xl bg-elevated/70 border border-hairline p-3">
          <div>
            <div className="text-[12.5px] font-medium text-ink-primary">
              {t("settings.appearance")}
            </div>
            <div className="text-[11px] text-ink-muted">
              {t("settings.appearanceDesc")}
            </div>
          </div>
          <SegmentedControl
            size="xs"
            value={theme}
            onChange={onThemeChange}
            options={[
              {
                value: "system",
                label: t("settings.theme.system"),
                icon: <Monitor className="h-3 w-3" />,
              },
              {
                value: "light",
                label: t("settings.theme.light"),
                icon: <Sun className="h-3 w-3" />,
              },
              {
                value: "dark",
                label: t("settings.theme.dark"),
                icon: <Moon className="h-3 w-3" />,
              },
            ]}
          />
        </div>

        {/* Transport & Gateway Connection Card */}
        <div className="rounded-xl bg-elevated/70 border border-hairline p-4 flex items-center justify-between gap-3">
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <span className="text-[11px] uppercase tracking-wider text-ink-muted">
                {t("settings.gatewayUrl")}
              </span>
              <Badge variant="cool" className="text-[9.5px] font-mono">
                {isNativeTauri
                  ? t("settings.transportTauri")
                  : t("settings.transportWeb")}
              </Badge>
            </div>
            <div className="font-mono text-[13px] font-medium text-ink-primary truncate mt-1">
              {draft.gatewayBaseUrl.trim()
                ? extractGatewayHost(draft.gatewayBaseUrl)
                : t("common.none")}
            </div>
          </div>
          <Button
            variant="outline"
            size="sm"
            disabled={testing || !draft.gatewayBaseUrl.trim()}
            onClick={() => void handleTest()}
          >
            {testing ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin text-accent-cool" />
            ) : (
              <Wifi className="h-3.5 w-3.5 text-accent-emerald" />
            )}
            {t("settings.test")}
          </Button>
        </div>

        {testResult && (
          <div
            className={cn(
              "rounded-xl border px-3.5 py-2.5 text-[12px] flex items-start gap-2 animate-surface-enter",
              testResult.ok
                ? "bg-[var(--accent-emerald-soft)] border-accent-emerald/35 text-ink-primary"
                : "bg-[var(--accent-rose-soft)] border-accent-rose/35 text-accent-rose",
            )}
          >
            {testResult.ok ? (
              <CheckCircle2 className="h-4 w-4 text-accent-emerald shrink-0 mt-0.5" />
            ) : (
              <AlertCircle className="h-4 w-4 text-accent-rose shrink-0 mt-0.5" />
            )}
            <div className="min-w-0">
              {testResult.ok ? (
                <span>
                  {t("settings.testSuccessBeforeLatency")}
                  <strong className="font-mono tabular-nums">
                    {testResult.latencyMs}ms
                  </strong>
                  {t("settings.testSuccessBetween")}
                  <strong className="font-mono tabular-nums">
                    {testResult.modelCount}
                  </strong>
                  {testResult.modelCount === 1
                    ? t("settings.testSuccessAfterOne")
                    : t("settings.testSuccessAfterOther")}
                </span>
              ) : (
                <span className="break-words">{testResult.error}</span>
              )}
            </div>
          </div>
        )}

        {/* Gateway Base URL + Quick Provider Chips */}
        <div className="space-y-2">
          <label className="flex items-center gap-1.5 text-[12px] font-medium text-ink-primary">
            <Server className="h-3.5 w-3.5 text-accent-cool" />
            {t("settings.gatewayUrl")}
          </label>
          <input
            value={draft.gatewayBaseUrl}
            onChange={(e) =>
              setDraft({ ...draft, gatewayBaseUrl: e.target.value })
            }
            placeholder="https://api.openai.com/v1"
            className="w-full h-9 px-3 rounded-lg bg-elevated border border-hairline font-mono text-[12.5px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60 transition-colors"
          />
          <div className="flex flex-wrap gap-1.5">
            {PROVIDER_QUICK_PRESETS.map((p) => (
              <button
                key={p.label}
                type="button"
                onClick={() => setDraft({ ...draft, gatewayBaseUrl: p.url })}
                className={cn(
                  "h-6 px-2 rounded-md text-[11px] border transition-colors",
                  draft.gatewayBaseUrl.trim() === p.url
                    ? "bg-[var(--accent-cool-soft)] border-accent-cool/40 text-accent-cool font-medium"
                    : "bg-canvas border-hairline text-ink-secondary hover:text-ink-primary",
                )}
              >
                {p.label === "Ollama Local" ? t("settings.ollamaLocal") : p.label}
              </button>
            ))}
          </div>
        </div>

        {/* API Key with S-04 Keychain Status, Reveal & Copy */}
        <div className="space-y-1.5">
          <div className="flex items-center justify-between gap-2">
            <label className="flex items-center gap-1.5 text-[12px] font-medium text-ink-primary">
              <KeyRound className="h-3.5 w-3.5 text-accent-warm" />
              {t("settings.apiKey")}
            </label>
            <div className="flex items-center gap-1">
              {draft.hasApiKey && (
                <>
                  <Badge variant="emerald" className="text-[10px]">
                    {draft.apiKeyHint
                      ? t("settings.keyConfigured", { hint: draft.apiKeyHint })
                      : t("settings.keyConfiguredNoHint")}
                  </Badge>
                  <Button
                    variant="ghost"
                    size="xs"
                    aria-label={t("common.clear")}
                    onClick={() =>
                      setDraft({
                        ...draft,
                        apiKey: "",
                        hasApiKey: false,
                        apiKeyHint: null,
                      })
                    }
                    className="text-ink-muted hover:text-accent-rose"
                  >
                    {t("common.clear")}
                  </Button>
                </>
              )}
              <Button
                variant="ghost"
                size="xs"
                aria-label={t("settings.toggleKeyVisibilityAria")}
                onClick={() => setShowKey((s) => !s)}
              >
                {showKey ? (
                  <EyeOff className="h-3 w-3" />
                ) : (
                  <Eye className="h-3 w-3" />
                )}
                {showKey ? t("common.hide") : t("common.reveal")}
              </Button>
              {draft.apiKey && (
                <Button
                  variant="outline"
                  size="xs"
                  aria-label={t("settings.copyKeyAria")}
                  onClick={handleCopy}
                >
                  {copied ? (
                    <>
                      <Check
                        key="copied"
                        className="h-3 w-3 text-accent-emerald animate-icon-morph"
                      />
                      <span className="text-accent-emerald">
                        {t("common.copied")}
                      </span>
                    </>
                  ) : (
                    <>
                      <Copy key="copy" className="h-3 w-3" />
                      {t("common.copy")}
                    </>
                  )}
                </Button>
              )}
            </div>
          </div>
          <input
            ref={apiKeyInputRef}
            type={showKey ? "text" : "password"}
            value={draft.apiKey}
            onChange={(e) => setDraft({ ...draft, apiKey: e.target.value })}
            placeholder={
              draft.hasApiKey && !draft.apiKey
                ? t("settings.keyReplacePlaceholder")
                : t("settings.apiKeyPlaceholder")
            }
            className="w-full h-9 px-3 rounded-lg bg-elevated border border-hairline font-mono text-[12.5px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60 transition-colors"
          />
          {draft.keychainDegraded && (
            <div className="rounded-lg border border-accent-warm/35 bg-[var(--accent-warm-soft)] px-2.5 py-1.5 text-[11px] text-accent-warm flex items-start gap-1.5">
              <AlertTriangle className="h-3.5 w-3.5 shrink-0 mt-0.5" />
              <span>{t("settings.keychainDegraded")}</span>
            </div>
          )}
        </div>

        {/* Default Model + Sync Models + U-13 Unit Note */}
        <div className="space-y-1.5">
          <div className="flex items-center justify-between">
            <label className="text-[12px] font-medium text-ink-primary">
              {t("settings.defaultModel")}
            </label>
            <Button
              variant="outline"
              size="xs"
              disabled={isSyncingModels || !draft.gatewayBaseUrl.trim()}
              onClick={() => void handleSyncClick()}
            >
              <RefreshCw
                className={cn(
                  "h-3 w-3 text-accent-warm",
                  isSyncingModels && "animate-spin",
                )}
              />
              {isSyncingModels
                ? t("settings.syncing")
                : t("settings.syncModels")}
            </Button>
          </div>
          <select
            value={draft.defaultModel}
            onChange={(e) =>
              setDraft({ ...draft, defaultModel: e.target.value })
            }
            className="w-full h-9 px-3 rounded-lg bg-elevated border border-hairline text-[13px] text-ink-primary focus:outline-none focus:border-accent-warm/60 transition-colors"
          >
            {models.length === 0 && !draft.defaultModel.trim() && (
              <option value="" disabled className="bg-surface">
                {modelCatalogStatus === "error"
                  ? t("models.unavailableTitle")
                  : t("models.unconfiguredTitle")}
              </option>
            )}
            {!hasDraftDefaultInList && draft.defaultModel.trim() && (
              <option value={draft.defaultModel} className="bg-surface">
                {t("settings.customModelOption", { model: draft.defaultModel })}
              </option>
            )}
            {models.map((m) => (
              <option key={m.id} value={m.id} className="bg-surface">
                {m.name} ({m.billingMultiplier.toFixed(1)}x
                {m.isEstimated ? ` · ${t("settings.estimatedBadge")}` : ""})
              </option>
            ))}
          </select>
          {models.length === 0 &&
            (modelCatalogStatus === "error" ? (
              <div
                role="alert"
                className="rounded-lg border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-2.5 py-1.5 text-[11px] text-accent-rose flex items-start gap-1.5"
              >
                <AlertCircle className="h-3.5 w-3.5 shrink-0 mt-0.5" />
                <span className="break-words">
                  {t("models.unavailableTitle")}
                  {modelCatalogError ? ` · ${modelCatalogError}` : ""}
                </span>
              </div>
            ) : !draft.gatewayBaseUrl.trim() ||
              modelCatalogStatus === "unconfigured" ? (
              <p className="text-[11px] text-accent-warm">
                {t("models.unconfiguredTitle")} · {t("models.unconfiguredDesc")}
              </p>
            ) : null)}
          <p className="text-[11px] text-ink-muted">
            {t("settings.priceUnitNote")}
          </p>
        </div>

        {/* Auxiliary & Commit Model Routing + Reasoning Effort + Commit Style */}
        <ModelRoutingSection
          draft={draft}
          models={models}
          onChange={(patch) =>
            setDraft((prev) => (prev ? { ...prev, ...patch } : prev))
          }
        />

        {/* Global User Rules */}
        <div className="space-y-1.5">
          <label className="flex items-center gap-1.5 text-[12px] font-medium text-ink-primary">
            <Shield className="h-3.5 w-3.5 text-accent-emerald" />
            {t("settings.customInstructions")}
          </label>
          <p className="text-[11.5px] text-ink-muted">
            {t("settings.customInstructionsDesc")}
          </p>
          <textarea
            rows={4}
            value={draft.globalUserRules}
            onChange={(e) =>
              setDraft({ ...draft, globalUserRules: e.target.value })
            }
            placeholder={t("settings.customInstructionsPlaceholder")}
            className="w-full p-3 rounded-lg bg-elevated border border-hairline text-[12.5px] leading-relaxed text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60 resize-y transition-colors"
          />
        </div>

        {/* Governance quick launchers (Safety Rules, Agent Roles & MCP Plugins, Sections 6.9-6.10) */}
        {(onOpenRules || onOpenRoles || onOpenPlugins) && (
          <div className="rounded-xl bg-elevated/50 border border-hairline p-3 space-y-2">
            <div className="text-[12px] font-medium text-ink-primary">
              {t("settings.governanceTitle")}
            </div>
            <div className="flex items-center gap-2 flex-wrap">
              {onOpenRules && (
                <Button size="xs" variant="outline" onClick={onOpenRules}>
                  <Shield className="h-3 w-3 text-accent-emerald" />
                  {t("settings.openRules")}
                </Button>
              )}
              {onOpenRoles && (
                <Button size="xs" variant="outline" onClick={onOpenRoles}>
                  <Server className="h-3 w-3 text-accent-cool" />
                  {t("settings.openRoles")}
                </Button>
              )}
              {onOpenPlugins && (
                <Button size="xs" variant="outline" onClick={onOpenPlugins}>
                  <Wifi className="h-3 w-3 text-accent-warm" />
                  {t("settings.openPlugins")}
                </Button>
              )}
            </div>
          </div>
        )}

        {/* Permissions Mode & Command Sandbox */}
        <PermissionsSection
          draft={draft}
          onChange={(patch) =>
            setDraft((prev) => (prev ? { ...prev, ...patch } : prev))
          }
        />

        {/* Collapsed Advanced Disclosure */}
        <details className="group rounded-xl bg-elevated/50 border border-hairline">
          <summary className="flex items-center justify-between px-3.5 py-2.5 cursor-pointer list-none text-[12px] font-medium text-ink-secondary hover:text-ink-primary select-none">
            <span className="inline-flex items-center gap-1.5">
              <ChevronRight className="h-3.5 w-3.5 transition-transform duration-[180ms] ease-spring group-open:rotate-90" />
              {t("settings.advanced")}
            </span>
            <span className="font-mono text-[11px] tabular-nums text-ink-muted">
              {t("settings.autoRetriesSummary", {
                count: draft.maxSelfHealRetries,
              })}
            </span>
          </summary>
          <div className="px-3.5 pb-3 pt-1 border-t border-hairline flex items-center justify-between gap-3">
            <div>
              <div className="text-[12px] text-ink-primary">
                {t("settings.autoRetriesTitle")}
              </div>
              <div className="text-[11px] text-ink-muted">
                {t("settings.autoRetriesDesc")}
              </div>
            </div>
            <input
              type="number"
              min={0}
              max={5}
              value={draft.maxSelfHealRetries}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  maxSelfHealRetries: Math.max(
                    0,
                    Math.min(5, Number(e.target.value) || 0),
                  ),
                })
              }
              className="w-16 text-right font-mono tabular-nums h-8 px-2 rounded-lg bg-canvas border border-hairline text-[13px] text-ink-primary focus:outline-none focus:border-accent-warm/60"
            />
          </div>
        </details>

        {/* Footer Save */}
        <div className="pt-2 flex items-center justify-end gap-2 border-t border-hairline">
          <Button variant="ghost" onClick={requestClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="accent" onClick={handleSave} disabled={saving}>
            <Save className="h-3.5 w-3.5" />
            {saving ? t("common.saving") : t("settings.saveChanges")}
          </Button>
        </div>
      </div>
    </Drawer>
  );
}
