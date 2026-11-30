import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type {
  ApprovalRequest,
  Attachment,
  BrowserExecResult,
  BrowserSpaceState,
  Conversation,
  ConversationTreeView,
  GlobalConfig,
  HarnessPhase,
  ScenarioPreset,
  SshHostSummary,
} from "@/core/bindings";
import type { ArtifactPreview } from "@/core/artifacts";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { ipc, isLocalGatewayUrl } from "@/core/transport";
import {
  extractLatestPreviewableArtifact,
  extractPreviewableArtifacts,
} from "@/core/markdown";
import { useTheme } from "@/core/theme";
import { cn, extractErrorMessage } from "@/ui/utils";
import { ErrorToast, type ToastMessage } from "@/app/ErrorToast";
import { useGlobalShortcuts } from "@/app/useGlobalShortcuts";
import { useHarnessEvents } from "@/app/useHarnessEvents";
import { useModelCatalog } from "@/app/useModelCatalog";
import { useWorkspaceActions } from "@/app/useWorkspaceActions";
import { TopNav } from "@/app/TopNav";
import { Sidebar } from "@/features/sidebar/Sidebar";
import { ModelCommandPalette } from "@/features/models/ModelCommandPalette";
import { ChatStream } from "@/features/chat/ChatStream";
import { Composer } from "@/features/chat/Composer";
import { TokenBudgetDrawer } from "@/features/context/TokenBudgetDrawer";
import { SettingsDrawer } from "@/features/settings/SettingsDrawer";
import { SshDrawer } from "@/features/ssh/SshDrawer";
import { MemoryPalaceDrawer } from "@/features/memory/MemoryPalaceDrawer";
import { DiagnosticsDrawer } from "@/features/diagnostics/DiagnosticsDrawer";
import { useDiagnosticsStore } from "@/features/diagnostics/store";
import {
  HitlApprovalBanner,
  SplitWorkspace,
} from "@/app/SplitWorkspace";

const SPLIT_WIDTH_KEY = "noexp-split-width";
const LEGACY_SPLIT_WIDTH_KEY = "prism-split-width";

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
    let raw = localStorage.getItem(SPLIT_WIDTH_KEY);
    if (!raw) {
      const legacy = localStorage.getItem(LEGACY_SPLIT_WIDTH_KEY);
      if (legacy) {
        localStorage.setItem(SPLIT_WIDTH_KEY, legacy);
        raw = legacy;
      }
    }
    if (raw) {
      const parsed = Number(raw);
      if (Number.isFinite(parsed) && parsed >= 300) {
        return clampSplitWidth(parsed);
      }
    }
  } catch (err) {
    console.warn("[noexp/layout] failed to read stored split width:", err);
  }
  return getDefaultSplitWidth();
}

