import { useCallback, useRef, useState } from "react";
import type { GlobalConfig, ModelSpec } from "@/core/bindings";
import type { ModelCatalogStatus } from "@/core/models";
import { ipc, isGatewayConfigured } from "@/core/transport";
import { useI18n } from "@/core/i18n";
import type { ShowToast } from "@/core/errors";

export function useModelCatalog(
  showToast: ShowToast,
) {
  const { t } = useI18n();
  const [models, setModels] = useState<ModelSpec[]>([]);
  const [catalogStatus, setCatalogStatus] = useState<ModelCatalogStatus>("idle");
  const [catalogError, setCatalogError] = useState<unknown>(null);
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
        setCatalogError(error);
        if (!silent) showToast(error, "error");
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
    models, catalogStatus, catalogError,
    isSyncingModels: catalogStatus === "loading", resetCatalog, handleSyncModels,
  };
}
