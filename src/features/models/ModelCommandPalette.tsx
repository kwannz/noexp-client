import type { ModelSpec } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { NOEXP_MODEL_ID, type ModelCatalogStatus } from "@/core/models";
import { Button, Dialog } from "@/ui/primitives";
import { formatContextWindow } from "@/ui/utils";

interface Props {
  open: boolean;
  onClose: () => void;
  model: ModelSpec | null;
  catalogStatus: ModelCatalogStatus;
  catalogError: string | null;
  onOpenSettings: () => void;
  onSyncModels: () => Promise<void>;
}

export function ModelCommandPalette({ open, onClose, model, catalogStatus, catalogError, onOpenSettings, onSyncModels }: Props) {
  const { t } = useI18n();
  return (
    <Dialog open={open} onClose={onClose} className="max-w-md">
      <div className="space-y-4 p-5">
        <div className="flex items-center justify-between gap-3">
          <h2 className="font-medium text-ink-primary">{NOEXP_MODEL_ID}</h2>
          <Button variant="ghost" size="xs" onClick={onClose}>{t("common.close")}</Button>
        </div>
        {model && (
          <div className="space-y-1.5 text-sm text-ink-secondary">
            {model.provider && <div>{model.provider}</div>}
            {model.contextWindow !== null && <div>{t("models.ctxWindow", { size: formatContextWindow(model.contextWindow) })}</div>}
            {model.inputPricePer1k !== null && <div>{t("models.inputPrice", { price: model.inputPricePer1k })}</div>}
            {model.outputPricePer1k !== null && <div>{t("models.outputPrice", { price: model.outputPricePer1k })}</div>}
          </div>
        )}
        {catalogStatus === "error" && <p role="alert" className="text-sm text-accent-rose">{catalogError}</p>}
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
