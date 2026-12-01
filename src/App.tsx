import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArrowLeftRight } from "lucide-react";
import type {
  AskRequest,
  Attachment,
  BrowserExecResult,
  BrowserSpaceState,
  Conversation,
  ConversationTreeView,
  GlobalConfig,
  ReasoningEffort,
  Skill,
  SshHostSummary,
} from "@/core/bindings";
import { clampReasoningEffort, getSupportedEfforts } from "@/core/models";
import type { ArtifactPreview } from "@/core/artifacts";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { selectConversationRunView, useRunStore } from "@/core/runStore";
import { ipc, isGatewayConfigured } from "@/core/transport";
import { extractLatestPreviewableArtifact } from "@/core/markdown";
import { canSwapPanels } from "@/core/layoutModel";
import { useTheme } from "@/core/theme";
import { Button, Tooltip } from "@/ui/primitives";
import { extractErrorMessage, formatShortcut } from "@/ui/utils";
import { type ToastMessage } from "@/app/ErrorToast";
import { AppDrawers } from "@/app/AppDrawers";
import { DualRegionContainer } from "@/app/DualRegionContainer";
import { useGlobalShortcuts } from "@/app/useGlobalShortcuts";
import { useRunEvents } from "@/app/useRunEvents";
import { useLayoutOverlays } from "@/app/useLayoutOverlays";
import { useModelCatalog } from "@/app/useModelCatalog";
import { useQueueState } from "@/app/useQueueState";
import { useUsageState } from "@/app/useUsageState";
import { useWebSessionBridge } from "@/app/useWebSessionBridge";
import { useCodeWorkspaceActions } from "@/app/useCodeWorkspaceActions";
import { useWorkspaceActions } from "@/app/useWorkspaceActions";
import { TopNav } from "@/app/TopNav";
import { Sidebar } from "@/features/sidebar/Sidebar";
import { ChatStream } from "@/features/chat/ChatStream";
import { Composer } from "@/features/chat/Composer";
import { MessageQueueBar } from "@/features/chat/MessageQueueBar";
import { UsageMeter } from "@/features/chat/UsageMeter";
import { useChatStore } from "@/features/chat/store";
import { WorkspaceBar } from "@/features/workspace/WorkspaceBar";
import { PlanApprovalCard } from "@/features/workflows/PlanApprovalCard";
import { FanoutComparisonBar } from "@/features/fanout/FanoutComparisonBar";
import { FanoutLauncherModal } from "@/features/fanout/FanoutLauncherModal";
import {
  AskBanner,
  FANOUT_LAUNCH_TAB,
  SplitWorkspace,
} from "@/app/SplitWorkspace";

