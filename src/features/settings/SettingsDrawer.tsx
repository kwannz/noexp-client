/**
 * 职责：居中全局设置模态框（账户、通用、指令、规则与开发者分区，含网关、模型、压缩、桌面更新与权限）。
 * 边界与依赖：归属 `src/features/settings/`，组合同模块各设置分区组件与 `@/ui/primitives`。
 * 核心不变量/约束：未保存变更关闭时强制二次确认（D-04）；API Key 明文与网关测试状态在重新打开时通过 `useLayoutEffect` 同步复位。
 */
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import {
  AlertCircle, AlertTriangle, Check, CheckCircle2, ChevronRight, Copy,
  Eye, EyeOff, KeyRound, Loader2, Monitor, Moon, RefreshCw, Save, Shield, Sun, Wifi, X,
} from "lucide-react";
import type { GlobalConfig, ModelSpec } from "@/core/bindings";
import { describeAppError, describeErrorSummary } from "@/core/errors";
import { LOCALE_OPTIONS, useI18n, type TranslationKey } from "@/core/i18n";
import { useLayoutStore, type SettingsSectionId } from "@/core/layoutStore";
import { groupModelsByProvider, type ModelCatalogStatus } from "@/core/models";
import { THEME_PRESETS, type ThemePreference, type ThemePreset } from "@/core/theme";
import { isGatewayConfigured, isTauriRuntime, type GatewayTestResult } from "@/core/transport";
import { PRESS_TRANSITION } from "@/ui/motion";
import { Badge, Button, Dialog, SegmentedControl, Select } from "@/ui/primitives";
import { cn, copyToClipboard } from "@/ui/utils";
import { AccountSection } from "@/features/settings/AccountSection";
import { CompactionSection } from "@/features/settings/CompactionSection";
import { DesktopUpdateSettings, useDesktopUpdateEditor } from "@/features/settings/DesktopUpdates";
import { ModelRoutingSection } from "@/features/settings/ModelRoutingSection";
import { PermissionsSection } from "@/features/settings/PermissionsSection";
import { ProvidersSection } from "@/features/settings/ProvidersSection";
import { SaveErrorNotice } from "@/features/settings/SaveErrorNotice";
import { clearSettingsDraft, rememberSettingsDraft, restoreSettingsDraft, settingsPreferences } from "./draftMemory";
import { useNoexpAccount, type NoexpAccount } from "@/core/account/useNoexpAccount";

const settingsCloseEvent = "settings:request-close";
export function requestSettingsClose() {
  window.dispatchEvent(new Event(settingsCloseEvent));
}

const PRESET_SWATCHES: Record<ThemePreset, readonly string[]> = {
  paper: ["#F8F6F3", "#1B1B19", "#16181A"],
  warm: ["#F6F3EC", "#191716", "#C15F3C"],
  codex: ["#FFFFFF", "#11151E", "#2563EB"],
  orchid: ["#FAF9FC", "#0B0E14", "#DF6B9B"],
};

const SETTINGS_SECTIONS: ReadonlyArray<{ id: SettingsSectionId; label: TranslationKey }> = [
  { id: "account", label: "settings.section.account" },
  { id: "general", label: "settings.section.general" },
  { id: "instructions", label: "settings.section.instructions" },
  { id: "rules", label: "settings.section.rules" },
  { id: "developer", label: "settings.section.developer" },
];

interface SettingsDrawerProps {
  open: boolean;
  onClose: () => void;
  config: GlobalConfig | null;
  models: ModelSpec[];
  modelCatalogStatus?: ModelCatalogStatus;
  modelCatalogError?: unknown;
  theme: ThemePreference;
  onThemeChange: (next: ThemePreference) => void;
  themePreset?: ThemePreset;
  onThemePresetChange?: (next: ThemePreset) => void;
  onSaveConfig: (next: GlobalConfig) => Promise<true | { error: unknown }>;
  onSyncModels: () => Promise<void>;
  onAccountConfigChanged?: (config: GlobalConfig) => void;
  onTestConnection: (draftConfig: GlobalConfig, providerId?: string | null) => Promise<GatewayTestResult>;
  isSyncingModels: boolean;
  focusApiKeyNonce?: number;
  showGatewaySendGuide?: boolean;
  account?: NoexpAccount;
  activeSection?: SettingsSectionId;
  onSectionChange?: (next: SettingsSectionId) => void;
  rulesSlot?: ReactNode;
  developerSlot?: ReactNode;
}

