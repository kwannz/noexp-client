import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { AlertCircle, CheckCircle2, X } from "lucide-react";
import type {
  ApprovalRequest,
  ArtifactPreview,
  Attachment,
  BrowserAction,
  BrowserExecResult,
  BrowserSpaceState,
  Conversation,
  ConversationTreeView,
  GlobalConfig,
  HarnessPhase,
  ModelSpec,
  OffloadedRef,
  ScenarioPreset,
  SshExecResult,
  SshProfile,
} from "@/types/ipc";
import { ipc, type GatewayTestResult } from "@/lib/tauri";
import { isLocalGatewayUrl } from "@/lib/gateway";
import {
  loadModelPreferences,
  mergeModelCatalog,
  recordRecentModel,
  saveModelPreferences,
  sortModelsForPicker,
  synthesizeModelSpec,
  type ModelPreferences,
} from "@/lib/models";
import {
  extractLatestPreviewableArtifact,
  extractPreviewableArtifacts,
} from "@/lib/markdown";
import { useTheme } from "@/lib/theme";
import { cn, extractErrorMessage } from "@/lib/utils";
import { TopNav } from "@/components/TopNav";
import { Sidebar } from "@/components/Sidebar";
import { ModelCommandPalette } from "@/components/ModelCommandPalette";
import { ChatStream } from "@/components/ChatStream";
import { Composer } from "@/components/Composer";
import { TokenBudgetDrawer } from "@/components/TokenBudgetDrawer";
import { SettingsDrawer } from "@/components/SettingsDrawer";
import { SshDrawer } from "@/components/SshDrawer";
import {
  HitlApprovalBanner,
  SplitWorkspace,
} from "@/components/SplitWorkspace";

interface ToastMessage {
  id: number;
  kind: "info" | "error";
  text: string;
}

const SPLIT_WIDTH_KEY = "prism-split-width";

function getDefaultSplitWidth(): number {
  if (typeof window === "undefined") return 480;
  return Math.round(Math.min(640, Math.max(380, window.innerWidth * 0.44)));
}

function clampSplitWidth(px: number): number {
  if (typeof window === "undefined") return Math.min(720, Math.max(320, px));
  const maxAllowed = Math.min(720, Math.round(window.innerWidth * 0.62));
  return Math.round(Math.min(maxAllowed, Math.max(320, px)));
}

function readStoredSplitWidth(): number {
  try {
    const raw = localStorage.getItem(SPLIT_WIDTH_KEY);
    if (raw) {
      const parsed = Number(raw);
      if (Number.isFinite(parsed) && parsed >= 300) {
        return clampSplitWidth(parsed);
      }
    }
  } catch {
    // ignore storage errors
  }
  return getDefaultSplitWidth();
}

