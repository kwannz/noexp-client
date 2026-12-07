/**
 * 职责：设置页「模型供应商」分区，提供内置 DeepSeek 卡片与自定义 OpenAI 兼容供应商的增删改、启用开关与单源连通测试。
 * 边界与依赖：归属 `src/features/settings/`，仅依赖 `@/core/errors`、`@/core/i18n`、`@/core/transport` 与 `@/ui/primitives`，零跨 `features/` 依赖。
 * 核心不变量/约束：不直接持久化凭据，仅通过 `onChange` 回调更新父级草稿；内置 `deepseek` 不可删除且支持一键恢复默认地址。
 */
import { useState } from "react";
import { AlertCircle, CheckCircle2, Eye, EyeOff, KeyRound, Loader2, Plus, RotateCcw, Trash2, Wifi } from "lucide-react";
import type { ModelProviderConfig } from "@/core/bindings";
import { describeErrorSummary } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import type { GatewayTestResult } from "@/core/transport";
import { Badge, Button, InlineNotice, Switch } from "@/ui/primitives";
import { cn } from "@/ui/utils";

const BUILTIN_DEEPSEEK_ID = "deepseek";
const DEFAULT_DEEPSEEK_BASE_URL = "https://api.deepseek.com/v1";
const PROVIDER_ID_RE = /^[a-z0-9][a-z0-9_-]{0,63}$/;
const DEFAULT_DEEPSEEK_PROVIDER: ModelProviderConfig = {
  id: BUILTIN_DEEPSEEK_ID,
  name: "DeepSeek",
  apiKind: "openai_completions",
  baseUrl: DEFAULT_DEEPSEEK_BASE_URL,
  apiKey: "",
  hasApiKey: false,
  enabled: true,
};

interface ProvidersSectionProps {
  providers: readonly ModelProviderConfig[];
  disabled?: boolean;
  onChange: (next: ModelProviderConfig[]) => void;
  onTestProvider: (providerId: string) => Promise<GatewayTestResult>;
}

