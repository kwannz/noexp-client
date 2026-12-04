import type { ModelSpec } from "@/core/bindings";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import type { ModelCatalogStatus } from "@/core/models";
import { Button, Dialog } from "@/ui/primitives";
import { cn, formatContextWindow } from "@/ui/utils";

interface Props {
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
}

export function ModelCommandPalette({
  open, onClose, models, activeModelId, canChoose, onSelect, catalogStatus, catalogError, onOpenSettings, onSyncModels,
}: Props) {
  const { t } = useI18n();
  const listed = models.some((model) => model.id === activeModelId);
  return (
    <Dialog open={open} onClose={onClose} className="max-w-md">
      <div className="space-y-4 p-5">
        <div className="flex items-center justify-between gap-3">
          <h2 className="font-medium text-ink-primary">{t("models.paletteTitle")}</h2>
          <Button variant="ghost" size="xs" onClick={onClose}>{t("common.close")}</Button>
        </div>
        {activeModelId && !listed && (
          <p data-testid="model-palette-unverified" className="text-sm text-ink-secondary">
            <span className="font-mono">{activeModelId}</span> · {t("models.unverified")}
          </p>
        )}
        {models.length > 0 && (
          <ul className="space-y-1.5" data-testid="model-palette-list">
            {models.map((model) => {
              const current = model.id === activeModelId;
              return (
                <li key={model.id}>
                  <button
                    type="button"
                    data-testid={`model-option-${model.id}`}
                    aria-pressed={current}
                    disabled={!canChoose || current}
                    onClick={() => { onSelect(model.id); onClose(); }}
                    className={cn(
                      "w-full rounded-lg border px-3 py-2 text-left text-sm transition-colors disabled:cursor-default",
                      current ? "border-strong bg-elevated" : "border-hairline hover:border-strong",
                    )}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-medium text-ink-primary">{model.name}</span>
                      <span className="text-[11px] text-ink-muted">
                        {current ? t("common.current") : t("models.listedByNoexp")}
                      </span>
                    </div>
                    <div className="mt-0.5 space-y-0.5 text-[11.5px] text-ink-secondary">
                      <div className="font-mono">{model.id}{model.provider ? ` · ${model.provider}` : ""}</div>
                      <div>
                        {model.contextWindow !== null
                          ? t("models.ctxWindow", { size: formatContextWindow(model.contextWindow) })
                          : t("models.ctxUnpublished")}
                        {" · "}{t("models.priceUnavailable")}
                      </div>
                    </div>
                  </button>
                </li>
              );
            })}
          </ul>
        )}
        {models.length > 0 && !canChoose && <p className="text-sm text-ink-secondary">{t("models.chooseNeedsChat")}</p>}
        {models.length === 0 && catalogStatus !== "error" && catalogStatus !== "unconfigured" && (
          <p className="text-sm text-ink-secondary">{t("models.notSyncedHint")}</p>
        )}
        {catalogStatus === "error" && <p role="alert" className="text-sm text-accent-rose">{describeAppError(catalogError, t).summary}</p>}
        {catalogStatus === "unconfigured" && <p className="text-sm text-ink-secondary">{t("models.unconfiguredDesc")}</p>}
        <div className="flex justify-end gap-2">
          <Button size="xs" onClick={() => { onClose(); onOpenSettings(); }}>{t("settings.title")}</Button>
          <Button size="xs" variant="outline" disabled={catalogStatus === "loading" || catalogStatus === "unconfigured"} onClick={() => void onSyncModels()}>
            {catalogStatus === "loading" ? t("settings.syncing") : t("settings.syncModels")}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
