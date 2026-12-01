import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Check,
  Copy,
  Plus,
  RefreshCw,
  Search,
  Settings2,
  Sparkles,
  Star,
  Trash2,
  X,
} from "lucide-react";
import type { ModelSpec } from "@/core/bindings";
import { translateModelTag, useI18n, type TranslationKey } from "@/core/i18n";
import { isImeComposing } from "@/ui/ime";
import {
  createCustomModelSpec,
  extractGatewayHost,
  type ModelCatalogStatus,
} from "@/core/models";
import {
  cn,
  copyToClipboard,
  formatContextWindow,
  formatMultiplier,
} from "@/ui/utils";
import { Badge, Button, Dialog } from "@/ui/primitives";
import {
  resolvePaletteEnter,
  shouldRowHandleActivationKey,
} from "@/features/models/paletteLogic";

type FilterChip =
  | "All"
  | "Pinned"
  | "Reasoning"
  | "Vision"
  | "Fast"
  | "Tools"
  | "Custom";

const FILTER_CHIPS: FilterChip[] = [
  "All",
  "Pinned",
  "Reasoning",
  "Vision",
  "Fast",
  "Tools",
  "Custom",
];

interface ModelCommandPaletteProps {
  open: boolean;
  onClose: () => void;
  models: ModelSpec[];
  activeModelId: string;
  pinnedModelIds: string[];
  customModelIds: string[];
  gatewayBaseUrl?: string;
  isLiveSynced?: boolean;
  catalogStatus?: ModelCatalogStatus;
  catalogError?: string | null;
  onOpenSettings?: () => void;
  onSelectModel: (modelId: string) => void;
  onTogglePinModel: (modelId: string) => void;
  onAddCustomModel: (spec: ModelSpec) => void;
  onRemoveCustomModel: (modelId: string) => void;
  onSyncModels: () => Promise<void>;
  isSyncingModels: boolean;
}