function hasProviderSecretEdit(draft: GlobalConfig | null, config: GlobalConfig | null): boolean {
  if (!draft || !config) return false;
  const baseById = new Map((config.providers ?? []).map((p) => [p.id, p]));
  return (draft.providers ?? []).some((p) => {
    const base = baseById.get(p.id);
    if (!base) return (p.apiKey ?? "").trim().length > 0;
    return p.apiKey !== base.apiKey || p.hasApiKey !== base.hasApiKey;
  });
}

export function isSettingsDraftDirty(draft: GlobalConfig | null, config: GlobalConfig | null): boolean {
  if (!draft || !config) return false;
  return (
    draft.apiKey !== config.apiKey ||
    draft.hasApiKey !== config.hasApiKey ||
    hasProviderSecretEdit(draft, config) ||
    JSON.stringify(settingsPreferences(draft)) !== JSON.stringify(settingsPreferences(config))
  );
}

export function SettingsDrawer({
  open, onClose, config, models, modelCatalogStatus = "idle", modelCatalogError = null,
  theme, onThemeChange, themePreset = "paper", onThemePresetChange,
  onSaveConfig, onSyncModels, onAccountConfigChanged, onTestConnection,
  isSyncingModels, focusApiKeyNonce = 0, showGatewaySendGuide = false, account: externalAccount,
  activeSection, onSectionChange, rulesSlot, developerSlot,
}: SettingsDrawerProps) {
  const { t, locale, setLocale } = useI18n();
  const settingsSection = useLayoutStore((s) => s.settingsSection);
  const setSettingsSection = useLayoutStore((s) => s.setSettingsSection);
  const sidebarSide = useLayoutStore((s) => s.layout.sidebar.side);
  const setSidebarSide = useLayoutStore((s) => s.setSidebarSide);
  const resetLayout = useLayoutStore((s) => s.resetLayout);
  const viewportTier = useLayoutStore((s) => s.viewportTier);
  const requestedSection = activeSection ?? settingsSection;
  const resolvedSection = requestedSection === "rules" && rulesSlot === undefined
    ? "account"
    : requestedSection === "developer" && developerSlot === undefined
      ? "account"
      : requestedSection;
  const selectSection = onSectionChange ?? setSettingsSection;
  const [draft, setDraft] = useState<GlobalConfig | null>(config);
  const [showKey, setShowKey] = useState(false);
  const [copied, setCopied] = useState(false);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<GatewayTestResult | null>(null);
  const [confirmDiscard, setConfirmDiscard] = useState(false);
  const [saveError, setSaveError] = useState<{ error: unknown } | null>(null);
  const [draftMemoryFailed, setDraftMemoryFailed] = useState(false);

  const wasOpenRef = useRef(false);
  const saveSession = useRef<symbol | null>(null);
  const apiKeyInputRef = useRef<HTMLInputElement>(null);
  const lastFocusedApiKeyNonceRef = useRef(0);

  useLayoutEffect(() => {
    setSaving(false);
    if (!open) return;
    saveSession.current = Symbol();
    return () => { saveSession.current = null; };
  }, [open]);

  useLayoutEffect(() => {
    if (open && (!wasOpenRef.current || !draft) && config) {
      const restored = restoreSettingsDraft(config);
      setDraft(restored.draft);
      setDraftMemoryFailed(restored.failed);
      setShowKey(false);
      setTestResult(null);
      setConfirmDiscard(false);
    }
    wasOpenRef.current = open;
  }, [open, config, draft]);

  useEffect(() => {
    if (!open || resolvedSection !== "account" || focusApiKeyNonce <= lastFocusedApiKeyNonceRef.current) return;
    lastFocusedApiKeyNonceRef.current = focusApiKeyNonce;
    const rafId = requestAnimationFrame(() => apiKeyInputRef.current?.focus());
    return () => cancelAnimationFrame(rafId);
  }, [open, resolvedSection, focusApiKeyNonce]);

  const updates = useDesktopUpdateEditor(open);
  useEffect(() => {
    if (!open || !draft || !config) return;
    const volatile = draft.apiKey !== config.apiKey || draft.hasApiKey !== config.hasApiKey || hasProviderSecretEdit(draft, config) || updates?.edited || draftMemoryFailed;
    if (!volatile) return;
    const protect = (event: BeforeUnloadEvent) => { event.preventDefault(); event.returnValue = ""; };
    window.addEventListener("beforeunload", protect);
    return () => window.removeEventListener("beforeunload", protect);
  }, [open, draft, config, updates?.edited, draftMemoryFailed]);
  const syncDraftFromConfig = useCallback((next: GlobalConfig) => {
    setDraft((previous) => {
      if (!previous) return next;
      const editedKey = Boolean(config && (previous.apiKey !== config.apiKey || previous.hasApiKey !== config.hasApiKey));
      const editedProviders = Boolean(
        config && (hasProviderSecretEdit(previous, config) || JSON.stringify(previous.providers ?? []) !== JSON.stringify(config.providers ?? [])),
      );
      return {
        ...previous,
        ...(editedKey ? {} : { apiKey: next.apiKey, hasApiKey: next.hasApiKey }),
        ...(editedProviders ? {} : { providers: next.providers, defaultModel: next.defaultModel }),
        apiKeyHint: next.apiKeyHint,
        keychainDegraded: next.keychainDegraded,
      };
    });
  }, [config]);
  const fallbackAccount = useNoexpAccount(!externalAccount && open, (next) => {
    onAccountConfigChanged?.(next);
    syncDraftFromConfig(next);
  });
  const account = externalAccount ?? fallbackAccount;
  useEffect(() => {
    if (open && externalAccount && config) syncDraftFromConfig(config);
  }, [open, externalAccount, config, syncDraftFromConfig]);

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
    } finally {
      if (saveSession.current === session) setSaving(false);
    }
  };

  const configChanged = isSettingsDraftDirty(draft, config);
  const isDirty = configChanged || Boolean(updates?.edited);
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

  const saveBlocked = saving || account.credentialsBusy || updates?.state.phase === "saving" || Boolean(updates?.edited && updates.invalid);
  const isNativeTauri = isTauriRuntime();
  const keyDraftDirty = Boolean(config && (draft.apiKey !== config.apiKey || draft.hasApiKey !== config.hasApiKey));
  const providerDirty = Boolean(config && (
    hasProviderSecretEdit(draft, config) ||
    JSON.stringify(settingsPreferences(draft).providers) !== JSON.stringify(settingsPreferences(config).providers)
  ));
  const accountDirty = Boolean(config && (
    keyDraftDirty ||
    providerDirty ||
    draft.defaultModel !== config.defaultModel ||
    draft.gatewayTransport !== config.gatewayTransport ||
    (draft.defaultReasoningEffort ?? "default") !== (config.defaultReasoningEffort ?? "default")
  ));
  const generalDirty = Boolean(updates?.edited);
  const instructionsDirty = Boolean(config && (
    draft.globalUserRules !== config.globalUserRules ||
    draft.defaultPermissionMode !== config.defaultPermissionMode ||
    draft.strictGrounding !== config.strictGrounding ||
    draft.maxSelfHealRetries !== config.maxSelfHealRetries ||
    JSON.stringify(draft.commandAllowPrefixes) !== JSON.stringify(config.commandAllowPrefixes) ||
    JSON.stringify(draft.commandDenyPrefixes) !== JSON.stringify(config.commandDenyPrefixes)
  ));
  const sectionDirty: Record<SettingsSectionId, boolean> = {
    account: accountDirty,
    general: generalDirty,
    instructions: instructionsDirty,
    rules: false,
    developer: false,
  };
  const showFooter = resolvedSection === "account" || resolvedSection === "instructions" || isDirty;
  const crossTabUpdateInvalid = resolvedSection !== "general" && Boolean(updates?.edited && updates.invalid);
  const hasBanner = confirmDiscard || saveError !== null || draftMemoryFailed || crossTabUpdateInvalid;
  const patchDraft = (patch: Partial<GlobalConfig>) => {
    const next = { ...draft, ...patch };
    if (config) setDraftMemoryFailed(!rememberSettingsDraft(config, next));
    setDraft(next);
  };

  const handleCopy = async () => {
    if (!draft.apiKey || !(await copyToClipboard(draft.apiKey))) return;
    setCopied(true);
    setTimeout(() => setCopied(false), 1600);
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
      if (!clearSettingsDraft()) { setDraftMemoryFailed(true); return; }
      setConfirmDiscard(false);
      onClose();
    } finally {
      if (saveSession.current === session) setSaving(false);
    }
  };

  const handleTest = async () => {
    setTesting(true);
    setTestResult(null);
    try { setTestResult(await onTestConnection(draft)); }
    finally { setTesting(false); }
  };

  const handleSyncClick = async () => {
    if (!account.canSaveSettings() || saving) return;
    if (config && (draft.apiKey !== config.apiKey || draft.hasApiKey !== config.hasApiKey || providerDirty)) {
      if (await saveDraft({ ...draft, gatewayMigrationNotice: false })) setConfirmDiscard(false);
      return;
    }
    await onSyncModels();
  };

  return (
    <Dialog open={open} onClose={requestClose} ariaLabel={t("settings.title")} overlayClassName="items-center pt-0" className="max-w-[min(920px,94vw)]">
      <div data-testid="settings-modal" className="flex h-[min(84vh,760px)] flex-col">
        <header className="flex shrink-0 items-center justify-between border-b border-hairline px-6 py-4">
          <div><h2 className="font-display text-lg font-semibold text-ink-primary">{t("settings.title")}</h2><p className="mt-1 text-xs text-ink-muted">{t("settings.subtitle")}</p></div>
          <Button variant="ghost" size="icon" onClick={requestClose} aria-label={t("common.close")}><X className="h-4 w-4" /></Button>
        </header>

        {hasBanner && (
          <div className="shrink-0 space-y-2 border-b border-hairline px-6 py-3">
            {confirmDiscard && (
              <div role="alert" className="rounded-xl border border-accent-warm/45 bg-[var(--accent-warm-soft)] p-3.5 space-y-2.5 animate-surface-enter">
                <div className="flex items-start gap-2">
                  <AlertTriangle className="h-4 w-4 text-accent-warm shrink-0 mt-0.5" />
                  <div className="min-w-0">
                    <div className="text-[12.5px] font-semibold text-ink-primary">{t("settings.unsavedTitle")}</div>
                    <div className="text-[11.5px] text-ink-secondary mt-0.5">{t("settings.unsavedDesc")}</div>
                  </div>
                </div>
                <div className="flex items-center justify-end gap-2">
                  <Button variant="ghost" size="xs" onClick={() => setConfirmDiscard(false)}>{t("settings.keepEditing")}</Button>
                  <Button variant="outline" size="xs" onClick={() => {
                    if (!clearSettingsDraft()) { setDraftMemoryFailed(true); return; }
                    setConfirmDiscard(false); onClose();
                  }}>{t("settings.discard")}</Button>
                  <Button variant="accent" size="xs" disabled={saveBlocked} onClick={() => void handleSave()}>{t("common.save")}</Button>
                </div>
              </div>
            )}
            {saveError && <SaveErrorNotice error={saveError.error} />}
            {draftMemoryFailed && <p role="alert" className="text-sm text-accent-rose">{t("settings.draftMemoryFailed")}</p>}
            {crossTabUpdateInvalid && (
              <div role="alert" className="rounded-lg border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-2.5 py-1.5 text-[11px] text-accent-rose flex items-start gap-1.5">
                <AlertCircle className="h-3.5 w-3.5 shrink-0 mt-0.5" />
                <span className="break-words">{t("update.invalidSource")}</span>
              </div>
            )}
          </div>
        )}

        <div className="flex-1 min-h-0 flex flex-col sm:flex-row overflow-hidden">
          <nav aria-label={t("settings.categoriesAria")} className="shrink-0 overflow-x-auto border-b border-hairline p-2 sm:w-[196px] sm:overflow-y-auto sm:overflow-x-hidden sm:border-b-0 sm:border-r sm:p-3">
            <div className="flex gap-1 sm:flex-col">
              {SETTINGS_SECTIONS.filter((section) => (
                (section.id !== "rules" || rulesSlot !== undefined) &&
                (section.id !== "developer" || developerSlot !== undefined)
              )).map((section) => {
                const active = resolvedSection === section.id;
                return (
                  <button key={section.id} type="button" data-testid={`settings-nav-${section.id}`}
                    aria-current={active ? "page" : undefined}
                    onClick={() => selectSection(section.id)}
                    className={cn(
                      "flex shrink-0 items-center gap-2 whitespace-nowrap rounded-lg border px-2.5 py-2 text-left text-[12px] font-medium sm:w-full",
                      PRESS_TRANSITION,
                      active ? "border-primary/35 bg-primary/10 text-ink-primary" : "border-transparent text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                    )}>
                    <span className="min-w-0 flex-1 truncate">{t(section.label)}</span>
                    {sectionDirty[section.id] && <span title={t("settings.unsavedIndicator")} aria-label={t("settings.unsavedIndicator")} className="h-1.5 w-1.5 shrink-0 rounded-full bg-accent-warm" />}
                  </button>
                );
              })}
            </div>
          </nav>

          <div className="flex-1 min-w-0 overflow-y-auto px-5 py-4 space-y-5">
            {resolvedSection === "account" && (
              <>
                {showGatewaySendGuide && (
                  <div role="status" aria-live="polite" className="rounded-xl border border-accent-warm/40 bg-[var(--accent-warm-soft)] px-3.5 py-2.5 text-[12px] text-ink-primary flex items-start gap-2 animate-surface-enter">
                    <KeyRound className="h-4 w-4 text-accent-warm shrink-0 mt-0.5" /><span>{t("settings.gatewaySendGuide")}</span>
                  </div>
                )}

                <AccountSection account={account} desktop={isNativeTauri} settingsBusy={saving}
                  keyDraftDirty={keyDraftDirty} />

                <div className="space-y-1.5">
                  <div className="flex items-center justify-between gap-2">
                    <label className="flex items-center gap-1.5 text-[12px] font-medium text-ink-primary">
                      <KeyRound className="h-3.5 w-3.5 text-ink-secondary" />{t("settings.apiKey")}
                    </label>
                    <div className="flex items-center gap-1">
                      {draft.hasApiKey && (
                        <>
                          <Badge variant="emerald" className="text-[10px]">
                            {draft.apiKeyHint ? t("settings.keyConfigured", { hint: draft.apiKeyHint }) : t("settings.keyConfiguredNoHint")}
                          </Badge>
                          <Button variant="ghost" size="xs" aria-label={t("common.clear")} disabled={account.credentialsBusy || saving}
                            onClick={() => patchDraft({ apiKey: "", hasApiKey: false, apiKeyHint: null })} className="text-ink-muted hover:text-accent-rose">
                            {t("common.clear")}
                          </Button>
                        </>
                      )}
                      <Button variant="ghost" size="xs" aria-label={t("settings.toggleKeyVisibilityAria")} onClick={() => setShowKey((s) => !s)}>
                        {showKey ? <EyeOff className="h-3 w-3" /> : <Eye className="h-3 w-3" />}
                        {t(showKey ? "common.hide" : "common.reveal")}
                      </Button>
                      {draft.apiKey && (
                        <Button variant="outline" size="xs" aria-label={t("settings.copyKeyAria")} onClick={() => void handleCopy()}>
                          {copied ? (
                            <><Check key="copied" className="h-3 w-3 text-accent-emerald animate-icon-morph" /><span className="text-accent-emerald">{t("common.copied")}</span></>
                          ) : (
                            <><Copy key="copy" className="h-3 w-3" />{t("common.copy")}</>
                          )}
                        </Button>
                      )}
                    </div>
                  </div>
                  <input ref={apiKeyInputRef} disabled={account.credentialsBusy || saving} type={showKey ? "text" : "password"}
                    value={draft.apiKey} onChange={(e) => patchDraft({ apiKey: e.target.value })}
                    placeholder={t(draft.hasApiKey && !draft.apiKey ? "settings.keyReplacePlaceholder" : "settings.apiKeyPlaceholder")}
                    className="w-full h-9 px-3 rounded-lg bg-elevated border border-hairline font-mono text-[12.5px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-strong transition-colors" />
                  <p className="text-[11px] text-ink-muted flex items-start gap-1.5">
                    <Shield className="h-3.5 w-3.5 shrink-0 mt-0.5" /><span>{t("settings.localCredentialStorage")}</span>
                  </p>
                </div>

                {draft.gatewayMigrationNotice && <p role="status" className="rounded-lg border border-hairline p-3 text-sm text-ink-secondary">{t("settings.gatewayMigrated")}</p>}

                <div className="rounded-xl bg-elevated/70 border border-hairline px-3.5 py-2.5 flex items-center justify-between gap-3">
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <span className="text-[11px] uppercase tracking-wider text-ink-muted">{t("settings.gatewayUrl")}</span>
                      <Badge variant="cool" className="text-[9.5px] font-mono">
                        {t(isNativeTauri ? "settings.transportTauri" : "settings.transportWeb")}
                      </Badge>
                      {draft.gatewayGray && (
                        <Badge variant="warm" data-testid="gray-build-badge" aria-label={t("nav.grayAria", { host: new URL(draft.gatewayBaseUrl).host })} className="text-[9.5px]">
                          {t("nav.grayBadge")}
                        </Badge>
                      )}
                    </div>
                    <div className="font-mono text-[12.5px] font-medium text-ink-primary truncate mt-0.5">{draft.gatewayBaseUrl}</div>
                  </div>
                  <Button variant="outline" size="sm" disabled={testing || (!draft.hasApiKey && !draft.apiKey.trim())} onClick={() => void handleTest()}>
                    {testing ? <Loader2 className="h-3.5 w-3.5 animate-spin text-accent-cool" /> : <Wifi className="h-3.5 w-3.5 text-accent-emerald" />}
                    {t("settings.test")}
                  </Button>
                </div>

                {testResult && (
                  <div className={cn(
                    "rounded-xl border px-3.5 py-2.5 text-[12px] flex items-start gap-2 animate-surface-enter",
                    testResult.ok ? "bg-[var(--accent-emerald-soft)] border-accent-emerald/35 text-ink-primary" : "bg-[var(--accent-rose-soft)] border-accent-rose/35 text-accent-rose",
                  )}>
                    {testResult.ok ? <CheckCircle2 className="h-4 w-4 text-accent-emerald shrink-0 mt-0.5" /> : <AlertCircle className="h-4 w-4 text-accent-rose shrink-0 mt-0.5" />}
                    <div className="min-w-0">
                      {testResult.ok ? (
                        <span>
                          {t("settings.testSuccessBeforeLatency")}
                          <strong className="font-mono tabular-nums">{testResult.latencyMs}ms</strong>
                          {t("settings.testSuccessBetween")}
                          <strong className="font-mono tabular-nums">{testResult.modelCount}</strong>
                          {t(testResult.modelCount === 1 ? "settings.testSuccessAfterOne" : "settings.testSuccessAfterOther")}
                        </span>
                      ) : (
                        <span className="break-words">{describeErrorSummary(testResult.error, t)}</span>
                      )}
                    </div>
                  </div>
                )}

                <ProvidersSection
                  providers={draft.providers ?? []}
                  disabled={account.credentialsBusy || saving}
                  onChange={(providers) => patchDraft({ providers })}
                  onTestProvider={(providerId) => onTestConnection(draft, providerId)}
                />

                <div className="space-y-1.5">
                  <div className="flex items-center justify-between">
                    <label className="text-[12px] font-medium text-ink-primary">{t("settings.defaultModel")}</label>
                    <Button variant="outline" size="xs"
                      disabled={account.credentialsBusy || saving || isSyncingModels || !isGatewayConfigured(draft)}
                      onClick={() => void handleSyncClick()}>
                      <RefreshCw className={cn("h-3 w-3 text-ink-secondary", isSyncingModels && "animate-spin")} />
                      {t(isSyncingModels ? "settings.syncing" : "settings.syncModels")}
                    </Button>
                  </div>
                  {models.filter((m) => m.kind !== "image").length > 0 ? (
                    <Select wrapperClassName="flex w-full" data-testid="settings-default-model" value={draft.defaultModel} onChange={(e) => patchDraft({ defaultModel: e.target.value })}
                      className="h-9 bg-elevated text-[12.5px]">
                      {!models.some((m) => m.id === draft.defaultModel && m.kind !== "image") && (
                        <option value={draft.defaultModel}>{`${draft.defaultModel} · ${t("models.unverified")}`}</option>
                      )}
                      {(() => {
                        const chatModels = models.filter((m) => m.kind !== "image");
                        const groups = groupModelsByProvider(chatModels);
                        if (groups.length <= 1) {
                          return chatModels.map((m) => <option key={m.id} value={m.id}>{m.name === m.id ? m.id : `${m.name} (${m.id})`}</option>);
                        }
                        return groups.map((group) => (
                          <optgroup key={group.providerId} label={group.label}>
                            {group.items.map((m) => <option key={m.id} value={m.id}>{m.name === m.id ? m.id : `${m.name} (${m.id})`}</option>)}
                          </optgroup>
                        ));
                      })()}
                    </Select>
                  ) : (
                    <>
                      <div data-testid="settings-default-model" className="font-mono text-sm text-ink-primary">{draft.defaultModel}</div>
                      <p className="text-[11px] text-ink-muted">{t("models.unverified")} · {t("models.notSyncedHint")}</p>
                    </>
                  )}
                  {models.length === 0 && (modelCatalogStatus === "error" ? (
                    <div role="alert" className="rounded-lg border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-2.5 py-1.5 text-[11px] text-accent-rose flex items-start gap-1.5">
                      <AlertCircle className="h-3.5 w-3.5 shrink-0 mt-0.5" />
                      <span className="break-words">
                        {t("models.unavailableTitle")}{modelCatalogError != null ? ` · ${describeAppError(modelCatalogError, t).summary}` : ""}
                      </span>
                    </div>
                  ) : modelCatalogStatus === "unconfigured" ? (
                    <p className="text-[11px] text-ink-secondary">{t("models.unconfiguredTitle")} · {t("models.unconfiguredDesc")}</p>
                  ) : null)}
                </div>

                <ModelRoutingSection draft={draft} model={models.find((model) => model.id === draft.defaultModel)} onChange={patchDraft} />
              </>
            )}

            {resolvedSection === "general" && (
              <>
                <div className="rounded-lg bg-elevated/60 border border-hairline p-3 space-y-2.5">
                  <div className="flex items-center justify-between gap-3">
                    <div>
                      <div className="text-[12.5px] font-medium text-ink-primary">{t("settings.appearance")}</div>
                      <div className="text-[11px] text-ink-muted">{t("settings.appearanceDesc")}</div>
                    </div>
                    <SegmentedControl size="xs" value={theme} onChange={onThemeChange} options={[
                      { value: "system", label: t("settings.theme.system"), icon: <Monitor className="h-3 w-3" strokeWidth={1.5} /> },
                      { value: "light", label: t("settings.theme.light"), icon: <Sun className="h-3 w-3" strokeWidth={1.5} /> },
                      { value: "dark", label: t("settings.theme.dark"), icon: <Moon className="h-3 w-3" strokeWidth={1.5} /> },
                    ]} />
                  </div>

                  {onThemePresetChange && (
                    <div className="pt-2 border-t border-hairline space-y-1.5">
                      <div className="text-[11.5px] font-medium text-ink-secondary">{t("settings.themePreset")}</div>
                      <div className="grid grid-cols-2 sm:grid-cols-4 gap-1.5" role="radiogroup" aria-label={t("settings.themePreset")}>
                        {THEME_PRESETS.map((presetId) => {
                          const selected = themePreset === presetId;
                          return (
                            <button key={presetId} type="button" role="radio" aria-checked={selected} data-testid={`theme-preset-${presetId}`}
                              title={t(`settings.preset.${presetId}Desc`)}
                              onClick={() => onThemePresetChange(presetId)}
                              className={cn(
                                "flex flex-col items-start text-left rounded-[6px] border p-2 duration-fast active:scale-[0.98]",
                                PRESS_TRANSITION,
                                selected ? "bg-surface border-primary ring-1 ring-primary/20" : "bg-canvas/70 border-hairline hover:bg-surface hover:border-strong",
                              )}>
                              <div className="flex items-center justify-between w-full mb-1">
                                <span className="inline-flex items-center gap-1">
                                  {PRESET_SWATCHES[presetId].map((hex) => (
                                    <span key={hex} className="h-2.5 w-2.5 rounded-full border border-hairline" style={{ backgroundColor: hex }} />
                                  ))}
                                </span>
                                {selected && <Check className="h-3 w-3 text-ink-primary shrink-0" strokeWidth={2} />}
                              </div>
                              <div className="text-[11px] font-medium text-ink-primary leading-tight truncate w-full">{t(`settings.preset.${presetId}`)}</div>
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  )}
                </div>

                <div className="space-y-2">
                  <div className="text-[12px] font-medium text-ink-primary">{t("nav.languageLabel")}</div>
                  <div className="flex flex-wrap gap-1.5" role="group" aria-label={t("nav.languageLabel")}>
                    {LOCALE_OPTIONS.map((option) => (
                      <Button key={option.code} type="button" size="xs" data-testid={`settings-locale-${option.code}`}
                        variant={locale === option.code ? "accent" : "outline"} aria-pressed={locale === option.code}
                        onClick={() => setLocale(option.code)}>
                        {option.nativeLabel}
                      </Button>
                    ))}
                  </div>
                </div>

                {viewportTier !== "narrow" && (
                  <div className="space-y-2.5 rounded-lg bg-elevated/60 border border-hairline p-3">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div>
                        <div className="text-[12px] font-medium text-ink-primary">{t("settings.layoutTitle")}</div>
                        <div className="text-[11px] text-ink-muted">{t("settings.sidebarSide")}</div>
                      </div>
                      <div data-testid="settings-sidebar-side" role="group" aria-label={t("settings.sidebarSide")}>
                        <SegmentedControl<"left" | "right"> size="xs" value={sidebarSide} onChange={setSidebarSide} options={[
                          { value: "left", label: t("settings.sidebarLeft") },
                          { value: "right", label: t("settings.sidebarRight") },
                        ]} />
                      </div>
                    </div>
                    <Button variant="outline" size="xs" data-testid="settings-reset-layout" onClick={resetLayout}>{t("layout.resetLayout")}</Button>
                  </div>
                )}

                <DesktopUpdateSettings editor={updates} savingSettings={saving} />
                <CompactionSection settings={draft.compaction} />
              </>
            )}

            {resolvedSection === "instructions" && (
              <>
                <div className="space-y-1.5">
                  <label className="flex items-center gap-1.5 text-[12px] font-medium text-ink-primary">
                    <Shield className="h-3.5 w-3.5 text-accent-emerald" />{t("settings.customInstructions")}
                  </label>
                  <p className="text-[11.5px] text-ink-muted">{t("settings.customInstructionsDesc")}</p>
                  <textarea rows={4} value={draft.globalUserRules} onChange={(e) => patchDraft({ globalUserRules: e.target.value })}
                    placeholder={t("settings.customInstructionsPlaceholder")}
                    className="w-full p-3 rounded-lg bg-elevated border border-hairline text-[12.5px] leading-relaxed text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-strong resize-y transition-colors" />
                </div>

                <PermissionsSection draft={draft} onChange={patchDraft} />

                <details className="group rounded-xl bg-elevated/50 border border-hairline">
                  <summary className="flex items-center justify-between px-3.5 py-2.5 cursor-pointer list-none text-[12px] font-medium text-ink-secondary hover:text-ink-primary select-none">
                    <span className="inline-flex items-center gap-1.5">
                      <ChevronRight className="h-3.5 w-3.5 transition-transform duration-base ease-spring group-open:rotate-90" />
                      {t("settings.advanced")}
                    </span>
                    <span className="font-mono text-[11px] tabular-nums text-ink-muted">
                      {t("settings.autoRetriesSummary", { count: draft.maxSelfHealRetries })}
                    </span>
                  </summary>
                  <div className="px-3.5 pb-3 pt-1 border-t border-hairline flex items-center justify-between gap-3">
                    <div>
                      <div className="text-[12px] text-ink-primary">{t("settings.autoRetriesTitle")}</div>
                      <div className="text-[11px] text-ink-muted">{t("settings.autoRetriesDesc")}</div>
                    </div>
                    <input type="number" min={0} max={5} value={draft.maxSelfHealRetries}
                      onChange={(e) => patchDraft({ maxSelfHealRetries: Math.max(0, Math.min(5, Number(e.target.value) || 0)) })}
                      className="w-16 text-right font-mono tabular-nums h-8 px-2 rounded-lg bg-canvas border border-hairline text-[13px] text-ink-primary focus:outline-none focus:border-strong" />
                  </div>
                </details>
              </>
            )}

            {resolvedSection === "rules" && rulesSlot}
            {resolvedSection === "developer" && developerSlot}
          </div>
        </div>

        {showFooter && (
          <div className="flex shrink-0 items-center justify-end gap-2 border-t border-hairline px-6 py-3">
            {account.credentialsBusy && <p role="status" className="mr-auto text-xs text-ink-secondary">{t("account.settingsWaiting")}</p>}
            <Button variant="ghost" onClick={requestClose}>{t("common.cancel")}</Button>
            <Button variant="accent" onClick={() => void handleSave()} disabled={saveBlocked}>
              <Save className="h-3.5 w-3.5" />{t(saving ? "common.saving" : "settings.saveChanges")}
            </Button>
          </div>
        )}
      </div>
    </Dialog>
  );
}