export function App() {
  const { t } = useI18n();
  const { theme, resolvedTheme, setTheme, toggleQuickTheme } = useTheme();

  // Core domain state
  const [config, setConfig] = useState<GlobalConfig | null>(null);
  const [presets, setPresets] = useState<Skill[]>([]);
  const [conversations, setConversations] = useState<Conversation[]>([]);
  const [searchQuery, setSearchQuery] = useState("");
  const searchQueryRef = useRef(searchQuery);
  searchQueryRef.current = searchQuery;
  const [activeConvId, setActiveConvId] = useState<string | null>(null);
  const activeConvIdRef = useRef<string | null>(null);
  activeConvIdRef.current = activeConvId;
  const [treeView, setTreeView] = useState<ConversationTreeView | null>(null);
  const treeViewRef = useRef<ConversationTreeView | null>(null);
  treeViewRef.current = treeView;
  const [selectedPresetId, setSelectedPresetId] = useState<string | null>(null);

  // Composer state
  const [prompt, setPrompt] = useState("");
  const [attachments, setAttachments] = useState<Attachment[]>([]);
  const [enableBrowser, setEnableBrowser] = useState(false);
  const [isEnhancing, setIsEnhancing] = useState(false);
  const [scrollSignal, setScrollSignal] = useState(0);
  const composerInputRef = useRef<HTMLTextAreaElement | null>(null);

  // Streaming & Run Lifecycle state (single source of truth driven by sequenced backend events, M4)
  const runStoreRuns = useRunStore((s) => s.runs);
  const latestRunIdByConv = useRunStore((s) => s.latestRunIdByConversation);
  const { activeRunId, streamingMessageId, harnessPhase, phaseDetail, isStreaming } = useMemo(
    () => selectConversationRunView(runStoreRuns, latestRunIdByConv, activeConvId),
    [runStoreRuns, latestRunIdByConv, activeConvId],
  );

  const {
    viewportTier,
    layout,
    narrowActivePane,
    setNarrowActivePane,
    regionsContainerRef,
    isCompactViewport,
    sidebarOpen,
    sidebarSide,
    setSidebarOpen,
    flipSidebarSide,
    swapPanels,
    resetLayout,
    splitOpen,
    setSplitOpen,
    splitTab,
    setSplitTab,
    isDraggingSplit,
    dragSwapTargetRegion,
    startSplitDrag,
    startPanelHeaderDrag,
    resetSplitWidth,
    activeDrawer,
    modelPaletteOpen,
    setModelPaletteOpen,
    anyDrawerOpen,
    closeAllOverlays,
    handleCloseDrawer,
    openDrawerExclusive,
    toggleDrawerExclusive,
    openDiagnosticsForRun,
    toggleDiagnosticsDrawer,
    toggleModelPalette,
    toggleSidebar,
  } = useLayoutOverlays({ activeConvIdRef });

  // Right split pane & SSH data
  const [spaces, setSpaces] = useState<BrowserSpaceState[]>([]);
  const [activeSpaceId, setActiveSpaceId] = useState<string | null>(null);
  const [lastExecResult, setLastExecResult] = useState<BrowserExecResult | null>(null);
  const [artifact, setArtifact] = useState<ArtifactPreview | null>(null);
  const [pendingApprovals, setPendingApprovals] = useState<AskRequest[]>([]);
  const [sshProfiles, setSshProfiles] = useState<SshHostSummary[]>([]);
  const [activeSshProfileId, setActiveSshProfileId] = useState<string | null>(null);
  const [localPreviewUrl, setLocalPreviewUrl] = useState<string | null>(null);

  // Non-disruptive toast state (auto-dismiss & hover pause owned by ErrorToast)
  const [toast, setToast] = useState<ToastMessage | null>(null);
  const toastSeqRef = useRef(0);
  const [fanoutLauncherOpen, setFanoutLauncherOpen] = useState(false);
  const [settingsFocusApiKeyNonce, setSettingsFocusApiKeyNonce] = useState(0);
  const hasPendingGatewaySend = useChatStore((s) => s.pendingGatewaySend !== null);

  const openSettingsForGateway = useCallback(() => {
    openDrawerExclusive("settings");
    setSettingsFocusApiKeyNonce((n) => n + 1);
  }, [openDrawerExclusive]);

  const focusComposer = useCallback(() => {
    requestAnimationFrame(() => composerInputRef.current?.focus());
  }, []);

  const showToast = useCallback(
    (text: string, kind: "info" | "error" = "info", meta?: { err?: unknown; runId?: string | null }) => {
      toastSeqRef.current += 1;
      const id = toastSeqRef.current;
      const errorView = kind === "error" ? describeAppError(meta?.err ?? text, t, meta?.runId) : undefined;
      setToast({ id, kind, text, errorView });
    },
    [t],
  );

  const {
    models,
    setModels,
    selectedModelId,
    setSelectedModelId,
    isSyncingModels,
    isLiveSynced,
    catalogStatus,
    catalogError,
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

  const [reasoningEffort, setReasoningEffort] =
    useState<ReasoningEffort>("default");

  useEffect(() => {
    const next =
      treeView?.conversation.reasoningEffort ??
      config?.defaultReasoningEffort ??
      "default";
    setReasoningEffort(next);
  }, [
    treeView?.conversation.id,
    treeView?.conversation.reasoningEffort,
    config?.defaultReasoningEffort,
  ]);

  const effectiveReasoningEffort = useMemo(
    () => clampReasoningEffort(reasoningEffort, getSupportedEfforts(activeModel)),
    [reasoningEffort, activeModel],
  );
  const enableThinking = effectiveReasoningEffort !== "default";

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
    handlePickBrowserElement,
    handleListSshConfigAliases,
    handleSaveSshProfile,
    handleDeleteSshProfile,
    handleConnectSshProfile,
    handleDisconnectSshProfile,
    handleAddSshPortForward,
    handleCancelSshPortForward,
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
    reasoningEffort: effectiveReasoningEffort,
    enableBrowser,
    setEnableBrowser,
    isEnhancing,
    setIsEnhancing,
    setScrollSignal,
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
    onOpenSettingsForGateway: openSettingsForGateway,
    focusComposer,
    showToast,
  });

  const {
    webAuthNotice,
    bootstrapNonce,
    handleWebAuthUnlocked,
    handleReportErrorView,
    handleReportFromDiagnostics,
    handleReportHotspot,
    handleInspectHotspot,
    handleOpenFeedbackInbox,
  } = useWebSessionBridge({
    activeConvIdRef,
    setTreeView,
    setPendingApprovals,
    setSpaces,
  });

  const handleSkillsChanged = useCallback(() => {
    void ipc
      .listSkills()
      .then((list) => setPresets(list))
      .catch((err) => {
        showToast(extractErrorMessage(err), "error", { err });
      });
  }, [showToast]);

  const handleApplySkillFromDrawer = useCallback(
    (skill: Skill) => {
      void handleSelectPreset(skill);
      handleCloseDrawer();
    },
    [handleCloseDrawer, handleSelectPreset],
  );

  const handleUpdateConversationTags = useCallback(
    async (convId: string, tags: string[]) => {
      try {
        const updated = await ipc.updateConversationTags(convId, tags);
        setConversations((prev) =>
          prev.map((c) => (c.id === updated.id ? updated : c)),
        );
        setTreeView((prev) =>
          prev && prev.conversation.id === updated.id
            ? { ...prev, conversation: updated }
            : prev,
        );
      } catch (err) {
        showToast(extractErrorMessage(err), "error", { err });
      }
    },
    [showToast],
  );

  const tRef = useRef(t);
  tRef.current = t;
  const handleSyncModelsRef = useRef(handleSyncModels);
  handleSyncModelsRef.current = handleSyncModels;
  const showToastRef = useRef(showToast);
  showToastRef.current = showToast;
  const refreshConversationsRef = useRef(refreshConversations);
  refreshConversationsRef.current = refreshConversations;
  const prevSearchQueryRef = useRef(searchQuery);

  // Initial bootstrap + silent background model sync when gateway & key exist
  // Dependencies deliberately exclude locale-bound callbacks so switching language
  // never re-runs bootstrap or jumps back to convs[0].
  useEffect(() => {
    let mounted = true;
    (async () => {
      try {
        const [cfg, prsts, convs, spcs, approvals, sshList] =
          await Promise.all([
            ipc.getConfig(),
            ipc.listSkills(),
            ipc.listConversations(null),
            ipc.listBrowserSpaces().catch(() => [] as BrowserSpaceState[]),
            ipc.listPendingAsks().catch(() => [] as AskRequest[]),
            ipc.listSshProfiles().catch(() => [] as SshHostSummary[]),
          ]);
        if (!mounted) return;
        setConfig(cfg);
        setModels([]);
        setPresets(prsts);
        setConversations(convs);
        setSelectedModelId(cfg.defaultModel || "");
        setSpaces(spcs);
        if (spcs[0]) setActiveSpaceId(spcs[0].spaceId);
        setPendingApprovals(approvals);
        setSshProfiles(sshList);
        if (sshList[0]) setActiveSshProfileId(sshList[0].id);

        if (isGatewayConfigured(cfg)) {
          void handleSyncModelsRef.current(true);
        }

        if (convs.length > 0) {
          const preserved = activeConvIdRef.current
            ? convs.find((c) => c.id === activeConvIdRef.current)
            : undefined;
          const targetConvId = preserved ? preserved.id : convs[0].id;
          const view = await ipc.getConversationTree(targetConvId);
          if (!mounted) return;
          setTreeView(view);
          setActiveConvId(targetConvId);
          setSelectedModelId(view.conversation.activeModel);
          setSelectedPresetId(view.conversation.skillId);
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
            title: tRef.current("chat.newChatTitle"),
            model: cfg.defaultModel,
            skillId: null,
          });
          if (!mounted) return;
          setConversations([first]);
          const view = await ipc.getConversationTree(first.id);
          if (!mounted) return;
          setTreeView(view);
          setActiveConvId(first.id);
        }
      } catch (err) {
        if (mounted) showToastRef.current(extractErrorMessage(err), "error", { err });
      }
    })();

    return () => {
      mounted = false;
    };
  }, [bootstrapNonce, setModels, setSelectedModelId]);

  // Search filter — skip initial mount, locale changes, and locked Web auth state
  useEffect(() => {
    if (searchQuery === prevSearchQueryRef.current) return;
    prevSearchQueryRef.current = searchQuery;
    if (webAuthNotice) return;
    const timer = window.setTimeout(() => {
      void refreshConversationsRef.current(searchQuery);
    }, 150);
    return () => window.clearTimeout(timer);
  }, [searchQuery, webAuthNotice]);

  const handleShortcutNewChat = useCallback(
    () => handleNewChat(null),
    [handleNewChat],
  );

  const toggleSettingsDrawer = useCallback(
    () => toggleDrawerExclusive("settings"),
    [toggleDrawerExclusive],
  );

  useGlobalShortcuts({
    modelPaletteOpen,
    setModelPaletteOpen,
    activeDrawer,
    onCloseDrawer: handleCloseDrawer,
    isCompactViewport,
    splitOpen,
    setSplitOpen,
    sidebarOpen,
    setSidebarOpen,
    toggleModelPalette,
    toggleSidebar,
    toggleSettingsDrawer,
    onNewChat: handleShortcutNewChat,
    onSwapPanels: swapPanels,
  });

  const {
    activePermissionMode,
    activeWorkspaceCwd,
    activeWorkspaceBranch,
    activeWorkflow,
    workflowMutating,
    groundingWarningsByMessage,
    gatewayConnected,
    gatewayHostLabel,
    conversationArtifacts,
    handleChangePermissionMode,
    handleToggleSplit,
    handleGroundingWarnings,
    handleRunFinishedForConv,
    handleWorkflowChanged,
    handleApproveInlinePlan,
    handleCancelInlinePlan,
  } = useCodeWorkspaceActions({
    activeConvId,
    treeView,
    config,
    anyDrawerOpen,
    isCompactViewport,
    splitOpen,
    splitTab,
    spacesCount: spaces.length,
    setSplitTab,
    setSplitOpen,
    setSidebarOpen,
    closeAllOverlays,
    handleAllocateSpace,
    onRefreshConversation: loadConversationTree,
    showToast,
  });

  useRunEvents({
    activeConvIdRef,
    searchQueryRef,
    treeViewRef,
    setTreeView,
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
    onGroundingWarnings: handleGroundingWarnings,
    onRunFinishedForConv: handleRunFinishedForConv,
  });

  const {
    queue,
    handleEnqueue,
    handleUpdateQueued,
    handleDeleteQueued,
    handleResumeQueue,
    handleClearQueue,
    handleInjectQueuedItem,
    handleInjectDraft,
  } = useQueueState({
    activeConvId,
    activeRunId,
    showToast,
  });

  const activeUsage = useUsageState(activeConvId);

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

  return (
    <div className="h-dvh w-screen flex flex-col bg-canvas text-ink-primary overflow-hidden">
      {/* 52px Frosted-Glass Top Navbar */}
      <TopNav
        sidebarOpen={sidebarOpen}
        sidebarSide={sidebarSide}
        onToggleSidebar={toggleSidebar}
        activeModel={activeModel}
        modelCatalogStatus={catalogStatus}
        modelPaletteOpen={modelPaletteOpen}
        onToggleModelPalette={toggleModelPalette}
        budget={treeView?.budget ?? null}
        hasMessages={(treeView?.activePath.length ?? 0) > 0}
        budgetOpen={activeDrawer === "budget"}
        onToggleBudgetDrawer={() => toggleDrawerExclusive("budget")}
        memoryOpen={activeDrawer === "memory"}
        onToggleMemoryDrawer={() => toggleDrawerExclusive("memory")}
        skillsOpen={activeDrawer === "skills"}
        onToggleSkills={() => toggleDrawerExclusive("skills")}
        tasksOpen={activeDrawer === "tasks"}
        onToggleTasks={() => toggleDrawerExclusive("tasks")}
        pluginsOpen={activeDrawer === "plugins"}
        onTogglePluginsDrawer={() => toggleDrawerExclusive("plugins")}
        diagnosticsOpen={activeDrawer === "diagnostics"}
        onToggleDiagnostics={toggleDiagnosticsDrawer}
        activeSshProfile={activeSshProfile}
        sshOpen={activeDrawer === "ssh"}
        onToggleSshDrawer={() => toggleDrawerExclusive("ssh")}
        splitOpen={splitOpen}
        splitTab={splitTab}
        hasReadyArtifact={artifact !== null}
        onToggleSplit={handleToggleSplit}
        config={config}
        gatewayConnected={gatewayConnected}
        settingsOpen={activeDrawer === "settings"}
        onToggleSettings={toggleSettingsDrawer}
        resolvedTheme={resolvedTheme}
        onToggleQuickTheme={toggleQuickTheme}
        pendingApprovalCount={pendingApprovals.length}
      />

      {/* Main Dual-Region Responsive Workspace (M17: zero fixed-left chat assumptions) */}
      <div className="flex-1 min-h-0 flex overflow-hidden relative">
        {(() => {
          const sidebarNode = (
            <Sidebar
              open={sidebarOpen}
              side={sidebarSide}
              isOverlay={isCompactViewport}
              onCloseOverlay={() => setSidebarOpen(false)}
              onFlipSide={flipSidebarSide}
              onResetLayout={resetLayout}
              conversations={conversations}
              activeConversationId={activeConvId}
              searchQuery={searchQuery}
              onSearchChange={setSearchQuery}
              onSelectConversation={(id) => void loadConversationTree(id)}
              onNewChat={(skillId) => void handleNewChat(skillId)}
              onDeleteConversation={(id) => void handleDeleteConversation(id)}
              onRenameConversation={(id, title) =>
                void handleRenameConversation(id, title)
              }
              onExportConversation={(id) => void handleExportConversation(id)}
              onUpdateConversationTags={handleUpdateConversationTags}
              onOpenSkillsDrawer={() => openDrawerExclusive("skills")}
              presets={presets}
              activePresetId={selectedPresetId}
              onSelectPreset={(preset) => void handleSelectPreset(preset)}
              onClearPreset={() => void handleClearPreset()}
            />
          );
          const allowSwap = canSwapPanels(viewportTier) && splitOpen;
          const chatPane = (
            <main
              key="panel-chat"
              style={{ contain: "layout style" }}
              className="flex-1 min-w-0 h-full flex flex-col bg-canvas workspace-ambient relative"
            >
              {allowSwap && (
                <div
                  onPointerDown={(e) => startPanelHeaderDrag(layout.placement.chat, e)}
                  title={t("layout.dragHeaderHint")}
                  className="h-[34px] shrink-0 px-3 flex items-center justify-between border-b border-hairline bg-surface/60 select-none cursor-grab active:cursor-grabbing"
                >
                  <span className="text-[11.5px] font-medium text-ink-secondary truncate">
                    {treeView?.conversation.title || t("layout.chatPaneTitle")}
                  </span>
                  <Tooltip
                    label={t("layout.swapSidesTooltip", {
                      shortcut: formatShortcut("⌘⇧\\", "Ctrl+Shift+\\"),
                    })}
                    align="end"
                  >
                    <Button
                      variant="ghost"
                      size="icon"
                      className="h-6 w-6"
                      data-testid="chat-swap-btn"
                      onClick={swapPanels}
                      aria-label={t("layout.swapSides")}
                    >
                      <ArrowLeftRight className="h-3.5 w-3.5" />
                    </Button>
                  </Tooltip>
                </div>
              )}
              <WorkspaceBar
                conversationId={activeConvId}
                onWorkspaceChanged={() => {
                  if (activeConvId) void loadConversationTree(activeConvId);
                }}
                onOpenDiffDrawer={() => {
                  setSplitTab("review");
                  setSplitOpen(true);
                }}
                onOpenTerminal={() => {
                  setSplitTab("terminal");
                  setSplitOpen(true);
                }}
                onOpenFanout={() => setFanoutLauncherOpen(true)}
              />
              {!splitOpen && (
                <FanoutComparisonBar
                  conversationId={activeConvId}
                  onWorkspaceMutated={() => {
                    if (activeConvId) void loadConversationTree(activeConvId);
                  }}
                  className="mx-3 mt-2"
                />
              )}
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
                interruptedRuns={treeView?.interruptedRuns}
                onContinueInterruptedRun={(text) => { void handleSend(text); focusComposer(); }}
                groundingWarningsByMessage={groundingWarningsByMessage}
                workflowPlanSlot={
                  activeWorkflow?.stage === "awaiting_approval" ? (
                    <PlanApprovalCard
                      workflow={activeWorkflow}
                      busy={workflowMutating}
                      onApprove={() => void handleApproveInlinePlan()}
                      onCancel={() => void handleCancelInlinePlan()}
                    />
                  ) : undefined
                }
                onOpenSettings={() => openDrawerExclusive("settings")}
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
                    void handleSend(text, { clearDraftOnSuccess: true });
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
                onOpenSkillsDrawer={() => openDrawerExclusive("skills")}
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
                onQueueSend={() => {
                  void handleEnqueue(prompt, attachments).then((ok) => {
                    if (ok) {
                      setPrompt("");
                      setAttachments([]);
                    }
                  });
                }}
                onInjectNow={() => {
                  void handleInjectDraft(prompt).then((ok) => {
                    if (ok) {
                      setPrompt("");
                    }
                  });
                }}
                queueSlot={
                  <MessageQueueBar
                    queue={queue}
                    isStreaming={isStreaming}
                    onUpdate={handleUpdateQueued}
                    onDelete={handleDeleteQueued}
                    onInjectNow={handleInjectQueuedItem}
                    onResume={handleResumeQueue}
                    onClear={handleClearQueue}
                  />
                }
                usageSlot={<UsageMeter usage={activeUsage} />}
                onCancel={() => void handleCancel()}
                permissionMode={activePermissionMode}
                onChangePermissionMode={(mode) =>
                  void handleChangePermissionMode(mode)
                }
                reasoningEffort={effectiveReasoningEffort}
                onChangeReasoningEffort={setReasoningEffort}
              />
            </main>
          );

          const workspacePane = (
            <SplitWorkspace
              key="panel-workspace"
              open={splitOpen}
              isOverlay={isCompactViewport}
              region={layout.placement.workspace}
              canSwap={allowSwap}
              isDragging={isDraggingSplit}
              onSwapPanels={swapPanels}
              onResetLayout={resetLayout}
              onHeaderPointerDown={(e) =>
                startPanelHeaderDrag(layout.placement.workspace, e)
              }
              resolvedTheme={resolvedTheme}
              tab={splitTab}
              onTabChange={(next) => {
                setSplitTab(next);
                if (next === "browser" && spaces.length === 0) {
                  void handleAllocateSpace();
                }
              }}
              onClose={() => setSplitOpen(false)}
              activeConvId={activeConvId}
              workspaceCwd={activeWorkspaceCwd}
              workspaceBranch={activeWorkspaceBranch}
              onSendReviewAnnotations={(formatted) => {
                void handleSend(formatted);
                focusComposer();
              }}
              onReviewWorkspaceMutated={() => {
                if (activeConvId) {
                  void loadConversationTree(activeConvId);
                  handleWorkflowChanged();
                }
              }}
              spaces={spaces}
              activeSpaceId={activeSpaceId}
              onSelectSpace={setActiveSpaceId}
              onAllocateSpace={handleAllocateSpace}
              onReleaseSpace={handleReleaseSpace}
              onRunBrowserActions={handleRunBrowserActions}
              onPickBrowserElement={handlePickBrowserElement}
              lastExecResult={lastExecResult}
              artifact={artifact}
              artifacts={conversationArtifacts}
              onSelectArtifact={(next) => {
                setLocalPreviewUrl(null);
                setArtifact(next);
              }}
              onAskFixError={handleAskFixError}
              localPreviewUrl={localPreviewUrl}
              onCloseLocalPreview={() => setLocalPreviewUrl(null)}
              pendingApprovals={anyDrawerOpen ? [] : pendingApprovals}
              onResolveApproval={(reqId, approved, decision) =>
                void handleResolveApproval(reqId, approved, decision)
              }
              fanoutBar={
                <FanoutComparisonBar
                  conversationId={activeConvId}
                  onWorkspaceMutated={() => {
                    if (activeConvId) void loadConversationTree(activeConvId);
                  }}
                />
              }
            />
          );

          return (
            <>
              {sidebarSide === "left" && sidebarNode}
              <DualRegionContainer
                layout={layout}
                splitOpen={splitOpen}
                isCompactViewport={isCompactViewport}
                narrowActivePane={narrowActivePane}
                onNarrowPaneChange={setNarrowActivePane}
                regionsContainerRef={regionsContainerRef}
                isDraggingSplit={isDraggingSplit}
                dragSwapTargetRegion={dragSwapTargetRegion}
                onStartSplitDrag={startSplitDrag}
                onResetSplitWidth={resetSplitWidth}
                chatPane={chatPane}
                workspacePane={workspacePane}
              />
              {sidebarSide === "right" && sidebarNode}
            </>
          );
        })()}
      </div>

      {/* Floating Approval Banner (z-[60]) when right split pane is collapsed OR any z-50 drawer is open */}
      {(!splitOpen || anyDrawerOpen) && (
        <AskBanner
          floating
          approvals={pendingApprovals}
          onResolve={(reqId, approved, decision) =>
            void handleResolveApproval(reqId, approved, decision)
          }
        />
      )}

      <AppDrawers
        onCloseDrawer={handleCloseDrawer}
        onOpenRulesDrawer={() => openDrawerExclusive("rules")}
        onOpenRolesDrawer={() => openDrawerExclusive("roles")}
        onOpenPluginsDrawer={() => openDrawerExclusive("plugins")}
        catalogModels={catalogModels}
        selectedModelId={selectedModelId}
        pinnedModelIds={modelPrefs.pinnedIds}
        customModelIds={modelPrefs.customModels.map((m) => m.id)}
        gatewayBaseUrl={config?.gatewayBaseUrl}
        isLiveSynced={isLiveSynced}
        modelCatalogStatus={catalogStatus}
        modelCatalogError={catalogError}
        onOpenSettings={() => openDrawerExclusive("settings")}
        onSelectModel={(modelId) => handleSelectModel(modelId)}
        onTogglePinModel={handleTogglePinModel}
        onAddCustomModel={handleAddCustomModel}
        onRemoveCustomModel={handleRemoveCustomModel}
        onSyncModels={() => handleSyncModels(false)}
        isSyncingModels={isSyncingModels}
        activeConvId={activeConvId}
        treeView={treeView}
        onToggleMute={(msgId, muted) => void handleToggleMute(msgId, muted)}
        onCompactHistory={handleCompactHistory}
        onListCompactionSegments={handleListCompactionSegments}
        onRestoreCompactedSegment={handleRestoreCompactedSegment}
        sshProfiles={sshProfiles}
        activeSshProfileId={activeSshProfileId}
        onSelectSshProfile={setActiveSshProfileId}
        onListSshConfigAliases={handleListSshConfigAliases}
        onSaveSshProfile={handleSaveSshProfile}
        onDeleteSshProfile={handleDeleteSshProfile}
        onConnectSshProfile={handleConnectSshProfile}
        onDisconnectSshProfile={handleDisconnectSshProfile}
        onAddSshPortForward={handleAddSshPortForward}
        onCancelSshPortForward={handleCancelSshPortForward}
        onOpenForwardInPreview={(localPort) => {
          if (!Number.isInteger(localPort) || localPort < 1 || localPort > 65535) {
            return;
          }
          setLocalPreviewUrl(`http://127.0.0.1:${localPort}`);
          setSplitTab("preview");
          setSplitOpen(true);
          handleCloseDrawer();
        }}
        onExecuteSshCommand={handleExecuteSshCommand}
        onCancelActiveRun={activeRunId ? handleCancel : undefined}
        onFetchOffloadedRef={handleFetchOffloadedRef}
        settingsFocusApiKeyNonce={settingsFocusApiKeyNonce}
        showGatewaySendGuide={hasPendingGatewaySend}
        config={config}
        theme={theme}
        onThemeChange={setTheme}
        onSaveConfig={handleSaveConfig}
        onTestConnection={handleTestConnection}
        onSelectConversation={(id) => void loadConversationTree(id)}
        onWorkflowChanged={() => handleWorkflowChanged()}
        selectedPresetId={selectedPresetId}
        onApplySkill={handleApplySkillFromDrawer}
        onSkillsChanged={handleSkillsChanged}
        showToast={showToast}
        toast={toast}
        onDismissToast={() => setToast(null)}
        onInspectRun={(runId) => openDiagnosticsForRun(runId)}
        onReportErrorView={handleReportErrorView}
        onOpenSettingsFromToast={openSettingsForGateway}
        onReportFromDiagnostics={handleReportFromDiagnostics}
        onInspectHotspot={handleInspectHotspot}
        onReportHotspot={handleReportHotspot}
        onOpenFeedbackInbox={handleOpenFeedbackInbox}
        webAuthNotice={webAuthNotice}
        onWebAuthUnlocked={handleWebAuthUnlocked}
      />
      <FanoutLauncherModal
        open={fanoutLauncherOpen}
        conversationId={activeConvId}
        initialPrompt={prompt}
        models={catalogModels}
        hasGitWorkspace={Boolean(activeWorkspaceCwd && activeWorkspaceBranch)}
        onClose={() => setFanoutLauncherOpen(false)}
        onStarted={() => {
          setSplitTab(FANOUT_LAUNCH_TAB);
          setSplitOpen(true);
        }}
      />
    </div>
  );
}
export default App;
