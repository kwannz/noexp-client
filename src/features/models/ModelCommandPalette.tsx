/**
 * 职责：`⌘K` / `Ctrl+K` 命令面板组件，提供实时过滤、共享无头键盘导航、ADR-013 实时模型目录切换与注入式工具快捷跳转（UI-ERG-09）。
 * 边界与依赖：位于 `src/features/models/` 特性层，仅依赖 `@/core/*` 与 `@/ui/*`；严禁导入 `@/app/*` 或其他 `src/features/*`，工具跳转由组装根经 `quickActions` 注入。
 * 核心不变量/约束：严格延续 ADR-013（仅展示实时目录模型、未验证模型显式提示、诚实标注价格不可用、当前模型与无对话态禁用）；键盘列表与 IME 守卫统一走 `useCommandList`。
 */
import { useEffect, useMemo, useRef, useState } from "react";
import { Search, X } from "lucide-react";
import type { ModelSpec } from "@/core/bindings";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { formatProviderLabel, groupModelsByProvider, type ModelCatalogStatus } from "@/core/models";
import { Badge, Button, Dialog, InlineNotice } from "@/ui/primitives";
import { useCommandList, type CommandPaletteAction } from "@/ui/useCommandList";
import { cn, formatContextWindow } from "@/ui/utils";

type PaletteRow =
  | { kind: "model"; model: ModelSpec; current: boolean; disabled: boolean }
  | { kind: "action"; action: CommandPaletteAction };

function matchRank(
  tokens: readonly string[],
  primary: readonly (string | null | undefined)[],
  secondary: readonly (string | null | undefined)[] = [],
): number {
  if (tokens.length === 0) return 0;
  const primaryNorm = primary.filter((value): value is string => Boolean(value)).map((value) => value.toLowerCase());
  const secondaryNorm = secondary.filter((value): value is string => Boolean(value)).map((value) => value.toLowerCase());
  const haystack = [...primaryNorm, ...secondaryNorm].join(" ");
  if (!tokens.every((token) => haystack.includes(token))) return -1;
  const full = tokens.join(" ");
  if (primaryNorm.some((value) => value === full)) return 0;
  if (primaryNorm.some((value) => value.startsWith(full))) return 1;
  if (primaryNorm.some((value) => value.split(/[\s\-_./]+/).some((word) => word.startsWith(full)))) return 2;
  return 3;
}

function rankFilter<T>(
  items: readonly T[],
  tokens: readonly string[],
  score: (item: T) => number,
): T[] {
  if (tokens.length === 0) return [...items];
  return items
    .map((item) => ({ item, rank: score(item) }))
    .filter((entry) => entry.rank >= 0)
    .sort((a, b) => a.rank - b.rank)
    .map((entry) => entry.item);
}

export interface ModelCommandPaletteProps {
  open: boolean;
  onClose: () => void;
  /** The chat models of the last directory sync. */
  models: ModelSpec[];
  /** The open chat's model (or the default model with no chat open). */
  activeModelId: string | null;
  /** Whether a chat is open whose model can be changed. */
  canChoose: boolean;
  onSelect: (modelId: string) => void;
  catalogStatus: ModelCatalogStatus;
  /** The raw sync failure, shown through `describeAppError`. */
  catalogError: unknown;
  onOpenSettings: () => void;
  onSyncModels: () => Promise<void>;
  /** App-level tool & drawer jumps injected by the composition root (`src/app/AppDrawers.tsx`). */
  quickActions?: readonly CommandPaletteAction[];
}

