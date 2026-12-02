import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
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
  Shield,
  Sun,
  Wifi,
} from "lucide-react";
import type { GlobalConfig, ModelSpec } from "@/core/bindings";
import { describeErrorSummary, describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import {
  THEME_PRESETS,
  type ThemePreference,
  type ThemePreset,
} from "@/core/theme";
import {
  isTauriRuntime,
  type GatewayTestResult,
} from "@/core/transport";
import { type ModelCatalogStatus } from "@/core/models";
import { cn, copyToClipboard } from "@/ui/utils";
import { PRESS_TRANSITION } from "@/ui/motion";
import {
  Badge,
  Button,
  Drawer,
  SegmentedControl,
} from "@/ui/primitives";
import { DesktopUpdateSettings, useDesktopUpdateEditor } from "./DesktopUpdates";
import { PermissionsSection } from "@/features/settings/PermissionsSection";
import { ModelRoutingSection } from "@/features/settings/ModelRoutingSection";
import { SaveErrorNotice } from "@/features/settings/SaveErrorNotice";
import { CompactionSection } from "@/features/settings/CompactionSection";
import { AccountSection } from "@/features/settings/AccountSection";
import { useNoexpAccount } from "@/features/settings/useNoexpAccount";

const settingsCloseEvent = "settings:request-close";

export function requestSettingsClose() {
  window.dispatchEvent(new Event(settingsCloseEvent));
}

interface SettingsDrawerProps {
  open: boolean;
  onClose: () => void;
  config: GlobalConfig | null;
  models: ModelSpec[];
  modelCatalogStatus?: ModelCatalogStatus;
  /** The raw model-sync failure, shown through `describeAppError`. */
  modelCatalogError?: unknown;
  theme: ThemePreference;
  onThemeChange: (next: ThemePreference) => void;
  themePreset?: ThemePreset;
  onThemePresetChange?: (next: ThemePreset) => void;
  /** Resolves `true` once saved, or with the refusal, which the drawer shows in place. */
  onSaveConfig: (next: GlobalConfig) => Promise<true | { error: unknown }>;
  onSyncModels: () => Promise<void>;
  onAccountConfigChanged?: (config: GlobalConfig) => void;
  onTestConnection: (draftConfig: GlobalConfig) => Promise<GatewayTestResult>;
  isSyncingModels: boolean;
  focusApiKeyNonce?: number;
  showGatewaySendGuide?: boolean;
}

export function isSettingsDraftDirty(
  draft: GlobalConfig | null,
  config: GlobalConfig | null,
): boolean {
  if (!draft || !config) return false;
  return (
    draft.gatewayTransport !== config.gatewayTransport ||
    draft.apiKey !== config.apiKey ||
    draft.hasApiKey !== config.hasApiKey ||
    draft.globalUserRules !== config.globalUserRules ||
    draft.maxSelfHealRetries !== config.maxSelfHealRetries ||
    draft.defaultPermissionMode !== config.defaultPermissionMode ||
    draft.strictGrounding !== config.strictGrounding ||
    (draft.defaultReasoningEffort ?? "default") !==
      (config.defaultReasoningEffort ?? "default") ||
    (draft.commitStyle || "repo_conventions") !==
      (config.commitStyle || "repo_conventions") ||
    JSON.stringify(draft.commandAllowPrefixes) !==
      JSON.stringify(config.commandAllowPrefixes) ||
    JSON.stringify(draft.commandDenyPrefixes) !==
      JSON.stringify(config.commandDenyPrefixes) ||
    JSON.stringify(draft.compaction) !== JSON.stringify(config.compaction)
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
  themePreset = "paper",
  onThemePresetChange,
  onSaveConfig,
  onSyncModels,
  onAccountConfigChanged,
  onTestConnection,
  isSyncingModels,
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
  const [saveError, setSaveError] = useState<{ error: unknown } | null>(null);
  const saveDraft = async (next: GlobalConfig) => {
    if (!account.canSaveSettings()) return false;
    const session = saveSession.current;
    setSaveError(null);
    setSaving(true);
    try {
      const result = await account.saveSettings(() => onSaveConfig(next));
      if (result === null) return false;
      if (result === true) return true;
      if (saveSession.current === session) setSaveError(result);
      return false;
    } finally { if (saveSession.current === session) setSaving(false); }
  };
  const wasOpenRef = useRef(false);
  const saveSession = useRef<symbol | null>(null);
  useLayoutEffect(() => {
    setSaving(false);
    if (!open) return;
    saveSession.current = Symbol();
    return () => { saveSession.current = null; };
  }, [open]);
  const apiKeyInputRef = useRef<HTMLInputElement>(null);

  // The drawer stays mounted while closed, so its draft outlives a Discard. Copy the saved settings
  // in before the reopened drawer paints (a layout effect), never showing the discarded draft.
  useLayoutEffect(() => {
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

  const updates = useDesktopUpdateEditor(open);
  const account = useNoexpAccount(open, (next) => {
    onAccountConfigChanged?.(next);
    setDraft(previous => {
      if (!previous) return next;
      const editedKey = !!config && (previous.apiKey !== config.apiKey || previous.hasApiKey !== config.hasApiKey);
      return { ...previous, ...(editedKey ? {} : { apiKey: next.apiKey, hasApiKey: next.hasApiKey }), apiKeyHint: next.apiKeyHint, keychainDegraded: next.keychainDegraded };
    });
  });

  const configChanged = isSettingsDraftDirty(draft, config);
  const isDirty = configChanged || !!updates?.edited;
  const requestClose = useCallback(() => {
    if (isDirty) setConfirmDiscard(true);
    else onClose();
  }, [isDirty, onClose]);

  useLayoutEffect(() => {
    if (!open) return;
    window.addEventListener(settingsCloseEvent, requestClose);
    return () => window.removeEventListener(settingsCloseEvent, requestClose);
  }, [open, requestClose]);

  if (!draft) return null;

  const saveBlocked = saving || account.credentialsBusy || updates?.state.phase === "saving" || !!(updates?.edited && updates.invalid);
  const isNativeTauri = isTauriRuntime();

  const handleCopy = async () => {
    if (!draft.apiKey) return;
    if (await copyToClipboard(draft.apiKey)) {
      setCopied(true);
      setTimeout(() => setCopied(false), 1600);
    }
  };

  const handleSave = async () => {
    const session = saveSession.current;
    if (!session || saveBlocked) return;
    setSaving(true);
    try {
      if (updates?.edited && !(await updates.updater.saveDraft())) return;
      if (saveSession.current !== session) return;
      if ((configChanged || !updates?.edited) && !(await saveDraft({ ...draft, gatewayMigrationNotice: false }))) return;
      if (saveSession.current !== session) return;
      setConfirmDiscard(false);
      onClose();
    } finally {
      if (saveSession.current === session) setSaving(false);
    }
  };

  const handleTest = async () => {
    setTesting(true);
    setTestResult(null);
    try {
      const res = await onTestConnection(draft);
      setTestResult(res);
    } finally {
      setTesting(false);
    }
  };

  // U-06: Single click saves modified gateway URL/key AND immediately syncs models
  const handleSyncClick = async () => {
    if (!account.canSaveSettings() || saving) return;
    if (
      config &&
      (draft.apiKey !== config.apiKey ||
        draft.hasApiKey !== config.hasApiKey)
    ) {
      const saved = await saveDraft({ ...draft, gatewayMigrationNotice: false });
      if (saved) setConfirmDiscard(false);
      return;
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
                disabled={saveBlocked}
                onClick={() => void handleSave()}
              >
                {t("common.save")}
              </Button>
            </div>
          </div>
        )}

        {/* Appearance Theme Switcher & 3 Built-in Palette Presets */}
        <div className="rounded-lg bg-elevated/60 border border-hairline p-3 space-y-3">
          <div className="flex items-center justify-between gap-3">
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
                  icon: <Monitor className="h-3 w-3" strokeWidth={1.5} />,
                },
                {
                  value: "light",
                  label: t("settings.theme.light"),
                  icon: <Sun className="h-3 w-3" strokeWidth={1.5} />,
                },
                {
                  value: "dark",
                  label: t("settings.theme.dark"),
                  icon: <Moon className="h-3 w-3" strokeWidth={1.5} />,
                },
              ]}
            />
          </div>

          {onThemePresetChange && (
            <div className="pt-2.5 border-t border-hairline space-y-2">
              <div>
                <div className="text-[12px] font-medium text-ink-primary">
                  {t("settings.themePreset")}
                </div>
                <div className="text-[11px] text-ink-muted">
                  {t("settings.themePresetDesc")}
                </div>
              </div>
              <div
                className="grid grid-cols-1 sm:grid-cols-2 gap-2"
                role="radiogroup"
                aria-label={t("settings.themePreset")}
              >
                {THEME_PRESETS.map((presetId) => {
                  const selected = themePreset === presetId;
                  const swatches =
                    presetId === "paper"
                      ? ["#F8F6F3", "#1B1B19", "#16181A"]
                      : presetId === "warm"
                      ? ["#F6F3EC", "#191716", "#C15F3C"]
                      : presetId === "codex"
                        ? ["#FFFFFF", "#11151E", "#2563EB"]
                        : ["#FAF9FC", "#0B0E14", "#DF6B9B"];
                  return (
                    <button
                      key={presetId}
                      type="button"
                      role="radio"
                      aria-checked={selected}
                      data-testid={`theme-preset-${presetId}`}
                      onClick={() => onThemePresetChange(presetId)}
                      className={cn(
                        "flex flex-col items-start text-left rounded-[6px] border p-2.5 duration-fast active:scale-[0.98]",
                        PRESS_TRANSITION,
                        selected
                          ? "bg-surface border-accent-warm/60 ring-1 ring-accent-warm/25"
                          : "bg-canvas/70 border-hairline hover:bg-surface hover:border-strong",
                      )}
                    >
                      <div className="flex items-center justify-between w-full mb-1.5">
                        <span className="inline-flex items-center gap-1">
                          {swatches.map((hex) => (
                            <span
                              key={hex}
                              className="h-3 w-3 rounded-full border border-hairline"
                              style={{ backgroundColor: hex }}
                            />
                          ))}
                        </span>
                        {selected && (
                          <Check
                            className="h-3 w-3 text-accent-warm shrink-0"
                            strokeWidth={2}
                          />
                        )}
                      </div>
                      <div className="text-[11.5px] font-medium text-ink-primary leading-tight">
                        {t(`settings.preset.${presetId}`)}
                      </div>
                      <div className="text-[10px] text-ink-muted leading-snug mt-0.5 line-clamp-2">
                        {t(`settings.preset.${presetId}Desc`)}
                      </div>
                    </button>
                  );
                })}
              </div>
            </div>
          )}
        </div>

        {draft.gatewayMigrationNotice && <p role="status" className="rounded-lg border border-hairline p-3 text-sm text-ink-secondary">{t("settings.gatewayMigrated")}</p>}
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
              {draft.gatewayGray && (
                <Badge
                  variant="warm"
                  data-testid="gray-build-badge"
                  aria-label={t("nav.grayAria", { host: new URL(draft.gatewayBaseUrl).host })}
                  className="text-[9.5px]"
                >
                  {t("nav.grayBadge")}
                </Badge>
              )}
            </div>
            <div className="font-mono text-[13px] font-medium text-ink-primary truncate mt-1">
              {draft.gatewayBaseUrl}
            </div>
          </div>
          <Button
            variant="outline"
            size="sm"
            disabled={testing || (!draft.hasApiKey && !draft.apiKey.trim())}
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
                <span className="break-words">{describeErrorSummary(testResult.error, t)}</span>
              )}
            </div>
          </div>
        )}

        <AccountSection account={account} desktop={isNativeTauri} settingsBusy={saving} keyDraftDirty={!!config && (draft.apiKey !== config.apiKey || draft.hasApiKey !== config.hasApiKey)} />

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
                    disabled={account.credentialsBusy || saving}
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
            disabled={account.credentialsBusy || saving}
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
          {saveError && <SaveErrorNotice error={saveError.error} />}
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
              disabled={account.credentialsBusy || saving || isSyncingModels || (!draft.hasApiKey && !draft.apiKey.trim())}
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
          {models.length > 0 ? (
            <select
              data-testid="settings-default-model"
              value={draft.defaultModel}
              onChange={(e) => setDraft({ ...draft, defaultModel: e.target.value })}
              className="w-full h-9 px-2 rounded-lg bg-elevated border border-hairline text-[12.5px] text-ink-primary focus:outline-none focus:border-accent-warm/60"
            >
              {!models.some((m) => m.id === draft.defaultModel) && (
                <option value={draft.defaultModel}>{`${draft.defaultModel} · ${t("models.unverified")}`}</option>
              )}
              {models.map((m) => (
                <option key={m.id} value={m.id}>{m.name === m.id ? m.id : `${m.name} (${m.id})`}</option>
              ))}
            </select>
          ) : (
            <>
              <div data-testid="settings-default-model" className="font-mono text-sm text-ink-primary">{draft.defaultModel}</div>
              <p className="text-[11px] text-ink-muted">{t("models.unverified")} · {t("models.notSyncedHint")}</p>
            </>
          )}
          {models.length === 0 &&
            (modelCatalogStatus === "error" ? (
              <div
                role="alert"
                className="rounded-lg border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-2.5 py-1.5 text-[11px] text-accent-rose flex items-start gap-1.5"
              >
                <AlertCircle className="h-3.5 w-3.5 shrink-0 mt-0.5" />
                <span className="break-words">
                  {t("models.unavailableTitle")}
                  {modelCatalogError != null ? ` · ${describeAppError(modelCatalogError, t).summary}` : ""}
                </span>
              </div>
            ) : modelCatalogStatus === "unconfigured" ? (
              <p className="text-[11px] text-accent-warm">
                {t("models.unconfiguredTitle")} · {t("models.unconfiguredDesc")}
              </p>
            ) : null)}

        </div>

        {/* Auxiliary & Commit Model Routing + Reasoning Effort + Commit Style */}
        <ModelRoutingSection
          draft={draft}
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

        {/* Automatic context compaction (CTX-TRIG-01) */}
        <CompactionSection
          draft={draft}
          models={models}
          onChange={(patch) =>
            setDraft((prev) => (prev ? { ...prev, ...patch } : prev))
          }
        />

        {/* Permissions Mode & Command Sandbox */}
        <DesktopUpdateSettings editor={updates} savingSettings={saving} />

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
              <ChevronRight className="h-3.5 w-3.5 transition-transform duration-base ease-spring group-open:rotate-90" />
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

        {account.credentialsBusy && <p role="status" className="text-xs text-ink-secondary">{t("account.settingsWaiting")}</p>}

        {/* Footer Save */}
        <div className="pt-2 flex items-center justify-end gap-2 border-t border-hairline">
          <Button variant="ghost" onClick={requestClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="accent" onClick={handleSave} disabled={saveBlocked}>
            <Save className="h-3.5 w-3.5" />
            {saving ? t("common.saving") : t("settings.saveChanges")}
          </Button>
        </div>
      </div>
    </Drawer>
  );
}
