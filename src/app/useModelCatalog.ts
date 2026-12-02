import { useCallback, useRef, useState } from "react";
import type { GlobalConfig, ModelSpec } from "@/core/bindings";
import { defaultCatalogModel, type ModelCatalogStatus } from "@/core/models";
import { ipc, isGatewayConfigured } from "@/core/transport";
import { useI18n } from "@/core/i18n";
import { extractErrorMessage } from "@/ui/utils";

export function useModelCatalog(
  showToast: (text: string, kind?: "info" | "error", meta?: { err?: unknown }) => void,
) {
  const { t } = useI18n();
  const [models, setModels] = useState<ModelSpec[]>([]);
  const [catalogStatus, setCatalogStatus] = useState<ModelCatalogStatus>("idle");
  const [catalogError, setCatalogError] = useState<string | null>(null);
  const latest = useRef(0);
  const handleSyncModels = useCallback(async (silent = false) => {
    const attempt = ++latest.current;
    setCatalogStatus("loading");
    setCatalogError(null);
    await ipc.syncGatewayModels().then(
      (found) => {
        if (latest.current !== attempt) return;
        setModels(found);
        setCatalogStatus("synced");
        if (!silent) showToast(t("models.syncedToast", { count: found.length }));
      },
      (error: unknown) => {
        if (latest.current !== attempt) return;
        setModels([]);
        setCatalogStatus("error");
        setCatalogError(extractErrorMessage(error));
        if (!silent) showToast(extractErrorMessage(error), "error", { err: error });
      },
    );
  }, [showToast, t]);
  const resetCatalog = useCallback((config: GlobalConfig) => {
    ++latest.current;
    setModels([]);
    setCatalogError(null);
    setCatalogStatus(isGatewayConfigured(config) ? "idle" : "unconfigured");
  }, []);
  return {
    models, activeModel: defaultCatalogModel(models), catalogStatus, catalogError,
    isSyncingModels: catalogStatus === "loading", resetCatalog, handleSyncModels,
  };
}