export function ModelCommandPalette({
  open,
  onClose,
  models,
  activeModelId,
  pinnedModelIds,
  customModelIds,
  gatewayBaseUrl,
  isLiveSynced = false,
  catalogStatus = "idle",
  catalogError = null,
  onOpenSettings,
  onSelectModel,
  onTogglePinModel,
  onAddCustomModel,
  onRemoveCustomModel,
  onSyncModels,
  isSyncingModels,
}: ModelCommandPaletteProps) {
  const { t } = useI18n();
  const [query, setQuery] = useState("");
  const [activeFilter, setActiveFilter] = useState<FilterChip>("All");
  const [cursor, setCursor] = useState(0);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [showCustomForm, setShowCustomForm] = useState(false);
  const [customIdInput, setCustomIdInput] = useState("");
  const [customNameInput, setCustomNameInput] = useState("");
  const [customProvider, setCustomProvider] = useState<"openai" | "claude">(
    "openai",
  );
  const inputRef = useRef<HTMLInputElement>(null);

  const pinnedSet = useMemo(() => new Set(pinnedModelIds), [pinnedModelIds]);
  const customSet = useMemo(() => new Set(customModelIds), [customModelIds]);
  const trimmedQuery = query.trim();

  const filtered = useMemo(() => {
    const q = trimmedQuery.toLowerCase();
    return models.filter((m) => {
      if (activeFilter === "Pinned" && !pinnedSet.has(m.id)) return false;
      if (
        activeFilter === "Custom" &&
        !customSet.has(m.id) &&
        !m.tags.includes("Custom")
      ) {
        return false;
      }
      if (
        activeFilter !== "All" &&
        activeFilter !== "Pinned" &&
        activeFilter !== "Custom" &&
        !m.tags.includes(activeFilter)
      ) {
        return false;
      }

      if (!q) return true;
      const hay =
        `${m.name} ${m.id} ${m.provider} ${m.tags.join(" ")}`.toLowerCase();
      if (hay.includes(q)) return true;
      let qi = 0;
      for (let i = 0; i < hay.length && qi < q.length; i++) {
        if (hay[i] === q[qi]) qi++;
      }
      return qi === q.length;
    });
  }, [models, trimmedQuery, activeFilter, pinnedSet, customSet]);

  const hasExactMatch = useMemo(() => {
    if (!trimmedQuery) return true;
    const q = trimmedQuery.toLowerCase();
    return models.some((m) => m.id.toLowerCase() === q);
  }, [models, trimmedQuery]);

  const showQuickCustomOption = Boolean(trimmedQuery) && !hasExactMatch;
  const totalSelectable = filtered.length;

  useEffect(() => {
    if (open) {
      setQuery("");
      setActiveFilter("All");
      setCursor(0);
      setShowCustomForm(false);
      setCustomIdInput("");
      setCustomNameInput("");
      const raf = requestAnimationFrame(() => inputRef.current?.focus());
      return () => cancelAnimationFrame(raf);
    }
  }, [open]);

  useEffect(() => {
    setCursor(0);
  }, [query, activeFilter]);

  useEffect(() => {
    if (cursor >= totalSelectable) {
      setCursor(Math.max(0, totalSelectable - 1));
    }
  }, [totalSelectable, cursor]);

  const handleCopyModelId = async (e: React.MouseEvent, id: string) => {
    e.stopPropagation();
    if (await copyToClipboard(id)) {
      setCopiedId(id);
      window.setTimeout(() => {
        setCopiedId((curr) => (curr === id ? null : curr));
      }, 1400);
    }
  };

  const commitCustomModel = (
    rawId: string,
    rawName?: string,
    providerOverride?: "openai" | "claude",
  ) => {
    const cleanId = rawId.trim();
    if (!cleanId) return;
    const spec = createCustomModelSpec(
      cleanId,
      rawName,
      providerOverride ?? "openai",
    );
    onAddCustomModel(spec);
    onSelectModel(spec.id);
    onClose();
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (isImeComposing(e)) return;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setCursor((c) => (totalSelectable ? (c + 1) % totalSelectable : 0));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setCursor((c) =>
        totalSelectable ? (c - 1 + totalSelectable) % totalSelectable : 0,
      );
    } else if (e.key === "Enter") {
      e.preventDefault();
      const action = resolvePaletteEnter(filtered, cursor);
      if (action.type === "select") {
        onSelectModel(action.modelId);
        onClose();
      }
    }
  };

  const gatewayHost = gatewayBaseUrl
    ? extractGatewayHost(gatewayBaseUrl)
    : null;

  return (
    <Dialog open={open} onClose={onClose} className="max-w-[620px]">
      {/* Search + Sync + Custom ID Header */}
      <div className="flex items-center gap-2 px-4 py-3 border-b border-hairline bg-surface">
        <Search className="h-4 w-4 text-ink-muted shrink-0" />
        <input
          ref={inputRef}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={handleKeyDown}
          placeholder={t("models.searchPlaceholder")}
          className="w-full bg-transparent text-[13.5px] text-ink-primary placeholder:text-ink-muted focus:outline-none"
        />
        <Button
          variant={showCustomForm ? "default" : "outline"}
          size="xs"
          onClick={() => {
            setShowCustomForm((v) => !v);
            if (!showCustomForm && trimmedQuery) {
              setCustomIdInput(trimmedQuery);
            }
          }}
          className="shrink-0"
          title={t("models.customIdTitle")}
        >
          <Plus className="h-3 w-3 text-accent-warm" />
          <span className="hidden sm:inline">{t("models.customId")}</span>
        </Button>
        <Button
          variant="outline"
          size="xs"
          disabled={isSyncingModels}
          onClick={() => void onSyncModels()}
          className="shrink-0"
          title={t("models.syncTitle")}
        >
          <RefreshCw
            className={cn(
              "h-3 w-3 text-accent-warm",
              isSyncingModels && "animate-spin",
            )}
          />
          <span>{isSyncingModels ? t("models.syncing") : t("models.sync")}</span>
        </Button>
        <span className="hidden sm:inline font-mono text-[10px] text-ink-muted px-1.5 py-0.5 rounded bg-subtle border border-hairline">
          ESC
        </span>
      </div>

      {/* Inline Persistent Custom Model ID Registration Form */}
      {showCustomForm && (
        <div className="px-4 py-3 border-b border-hairline bg-elevated/60 space-y-2.5 animate-surface-enter">
          <div className="flex items-center justify-between">
            <span className="text-[11.5px] font-medium text-ink-primary">
              {t("models.registerTitle")}
            </span>
            <button
              type="button"
              onClick={() => setShowCustomForm(false)}
              className="text-ink-muted hover:text-ink-primary"
              aria-label={t("models.closeFormAria")}
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
          <div className="grid grid-cols-1 sm:grid-cols-12 gap-2">
            <input
              value={customIdInput}
              onChange={(e) => setCustomIdInput(e.target.value)}
              placeholder={t("models.exactIdPlaceholder")}
              className="sm:col-span-6 h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[12px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60"
            />
            <input
              value={customNameInput}
              onChange={(e) => setCustomNameInput(e.target.value)}
              placeholder={t("models.displayNamePlaceholder")}
              className="sm:col-span-4 h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60"
            />
            <select
              value={customProvider}
              onChange={(e) =>
                setCustomProvider(e.target.value as "openai" | "claude")
              }
              className="sm:col-span-2 h-8 px-2 rounded-lg bg-canvas border border-hairline text-[11.5px] text-ink-primary focus:outline-none focus:border-accent-warm/60"
            >
              <option value="openai" className="bg-surface">
                openai
              </option>
              <option value="claude" className="bg-surface">
                claude
              </option>
            </select>
          </div>
          <div className="flex items-center justify-end gap-2">
            <Button
              variant="accent"
              size="xs"
              disabled={!customIdInput.trim()}
              onClick={() =>
                commitCustomModel(
                  customIdInput,
                  customNameInput,
                  customProvider,
                )
              }
            >
              <Plus className="h-3 w-3" />
              {t("models.saveUseModel")}
            </Button>
          </div>
        </div>
      )}

      {/* Capability & Pin Filter Strip */}
      <div className="flex items-center gap-1.5 px-3.5 py-2 border-b border-hairline bg-canvas/50 overflow-x-auto">
        {FILTER_CHIPS.map((chip) => {
          const isActive = activeFilter === chip;
          const count =
            chip === "Pinned"
              ? pinnedModelIds.length
              : chip === "Custom"
                ? customModelIds.length
                : null;
          return (
            <button
              key={chip}
              type="button"
              onClick={() => {
                setActiveFilter(chip);
                setCursor(0);
              }}
              className={cn(
                "inline-flex items-center gap-1 h-6 px-2.5 rounded-full text-[11px] font-medium border transition-all duration-[140ms] shrink-0",
                isActive
                  ? "bg-elevated border-strong text-ink-primary"
                  : "bg-transparent border-hairline text-ink-secondary hover:text-ink-primary hover:bg-subtle",
              )}
            >
              {chip === "Pinned" && (
                <Star className="h-2.5 w-2.5 text-accent-warm fill-current" />
              )}
              <span>{t(`models.filter.${chip}` as TranslationKey)}</span>
              {count !== null && count > 0 && (
                <span className="font-mono text-[10px] tabular-nums text-ink-muted">
                  {count}
                </span>
              )}
            </button>
          );
        })}
      </div>

      {/* Model List */}
      <div className="max-h-[360px] overflow-y-auto p-2 space-y-1">
        {filtered.length === 0 && !showQuickCustomOption && (
          models.length === 0 && catalogStatus === "unconfigured" ? (
            <div className="py-8 px-4 text-center space-y-2.5">
              <div className="inline-flex items-center justify-center h-9 w-9 rounded-full bg-[var(--accent-warm-soft)] text-accent-warm">
                <Settings2 className="h-4 w-4" />
              </div>
              <div className="text-[13px] font-medium text-ink-primary">
                {t("models.unconfiguredTitle")}
              </div>
              <p className="text-[12px] text-ink-muted max-w-[360px] mx-auto">
                {t("models.unconfiguredDesc")}
              </p>
              {onOpenSettings && (
                <div className="pt-1">
                  <Button
                    variant="accent"
                    size="xs"
                    onClick={() => {
                      onClose();
                      onOpenSettings();
                    }}
                  >
                    <Settings2 className="h-3 w-3" />
                    {t("toast.openSettings")}
                  </Button>
                </div>
              )}
            </div>
          ) : models.length === 0 && catalogStatus === "error" ? (
            <div
              role="alert"
              className="py-7 px-4 text-center space-y-2.5"
            >
              <div className="inline-flex items-center justify-center h-9 w-9 rounded-full bg-[var(--accent-rose-soft)] text-accent-rose">
                <AlertTriangle className="h-4 w-4" />
              </div>
              <div className="text-[13px] font-medium text-ink-primary">
                {t("models.unavailableTitle")}
              </div>
              <p className="text-[12px] text-ink-muted max-w-[400px] mx-auto break-words">
                {catalogError ?? t("models.unavailableDesc")}
              </p>
              <div className="flex items-center justify-center gap-2 pt-1">
                <Button
                  variant="outline"
                  size="xs"
                  disabled={isSyncingModels}
                  onClick={() => void onSyncModels()}
                >
                  <RefreshCw
                    className={cn(
                      "h-3 w-3 text-accent-warm",
                      isSyncingModels && "animate-spin",
                    )}
                  />
                  {t("models.sync")}
                </Button>
                {onOpenSettings && (
                  <Button
                    variant="ghost"
                    size="xs"
                    onClick={() => {
                      onClose();
                      onOpenSettings();
                    }}
                  >
                    <Settings2 className="h-3 w-3" />
                    {t("toast.openSettings")}
                  </Button>
                )}
              </div>
            </div>
          ) : models.length === 0 && (catalogStatus === "loading" || isSyncingModels) ? (
            <div className="py-10 text-center text-[12.5px] text-ink-muted">
              {t("models.syncing")}
            </div>
          ) : (
            <div className="py-10 text-center text-[12.5px] text-ink-muted">
              {t("models.noMatch")}
            </div>
          )
        )}

        {filtered.map((model, idx) => {
          const isSelected = model.id === activeModelId;
          const isHighlighted = idx === cursor;
          const isPinned = pinnedSet.has(model.id);
          const isCustom = customSet.has(model.id);
          const isCopied = copiedId === model.id;

          return (
            <div
              key={model.id}
              role="button"
              tabIndex={0}
              onMouseEnter={() => setCursor(idx)}
              onClick={() => {
                onSelectModel(model.id);
                onClose();
              }}
              onKeyDown={(e) => {
                if (shouldRowHandleActivationKey(e)) {
                  e.preventDefault();
                  onSelectModel(model.id);
                  onClose();
                }
              }}
              className={cn(
                "group w-full flex items-center justify-between gap-3 px-3 py-2.5 rounded-lg text-left transition-all duration-[140ms] ease-spring border cursor-pointer",
                isHighlighted
                  ? "bg-elevated border-hairline"
                  : "bg-transparent border-transparent hover:bg-subtle",
              )}
            >
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      onTogglePinModel(model.id);
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" || e.key === " ") {
                        e.stopPropagation();
                      }
                    }}
                    title={isPinned ? t("models.unpin") : t("models.pinFavorite")}
                    aria-label={isPinned ? t("models.unpin") : t("models.pinAria")}
                    className={cn(
                      "p-0.5 rounded transition-colors shrink-0",
                      isPinned
                        ? "text-accent-warm"
                        : "text-ink-muted opacity-40 group-hover:opacity-100 hover:text-accent-warm",
                    )}
                  >
                    <Star
                      className={cn("h-3.5 w-3.5", isPinned && "fill-current")}
                    />
                  </button>
                  <span className="text-[13.5px] font-medium text-ink-primary truncate">
                    {model.name}
                  </span>
                  <Badge
                    variant={model.provider === "claude" ? "warm" : "cool"}
                    className="uppercase text-[9.5px] tracking-wider"
                  >
                    {model.provider}
                  </Badge>
                  {isSelected && (
                    <Check className="h-3.5 w-3.5 text-accent-emerald shrink-0" />
                  )}
                </div>

                {/* Exact Raw API Model ID */}
                <div className="flex items-center gap-1.5 mt-1 pl-5">
                  <span className="font-mono text-[11px] text-ink-secondary truncate">
                    {model.id}
                  </span>
                </div>

                <div className="flex flex-wrap items-center gap-1.5 mt-1.5 pl-5">
                  {model.tags.map((tag) => (
                    <Badge key={tag} variant="neutral" className="text-[10px]">
                      {translateModelTag(tag, t)}
                    </Badge>
                  ))}
                  <span className="font-mono text-[10.5px] tabular-nums text-ink-muted ml-1">
                    {t("models.ctxWindow", {
                      size: formatContextWindow(model.contextWindow),
                    })}
                  </span>
                </div>
              </div>

              <div className="flex flex-col items-end shrink-0 gap-1">
                <div className="flex items-center gap-1">
                  <button
                    type="button"
                    onClick={(e) => void handleCopyModelId(e, model.id)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" || e.key === " ") {
                        e.stopPropagation();
                      }
                    }}
                    title={t("models.copyIdTitle")}
                    aria-label={t("models.copyIdAria", { id: model.id })}
                    className="inline-flex items-center justify-center h-6 w-6 rounded text-ink-muted hover:text-ink-primary hover:bg-subtle transition-colors shrink-0"
                  >
                    {isCopied ? (
                      <Check className="h-3 w-3 text-accent-emerald" />
                    ) : (
                      <Copy className="h-3 w-3" />
                    )}
                  </button>
                  {isCustom && (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        onRemoveCustomModel(model.id);
                      }}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.stopPropagation();
                        }
                      }}
                      title={t("models.removeCustomTitle")}
                      aria-label={t("models.removeCustomAria", { id: model.id })}
                      className="inline-flex items-center justify-center h-6 w-6 rounded text-ink-muted hover:text-accent-rose hover:bg-[var(--accent-rose-soft)] transition-colors shrink-0"
                    >
                      <Trash2 className="h-3 w-3" />
                    </button>
                  )}
                  <span
                    className={cn(
                      "font-mono text-[12px] font-medium tabular-nums px-2 py-0.5 rounded border",
                      model.billingMultiplier <= 0.5
                        ? "bg-[var(--accent-emerald-soft)] text-accent-emerald border-accent-emerald/30"
                        : model.billingMultiplier >= 2.0
                          ? "bg-[var(--accent-warm-soft)] text-accent-warm border-accent-warm/30"
                          : "bg-subtle text-ink-primary border-hairline",
                    )}
                  >
                    {model.isEstimated ? "~" : ""}
                    {formatMultiplier(model.billingMultiplier)}
                  </span>
                </div>
                <span className="font-mono text-[10px] tabular-nums text-ink-muted">
                  ${model.inputPricePer1k.toFixed(4)} / $
                  {model.outputPricePer1k.toFixed(4)}
                </span>
              </div>
            </div>
          );
        })}

        {/* Explicit Custom Model ID Registration Trigger (never auto-committed by search Enter) */}
        {showQuickCustomOption && (
          <button
            type="button"
            onClick={() => {
              setCustomIdInput(trimmedQuery);
              setShowCustomForm(true);
            }}
            className="w-full flex items-center justify-between gap-3 px-3 py-2.5 rounded-lg text-left transition-all duration-[140ms] ease-spring active:scale-[0.99] border bg-subtle border-hairline hover:bg-elevated"
          >
            <div className="flex items-center gap-2 min-w-0">
              <Plus className="h-4 w-4 text-accent-warm shrink-0" />
              <div className="min-w-0">
                <div className="text-[13px] font-medium text-ink-primary truncate">
                  {t("models.registerCustomTitle")}{" "}
                  <span className="font-mono text-accent-warm">
                    {trimmedQuery}
                  </span>
                </div>
                <div className="text-[11px] text-ink-muted">
                  {t("models.registerCustomHint")}
                </div>
              </div>
            </div>
            <Badge variant="warm" className="uppercase text-[9.5px] shrink-0">
              {t("common.custom")}
            </Badge>
          </button>
        )}
      </div>

      {/* Footer Status */}
      <div className="flex items-center justify-between px-4 py-2 border-t border-hairline bg-canvas/70 text-[11px] text-ink-muted gap-2">
        <span className="inline-flex items-center gap-1.5 truncate">
          <Sparkles className="h-3 w-3 text-accent-warm shrink-0" />
          <span className="tabular-nums">
            {t(models.length === 1 ? "models.countOne" : "models.countOther", {
              count: models.length,
            })}
          </span>
          {gatewayHost ? (
            <span className="font-mono text-[10.5px] text-ink-secondary truncate">
              ·{" "}
              {isLiveSynced
                ? t("common.live")
                : catalogStatus === "error"
                  ? t("models.unavailableShort")
                  : t("models.catalog")}{" "}
              ({gatewayHost})
            </span>
          ) : (
            <span className="font-mono text-[10.5px] text-ink-secondary truncate">
              · {t("models.unconfiguredShort")}
            </span>
          )}
        </span>
        <span className="font-mono tabular-nums shrink-0">
          {t("models.keyboardHint")}
        </span>
      </div>
    </Dialog>
  );
}