export function App() {
  const { t } = useI18n();
  const { theme, resolvedTheme, setTheme, toggleQuickTheme } = useTheme();
  const diagnosticsOpen = useDiagnosticsStore((s) => s.open);
  const openDiagnosticsForRun = useDiagnosticsStore((s) => s.openForRun);
  const closeDiagnostics = useDiagnosticsStore((s) => s.close);

  // Responsive viewport breakpoint (<1024px uses overlay sheets for Sidebar & SplitWorkspace)
  const [isCompactViewport, setIsCompactViewport] = useState<boolean>(() =>
    typeof window !== "undefined" ? window.innerWidth < 1024 : false,
  );

  // Core domain state
  const [config, setConfig] = useState<GlobalConfig | null>(null);
  const [presets, setPresets] = useState<ScenarioPreset[]>([]);
  const [conversations, setConversations] = useState<Conversation[]>([]);
  const [searchQuery, setSearchQuery] = useState("");
  const searchQueryRef = useRef(searchQuery);
  searchQueryRef.current = searchQuery;
  const [activeConvId, setActiveConvId] = useState<string | null>(null);
  const [treeView, setTreeView] = useState<ConversationTreeView | null>(null);
  const [selectedPresetId, setSelectedPresetId] = useState<string | null>(null);

  // Composer state
  const [prompt, setPrompt] = useState("");
  const [attachments, setAttachments] = useState<Attachment[]>([]);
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
  const [memoryDrawerOpen, setMemoryDrawerOpen] = useState(false);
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
  const [sshProfiles, setSshProfiles] = useState<SshHostSummary[]>([]);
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
    (
      text: string,
      kind: "info" | "error" = "info",
      meta?: { err?: unknown; runId?: string | null },
    ) => {
      if (toastTimerRef.current !== null) {
        window.clearTimeout(toastTimerRef.current);
      }
      const id = Date.now();
      const errorView =
        kind === "error"
          ? describeAppError(meta?.err ?? text, t, meta?.runId)
          : undefined;
      setToast({ id, kind, text, errorView });
      const duration = kind === "error" ? 6500 : 2200;
      toastTimerRef.current = window.setTimeout(() => {
        setToast((curr) => (curr?.id === id ? null : curr));
        toastTimerRef.current = null;
      }, duration);
    },
    [t],
  );

  // Mutually exclusive symmetric toggles for overlays & drawers
  const closeAllOverlays = useCallback(() => {
    setModelPaletteOpen(false);
    setBudgetDrawerOpen(false);
    setMemoryDrawerOpen(false);
    setSshDrawerOpen(false);
    setSettingsDrawerOpen(false);
    closeDiagnostics();
  }, [closeDiagnostics]);

  const toggleDiagnosticsDrawer = useCallback(() => {
    if (diagnosticsOpen) {
      closeDiagnostics();
      return;
    }
    setModelPaletteOpen(false);
    setBudgetDrawerOpen(false);
    setMemoryDrawerOpen(false);
    setSshDrawerOpen(false);
    setSettingsDrawerOpen(false);
    if (isCompactViewport) {
      setSidebarOpen(false);
      setSplitOpen(false);
    }
    void openDiagnosticsForRun(activeRunIdRef.current);
  }, [closeDiagnostics, diagnosticsOpen, isCompactViewport, openDiagnosticsForRun]);

  const toggleMemoryDrawer = useCallback(() => {
    setMemoryDrawerOpen((prev) => {
      const next = !prev;
      if (next) {
        setModelPaletteOpen(false);
        setBudgetDrawerOpen(false);
        setSshDrawerOpen(false);
        setSettingsDrawerOpen(false);
        closeDiagnostics();
        if (isCompactViewport) {
          setSidebarOpen(false);
          setSplitOpen(false);
        }
      }
      return next;
    });
  }, [closeDiagnostics, isCompactViewport]);

  const toggleModelPalette = useCallback(() => {
    setModelPaletteOpen((prev) => {
      const next = !prev;
      if (next) {
        setBudgetDrawerOpen(false);
        setMemoryDrawerOpen(false);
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
        setMemoryDrawerOpen(false);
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
        setMemoryDrawerOpen(false);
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
        setMemoryDrawerOpen(false);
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
        setMemoryDrawerOpen(false);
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
      } catch (err) {
        console.warn("[noexp/layout] failed to persist split width:", err);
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
    } catch (err) {
      console.warn("[noexp/layout] failed to reset split width:", err);
    }
  };

  const {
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
  } = useModelCatalog({
    config,
    setConfig,
    activeConvIdRef,
    setConversations,
    setTreeView,
    focusComposer,
    showToast,
  });

  // Reasoning models auto-enable deep thinking without a manual composer switch (Section 6.4).
  const enableThinking =
    activeModel?.tags.some((tag) => tag.toLowerCase() === "reasoning") ?? false;

  const {
    refreshConversations,
    loadConversationTree,
    handleNewChat,
    handleAllocateSpace,
    handleSelectPreset,
    handleClearPreset,
    handleCompactHistory,
    handleListCompactionSegments,
    handleRestoreCompactedSegment,
    handleDeleteConversation,
    handleRenameConversation,
    handleExportConversation,
    handleAskFixError,
    handleSend,
    handleRetryWithModel,
    handleCancel,
    handleSwitchBranch,
    handleForkFromMessage,
    handleToggleMute,
    handleEnhancePrompt,
    handleSaveConfig,
    handlePreviewArtifact,
    handleReleaseSpace,
    handleRunBrowserActions,
    handleListSshConfigAliases,
    handleSaveSshProfile,
    handleDeleteSshProfile,
    handleConnectSshProfile,
    handleDisconnectSshProfile,
    handleExecuteSshCommand,
    handleFetchOffloadedRef,
    handleResolveApproval,
  } = useWorkspaceActions({
    config,
    setConfig,
    models,
    catalogModels,
    customModelsRef,
    isLiveSynced,
    presets,
    searchQuery,
    activeConvId,
    setActiveConvId,
    setConversations,
    treeView,
    setTreeView,
    selectedModelId,
    setSelectedModelId,
    selectedPresetId,
    setSelectedPresetId,
    prompt,
    setPrompt,
    attachments,
    setAttachments,
    enableThinking,
    enableBrowser,
    setEnableBrowser,
    isEnhancing,
    setIsEnhancing,
    setScrollSignal,
    activeRunId,
    setActiveRunId,
    setStreamingMessageId,
    setHarnessPhase,
    setPhaseDetail,
    spaces,
    setSpaces,
    activeSpaceId,
    setActiveSpaceId,
    setLastExecResult,
    setArtifact,
    setSplitTab,
    setSplitOpen,
    setPendingApprovals,
    setSshProfiles,
    activeSshProfileId,
    setActiveSshProfileId,
    handleSyncModels,
    focusComposer,
    showToast,
  });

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
            ipc.listSshProfiles().catch(() => [] as SshHostSummary[]),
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
          (cfg.hasApiKey || cfg.apiKey.trim() || isLocalGatewayUrl(cfg.gatewayBaseUrl))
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
  }, [handleSyncModels, setModels, setSelectedModelId, showToast]);

  // Search filter
  useEffect(() => {
    const timer = window.setTimeout(() => {
      void refreshConversations(searchQuery);
    }, 150);
    return () => window.clearTimeout(timer);
  }, [searchQuery, refreshConversations]);

  const handleShortcutNewChat = useCallback(
    () => handleNewChat(null),
    [handleNewChat],
  );

  useGlobalShortcuts({
    modelPaletteOpen,
    setModelPaletteOpen,
    settingsDrawerOpen,
    setSettingsDrawerOpen,
    sshDrawerOpen,
    setSshDrawerOpen,
    budgetDrawerOpen,
    setBudgetDrawerOpen,
    isCompactViewport,
    splitOpen,
    setSplitOpen,
    sidebarOpen,
    setSidebarOpen,
    toggleModelPalette,
    toggleSidebar,
    toggleSettingsDrawer,
    onNewChat: handleShortcutNewChat,
  });

  useHarnessEvents({
    activeRunIdRef,
    activeConvIdRef,
    searchQueryRef,
    setHarnessPhase,
    setPhaseDetail,
    setTreeView,
    setActiveRunId,
    setStreamingMessageId,
    setConfig,
    setArtifact,
    setSplitTab,
    setSplitOpen,
    setConversations,
    setPendingApprovals,
    setSpaces,
    setSshProfiles,
    showToast,
    approvalDeclinedText: t("toast.approvalRejected"),
  });

  // Derived objects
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
    sshDrawerOpen || budgetDrawerOpen || memoryDrawerOpen || settingsDrawerOpen;

  const gatewayConnected = useMemo(() => {
    if (!config) return false;
    return (
      Boolean(config.hasApiKey || config.apiKey.trim()) ||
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
        hasMessages={(treeView?.activePath.length ?? 0) > 0}
        budgetOpen={budgetDrawerOpen}
        onToggleBudgetDrawer={toggleBudgetDrawer}
        memoryOpen={memoryDrawerOpen}
        onToggleMemoryDrawer={toggleMemoryDrawer}
        diagnosticsOpen={diagnosticsOpen}
        onToggleDiagnostics={toggleDiagnosticsDrawer}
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
          onResolveApproval={(reqId, approved, decision) =>
            void handleResolveApproval(reqId, approved, decision)
          }
        />
      </div>

      {/* Floating Approval Banner (z-[60]) when right split pane is collapsed OR any z-50 drawer is open */}
      {(!splitOpen || anyDrawerOpen) && (
        <HitlApprovalBanner
          floating
          approvals={pendingApprovals}
          onResolve={(reqId, approved, decision) =>
            void handleResolveApproval(reqId, approved, decision)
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
        conversationId={activeConvId}
        budget={treeView?.budget ?? null}
        rollingSummary={treeView?.conversation.rollingSummary ?? null}
        activePath={treeView?.activePath ?? []}
        onToggleMute={(msgId, muted) => void handleToggleMute(msgId, muted)}
        onCompactHistory={handleCompactHistory}
        onListCompactionSegments={handleListCompactionSegments}
        onRestoreCompactedSegment={handleRestoreCompactedSegment}
      />

      {/* Remote SSH Terminal Drawer */}
      <SshDrawer
        open={sshDrawerOpen}
        onClose={() => setSshDrawerOpen(false)}
        profiles={sshProfiles}
        activeProfileId={activeSshProfileId}
        onSelectProfile={setActiveSshProfileId}
        onListConfigAliases={handleListSshConfigAliases}
        onSaveProfile={handleSaveSshProfile}
        onDeleteProfile={handleDeleteSshProfile}
        onConnectProfile={handleConnectSshProfile}
        onDisconnectProfile={handleDisconnectSshProfile}
        onExecuteCommand={handleExecuteSshCommand}
        onCancelActiveRun={activeRunId ? handleCancel : undefined}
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

      <MemoryPalaceDrawer
        open={memoryDrawerOpen}
        onClose={() => setMemoryDrawerOpen(false)}
        conversationId={activeConvId}
        onNotice={showToast}
      />

      <DiagnosticsDrawer />

      <ErrorToast
        toast={toast}
        onDismiss={() => setToast(null)}
        onInspectRun={(runId) => void openDiagnosticsForRun(runId)}
      />
    </div>
  );
}
export default App;