export function ModelCommandPalette({
  open,
  onClose,
  models,
  activeModelId,
  canChoose,
  onSelect,
  catalogStatus,
  catalogError,
  onOpenSettings,
  onSyncModels,
  quickActions = [],
}: ModelCommandPaletteProps) {
  const { t } = useI18n();
  const [query, setQuery] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);

  const tokens = useMemo(
    () => query.trim().toLowerCase().split(/\s+/).filter(Boolean),
    [query],
  );
  const hasQuery = tokens.length > 0;
  const listed = models.some((model) => model.id === activeModelId);

  const rankedModels = useMemo(
    () => rankFilter(models, tokens, (model) => matchRank(
      tokens,
      [model.name, model.id],
      [model.provider, model.providerId, model.kind === "image" ? "image 生图 生圖 图像" : "chat 对话 對話 text"],
    )),
    [models, tokens],
  );

  const { groupedModels, filteredModels } = useMemo(() => {
    const groups: Array<{ providerId: string; label: string; items: Array<{ model: ModelSpec; index: number }> }> = [];
    const flat: ModelSpec[] = [];
    for (const group of groupModelsByProvider(rankedModels)) {
      const items = group.items.map((model) => {
        const index = flat.length;
        flat.push(model);
        return { model, index };
      });
      groups.push({ providerId: group.providerId, label: group.label, items });
    }
    return { groupedModels: groups, filteredModels: flat };
  }, [rankedModels]);

  const filteredActions = useMemo(
    () => rankFilter(quickActions, tokens, (action) => matchRank(tokens, [action.label, action.id], [action.shortcut, ...action.keywords])),
    [quickActions, tokens],
  );

  const rows = useMemo<PaletteRow[]>(() => [
    ...filteredModels.map((model): PaletteRow => {
      const current = model.id === activeModelId;
      return { kind: "model", model, current, disabled: !canChoose || current };
    }),
    ...filteredActions.map((action): PaletteRow => ({ kind: "action", action })),
  ], [filteredModels, filteredActions, activeModelId, canChoose]);

  const chooseRow = (row: PaletteRow) => {
    if (row.kind === "model") {
      if (row.disabled) return;
      onSelect(row.model.id);
      onClose();
      return;
    }
    onClose();
    row.action.onRun();
  };

  const {
    activeIndex,
    setActiveIndex,
    handleKeyDown,
    activeOptionId,
    listId,
    listRef,
    optionId,
  } = useCommandList({
    items: rows,
    isDisabled: (row) => row.kind === "model" && row.disabled,
    onSelect: chooseRow,
  });

  useEffect(() => {
    if (!open) {
      setQuery("");
      setActiveIndex(0);
    }
  }, [open, setActiveIndex]);

  const noMatches = hasQuery && filteredModels.length === 0 && filteredActions.length === 0;

  return (
    <Dialog open={open} onClose={onClose} ariaLabel={t("models.paletteTitle")} className="max-w-lg">
      <h2 className="sr-only">{t("models.paletteTitle")}</h2>
      <div className="flex items-center gap-2 border-b border-hairline px-3 py-2.5">
        <Search aria-hidden="true" className="h-4 w-4 shrink-0 text-ink-muted" strokeWidth={1.6} />
        <input
          ref={inputRef}
          role="combobox"
          aria-label={t("models.paletteTitle")}
          aria-expanded="true"
          aria-autocomplete="list"
          aria-controls={listId}
          aria-activedescendant={activeOptionId}
          placeholder={t("models.searchPlaceholder")}
          value={query}
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => {
            setQuery(event.target.value);
            setActiveIndex(0);
          }}
          onKeyDown={handleKeyDown}
          className="min-w-0 flex-1 bg-transparent text-sm text-ink-primary placeholder:text-ink-muted outline-none"
        />
        <button
          type="button"
          onClick={onClose}
          aria-label={t("common.close")}
          className="rounded-md p-1.5 text-ink-muted hover:bg-subtle hover:text-ink-primary transition-colors duration-fast"
        >
          <X aria-hidden="true" className="h-4 w-4" strokeWidth={1.6} />
        </button>
      </div>

      <div
        ref={listRef}
        id={listId}
        role="listbox"
        aria-label={t("models.paletteTitle")}
        className="max-h-[55dvh] overflow-y-auto p-2 space-y-3"
      >
        {activeModelId && !listed && (
          <p data-testid="model-palette-unverified" className="px-2 text-xs text-ink-secondary">
            <span className="font-mono">{activeModelId}</span> · {t("models.unverified")}
          </p>
        )}

        {catalogStatus === "error" && (
          <InlineNotice tone="error">{describeAppError(catalogError, t).summary}</InlineNotice>
        )}

        {(filteredModels.length > 0 || (!hasQuery && models.length === 0)) && (
          <div role="group" aria-label={t("models.sectionModels")} className="space-y-1.5">
            <div aria-hidden="true" className="px-2 text-[11px] font-medium text-ink-muted">
              {t("models.sectionModels")}
            </div>

            {filteredModels.length > 0 && (
              <div className="space-y-2" data-testid="model-palette-list">
                {groupedModels.map((group) => (
                  <div key={group.providerId} data-testid={`model-group-${group.providerId}`} className="space-y-1">
                    {groupedModels.length > 1 && (
                      <div className="px-2 pt-0.5 text-[10.5px] font-semibold uppercase tracking-wider text-ink-muted">
                        {group.label}
                      </div>
                    )}
                    {group.items.map(({ model, index }) => {
                      const current = model.id === activeModelId;
                      const disabled = !canChoose || current;
                      const selected = index === activeIndex;
                      const sourceLabel = current
                        ? t("common.current")
                        : model.providerId && model.providerId !== "noexp"
                          ? formatProviderLabel(model.providerId)
                          : t("models.listedByNoexp");
                      return (
                        <button
                          key={model.id}
                          id={optionId(index)}
                          type="button"
                          role="option"
                          data-testid={`model-option-${model.id}`}
                          aria-selected={selected}
                          aria-pressed={current}
                          aria-disabled={disabled || undefined}
                          disabled={disabled}
                          onMouseDown={(event) => event.preventDefault()}
                          onMouseMove={() => {
                            if (!disabled && index !== activeIndex) setActiveIndex(index);
                          }}
                          onClick={() => {
                            if (disabled) return;
                            onSelect(model.id);
                            onClose();
                          }}
                          className={cn(
                            "w-full rounded-lg border px-3 py-2 text-left text-sm transition-colors duration-fast disabled:cursor-default",
                            current
                              ? "border-strong bg-elevated"
                              : selected
                                ? "border-strong bg-subtle"
                                : "border-hairline hover:border-strong hover:bg-subtle",
                          )}
                        >
                          <div className="flex items-center justify-between gap-2">
                            <div className="flex items-center gap-1.5 min-w-0">
                              <span className="font-medium text-ink-primary truncate">{model.name}</span>
                              <Badge variant={model.kind === "image" ? "cool" : "neutral"} className="shrink-0">
                                {t(model.kind === "image" ? "models.kindImage" : "models.kindChat")}
                              </Badge>
                            </div>
                            <span className="text-[11px] text-ink-muted shrink-0">
                              {sourceLabel}
                            </span>
                          </div>
                          <div className="mt-0.5 space-y-0.5 text-[11.5px] text-ink-secondary">
                            <div className="font-mono">
                              {model.id}{model.provider ? ` · ${model.provider}` : ""}
                            </div>
                            <div>
                              {model.kind === "image"
                                ? t("models.imageGenerationHint")
                                : model.contextWindow !== null
                                  ? t("models.ctxWindow", { size: formatContextWindow(model.contextWindow) })
                                  : t("models.ctxUnpublished")}
                              {" · "}{t("models.priceUnavailable")}
                            </div>
                          </div>
                        </button>
                      );
                    })}
                  </div>
                ))}
              </div>
            )}

            {!hasQuery && models.length > 0 && !canChoose && (
              <p className="px-2 text-xs text-ink-secondary">{t("models.chooseNeedsChat")}</p>
            )}
            {!hasQuery && models.length === 0 && catalogStatus !== "error" && catalogStatus !== "unconfigured" && (
              <p className="px-2 text-xs text-ink-secondary">{t("models.notSyncedHint")}</p>
            )}
            {!hasQuery && catalogStatus === "unconfigured" && (
              <p className="px-2 text-xs text-ink-secondary">{t("models.unconfiguredDesc")}</p>
            )}
          </div>
        )}

        {filteredActions.length > 0 && (
          <div role="group" aria-label={t("models.sectionActions")} className="space-y-1">
            <div aria-hidden="true" className="px-2 text-[11px] font-medium text-ink-muted">
              {t("models.sectionActions")}
            </div>
            <div className="space-y-0.5" data-testid="command-palette-actions">
              {filteredActions.map((action, offset) => {
                const position = filteredModels.length + offset;
                const selected = position === activeIndex;
                return (
                  <button
                    key={action.id}
                    id={optionId(position)}
                    type="button"
                    role="option"
                    data-testid={`command-action-${action.id}`}
                    aria-selected={selected}
                    onMouseDown={(event) => event.preventDefault()}
                    onMouseMove={() => {
                      if (position !== activeIndex) setActiveIndex(position);
                    }}
                    onClick={() => {
                      onClose();
                      action.onRun();
                    }}
                    className={cn(
                      "flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 text-left text-sm transition-colors duration-fast",
                      selected
                        ? "bg-subtle text-ink-primary"
                        : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                    )}
                  >
                    {action.icon}
                    <span className="min-w-0 flex-1 truncate">{action.label}</span>
                    {action.shortcut && (
                      <kbd className="shrink-0 rounded border border-hairline bg-elevated px-1.5 py-0.5 font-mono text-[10.5px] text-ink-muted">
                        {action.shortcut}
                      </kbd>
                    )}
                  </button>
                );
              })}
            </div>
          </div>
        )}

        {noMatches && (
          <div
            role="status"
            data-testid="model-palette-empty"
            className="px-3 py-6 text-center text-sm text-ink-muted"
          >
            {t("models.filterEmpty")}
          </div>
        )}
      </div>

      <div className="flex items-center justify-end gap-2 border-t border-hairline px-3 py-2.5">
        <Button size="xs" onClick={() => { onClose(); onOpenSettings(); }}>{t("settings.title")}</Button>
        <Button
          size="xs"
          variant="outline"
          disabled={catalogStatus === "loading" || catalogStatus === "unconfigured"}
          onClick={() => void onSyncModels()}
        >
          {catalogStatus === "loading" ? t("settings.syncing") : t("settings.syncModels")}
        </Button>
      </div>
    </Dialog>
  );
}