export function ProvidersSection({ providers = [], disabled = false, onChange, onTestProvider }: ProvidersSectionProps) {
  const { t } = useI18n();
  const [revealed, setRevealed] = useState<Record<string, boolean>>({});
  const [testingId, setTestingId] = useState<string | null>(null);
  const [testResults, setTestResults] = useState<Record<string, GatewayTestResult>>({});
  const [showAddForm, setShowAddForm] = useState(false);
  const [newId, setNewId] = useState("");
  const [newName, setNewName] = useState("");
  const [newBaseUrl, setNewBaseUrl] = useState("");
  const [newApiKey, setNewApiKey] = useState("");
  const [formError, setFormError] = useState<string | null>(null);

  const otherProviders = providers.filter((p) => p.id !== "noexp");
  const hasDeepSeek = otherProviders.some((p) => p.id === BUILTIN_DEEPSEEK_ID);
  const visibleProviders = hasDeepSeek ? otherProviders : [DEFAULT_DEEPSEEK_PROVIDER, ...otherProviders];

  const updateProvider = (id: string, patch: Partial<ModelProviderConfig>) => {
    if (id === BUILTIN_DEEPSEEK_ID && !providers.some((p) => p.id === BUILTIN_DEEPSEEK_ID)) {
      onChange([...providers, { ...DEFAULT_DEEPSEEK_PROVIDER, ...patch }]);
      return;
    }
    onChange(providers.map((p) => (p.id === id ? { ...p, ...patch } : p)));
  };

  const handleTest = async (provider: ModelProviderConfig) => {
    if (!provider.hasApiKey && !provider.apiKey.trim()) return;
    setTestingId(provider.id);
    try {
      const res = await onTestProvider(provider.id);
      setTestResults((prev) => ({ ...prev, [provider.id]: res }));
    } finally {
      setTestingId((cur) => (cur === provider.id ? null : cur));
    }
  };

  const handleAdd = () => {
    const id = newId.trim().toLowerCase();
    const name = newName.trim();
    const baseUrl = newBaseUrl.trim();
    if (!id || !name || !baseUrl.startsWith("https://")) {
      setFormError(t("settings.providerMissingFields"));
      return;
    }
    if (!PROVIDER_ID_RE.test(id) || id === "noexp" || id === BUILTIN_DEEPSEEK_ID) {
      setFormError(t("settings.providerInvalidId"));
      return;
    }
    if (providers.some((p) => p.id === id)) {
      setFormError(t("settings.providerDuplicateId"));
      return;
    }
    const created: ModelProviderConfig = {
      id,
      name,
      apiKind: "openai_completions",
      baseUrl,
      apiKey: newApiKey.trim(),
      hasApiKey: false,
      enabled: true,
    };
    onChange([...providers, created]);
    setNewId("");
    setNewName("");
    setNewBaseUrl("");
    setNewApiKey("");
    setFormError(null);
    setShowAddForm(false);
  };

  return (
    <section className="space-y-3 pt-2 border-t border-hairline" data-testid="settings-providers-section">
      <div className="flex items-start justify-between gap-3">
        <div>
          <h3 className="text-[12.5px] font-semibold text-ink-primary">{t("settings.providersTitle")}</h3>
          <p className="text-[11px] text-ink-muted mt-0.5">{t("settings.providersDesc")}</p>
        </div>
        <Button type="button" variant="outline" size="xs" data-testid="provider-add-button" disabled={disabled}
          onClick={() => { setShowAddForm((v) => !v); setFormError(null); }}>
          <Plus className="h-3 w-3" />{t("settings.providerAdd")}
        </Button>
      </div>

      {showAddForm && (
        <div data-testid="provider-add-form" className="rounded-xl border border-hairline bg-elevated/70 p-3.5 space-y-2.5">
          <div className="text-[12px] font-medium text-ink-primary">{t("settings.providerAddTitle")}</div>
          {formError && <InlineNotice tone="error">{formError}</InlineNotice>}
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            <label className="space-y-1">
              <span className="text-[11px] text-ink-secondary">{t("settings.providerId")}</span>
              <input data-testid="provider-new-id" value={newId} onChange={(e) => setNewId(e.target.value)}
                placeholder={t("settings.providerIdPlaceholder")}
                className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-xs text-ink-primary focus:outline-none focus:border-strong" />
            </label>
            <label className="space-y-1">
              <span className="text-[11px] text-ink-secondary">{t("settings.providerName")}</span>
              <input data-testid="provider-new-name" value={newName} onChange={(e) => setNewName(e.target.value)}
                placeholder={t("settings.providerNamePlaceholder")}
                className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-xs text-ink-primary focus:outline-none focus:border-strong" />
            </label>
          </div>
          <label className="block space-y-1">
            <span className="text-[11px] text-ink-secondary">{t("settings.providerBaseUrl")}</span>
            <input data-testid="provider-new-url" value={newBaseUrl} onChange={(e) => setNewBaseUrl(e.target.value)}
              placeholder={t("settings.providerBaseUrlPlaceholder")}
              className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-xs text-ink-primary focus:outline-none focus:border-strong" />
          </label>
          <label className="block space-y-1">
            <span className="text-[11px] text-ink-secondary">{t("settings.apiKey")}</span>
            <input data-testid="provider-new-key" type="password" value={newApiKey} onChange={(e) => setNewApiKey(e.target.value)}
              placeholder={t("settings.providerApiKeyPlaceholder")}
              className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-xs text-ink-primary focus:outline-none focus:border-strong" />
          </label>
          <div className="flex items-center justify-end gap-2 pt-1">
            <Button type="button" variant="ghost" size="xs" onClick={() => setShowAddForm(false)}>{t("common.cancel")}</Button>
            <Button type="button" variant="accent" size="xs" data-testid="provider-confirm-add" onClick={handleAdd}>
              {t("settings.providerConfirmAdd")}
            </Button>
          </div>
        </div>
      )}

      <div className="space-y-2.5">
        {visibleProviders.map((provider) => {
          const isDeepSeek = provider.id === BUILTIN_DEEPSEEK_ID;
          const isRevealed = Boolean(revealed[provider.id]);
          const isTesting = testingId === provider.id;
          const result = testResults[provider.id];
          const hasCreds = provider.hasApiKey || provider.apiKey.trim().length > 0;
          return (
            <div key={provider.id} data-testid={`provider-card-${provider.id}`}
              className="rounded-xl border border-hairline bg-elevated/60 p-3.5 space-y-2.5">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2 min-w-0">
                  <span className="text-[12.5px] font-semibold text-ink-primary truncate">{provider.name}</span>
                  <Badge variant={isDeepSeek ? "cool" : "neutral"} className="text-[10px]">
                    {t(isDeepSeek ? "settings.providerBuiltinBadge" : "settings.providerOpenAiCompatible")}
                  </Badge>
                  <span className="font-mono text-[10.5px] text-ink-muted">{provider.id}</span>
                </div>
                <div className="flex items-center gap-2 shrink-0">
                  <span className="text-[11px] text-ink-muted">
                    {t(provider.enabled ? "settings.providerEnabled" : "settings.providerDisabled")}
                  </span>
                  <span data-testid={`provider-toggle-${provider.id}`} className="inline-flex items-center">
                    <Switch checked={provider.enabled} disabled={disabled}
                      label={`${provider.name} ${t(provider.enabled ? "settings.providerEnabled" : "settings.providerDisabled")}`}
                      onCheckedChange={(checked) => updateProvider(provider.id, { enabled: checked })} />
                  </span>
                  {!isDeepSeek && (
                    <Button type="button" variant="ghost" size="xs" disabled={disabled}
                      aria-label={t("settings.providerDelete")} data-testid={`provider-delete-${provider.id}`}
                      onClick={() => onChange(providers.filter((p) => p.id !== provider.id))}
                      className="text-ink-muted hover:text-accent-rose">
                      <Trash2 className="h-3.5 w-3.5" />
                    </Button>
                  )}
                </div>
              </div>

              <div className="space-y-1">
                <div className="flex items-center justify-between gap-2">
                  <label className="flex items-center gap-1 text-[11px] font-medium text-ink-secondary">
                    <KeyRound className="h-3 w-3" />{t("settings.apiKey")}
                  </label>
                  <div className="flex items-center gap-1">
                    {provider.hasApiKey && (
                      <>
                        <Badge variant="emerald" className="text-[10px]">
                          {t("settings.keyConfiguredNoHint")}
                        </Badge>
                        <Button type="button" variant="ghost" size="xs" disabled={disabled}
                          onClick={() => updateProvider(provider.id, { apiKey: "", hasApiKey: false })}
                          className="text-ink-muted hover:text-accent-rose">
                          {t("common.clear")}
                        </Button>
                      </>
                    )}
                    <Button type="button" variant="ghost" size="xs" aria-label={t("settings.toggleKeyVisibilityAria")}
                      onClick={() => setRevealed((prev) => ({ ...prev, [provider.id]: !isRevealed }))}>
                      {isRevealed ? <EyeOff className="h-3 w-3" /> : <Eye className="h-3 w-3" />}
                      {t(isRevealed ? "common.hide" : "common.reveal")}
                    </Button>
                  </div>
                </div>
                <input data-testid={`provider-key-${provider.id}`} disabled={disabled}
                  type={isRevealed ? "text" : "password"} value={provider.apiKey}
                  onChange={(e) => updateProvider(provider.id, { apiKey: e.target.value })}
                  placeholder={t(provider.hasApiKey && !provider.apiKey ? "settings.keyReplacePlaceholder" : "settings.providerApiKeyPlaceholder")}
                  className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-xs text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-strong" />
              </div>

              <div className="space-y-1">
                <div className="flex items-center justify-between gap-2">
                  <label className="text-[11px] font-medium text-ink-secondary">{t("settings.providerBaseUrl")}</label>
                  {isDeepSeek && provider.baseUrl !== DEFAULT_DEEPSEEK_BASE_URL && (
                    <Button type="button" variant="ghost" size="xs" disabled={disabled} data-testid="provider-reset-url-deepseek"
                      onClick={() => updateProvider(provider.id, { baseUrl: DEFAULT_DEEPSEEK_BASE_URL })}>
                      <RotateCcw className="h-3 w-3" />{t("settings.providerResetUrl")}
                    </Button>
                  )}
                </div>
                <div className="flex items-center gap-2">
                  <input data-testid={`provider-url-${provider.id}`} disabled={disabled} value={provider.baseUrl}
                    onChange={(e) => updateProvider(provider.id, { baseUrl: e.target.value })}
                    placeholder={t("settings.providerBaseUrlPlaceholder")}
                    className="min-w-0 flex-1 h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-xs text-ink-primary focus:outline-none focus:border-strong" />
                  <Button type="button" variant="outline" size="xs" data-testid={`provider-test-${provider.id}`}
                    disabled={disabled || isTesting || !hasCreds} onClick={() => void handleTest(provider)}>
                    {isTesting ? <Loader2 className="h-3 w-3 animate-spin text-accent-cool" /> : <Wifi className={cn("h-3 w-3", hasCreds ? "text-ink-secondary" : "text-ink-muted")} />}
                    {t(isTesting ? "settings.providerTesting" : "settings.providerTest")}
                  </Button>
                </div>
              </div>

              {result && (
                <div className={cn(
                  "rounded-lg border px-2.5 py-1.5 text-[11.5px] flex items-start gap-1.5",
                  result.ok ? "bg-[var(--accent-emerald-soft)] border-accent-emerald/35 text-ink-primary" : "bg-[var(--accent-rose-soft)] border-accent-rose/35 text-accent-rose",
                )}>
                  {result.ok ? <CheckCircle2 className="h-3.5 w-3.5 text-accent-emerald shrink-0 mt-0.5" /> : <AlertCircle className="h-3.5 w-3.5 text-accent-rose shrink-0 mt-0.5" />}
                  <span className="min-w-0 break-words">
                    {result.ok ? (
                      <>
                        {t("settings.testSuccessBeforeLatency")}
                        <strong className="font-mono tabular-nums">{result.latencyMs}ms</strong>
                        {t("settings.testSuccessBetween")}
                        <strong className="font-mono tabular-nums">{result.modelCount}</strong>
                        {t(result.modelCount === 1 ? "settings.testSuccessAfterOne" : "settings.testSuccessAfterOther")}
                      </>
                    ) : describeErrorSummary(result.error, t)}
                  </span>
                </div>
              )}
            </div>
          );
        })}
      </div>
    </section>
  );
}