export function App() {
  const { theme, resolvedTheme, setTheme, toggleQuickTheme } = useTheme();

  // Responsive viewport breakpoint (<1024px uses overlay sheets for Sidebar & SplitWorkspace)
  const [isCompactViewport, setIsCompactViewport] = useState<boolean>(() =>
    typeof window !== "undefined" ? window.innerWidth < 1024 : false,
  );

  // Core domain state
  const [config, setConfig] = useState<GlobalConfig | null>(null);
  const [models, setModels] = useState<ModelSpec[]>([]);
  const [presets, setPresets] = useState<ScenarioPreset[]>([]);
  const [conversations, setConversations] = useState<Conversation[]>([]);
  const [searchQuery, setSearchQuery] = useState("");
  const [activeConvId, setActiveConvId] = useState<string | null>(null);
  const [treeView, setTreeView] = useState<ConversationTreeView | null>(null);

  // Active model & preset selection
  const [selectedModelId, setSelectedModelId] = useState("claude-sonnet-4");
  const [selectedPresetId, setSelectedPresetId] = useState<string | null>(null);
  const [isSyncingModels, setIsSyncingModels] = useState(false);
  const [isLiveSynced, setIsLiveSynced] = useState(false);
  const [modelPrefs, setModelPrefs] = useState<ModelPreferences>(() =>
    loadModelPreferences(),
  );
  const selectedModelIdRef = useRef(selectedModelId);
  selectedModelIdRef.current = selectedModelId;
  const customModelsRef = useRef(modelPrefs.customModels);
  customModelsRef.current = modelPrefs.customModels;

  // Composer state
  const [prompt, setPrompt] = useState("");
  const [attachments, setAttachments] = useState<Attachment[]>([]);
  const [enableThinking, setEnableThinking] = useState(true);
  const [enableBrowser, setEnableBrowser] = useState(false);
  const [isEnhancing, setIsEnhancing] = useState(false);
  const [scrollSignal, setScrollSignal] = useState(0);
  const composerInputRef = useRef<HTMLTextAreaElement | null>(null);

  // Streaming & Harness state
  const [activeRunId, setActiveRunId] = useState<string | null>(null);
  const activeRunIdRef = useRef<string | null>(null);
  activeRunIdRef.current = activeRunId;
  const [streamingMessageId, setStreamingMessageId] = useState<string | null>(
    null,
  );
  const [harnessPhase, setHarnessPhase] = useState<HarnessPhase>("idle");
  const [phaseDetail, setPhaseDetail] = useState<string | null>(null);

  // Layout panels & mutually exclusive drawers
  const [sidebarOpen, setSidebarOpen] = useState<boolean>(() =>
    typeof window !== "undefined" ? window.innerWidth >= 1024 : true,
  );
  const [splitOpen, setSplitOpen] = useState(false);
  const [splitTab, setSplitTab] = useState<"browser" | "preview">("browser");
  const [splitWidth, setSplitWidth] = useState<number>(() =>
    readStoredSplitWidth(),
  );
  const [isDraggingSplit, setIsDraggingSplit] = useState(false);
  const [modelPaletteOpen, setModelPaletteOpen] = useState(false);
  const [budgetDrawerOpen, setBudgetDrawerOpen] = useState(false);
  const [settingsDrawerOpen, setSettingsDrawerOpen] = useState(false);
  const [sshDrawerOpen, setSshDrawerOpen] = useState(false);

  // Right split pane & SSH data
  const [spaces, setSpaces] = useState<BrowserSpaceState[]>([]);
  const [activeSpaceId, setActiveSpaceId] = useState<string | null>(null);
  const [lastExecResult, setLastExecResult] =
    useState<BrowserExecResult | null>(null);
  const [artifact, setArtifact] = useState<ArtifactPreview | null>(null);
  const [pendingApprovals, setPendingApprovals] = useState<ApprovalRequest[]>(
    [],
  );
  const [sshProfiles, setSshProfiles] = useState<SshProfile[]>([]);
  const [activeSshProfileId, setActiveSshProfileId] = useState<string | null>(
    null,
  );

  // Non-disruptive toast state with proper timer cleanup
  const [toast, setToast] = useState<ToastMessage | null>(null);
  const toastTimerRef = useRef<number | null>(null);
  const activeConvIdRef = useRef<string | null>(null);
  activeConvIdRef.current = activeConvId;

  const focusComposer = useCallback(() => {
    requestAnimationFrame(() => composerInputRef.current?.focus());
  }, []);

  const showToast = useCallback(
    (text: string, kind: "info" | "error" = "info") => {
      if (toastTimerRef.current !== null) {
        window.clearTimeout(toastTimerRef.current);
      }
      const id = Date.now();
      setToast({ id, kind, text });
      const duration = kind === "error" ? 4500 : 2200;
      toastTimerRef.current = window.setTimeout(() => {
        setToast((curr) => (curr?.id === id ? null : curr));
        toastTimerRef.current = null;
      }, duration);
    },
    [],
  );

  // Mutually exclusive symmetric toggles for overlays & drawers
  const closeAllOverlays = useCallback(() => {
    setModelPaletteOpen(false);
    setBudgetDrawerOpen(false);
    setSshDrawerOpen(false);
    setSettingsDrawerOpen(false);
  }, []);

  const toggleModelPalette = useCallback(() => {
    setModelPaletteOpen((prev) => {
      const next = !prev;
      if (next) {
        setBudgetDrawerOpen(false);
        setSshDrawerOpen(false);
        setSettingsDrawerOpen(false);
      }
      return next;
    });
  }, []);

  const toggleSidebar = useCallback(() => {
    setSidebarOpen((prev) => {
      const next = !prev;
      if (next && isCompactViewport) {
        setSplitOpen(false);
        setModelPaletteOpen(false);
        setBudgetDrawerOpen(false);
        setSshDrawerOpen(false);
        setSettingsDrawerOpen(false);
      }
      return next;
    });
  }, [isCompactViewport]);

  const toggleBudgetDrawer = useCallback(() => {
    setBudgetDrawerOpen((prev) => {
      const next = !prev;
      if (next) {
        setModelPaletteOpen(false);
        setSshDrawerOpen(false);
        setSettingsDrawerOpen(false);
        if (isCompactViewport) {
          setSidebarOpen(false);
          setSplitOpen(false);
        }
      }
      return next;
    });
  }, [isCompactViewport]);

  const toggleSshDrawer = useCallback(() => {
    setSshDrawerOpen((prev) => {
      const next = !prev;
      if (next) {
        setModelPaletteOpen(false);
        setBudgetDrawerOpen(false);
        setSettingsDrawerOpen(false);
        if (isCompactViewport) {
          setSidebarOpen(false);
          setSplitOpen(false);
        }
      }
      return next;
    });
  }, [isCompactViewport]);

  const toggleSettingsDrawer = useCallback(() => {
    setSettingsDrawerOpen((prev) => {
      const next = !prev;
      if (next) {
        setModelPaletteOpen(false);
        setBudgetDrawerOpen(false);
        setSshDrawerOpen(false);
        if (isCompactViewport) {
          setSidebarOpen(false);
          setSplitOpen(false);
        }
      }
      return next;
    });
  }, [isCompactViewport]);

  // Responsive viewport listener (auto-collapse Sidebar & Split overlays when crossing <1024px)
  useEffect(() => {
    const onResize = () => {
      const compact = window.innerWidth < 1024;
      setIsCompactViewport((prev) => {
        if (!prev && compact) {
          setSidebarOpen(false);
          setSplitOpen(false);
        }
        return compact;
      });
      setSplitWidth((w) => clampSplitWidth(w));
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  // 1:1 Pointer-following draggable split-pane resizer
  const startSplitDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    if (isCompactViewport || !splitOpen) return;
    e.preventDefault();
    setIsDraggingSplit(true);
    const prevCursor = document.body.style.cursor;
    const prevSelect = document.body.style.userSelect;
    document.body.style.cursor = "col-resize";
    document.body.style.userSelect = "none";

    const onMove = (ev: PointerEvent) => {
      const nextWidth = clampSplitWidth(window.innerWidth - ev.clientX);
      setSplitWidth(nextWidth);
    };

    const onUp = (ev: PointerEvent) => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
      document.body.style.cursor = prevCursor;
      document.body.style.userSelect = prevSelect;
      setIsDraggingSplit(false);
      const finalWidth = clampSplitWidth(window.innerWidth - ev.clientX);
      setSplitWidth(finalWidth);
      try {
        localStorage.setItem(SPLIT_WIDTH_KEY, String(finalWidth));
      } catch {
        // ignore storage errors
      }
    };

    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
  };

  const resetSplitWidth = () => {
    const def = getDefaultSplitWidth();
    setSplitWidth(def);
    try {
      localStorage.setItem(SPLIT_WIDTH_KEY, String(def));
    } catch {
      // ignore storage errors
    }
  };

  const refreshConversations = useCallback(
    async (query: string = "") => {
      try {
        const list = await ipc.listConversations(query.trim() || null);
        setConversations(list);
        return list;
      } catch (err) {
        showToast(extractErrorMessage(err), "error");
        return [];
      }
    },
    [showToast],
  );

  const loadConversationTree = useCallback(
    async (conversationId: string) => {
      try {
        const view = await ipc.getConversationTree(conversationId);
        setTreeView(view);
        setActiveConvId(conversationId);
        setSelectedModelId(view.conversation.activeModel);
        setSelectedPresetId(view.conversation.presetId);
        // Auto-discover latest previewable artifact in loaded thread (or clear if none)
        let latestArtifact: ArtifactPreview | null = null;
        for (let i = view.activePath.length - 1; i >= 0; i--) {
          const n = view.activePath[i];
          if (n.role === "assistant") {
            const found = extractLatestPreviewableArtifact(n.content, n.id);
            if (found) {
              latestArtifact = found;
              break;
            }
          }
        }
        setArtifact(latestArtifact);
      } catch (err) {
        showToast(extractErrorMessage(err), "error");
      }
    },
    [showToast],
  );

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
                `Synced ${synced.length} models · Switched to ${synced[0].name}`,
              );
            }
          } else if (!silent) {
            showToast(`Synced ${synced.length} models`);
          }
        }
      } catch (err) {
        if (!silent) {
          showToast(extractErrorMessage(err), "error");
        }
      } finally {
        setIsSyncingModels(false);
      }
    },
    [showToast],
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
        showToast(`Model: ${clean}`);
      }
      focusComposer();
    },
    [focusComposer, showToast, updateModelPrefs],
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
      showToast(`Saved custom model: ${spec.id}`);
    },
    [showToast, updateModelPrefs],
  );

  const handleRemoveCustomModel = useCallback(
    (modelId: string) => {
      updateModelPrefs((prev) => ({
        ...prev,
        customModels: prev.customModels.filter((m) => m.id !== modelId),
        pinnedIds: prev.pinnedIds.filter((id) => id !== modelId),
        recentIds: prev.recentIds.filter((id) => id !== modelId),
      }));
      showToast(`Removed custom model: ${modelId}`);
    },
    [showToast, updateModelPrefs],
  );

  const handleTestConnection = useCallback(
    async (override: {
      gatewayBaseUrl: string;
      apiKey: string;
    }): Promise<GatewayTestResult> => {
      const cfgToTest: GlobalConfig = {
        gatewayBaseUrl: override.gatewayBaseUrl,
        apiKey: override.apiKey,
        globalUserRules: config?.globalUserRules ?? "",
        balanceUsd: config?.balanceUsd ?? 0,
        defaultModel: config?.defaultModel ?? selectedModelIdRef.current,
        maxSelfHealRetries: config?.maxSelfHealRetries ?? 2,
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
    [config],
  );

  const handleNewChat = useCallback(
    async (presetId: string | null = null) => {
      try {
        const preset = presets.find((p) => p.id === presetId) ?? null;
        const presetModelAvailable =
          preset &&
          (!isLiveSynced ||
            models.some((m) => m.id === preset.defaultModel) ||
            customModelsRef.current.some((m) => m.id === preset.defaultModel));
        const model =
          (presetModelAvailable ? preset.defaultModel : null) ??
          selectedModelId ??
          config?.defaultModel ??
          models[0]?.id ??
          "claude-sonnet-4";
        const created = await ipc.createConversation({
          title: preset ? `${preset.title} Session` : "New Chat",
          model,
          presetId,
        });
        await refreshConversations(searchQuery);
        await loadConversationTree(created.id);
        setSelectedPresetId(presetId);
        if (preset?.enabledTools.includes("ego_lite_browser")) {
          setEnableBrowser(true);
        }
        focusComposer();
      } catch (err) {
        showToast(extractErrorMessage(err), "error");
      }
    },
    [
      config?.defaultModel,
      focusComposer,
      isLiveSynced,
      loadConversationTree,
      models,
      presets,
      refreshConversations,
      searchQuery,
      selectedModelId,
      showToast,
    ],
  );

  // Initial bootstrap + silent background model sync when gateway & key exist
  useEffect(() => {
    let mounted = true;
    (async () => {
      try {
        const [cfg, mdls, prsts, convs, spcs, approvals, sshList] =
          await Promise.all([
            ipc.getConfig(),
            ipc.listModels(),
            ipc.listPresets(),
            ipc.listConversations(null),
            ipc.listBrowserSpaces().catch(() => [] as BrowserSpaceState[]),
            ipc.listPendingApprovals().catch(() => [] as ApprovalRequest[]),
            ipc.listSshProfiles().catch(() => [] as SshProfile[]),
          ]);
        if (!mounted) return;
        setConfig(cfg);
        setModels(mdls);
        setPresets(prsts);
        setConversations(convs);
        setSelectedModelId(
          cfg.defaultModel || mdls[0]?.id || "claude-sonnet-4",
        );
        setSpaces(spcs);
        if (spcs[0]) setActiveSpaceId(spcs[0].spaceId);
        setPendingApprovals(approvals);
        setSshProfiles(sshList);
        if (sshList[0]) setActiveSshProfileId(sshList[0].id);

        if (
          cfg.gatewayBaseUrl.trim() &&
          (cfg.apiKey.trim() || isLocalGatewayUrl(cfg.gatewayBaseUrl))
        ) {
          void handleSyncModels(true);
        }

        if (convs.length > 0) {
          const view = await ipc.getConversationTree(convs[0].id);
          if (!mounted) return;
          setTreeView(view);
          setActiveConvId(convs[0].id);
          setSelectedModelId(view.conversation.activeModel);
          setSelectedPresetId(view.conversation.presetId);
          for (let i = view.activePath.length - 1; i >= 0; i--) {
            const n = view.activePath[i];
            if (n.role === "assistant") {
              const found = extractLatestPreviewableArtifact(n.content, n.id);
              if (found) {
                setArtifact(found);
                break;
              }
            }
          }
        } else {
          const first = await ipc.createConversation({
            title: "New Chat",
            model: cfg.defaultModel,
            presetId: null,
          });
          if (!mounted) return;
          setConversations([first]);
          const view = await ipc.getConversationTree(first.id);
          if (!mounted) return;
          setTreeView(view);
          setActiveConvId(first.id);
        }
      } catch (err) {
        if (mounted) showToast(extractErrorMessage(err), "error");
      }
    })();

    return () => {
      mounted = false;
    };
  }, [handleSyncModels, showToast]);

  // Search filter
  useEffect(() => {
    const timer = window.setTimeout(() => {
      void refreshConversations(searchQuery);
    }, 150);
    return () => window.clearTimeout(timer);
  }, [searchQuery, refreshConversations]);

  // Global keyboard shortcuts & unified top-most Escape stack
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const mod = e.metaKey || e.ctrlKey;
      if (mod && e.key.toLowerCase() === "k") {
        e.preventDefault();
        toggleModelPalette();
        return;
      }
      if (mod && e.shiftKey && e.key.toLowerCase() === "o") {
        e.preventDefault();
        void handleNewChat(null);
        return;
      }
      if (mod && (e.key.toLowerCase() === "b" || e.key === "\\")) {
        e.preventDefault();
        toggleSidebar();
        return;
      }
      if (mod && e.key === ",") {
        e.preventDefault();
        toggleSettingsDrawer();
        return;
      }
      if (e.key === "Escape") {
        // Close ONLY the top-most surface (never cancels streaming)
        if (modelPaletteOpen) {
          e.preventDefault();
          setModelPaletteOpen(false);
        } else if (settingsDrawerOpen) {
          e.preventDefault();
          setSettingsDrawerOpen(false);
        } else if (sshDrawerOpen) {
          e.preventDefault();
          setSshDrawerOpen(false);
        } else if (budgetDrawerOpen) {
          e.preventDefault();
          setBudgetDrawerOpen(false);
        } else if (isCompactViewport && splitOpen) {
          e.preventDefault();
          setSplitOpen(false);
        } else if (isCompactViewport && sidebarOpen) {
          e.preventDefault();
          setSidebarOpen(false);
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    budgetDrawerOpen,
    handleNewChat,
    isCompactViewport,
    modelPaletteOpen,
    settingsDrawerOpen,
    sidebarOpen,
    splitOpen,
    sshDrawerOpen,
    toggleModelPalette,
    toggleSettingsDrawer,
    toggleSidebar,
  ]);

  // Real-time event subscriptions
  useEffect(() => {
    const unlisteners: UnlistenFn[] = [];
    let cancelled = false;

    const bind = async () => {
      const subs = await Promise.all([
        ipc.listen("harness:phase", (ev) => {
          setHarnessPhase(ev.phase);
          setPhaseDetail(ev.detail ?? null);

          if (ev.phase === "self_healing" && ev.messageId) {
            const targetId = ev.messageId;
            setTreeView((prev) => {
              if (!prev || prev.conversation.id !== ev.conversationId) {
                return prev;
              }
              const node = prev.nodes[targetId];
              if (!node) return prev;
              const resetNode = {
                ...node,
                content: "",
                reasoning: node.reasoning !== null ? "" : null,
              };
              return {
                ...prev,
                nodes: { ...prev.nodes, [targetId]: resetNode },
                activePath: prev.activePath.map((n) =>
                  n.id === targetId ? resetNode : n,
                ),
              };
            });
          }

          if (
            ev.phase === "completed" ||
            ev.phase === "cancelled" ||
            ev.phase === "failed"
          ) {
            if (!activeRunIdRef.current || activeRunIdRef.current === ev.runId) {
              setActiveRunId(null);
              setStreamingMessageId(null);
            }
          }
        }),

        ipc.listen("harness:reasoning", (ev) => {
          setTreeView((prev) => {
            if (!prev || prev.conversation.id !== ev.conversationId) {
              return prev;
            }
            const target = prev.nodes[ev.messageId];
            if (!target) return prev;
            const updatedNode = {
              ...target,
              reasoning: (target.reasoning ?? "") + ev.delta,
            };
            return {
              ...prev,
              nodes: { ...prev.nodes, [ev.messageId]: updatedNode },
              activePath: prev.activePath.map((n) =>
                n.id === ev.messageId ? updatedNode : n,
              ),
            };
          });
        }),

        ipc.listen("harness:delta", (ev) => {
          setTreeView((prev) => {
            if (!prev || prev.conversation.id !== ev.conversationId) {
              return prev;
            }
            const target = prev.nodes[ev.messageId];
            if (!target) return prev;
            const updatedNode = {
              ...target,
              content: target.content + ev.delta,
            };
            return {
              ...prev,
              nodes: { ...prev.nodes, [ev.messageId]: updatedNode },
              activePath: prev.activePath.map((n) =>
                n.id === ev.messageId ? updatedNode : n,
              ),
            };
          });
        }),

        ipc.listen("harness:done", (ev) => {
          setActiveRunId(null);
          setStreamingMessageId(null);
          setHarnessPhase("completed");
          setPhaseDetail(null);

          if (typeof ev.balanceUsd === "number") {
            const nextBal = ev.balanceUsd;
            setConfig((c) => (c ? { ...c, balanceUsd: nextBal } : c));
          }
          if (ev.budget || ev.usage || ev.reasoningDurationMs != null) {
            setTreeView((prev) => {
              if (!prev || prev.conversation.id !== ev.conversationId) {
                return prev;
              }
              const target = prev.nodes[ev.messageId];
              const updatedNode = target
                ? {
                    ...target,
                    tokenUsage: ev.usage ?? target.tokenUsage,
                    reasoningDurationMs:
                      ev.reasoningDurationMs ?? target.reasoningDurationMs,
                  }
                : undefined;
              return {
                ...prev,
                budget: ev.budget ?? prev.budget,
                nodes: updatedNode
                  ? { ...prev.nodes, [ev.messageId]: updatedNode }
                  : prev.nodes,
                activePath: updatedNode
                  ? prev.activePath.map((n) =>
                      n.id === ev.messageId ? updatedNode : n,
                    )
                  : prev.activePath,
              };
            });
          }
          if (activeConvIdRef.current === ev.conversationId) {
            void ipc.getConversationTree(ev.conversationId).then((view) => {
              setTreeView(view);
              // Auto-capture latest previewable artifact and present it live in Live Studio
              const finished = view.nodes[ev.messageId];
              if (finished) {
                const found = extractLatestPreviewableArtifact(
                  finished.content,
                  finished.id,
                );
                if (found) {
                  setArtifact(found);
                  setSplitTab("preview");
                  setSplitOpen(true);
                }
              }
            });
          }
          void ipc.listConversations(null).then(setConversations);
        }),

        ipc.listen("harness:error", (ev) => {
          const errText = ev.message || ev.error || "Request failed";
          const isTerminal =
            typeof ev.terminal === "boolean"
              ? ev.terminal
              : !(typeof ev.retryAttempt === "number" && ev.retryAttempt > 0);
          showToast(
            !isTerminal && ev.retryAttempt
              ? `Retrying (attempt ${ev.retryAttempt}): ${errText}`
              : errText,
            "error",
          );
          if (isTerminal) {
            setActiveRunId(null);
            setStreamingMessageId(null);
            setHarnessPhase("failed");
            setPhaseDetail(errText);
          }
        }),

        ipc.listen("hitl:approval_required", (req) => {
          setPendingApprovals((prev) => {
            if (prev.some((p) => p.requestId === req.requestId)) return prev;
            return [...prev, req];
          });
          setHarnessPhase("awaiting_approval");
          setPhaseDetail(req.summary);
        }),

        ipc.listen("hitl:approval_resolved", (ev) => {
          setPendingApprovals((prev) =>
            prev.filter((p) => p.requestId !== ev.requestId),
          );
        }),

        ipc.listen("browser:space_updated", (sp) => {
          setSpaces((prev) => {
            const idx = prev.findIndex((x) => x.spaceId === sp.spaceId);
            if (idx === -1) return [...prev, sp];
            const copy = [...prev];
            copy[idx] = sp;
            return copy;
          });
        }),

        ipc.listen("ssh:status_updated", (prof) => {
          setSshProfiles((prev) => {
            const idx = prev.findIndex((p) => p.id === prof.id);
            if (idx === -1) return [...prev, prof];
            const copy = [...prev];
            copy[idx] = prof;
            return copy;
          });
        }),
      ]);

      if (cancelled) {
        subs.forEach((u) => u());
      } else {
        unlisteners.push(...subs);
      }
    };

    void bind();

    return () => {
      cancelled = true;
      unlisteners.forEach((u) => u());
    };
  }, [showToast]);

  // Derived objects
  const catalogModels = useMemo<ModelSpec[]>(
    () =>
      sortModelsForPicker(
        mergeModelCatalog(models, modelPrefs.customModels),
        modelPrefs.pinnedIds,
        modelPrefs.recentIds,
      ),
    [models, modelPrefs.customModels, modelPrefs.pinnedIds, modelPrefs.recentIds],
  );

  const activeModel = useMemo<ModelSpec | null>(() => {
    const found = catalogModels.find((m) => m.id === selectedModelId);
    if (found) return found;
    if (selectedModelId.trim()) {
      const spec = synthesizeModelSpec(selectedModelId);
      return {
        ...spec,
        tags: spec.tags.includes("Custom") ? spec.tags : [...spec.tags, "Custom"],
      };
    }
    return catalogModels[0] ?? null;
  }, [catalogModels, selectedModelId]);

  const activePreset = useMemo(
    () => presets.find((p) => p.id === selectedPresetId) ?? null,
    [presets, selectedPresetId],
  );
  const activeSshProfile = useMemo(
    () =>
      sshProfiles.find((p) => p.id === activeSshProfileId) ??
      sshProfiles[0] ??
      null,
    [sshProfiles, activeSshProfileId],
  );
  const isStreaming = activeRunId !== null;
  const anyDrawerOpen =
    sshDrawerOpen || budgetDrawerOpen || settingsDrawerOpen;

  const gatewayConnected = useMemo(() => {
    if (!config) return false;
    return (
      Boolean(config.apiKey.trim()) ||
      isLocalGatewayUrl(config.gatewayBaseUrl)
    );
  }, [config]);

  const gatewayHostLabel = useMemo(() => {
    if (!config?.gatewayBaseUrl) return "";
    try {
      return new URL(config.gatewayBaseUrl).host;
    } catch {
      return config.gatewayBaseUrl;
    }
  }, [config?.gatewayBaseUrl]);

  const conversationArtifacts = useMemo(() => {
    const out: ArtifactPreview[] = [];
    for (const node of treeView?.activePath ?? []) {
      if (node.role === "assistant") {
        out.push(...extractPreviewableArtifacts(node.content, node.id));
      }
    }
    return out;
  }, [treeView?.activePath]);

  // Handlers
  const handleAllocateSpace = useCallback(async () => {
    try {
      const created = await ipc.allocateBrowserSpace(activeConvId);
      setSpaces((prev) =>
        prev.some((s) => s.spaceId === created.spaceId)
          ? prev
          : [...prev, created],
      );
      setActiveSpaceId(created.spaceId);
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
    }
  }, [activeConvId, showToast]);

  const handleToggleSplit = useCallback(
    (requestedTab?: "browser" | "preview") => {
      const openSplit = (tabToOpen: "browser" | "preview") => {
        setSplitTab(tabToOpen);
        setSplitOpen(true);
        if (isCompactViewport) {
          setSidebarOpen(false);
          closeAllOverlays();
        }
        if (tabToOpen === "browser" && spaces.length === 0) {
          void handleAllocateSpace();
        }
      };

      if (!requestedTab) {
        if (splitOpen) {
          setSplitOpen(false);
        } else {
          openSplit(splitTab);
        }
        return;
      }
      if (splitOpen && splitTab === requestedTab) {
        setSplitOpen(false);
      } else {
        openSplit(requestedTab);
      }
    },
    [
      closeAllOverlays,
      handleAllocateSpace,
      isCompactViewport,
      spaces.length,
      splitOpen,
      splitTab,
    ],
  );

  const handleSelectPreset = async (preset: ScenarioPreset) => {
    setSelectedPresetId(preset.id);
    const presetModelAvailable =
      !isLiveSynced ||
      catalogModels.some((m) => m.id === preset.defaultModel);
    if (presetModelAvailable) {
      setSelectedModelId(preset.defaultModel);
      if (activeConvId) {
        void ipc.updateConversationModel(activeConvId, preset.defaultModel);
      }
    }
    if (preset.enabledTools.includes("ego_lite_browser")) {
      setEnableBrowser(true);
      setSplitOpen(true);
      setSplitTab("browser");
      if (spaces.length === 0) void handleAllocateSpace();
    }
    if (activeConvId) {
      try {
        await ipc.updateConversationPreset({
          conversationId: activeConvId,
          presetId: preset.id,
        });
        const view = await ipc.getConversationTree(activeConvId);
        setTreeView(view);
      } catch (err) {
        showToast(extractErrorMessage(err), "error");
      }
    }
    showToast(`Preset active: ${preset.title}`);
    focusComposer();
  };

  const handleClearPreset = async () => {
    setSelectedPresetId(null);
    if (activeConvId) {
      try {
        await ipc.updateConversationPreset({
          conversationId: activeConvId,
          presetId: null,
        });
        const view = await ipc.getConversationTree(activeConvId);
        setTreeView(view);
        showToast("Preset cleared");
      } catch (err) {
        showToast(extractErrorMessage(err), "error");
      }
    }
    focusComposer();
  };

  const handleCompactHistory = async () => {
    if (!activeConvId) return;
    try {
      const view = await ipc.compactConversation(activeConvId);
      setTreeView(view);
      showToast("History compacted into rolling summary");
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
    }
  };

  const handleDeleteConversation = async (id: string) => {
    try {
      await ipc.deleteConversation(id);
      const remaining = await refreshConversations(searchQuery);
      if (activeConvId === id) {
        if (remaining.length > 0) {
          await loadConversationTree(remaining[0].id);
        } else {
          await handleNewChat(null);
        }
      }
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
    }
  };

  const handleRenameConversation = async (id: string, title: string) => {
    try {
      const updated = await ipc.renameConversation(id, title);
      if (updated) {
        await refreshConversations(searchQuery);
        if (activeConvId === id) {
          setTreeView((prev) =>
            prev
              ? { ...prev, conversation: { ...prev.conversation, title: updated.title } }
              : prev,
          );
        }
        showToast("Thread renamed");
      }
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
    }
  };

  const handleExportConversation = async (id: string) => {
    try {
      const view = await ipc.getConversationTree(id);
      const mdLines = [
        `# ${view.conversation.title}`,
        ``,
        `> Model: ${view.conversation.activeModel} · Exported ${new Date().toISOString()}`,
        ``,
      ];
      for (const msg of view.activePath) {
        mdLines.push(
          `## ${msg.role === "user" ? "User" : msg.model ?? "Assistant"}`,
          ``,
          msg.content,
          ``,
        );
      }
      const blob = new Blob([mdLines.join("\n")], {
        type: "text/markdown;charset=utf-8",
      });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      const safe = view.conversation.title
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, "-")
        .replace(/^-|-$/g, "");
      a.href = url;
      a.download = `${safe || "prism-chat"}.md`;
      a.click();
      window.setTimeout(() => URL.revokeObjectURL(url), 1000);
      showToast("Exported thread as Markdown");
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
    }
  };

  const handleAskFixError = (errorSummary: string) => {
    setPrompt(
      `The Live Studio artifact threw this runtime error:\n\`\`\`\n${errorSummary}\n\`\`\`\nPlease fix it and return the updated complete artifact.`,
    );
    focusComposer();
  };

  const handleSend = async (overrideText?: string) => {
    const content = (overrideText ?? prompt).trim();
    if (!content && attachments.length === 0) return;

    try {
      let convId = activeConvId;
      if (!convId) {
        const created = await ipc.createConversation({
          title: content.slice(0, 44) || "New Chat",
          model: selectedModelId,
          presetId: selectedPresetId,
        });
        convId = created.id;
        setActiveConvId(convId);
      }

      const activePath = treeView?.activePath ?? [];
      const parentId =
        activePath.length > 0 ? activePath[activePath.length - 1].id : null;

      setPrompt("");
      const sentAttachments = [...attachments];
      setAttachments([]);
      setHarnessPhase("compiling_prompt");
      setScrollSignal((n) => n + 1);

      const started = await ipc.sendMessage({
        conversationId: convId,
        parentId,
        content,
        model: selectedModelId,
        presetId: selectedPresetId,
        attachments: sentAttachments,
        enableThinking,
        enableBrowser,
      });

      setActiveRunId(started.runId);
      setStreamingMessageId(started.assistantMessageId);

      const view = await ipc.getConversationTree(convId);
      setTreeView(view);
      await refreshConversations(searchQuery);
    } catch (err) {
      setActiveRunId(null);
      setStreamingMessageId(null);
      setHarnessPhase("failed");
      showToast(extractErrorMessage(err), "error");
    }
  };

  const handleRetryWithModel = async (
    assistantMessageId: string,
    modelId: string,
  ) => {
    if (!activeConvId) return;
    try {
      setSelectedModelId(modelId);
      setHarnessPhase("compiling_prompt");
      setScrollSignal((n) => n + 1);
      const started = await ipc.retryMessageWithModel({
        conversationId: activeConvId,
        targetAssistantId: assistantMessageId,
        model: modelId,
        enableThinking,
        enableBrowser,
      });
      setActiveRunId(started.runId);
      setStreamingMessageId(started.assistantMessageId);
      const view = await ipc.getConversationTree(activeConvId);
      setTreeView(view);
    } catch (err) {
      setActiveRunId(null);
      setStreamingMessageId(null);
      showToast(extractErrorMessage(err), "error");
    }
  };

  const handleCancel = async () => {
    if (!activeRunId) return;
    try {
      await ipc.cancelRun(activeRunId);
      setActiveRunId(null);
      setStreamingMessageId(null);
      setHarnessPhase("cancelled");
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
    }
  };

  const handleSwitchBranch = async (parentId: string, childId: string) => {
    if (!activeConvId) return;
    try {
      const view = await ipc.switchBranch({
        conversationId: activeConvId,
        parentId,
        childId,
      });
      setTreeView(view);
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
    }
  };

  const handleForkFromMessage = async (messageId: string) => {
    if (!activeConvId) return;
    try {
      const forked = await ipc.forkConversation({
        conversationId: activeConvId,
        fromMessageId: messageId,
      });
      await refreshConversations(searchQuery);
      await loadConversationTree(forked.id);
      showToast(`Forked to "${forked.title}"`);
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
    }
  };

  const handleToggleMute = async (messageId: string, muted: boolean) => {
    if (!activeConvId) return;
    try {
      const budget = await ipc.setMessageMuted({
        conversationId: activeConvId,
        messageId,
        muted,
      });
      setTreeView((prev) => {
        if (!prev) return prev;
        const target = prev.nodes[messageId];
        if (!target) return prev;
        const updated = { ...target, mutedFromContext: muted };
        return {
          ...prev,
          budget,
          nodes: { ...prev.nodes, [messageId]: updated },
          activePath: prev.activePath.map((n) =>
            n.id === messageId ? updated : n,
          ),
        };
      });
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
    }
  };

  const handleEnhancePrompt = async () => {
    if (!prompt.trim() || isEnhancing) return;
    setIsEnhancing(true);
    try {
      const res = await ipc.enhancePrompt({
        rawPrompt: prompt,
        presetId: selectedPresetId,
        modelId: selectedModelId,
      });
      setPrompt(res.enhancedPrompt);
      showToast(
        res.usedGateway ? "Prompt polished via gateway" : "Prompt structured",
      );
      focusComposer();
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
    } finally {
      setIsEnhancing(false);
    }
  };

  const handleSaveConfig = async (next: GlobalConfig): Promise<boolean> => {
    try {
      const saved = await ipc.saveConfig(next);
      setConfig(saved);
      if (activeConvId) {
        const budget = await ipc.getTokenBudget(activeConvId);
        setTreeView((prev) => (prev ? { ...prev, budget } : prev));
      }
      showToast("Settings saved");
      if (
        saved.gatewayBaseUrl.trim() &&
        (saved.apiKey.trim() || isLocalGatewayUrl(saved.gatewayBaseUrl))
      ) {
        void handleSyncModels(false);
      }
      return true;
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
      return false;
    }
  };

  const handlePreviewArtifact = (nextArtifact: ArtifactPreview) => {
    setArtifact(nextArtifact);
    setSplitTab("preview");
    setSplitOpen(true);
  };

  const handleReleaseSpace = async (spaceId: string) => {
    try {
      await ipc.releaseBrowserSpace(spaceId);
      setSpaces((prev) => {
        const next = prev.filter((s) => s.spaceId !== spaceId);
        if (activeSpaceId === spaceId) {
          setActiveSpaceId(next[0]?.spaceId ?? null);
        }
        return next;
      });
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
    }
  };

  const handleRunBrowserActions = async (
    spaceId: string,
    actions: BrowserAction[],
    taskDoneCleanup: boolean,
  ): Promise<BrowserExecResult | null> => {
    try {
      const res = await ipc.executeBrowserScript({
        conversationId: activeConvId,
        spaceId,
        actions,
        taskDoneCleanup,
      });
      setLastExecResult(res);
      const updated = await ipc.listBrowserSpaces();
      setSpaces(updated);
      return res;
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
      return null;
    }
  };

  // SSH Handlers
  const handleSaveSshProfile = async (profile: SshProfile) => {
    try {
      const saved = await ipc.saveSshProfile(profile);
      setSshProfiles((prev) => {
        const idx = prev.findIndex((p) => p.id === saved.id);
        if (idx === -1) return [...prev, saved];
        const copy = [...prev];
        copy[idx] = saved;
        return copy;
      });
      setActiveSshProfileId(saved.id);
      showToast(`Saved host "${saved.label}"`);
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
    }
  };

  const handleDeleteSshProfile = async (profileId: string) => {
    try {
      await ipc.deleteSshProfile(profileId);
      setSshProfiles((prev) => {
        const next = prev.filter((p) => p.id !== profileId);
        if (activeSshProfileId === profileId) {
          setActiveSshProfileId(next[0]?.id ?? null);
        }
        return next;
      });
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
    }
  };

  const handleConnectSshProfile = async (
    profileId: string,
    readOnlyMode: boolean,
  ) => {
    try {
      const updated = await ipc.connectSshProfile({ profileId, readOnlyMode });
      setSshProfiles((prev) =>
        prev.map((p) => (p.id === updated.id ? updated : p)),
      );
      showToast(`SSH ${updated.label}: ${updated.status}`);
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
    }
  };

  const handleDisconnectSshProfile = async (profileId: string) => {
    try {
      const updated = await ipc.disconnectSshProfile(profileId);
      setSshProfiles((prev) =>
        prev.map((p) => (p.id === updated.id ? updated : p)),
      );
      showToast(`Disconnected ${updated.label}`);
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
    }
  };

  const handleExecuteSshCommand = async (
    profileId: string,
    command: string,
  ): Promise<SshExecResult | null> => {
    try {
      const res = await ipc.executeSshCommand({
        conversationId: activeConvId,
        profileId,
        command,
      });
      if (activeConvId) {
        const budget = await ipc.getTokenBudget(activeConvId);
        setTreeView((prev) => (prev ? { ...prev, budget } : prev));
      }
      return res;
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
      return null;
    }
  };

  const handleFetchOffloadedRef = async (
    refId: string,
  ): Promise<OffloadedRef | null> => {
    try {
      return await ipc.fetchOffloadedRef(refId);
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
      return null;
    }
  };

  const handleResolveApproval = async (
    requestId: string,
    approved: boolean,
  ) => {
    try {
      await ipc.resolveApproval({ requestId, approved, note: null });
      setPendingApprovals((prev) =>
        prev.filter((p) => p.requestId !== requestId),
      );
      setHarnessPhase("idle");
      setPhaseDetail(null);
      showToast(
        approved ? "Approved — continuing" : "Action rejected",
        approved ? "info" : "error",
      );
    } catch (err) {
      showToast(extractErrorMessage(err), "error");
    }
  };

  return (
    <div className="h-dvh w-screen flex flex-col bg-canvas text-ink-primary overflow-hidden">
      {/* 52px Frosted-Glass Top Navbar */}
      <TopNav
        sidebarOpen={sidebarOpen}
        onToggleSidebar={toggleSidebar}
        activeModel={activeModel}
        modelPaletteOpen={modelPaletteOpen}
        onToggleModelPalette={toggleModelPalette}
        budget={treeView?.budget ?? null}
        budgetOpen={budgetDrawerOpen}
        onToggleBudgetDrawer={toggleBudgetDrawer}
        activeSshProfile={activeSshProfile}
        sshOpen={sshDrawerOpen}
        onToggleSshDrawer={toggleSshDrawer}
        splitOpen={splitOpen}
        splitTab={splitTab}
        hasReadyArtifact={artifact !== null}
        onToggleSplit={handleToggleSplit}
        config={config}
        gatewayConnected={gatewayConnected}
        settingsOpen={settingsDrawerOpen}
        onToggleSettings={toggleSettingsDrawer}
        resolvedTheme={resolvedTheme}
        onToggleQuickTheme={toggleQuickTheme}
        pendingApprovalCount={pendingApprovals.length}
      />

      {/* Main Dual-Pane Responsive Workspace */}
      <div className="flex-1 min-h-0 flex overflow-hidden relative">
        {/* Left Collapsible Sidebar (inline >=1024px, slide-over <1024px) */}
        <Sidebar
          open={sidebarOpen}
          isOverlay={isCompactViewport}
          onCloseOverlay={() => setSidebarOpen(false)}
          conversations={conversations}
          activeConversationId={activeConvId}
          searchQuery={searchQuery}
          onSearchChange={setSearchQuery}
          onSelectConversation={(id) => void loadConversationTree(id)}
          onNewChat={(presetId) => void handleNewChat(presetId)}
          onDeleteConversation={(id) => void handleDeleteConversation(id)}
          onRenameConversation={(id, title) =>
            void handleRenameConversation(id, title)
          }
          onExportConversation={(id) => void handleExportConversation(id)}
          presets={presets}
          activePresetId={selectedPresetId}
          onSelectPreset={(preset) => void handleSelectPreset(preset)}
          onClearPreset={() => void handleClearPreset()}
        />

        {/* Center Chat Canvas */}
        <main className="flex-1 min-w-0 h-full flex flex-col bg-canvas workspace-ambient relative">
          <ChatStream
            conversationId={activeConvId}
            activePath={treeView?.activePath ?? []}
            nodes={treeView?.nodes ?? {}}
            models={catalogModels}
            activePreset={activePreset}
            streamingMessageId={streamingMessageId}
            harnessPhase={harnessPhase}
            hasApiKey={gatewayConnected}
            gatewayLabel={gatewayHostLabel}
            scrollSignal={scrollSignal}
            onOpenSettings={() => {
              closeAllOverlays();
              setSettingsDrawerOpen(true);
            }}
            onSwitchBranch={(parentId, childId) =>
              void handleSwitchBranch(parentId, childId)
            }
            onRetryWithModel={(assistantId, modelId) =>
              void handleRetryWithModel(assistantId, modelId)
            }
            onForkFromMessage={(msgId) => void handleForkFromMessage(msgId)}
            onToggleMute={(msgId, muted) => void handleToggleMute(msgId, muted)}
            onPreviewArtifact={handlePreviewArtifact}
            onQuickPrompt={(text) => {
              if (!gatewayConnected) {
                setPrompt(text);
                closeAllOverlays();
                setSettingsDrawerOpen(true);
                showToast("Connect your Gateway URL & API Key to run live");
                return;
              }
              void handleSend(text);
              focusComposer();
            }}
          />

          <Composer
            value={prompt}
            onChange={setPrompt}
            inputRef={composerInputRef}
            activeModel={activeModel}
            attachments={attachments}
            onAddAttachments={(files) =>
              setAttachments((prev) => [...prev, ...files])
            }
            onRemoveAttachment={(id) =>
              setAttachments((prev) => prev.filter((a) => a.id !== id))
            }
            enableThinking={enableThinking}
            onToggleThinking={() => setEnableThinking((v) => !v)}
            enableBrowser={enableBrowser}
            onToggleBrowser={() => setEnableBrowser((v) => !v)}
            activePreset={activePreset}
            presets={presets}
            spaces={spaces}
            onSelectPreset={(preset) => void handleSelectPreset(preset)}
            onClearPreset={() => void handleClearPreset()}
            onSelectSpace={(spaceId) => {
              setActiveSpaceId(spaceId);
              setSplitTab("browser");
              setSplitOpen(true);
            }}
            isStreaming={isStreaming}
            isEnhancing={isEnhancing}
            harnessPhase={harnessPhase}
            phaseDetail={phaseDetail}
            onEnhancePrompt={() => void handleEnhancePrompt()}
            onSend={() => void handleSend()}
            onCancel={() => void handleCancel()}
          />
        </main>

        {/* 1:1 Pointer-Following Draggable Split Resizer (Desktop >=1024px) */}
        {!isCompactViewport && splitOpen && (
          <div
            role="separator"
            aria-orientation="vertical"
            aria-label="Resize split workspace"
            title="Drag to resize · Double-click to reset"
            onPointerDown={startSplitDrag}
            onDoubleClick={resetSplitWidth}
            className="group relative w-[6px] -mx-[3px] z-20 cursor-col-resize flex items-center justify-center shrink-0 select-none"
          >
            <span
              className={cn(
                "h-full w-px transition-colors duration-[150ms]",
                isDraggingSplit
                  ? "bg-accent-warm w-[2px]"
                  : "bg-transparent group-hover:bg-accent-warm/70",
              )}
            />
          </div>
        )}

        {/* Right Split Workspace: ego lite & Offline Live Preview */}
        <SplitWorkspace
          open={splitOpen}
          isOverlay={isCompactViewport}
          widthPx={splitWidth}
          isDragging={isDraggingSplit}
          resolvedTheme={resolvedTheme}
          tab={splitTab}
          onTabChange={(next) => {
            setSplitTab(next);
            if (next === "browser" && spaces.length === 0) {
              void handleAllocateSpace();
            }
          }}
          onClose={() => setSplitOpen(false)}
          spaces={spaces}
          activeSpaceId={activeSpaceId}
          onSelectSpace={setActiveSpaceId}
          onAllocateSpace={handleAllocateSpace}
          onReleaseSpace={handleReleaseSpace}
          onRunBrowserActions={handleRunBrowserActions}
          lastExecResult={lastExecResult}
          artifact={artifact}
          artifacts={conversationArtifacts}
          onSelectArtifact={setArtifact}
          onAskFixError={handleAskFixError}
          pendingApprovals={anyDrawerOpen ? [] : pendingApprovals}
          onResolveApproval={(reqId, approved) =>
            void handleResolveApproval(reqId, approved)
          }
        />
      </div>

      {/* Floating Approval Banner (z-[60]) when right split pane is collapsed OR any z-50 drawer is open */}
      {(!splitOpen || anyDrawerOpen) && (
        <HitlApprovalBanner
          floating
          approvals={pendingApprovals}
          onResolve={(reqId, approved) =>
            void handleResolveApproval(reqId, approved)
          }
        />
      )}

      {/* Cmd/Ctrl + K Model Command Palette */}
      <ModelCommandPalette
        open={modelPaletteOpen}
        onClose={() => setModelPaletteOpen(false)}
        models={catalogModels}
        activeModelId={selectedModelId}
        pinnedModelIds={modelPrefs.pinnedIds}
        customModelIds={modelPrefs.customModels.map((m) => m.id)}
        gatewayBaseUrl={config?.gatewayBaseUrl}
        isLiveSynced={isLiveSynced}
        onSelectModel={(modelId) => handleSelectModel(modelId)}
        onTogglePinModel={handleTogglePinModel}
        onAddCustomModel={handleAddCustomModel}
        onRemoveCustomModel={handleRemoveCustomModel}
        onSyncModels={() => handleSyncModels(false)}
        isSyncingModels={isSyncingModels}
      />

      {/* Context & Token Budget Drawer */}
      <TokenBudgetDrawer
        open={budgetDrawerOpen}
        onClose={() => setBudgetDrawerOpen(false)}
        budget={treeView?.budget ?? null}
        rollingSummary={treeView?.conversation.rollingSummary ?? null}
        activePath={treeView?.activePath ?? []}
        onToggleMute={(msgId, muted) => void handleToggleMute(msgId, muted)}
        onCompactHistory={handleCompactHistory}
      />

      {/* Remote SSH Terminal Drawer */}
      <SshDrawer
        open={sshDrawerOpen}
        onClose={() => setSshDrawerOpen(false)}
        profiles={sshProfiles}
        activeProfileId={activeSshProfileId}
        onSelectProfile={setActiveSshProfileId}
        onSaveProfile={handleSaveSshProfile}
        onDeleteProfile={handleDeleteSshProfile}
        onConnectProfile={handleConnectSshProfile}
        onDisconnectProfile={handleDisconnectSshProfile}
        onExecuteCommand={handleExecuteSshCommand}
        onFetchOffloadedRef={handleFetchOffloadedRef}
      />

      {/* Settings Drawer (Appearance, Gateway & Custom Instructions) */}
      <SettingsDrawer
        open={settingsDrawerOpen}
        onClose={() => setSettingsDrawerOpen(false)}
        config={config}
        models={catalogModels}
        theme={theme}
        onThemeChange={setTheme}
        onSaveConfig={handleSaveConfig}
        onSyncModels={() => handleSyncModels(false)}
        onTestConnection={handleTestConnection}
        isSyncingModels={isSyncingModels}
      />

      {/* Non-Disruptive Top-Right Toast Pill */}
      {toast && (
        <div className="pointer-events-none fixed top-[60px] right-4 z-[75] max-w-[calc(100vw-32px)]">
          <div
            key={toast.id}
            className={cn(
              "pointer-events-auto flex items-center gap-2 rounded-xl bg-surface border px-3.5 py-2 text-[12.5px] shadow-popover animate-surface-enter",
              toast.kind === "error"
                ? "border-accent-rose/40 animate-gentle-shake"
                : "border-hairline",
            )}
          >
            {toast.kind === "error" ? (
              <AlertCircle className="h-3.5 w-3.5 text-accent-rose shrink-0" />
            ) : (
              <CheckCircle2 className="h-3.5 w-3.5 text-accent-emerald shrink-0" />
            )}
            <span className="text-ink-primary truncate max-w-[340px]">
              {toast.text}
            </span>
            <button
              type="button"
              onClick={() => setToast(null)}
              className="text-ink-muted hover:text-ink-primary ml-1"
              aria-label="Dismiss notification"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
export default App;
