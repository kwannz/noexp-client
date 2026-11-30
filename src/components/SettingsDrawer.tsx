import { useEffect, useRef, useState } from "react";
import {
  AlertCircle,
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
import type { ThemePreference } from "@/lib/theme";
import { isTauriRuntime, type GatewayTestResult } from "@/core/transport";
import { extractGatewayHost } from "@/lib/models";
import { cn, copyToClipboard } from "@/lib/utils";
import {
  Badge,
  Button,
  Drawer,
  SegmentedControl,
} from "@/components/ui/primitives";

interface SettingsDrawerProps {
  open: boolean;
  onClose: () => void;
  config: GlobalConfig | null;
  models: ModelSpec[];
  theme: ThemePreference;
  onThemeChange: (next: ThemePreference) => void;
  onSaveConfig: (next: GlobalConfig) => Promise<boolean>;
  onSyncModels: () => Promise<void>;
  onTestConnection: (draftConfig: GlobalConfig) => Promise<GatewayTestResult>;
  isSyncingModels: boolean;
}

const PROVIDER_QUICK_PRESETS = [
  { label: "OpenAI", url: "https://api.openai.com/v1" },
  { label: "Anthropic", url: "https://api.anthropic.com/v1" },
  { label: "OpenRouter", url: "https://openrouter.ai/api/v1" },
  { label: "Ollama Local", url: "http://localhost:11434/v1" },
];

export function SettingsDrawer({
  open,
  onClose,
  config,
  models,
  theme,
  onThemeChange,
  onSaveConfig,
  onSyncModels,
  onTestConnection,
  isSyncingModels,
}: SettingsDrawerProps) {
  const [draft, setDraft] = useState<GlobalConfig | null>(config);
  const [showKey, setShowKey] = useState(false);
  const [copied, setCopied] = useState(false);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<GatewayTestResult | null>(null);
  const wasOpenRef = useRef(false);

  useEffect(() => {
    if (open && (!wasOpenRef.current || !draft) && config) {
      setDraft({ ...config });
      setShowKey(false);
      setTestResult(null);
    }
    wasOpenRef.current = open;
  }, [open, config, draft]);

  const liveBalanceUsd = config?.balanceUsd ?? draft?.balanceUsd ?? 0;

  if (!draft) return null;

  const hasDraftDefaultInList = models.some((m) => m.id === draft.defaultModel);
  const isNativeTauri = isTauriRuntime();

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

  const handleSyncClick = async () => {
    if (
      config &&
      (draft.gatewayBaseUrl !== config.gatewayBaseUrl ||
        draft.apiKey !== config.apiKey)
    ) {
      const saved = await onSaveConfig({ ...draft, balanceUsd: liveBalanceUsd });
      if (!saved) return;
      return;
    }
    await onSyncModels();
  };

  return (
    <Drawer
      open={open}
      onClose={onClose}
      title="Settings"
      subtitle="Appearance, live AI gateway credentials, and workspace rules"
      widthClass="w-full sm:w-[450px]"
    >
      <div className="space-y-5">
        {/* Appearance Theme Switcher */}
        <div className="flex items-center justify-between gap-3 rounded-xl bg-elevated/70 border border-hairline p-3">
          <div>
            <div className="text-[12.5px] font-medium text-ink-primary">
              Appearance
            </div>
            <div className="text-[11px] text-ink-muted">
              Warm Alabaster Light or Obsidian Dark
            </div>
          </div>
          <SegmentedControl
            size="xs"
            value={theme}
            onChange={onThemeChange}
            options={[
              {
                value: "system",
                label: "System",
                icon: <Monitor className="h-3 w-3" />,
              },
              {
                value: "light",
                label: "Light",
                icon: <Sun className="h-3 w-3" />,
              },
              {
                value: "dark",
                label: "Dark",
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
                Gateway Connection
              </span>
              <Badge variant="cool" className="text-[9.5px] font-mono">
                {isNativeTauri ? "Tauri Native" : "Local HTTP Server"}
              </Badge>
            </div>
            <div className="font-mono text-[13px] font-medium text-ink-primary truncate mt-1">
              {draft.gatewayBaseUrl.trim()
                ? extractGatewayHost(draft.gatewayBaseUrl)
                : "Not configured"}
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
            Test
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
                  Connected cleanly in{" "}
                  <strong className="font-mono tabular-nums">
                    {testResult.latencyMs}ms
                  </strong>{" "}
                  · discovered{" "}
                  <strong className="font-mono tabular-nums">
                    {testResult.modelCount}
                  </strong>{" "}
                  live models.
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
            Gateway URL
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
                {p.label}
              </button>
            ))}
          </div>
        </div>

        {/* API Key with Reveal & Copy */}
        <div className="space-y-1.5">
          <div className="flex items-center justify-between">
            <label className="flex items-center gap-1.5 text-[12px] font-medium text-ink-primary">
              <KeyRound className="h-3.5 w-3.5 text-accent-warm" />
              API Key
            </label>
            <div className="flex items-center gap-1">
              <Button
                variant="ghost"
                size="xs"
                onClick={() => setShowKey((s) => !s)}
              >
                {showKey ? (
                  <EyeOff className="h-3 w-3" />
                ) : (
                  <Eye className="h-3 w-3" />
                )}
                {showKey ? "Hide" : "Reveal"}
              </Button>
              <Button variant="outline" size="xs" onClick={handleCopy}>
                {copied ? (
                  <>
                    <Check
                      key="copied"
                      className="h-3 w-3 text-accent-emerald animate-icon-morph"
                    />
                    <span className="text-accent-emerald">Copied</span>
                  </>
                ) : (
                  <>
                    <Copy key="copy" className="h-3 w-3" />
                    Copy
                  </>
                )}
              </Button>
            </div>
          </div>
          <input
            type={showKey ? "text" : "password"}
            value={draft.apiKey}
            onChange={(e) => setDraft({ ...draft, apiKey: e.target.value })}
            placeholder="sk-… (optional for localhost Ollama)"
            className="w-full h-9 px-3 rounded-lg bg-elevated border border-hairline font-mono text-[12.5px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60 transition-colors"
          />
        </div>

        {/* Default Model + Sync Models */}
        <div className="space-y-1.5">
          <div className="flex items-center justify-between">
            <label className="text-[12px] font-medium text-ink-primary">
              Default Model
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
              {isSyncingModels ? "Syncing…" : "Sync Models"}
            </Button>
          </div>
          <select
            value={draft.defaultModel}
            onChange={(e) =>
              setDraft({ ...draft, defaultModel: e.target.value })
            }
            className="w-full h-9 px-3 rounded-lg bg-elevated border border-hairline text-[13px] text-ink-primary focus:outline-none focus:border-accent-warm/60 transition-colors"
          >
            {!hasDraftDefaultInList && draft.defaultModel.trim() && (
              <option value={draft.defaultModel} className="bg-surface">
                {draft.defaultModel} (custom)
              </option>
            )}
            {models.map((m) => (
              <option key={m.id} value={m.id} className="bg-surface">
                {m.name} ({m.billingMultiplier.toFixed(1)}x)
              </option>
            ))}
          </select>
        </div>

        {/* Global User Rules */}
        <div className="space-y-1.5">
          <label className="flex items-center gap-1.5 text-[12px] font-medium text-ink-primary">
            <Shield className="h-3.5 w-3.5 text-accent-emerald" />
            Custom Instructions
          </label>
          <p className="text-[11.5px] text-ink-muted">
            Applied automatically across every conversation above your active
            preset.
          </p>
          <textarea
            rows={4}
            value={draft.globalUserRules}
            onChange={(e) =>
              setDraft({ ...draft, globalUserRules: e.target.value })
            }
            placeholder="e.g. Keep answers concise, strongly typed, and explain trade-offs clearly…"
            className="w-full p-3 rounded-lg bg-elevated border border-hairline text-[12.5px] leading-relaxed text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60 resize-y transition-colors"
          />
        </div>

        {/* Collapsed Advanced Disclosure */}
        <details className="group rounded-xl bg-elevated/50 border border-hairline">
          <summary className="flex items-center justify-between px-3.5 py-2.5 cursor-pointer list-none text-[12px] font-medium text-ink-secondary hover:text-ink-primary select-none">
            <span className="inline-flex items-center gap-1.5">
              <ChevronRight className="h-3.5 w-3.5 transition-transform duration-[180ms] ease-spring group-open:rotate-90" />
              Advanced
            </span>
            <span className="font-mono text-[11px] tabular-nums text-ink-muted">
              Auto-retries: {draft.maxSelfHealRetries}
            </span>
          </summary>
          <div className="px-3.5 pb-3 pt-1 border-t border-hairline flex items-center justify-between gap-3">
            <div>
              <div className="text-[12px] text-ink-primary">
                Automatic Retries
              </div>
              <div className="text-[11px] text-ink-muted">
                Retry transient gateway interruptions up to N times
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
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="accent" onClick={handleSave} disabled={saving}>
            <Save className="h-3.5 w-3.5" />
            {saving ? "Saving…" : "Save Changes"}
          </Button>
        </div>
      </div>
    </Drawer>
  );
}
