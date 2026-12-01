import {
  useCallback,
  useMemo,
  useRef,
  useState,
  type Dispatch,
  type MutableRefObject,
  type SetStateAction,
} from "react";
import type {
  Conversation,
  ConversationTreeView,
  GlobalConfig,
  ModelSpec,
} from "@/core/bindings";
import { ipc, type GatewayTestResult } from "@/core/transport";
import {
  createCustomModelSpec,
  loadModelPreferences,
  mergeModelCatalog,
  recordRecentModel,
  saveModelPreferences,
  sortModelsForPicker,
  type ModelPreferences,
} from "@/core/models";
import { extractErrorMessage } from "@/ui/utils";
import { useI18n } from "@/core/i18n";

interface UseModelCatalogParams {
  config: GlobalConfig | null;
  setConfig: Dispatch<SetStateAction<GlobalConfig | null>>;
  activeConvIdRef: MutableRefObject<string | null>;
  setConversations: Dispatch<SetStateAction<Conversation[]>>;
  setTreeView: Dispatch<SetStateAction<ConversationTreeView | null>>;
  focusComposer: () => void;
  showToast: (
    text: string,
    kind?: "info" | "error",
    meta?: { err?: unknown; runId?: string | null },
  ) => void;
}

export function useModelCatalog({
  config,
  setConfig,
  activeConvIdRef,
  setConversations,
  setTreeView,
  focusComposer,
  showToast,
}: UseModelCatalogParams) {
  const { t } = useI18n();
  const [models, setModels] = useState<ModelSpec[]>([]);
  const [selectedModelId, setSelectedModelId] = useState("claude-sonnet-4");
  const [isSyncingModels, setIsSyncingModels] = useState(false);
  const [isLiveSynced, setIsLiveSynced] = useState(false);
  const [modelPrefs, setModelPrefs] = useState<ModelPreferences>(() =>
    loadModelPreferences(),
  );

  const selectedModelIdRef = useRef(selectedModelId);
  selectedModelIdRef.current = selectedModelId;
  const customModelsRef = useRef(modelPrefs.customModels);
  customModelsRef.current = modelPrefs.customModels;

  const handleSyncModels = useCallback(
    async (silent = false) => {
      setIsSyncingModels(true);
      try {
        const synced = await ipc.syncGatewayModels();
        if (synced.length > 0) {
          setModels(synced);
          setIsLiveSynced(true);
          const currentId = selectedModelIdRef.current;
          const inSynced = synced.some((m) => m.id === currentId);
          const inCustom = customModelsRef.current.some(
            (m) => m.id === currentId,
          );
          if (!inSynced && !inCustom) {
            const fallbackId = synced[0].id;
            setSelectedModelId(fallbackId);
            if (activeConvIdRef.current) {
              void ipc.updateConversationModel(
                activeConvIdRef.current,
                fallbackId,
              );
            }
            setConfig((prev) => {
              if (!prev) return prev;
              const defValid =
                synced.some((m) => m.id === prev.defaultModel) ||
                customModelsRef.current.some((m) => m.id === prev.defaultModel);
              if (defValid) return prev;
              const updated = { ...prev, defaultModel: fallbackId };
              void ipc.saveConfig(updated);
              return updated;
            });
            if (!silent) {
              showToast(
                t("models.syncedSwitchedToast", {
                  count: synced.length,
                  name: synced[0].name,
                }),
              );
            }
          } else if (!silent) {
            showToast(t("models.syncedToast", { count: synced.length }));
          }
        }
      } catch (err) {
        if (!silent) {
          showToast(extractErrorMessage(err), "error", { err });
        }
      } finally {
        setIsSyncingModels(false);
      }
    },
    [activeConvIdRef, setConfig, showToast, t],
  );

  const updateModelPrefs = useCallback(
    (updater: (prev: ModelPreferences) => ModelPreferences) => {
      setModelPrefs((prev) => {
        const next = updater(prev);
        saveModelPreferences(next);
        return next;
      });
    },
    [],
  );

  const handleSelectModel = useCallback(
    (modelId: string, silent = false) => {
      const clean = modelId.trim();
      if (!clean) return;
      setSelectedModelId(clean);
      updateModelPrefs((prev) => ({
        ...prev,
        recentIds: recordRecentModel(prev.recentIds, clean),
      }));
      const convId = activeConvIdRef.current;
      if (convId) {
        setConversations((prev) =>
          prev.map((c) => (c.id === convId ? { ...c, activeModel: clean } : c)),
        );
        setTreeView((prev) =>
          prev && prev.conversation.id === convId
            ? {
                ...prev,
                conversation: { ...prev.conversation, activeModel: clean },
              }
            : prev,
        );
        void ipc.updateConversationModel(convId, clean);
      }
      if (!silent) {
        showToast(t("models.selectedToast", { model: clean }));
      }
      focusComposer();
    },
    [
      activeConvIdRef,
      focusComposer,
      setConversations,
      setTreeView,
      showToast,
      t,
      updateModelPrefs,
    ],
  );

  const handleTogglePinModel = useCallback(
    (modelId: string) => {
      updateModelPrefs((prev) => {
        const exists = prev.pinnedIds.includes(modelId);
        return {
          ...prev,
          pinnedIds: exists
            ? prev.pinnedIds.filter((id) => id !== modelId)
            : [modelId, ...prev.pinnedIds],
        };
      });
    },
    [updateModelPrefs],
  );

  const handleAddCustomModel = useCallback(
    (spec: ModelSpec) => {
      updateModelPrefs((prev) => ({
        ...prev,
        customModels: [
          spec,
          ...prev.customModels.filter((m) => m.id !== spec.id),
        ],
      }));
      showToast(t("models.savedCustomToast", { model: spec.id }));
    },
    [showToast, t, updateModelPrefs],
  );

  const handleRemoveCustomModel = useCallback(
    (modelId: string) => {
      updateModelPrefs((prev) => ({
        ...prev,
        customModels: prev.customModels.filter((m) => m.id !== modelId),
        pinnedIds: prev.pinnedIds.filter((id) => id !== modelId),
        recentIds: prev.recentIds.filter((id) => id !== modelId),
      }));
      showToast(t("models.removedCustomToast", { model: modelId }));
    },
    [showToast, t, updateModelPrefs],
  );

  const handleTestConnection = useCallback(
    async (override: {
      gatewayBaseUrl: string;
      apiKey: string;
    }): Promise<GatewayTestResult> => {
      const cfgToTest: GlobalConfig = {
        gatewayBaseUrl: override.gatewayBaseUrl,
        apiKey: override.apiKey,
        hasApiKey: Boolean(override.apiKey.trim()) || (config?.hasApiKey ?? false),
        apiKeyHint: config?.apiKeyHint ?? null,
        keychainDegraded: config?.keychainDegraded ?? false,
        globalUserRules: config?.globalUserRules ?? "",
        balanceUsd: config?.balanceUsd ?? 0,
        defaultModel: config?.defaultModel ?? selectedModelIdRef.current,
        maxSelfHealRetries: config?.maxSelfHealRetries ?? 2,
        defaultPermissionMode: config?.defaultPermissionMode ?? "supervised",
        commandAllowPrefixes: config?.commandAllowPrefixes ?? [],
        commandDenyPrefixes: config?.commandDenyPrefixes ?? [],
        strictGrounding: config?.strictGrounding ?? false,
      };
      const res = await ipc.testGatewayConnection(cfgToTest);
      if (res.ok && res.models.length > 0) {
        setModels(res.models);
        setIsLiveSynced(true);
        const currentId = selectedModelIdRef.current;
        const inSynced = res.models.some((m) => m.id === currentId);
        const inCustom = customModelsRef.current.some((m) => m.id === currentId);
        if (!inSynced && !inCustom) {
          const fallbackId = res.models[0].id;
          setSelectedModelId(fallbackId);
          if (activeConvIdRef.current) {
            void ipc.updateConversationModel(activeConvIdRef.current, fallbackId);
          }
        }
      }
      return res;
    },
    [activeConvIdRef, config],
  );

  const catalogModels = useMemo<ModelSpec[]>(
    () =>
      sortModelsForPicker(
        mergeModelCatalog(models, modelPrefs.customModels),
        modelPrefs.pinnedIds,
        modelPrefs.recentIds,
      ),
    [
      models,
      modelPrefs.customModels,
      modelPrefs.pinnedIds,
      modelPrefs.recentIds,
    ],
  );

  const activeModel = useMemo<ModelSpec | null>(() => {
    const found = catalogModels.find((m) => m.id === selectedModelId);
    if (found) return found;
    if (selectedModelId.trim()) {
      return createCustomModelSpec(selectedModelId);
    }
    return catalogModels[0] ?? null;
  }, [catalogModels, selectedModelId]);

  return {
    models,
    setModels,
    selectedModelId,
    setSelectedModelId,
    isSyncingModels,
    isLiveSynced,
    modelPrefs,
    customModelsRef,
    catalogModels,
    activeModel,
    handleSyncModels,
    handleSelectModel,
    handleTogglePinModel,
    handleAddCustomModel,
    handleRemoveCustomModel,
    handleTestConnection,
  };
}
