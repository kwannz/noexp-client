import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type {
  ApprovalRequest,
  Attachment,
  BrowserExecResult,
  BrowserSpaceState,
  Conversation,
  ConversationTreeView,
  GlobalConfig,
  ScenarioPreset,
  SshHostSummary,
} from "@/core/bindings";
import type { ArtifactPreview } from "@/core/artifacts";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import {
  selectConversationRunView,
  selectRunningConversationIds,
  useRunStore,
} from "@/core/runStore";
import { ipc, isLocalGatewayUrl } from "@/core/transport";
import { extractLatestPreviewableArtifact } from "@/core/markdown";
import { useTheme } from "@/core/theme";
import { cn, extractErrorMessage } from "@/ui/utils";
import { type ToastMessage } from "@/app/ErrorToast";
import { AppDrawers } from "@/app/AppDrawers";
import { useGlobalShortcuts } from "@/app/useGlobalShortcuts";
import { useHarnessEvents } from "@/app/useHarnessEvents";
import { isCenterApprovalCovered, useLayoutOverlays } from "@/app/useLayoutOverlays";
import { useModelCatalog } from "@/app/useModelCatalog";
import { useWebSessionBridge } from "@/app/useWebSessionBridge";
import { useCodeWorkspaceActions } from "@/app/useCodeWorkspaceActions";
import { useWorkspaceActions } from "@/app/useWorkspaceActions";
import { TopNav } from "@/app/TopNav";
import { Sidebar } from "@/features/sidebar/Sidebar";
import { ChatStream } from "@/features/chat/ChatStream";
import { Composer } from "@/features/chat/Composer";
import { useChatStore } from "@/features/chat/store";
import { WorkspaceBar } from "@/features/workspace/WorkspaceBar";
import { useWorkspaceStore } from "@/features/workspace/store";
import { PlanApprovalCard } from "@/features/workflows/PlanApprovalCard";
import { useDiagnosticsStore } from "@/features/diagnostics/store";
import { useFeedbackStore } from "@/features/feedback/store";
import { useMonitorStore } from "@/features/monitor/store";
import { useSkillsStore } from "@/features/skills/store";
import { useSchedulesStore } from "@/features/schedules/store";
import { useTasksStore } from "@/features/tasks/store";
import {
  HitlApprovalBanner,
  SplitWorkspace,
} from "@/app/SplitWorkspace";

export function App() {
  const { t } = useI18n();
  const { theme, resolvedTheme, preset, setTheme, setPreset, toggleQuickTheme } =
    useTheme();
  const diagnosticsOpen = useDiagnosticsStore((s) => s.open);
  const openDiagnosticsForRun = useDiagnosticsStore((s) => s.openForRun);
  const closeDiagnostics = useDiagnosticsStore((s) => s.close);
  const feedbackOpen = useFeedbackStore((s) => s.open);
  const openFeedbackBlank = useFeedbackStore((s) => s.openBlank);
  const openFeedbackFromError = useFeedbackStore((s) => s.openFromError);
  const openFeedbackInbox = useFeedbackStore((s) => s.openInbox);
  const closeFeedback = useFeedbackStore((s) => s.close);
  const monitorOpen = useMonitorStore((s) => s.open);
  const openMonitorDrawer = useMonitorStore((s) => s.openDrawer);
  const closeMonitor = useMonitorStore((s) => s.close);
  const skillsOpen = useSkillsStore((s) => s.open);
  const openSkillsDrawer = useSkillsStore((s) => s.openDrawer);
  const closeSkills = useSkillsStore((s) => s.close);
  const schedulesOpen = useSchedulesStore((s) => s.open);
  const openSchedulesDrawer = useSchedulesStore((s) => s.openDrawer);
  const closeSchedules = useSchedulesStore((s) => s.close);
  const tasksOpen = useTasksStore((s) => s.open);
  const openTasksDrawer = useTasksStore((s) => s.openDrawer);
  const closeTasks = useTasksStore((s) => s.close);
  const workspaceDrawerOpen = useWorkspaceStore((s) => s.drawerOpen);
  const setWorkspaceDrawerOpen = useWorkspaceStore((s) => s.setDrawerOpen);

  // Core domain state
  const [config, setConfig] = useState<GlobalConfig | null>(null);
  const [presets, setPresets] = useState<ScenarioPreset[]>([]);
  const [conversations, setConversations] = useState<Conversation[]>([]);
  const [searchQuery, setSearchQuery] = useState("");
  const searchQueryRef = useRef(searchQuery);
  searchQueryRef.current = searchQuery;
  const [activeConvId, setActiveConvId] = useState<string | null>(null);
  const activeConvIdRef = useRef<string | null>(null);
  activeConvIdRef.current = activeConvId;
  const [treeView, setTreeView] = useState<ConversationTreeView | null>(null);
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
  const runningConversationIds = useMemo(
    () => selectRunningConversationIds(runStoreRuns),
    [runStoreRuns],
  );
  const { activeRunId, streamingMessageId, harnessPhase, phaseDetail, isStreaming } = useMemo(
    () => selectConversationRunView(runStoreRuns, latestRunIdByConv, activeConvId),
    [runStoreRuns, latestRunIdByConv, activeConvId],
  );
  const activeRunIdRef = useRef<string | null>(null);
  activeRunIdRef.current = activeRunId;

  const {
    isCompactViewport,
    sidebarOpen,
    setSidebarOpen,
    splitOpen,
    setSplitOpen,
    splitTab,
    setSplitTab,
    splitWidth,
    isDraggingSplit,
    startSplitDrag,
    resetSplitWidth,
    modelPaletteOpen,
    setModelPaletteOpen,
    budgetDrawerOpen,
    setBudgetDrawerOpen,
    memoryDrawerOpen,
    setMemoryDrawerOpen,
    settingsDrawerOpen,
    setSettingsDrawerOpen,
    sshDrawerOpen,
    setSshDrawerOpen,
    rulesDrawerOpen,
    setRulesDrawerOpen,
    rolesDrawerOpen,
    setRolesDrawerOpen,
    pluginsDrawerOpen,
    setPluginsDrawerOpen,
    workflowsDrawerOpen,
    setWorkflowsDrawerOpen,
    anyDrawerOpen,
    closeAllOverlays,
    openRulesDrawer,
    openRolesDrawer,
    openPluginsDrawer,
    openSkillsDrawerExclusive,
    toggleSkillsDrawer,
    toggleSchedulesDrawer,
    toggleTasksDrawer,
    toggleDiagnosticsDrawer,
    toggleMonitorDrawer,
    toggleFeedbackDrawer,
    toggleMemoryDrawer,
    toggleModelPalette,
    toggleSidebar,
    toggleBudgetDrawer,
    toggleSshDrawer,
    toggleSettingsDrawer,
    togglePluginsDrawer,
    toggleWorkspaceDrawer,
    toggleWorkflowsDrawer,
  } = useLayoutOverlays({
    diagnosticsOpen,
    openDiagnosticsForRun,
    closeDiagnostics,
    feedbackOpen,
    openFeedbackBlank,
    closeFeedback,
    monitorOpen,
    openMonitorDrawer,
    closeMonitor,
    skillsOpen,
    openSkillsDrawer,
    closeSkills,
    schedulesOpen,
    openSchedulesDrawer,
    closeSchedules,
    tasksOpen,
    openTasksDrawer,
    closeTasks,
    workspaceDrawerOpen,
    setWorkspaceDrawerOpen,
    activeRunIdRef,
    activeConvIdRef,
  });

  // Right split pane & SSH data
  const [spaces, setSpaces] = useState<BrowserSpaceState[]>([]);
  const [activeSpaceId, setActiveSpaceId] = useState<string | null>(null);
  const [lastExecResult, setLastExecResult] = useState<BrowserExecResult | null>(null);
  const [artifact, setArtifact] = useState<ArtifactPreview | null>(null);
  const [pendingApprovals, setPendingApprovals] = useState<ApprovalRequest[]>([]);
  const [sshProfiles, setSshProfiles] = useState<SshHostSummary[]>([]);
  const [activeSshProfileId, setActiveSshProfileId] = useState<string | null>(null);

  // Non-disruptive toast state (auto-dismiss & hover pause owned by ErrorToast)
  const [toast, setToast] = useState<ToastMessage | null>(null);
  const toastSeqRef = useRef(0);
  const [settingsFocusApiKeyNonce, setSettingsFocusApiKeyNonce] = useState(0);
  const hasPendingGatewaySend = useChatStore((s) => s.pendingGatewaySend !== null);

  const openSettingsForGateway = useCallback(() => {
    closeAllOverlays();
    setSettingsDrawerOpen(true);
    setSettingsFocusApiKeyNonce((n) => n + 1);
  }, [closeAllOverlays, setSettingsDrawerOpen]);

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
    activeRunIdRef,
    setTreeView,
    setPendingApprovals,
    setSpaces,
    closeAllOverlays,
    openDiagnosticsForRun,
    openFeedbackFromError,
    openFeedbackInbox,
  });

  const handleSkillsChanged = useCallback(() => {
    void ipc
      .listPresets()
      .then((list) => setPresets(list))
      .catch((err) => {
        showToast(extractErrorMessage(err), "error", { err });
      });
  }, [showToast]);

  const handleApplySkillFromDrawer = useCallback(
    (skill: ScenarioPreset) => {
      void handleSelectPreset(skill);
      closeSkills();
    },
    [closeSkills, handleSelectPreset],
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
            title: tRef.current("chat.newChatTitle"),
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

  useGlobalShortcuts({
    modelPaletteOpen,
    setModelPaletteOpen,
    settingsDrawerOpen,
    setSettingsDrawerOpen,
    sshDrawerOpen,
    setSshDrawerOpen,
    budgetDrawerOpen,
    setBudgetDrawerOpen,
    diagnosticsDrawerOpen: diagnosticsOpen,
    setDiagnosticsDrawerOpen: (open) => { if (!open) closeDiagnostics(); },
    memoryDrawerOpen,
    setMemoryDrawerOpen,
    pluginsDrawerOpen,
    setPluginsDrawerOpen,
    rulesDrawerOpen,
    setRulesDrawerOpen,
    rolesDrawerOpen,
    setRolesDrawerOpen,
    feedbackDrawerOpen: feedbackOpen,
    setFeedbackDrawerOpen: (open) => { if (!open) closeFeedback(); },
    monitorDrawerOpen: monitorOpen,
    setMonitorDrawerOpen: (open) => { if (!open) closeMonitor(); },
    skillsDrawerOpen: skillsOpen,
    setSkillsDrawerOpen: (open) => { if (!open) closeSkills(); },
    schedulesDrawerOpen: schedulesOpen,
    setSchedulesDrawerOpen: (open) => { if (!open) closeSchedules(); },
    tasksDrawerOpen: tasksOpen,
    setTasksDrawerOpen: (open) => { if (!open) closeTasks(); },
    workspaceDrawerOpen,
    setWorkspaceDrawerOpen,
    workflowsDrawerOpen,
    setWorkflowsDrawerOpen,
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

  const {
    activePermissionMode,
    activeWorkspaceCwd,
    activeWorkspaceBranch,
    workspaceDirtyCount,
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

  useHarnessEvents({
    activeConvIdRef,
    searchQueryRef,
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

  // Derived objects
  const activePreset = useMemo(
    () => presets.find((p) => p.id === selectedPresetId) ?? null,
    [presets, selectedPresetId],
  );
  const activeSshProfile = useMemo(
    () => sshProfiles.find((p) => p.id === activeSshProfileId) ?? sshProfiles[0] ?? null,
    [sshProfiles, activeSshProfileId],
  );
  const approvalConversationIds = useMemo(
    () => new Set(pendingApprovals.map((req) => req.conversationId).filter(Boolean)),
    [pendingApprovals],
  );
  const centerApprovalCovered = isCenterApprovalCovered(anyDrawerOpen, isCompactViewport, splitOpen, sidebarOpen);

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
        skillsOpen={skillsOpen}
        onToggleSkills={toggleSkillsDrawer}
        schedulesOpen={schedulesOpen}
        onToggleSchedules={toggleSchedulesDrawer}
        tasksOpen={tasksOpen}
        onToggleTasks={toggleTasksDrawer}
        pluginsOpen={pluginsDrawerOpen}
        onTogglePluginsDrawer={togglePluginsDrawer}
        diagnosticsOpen={diagnosticsOpen}
        onToggleDiagnostics={toggleDiagnosticsDrawer}
        monitorOpen={monitorOpen}
        onToggleMonitor={toggleMonitorDrawer}
        feedbackOpen={feedbackOpen}
        onToggleFeedback={toggleFeedbackDrawer}
        workflowsOpen={workflowsDrawerOpen}
        onToggleWorkflows={toggleWorkflowsDrawer}
        rulesOpen={rulesDrawerOpen}
        onOpenRules={openRulesDrawer}
        rolesOpen={rolesDrawerOpen}
        onOpenRoles={openRolesDrawer}
        activeSshProfile={activeSshProfile}
        sshOpen={sshDrawerOpen}
        onToggleSshDrawer={toggleSshDrawer}
        splitOpen={splitOpen}
        splitTab={splitTab}
        hasReadyArtifact={artifact !== null}
        dirtyDiffCount={workspaceDirtyCount}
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
          runningConversationIds={runningConversationIds}
          approvalConversationIds={approvalConversationIds}
          searchQuery={searchQuery}
          onSearchChange={setSearchQuery}
          onSelectConversation={(id) => void loadConversationTree(id)}
          onNewChat={(presetId) => void handleNewChat(presetId)}
          onDeleteConversation={(id) => void handleDeleteConversation(id)}
          onRenameConversation={(id, title) =>
            void handleRenameConversation(id, title)
          }
          onExportConversation={(id) => void handleExportConversation(id)}
          onUpdateConversationTags={handleUpdateConversationTags}
          onOpenSkillsDrawer={openSkillsDrawerExclusive}
          onOpenMemoryDrawer={toggleMemoryDrawer}
          onOpenPluginsDrawer={togglePluginsDrawer}
          onOpenSshDrawer={toggleSshDrawer}
          presets={presets}
          activePresetId={selectedPresetId}
          onSelectPreset={(preset) => void handleSelectPreset(preset)}
          onClearPreset={() => void handleClearPreset()}
        />

        {/* Center Chat Canvas */}
        <main className="flex-1 min-w-0 h-full flex flex-col bg-canvas workspace-ambient relative">
          <WorkspaceBar
            conversationId={activeConvId}
            onWorkspaceChanged={() => {
              if (activeConvId) void loadConversationTree(activeConvId);
              void refreshConversations();
            }}
            onOpenDiffDrawer={toggleWorkspaceDrawer}
            onOpenTerminal={() => {
              if (!splitOpen || splitTab !== "terminal") handleToggleSplit("terminal");
            }}
          />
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
          onOpenSettings={() => { closeAllOverlays(); setSettingsDrawerOpen(true); }}
          onSwitchBranch={(parentId, childId) => void handleSwitchBranch(parentId, childId)}
          onRetryWithModel={(assistantId, modelId) => void handleRetryWithModel(assistantId, modelId)}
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

          {!centerApprovalCovered && pendingApprovals.length > 0 && (
            <div className="shrink-0 px-3 sm:px-6 pt-2">
              <HitlApprovalBanner
                docked
                approvals={pendingApprovals}
                onResolve={(reqId, approved, decision) => void handleResolveApproval(reqId, approved, decision)}
              />
            </div>
          )}

          <Composer
            value={prompt}
            onChange={setPrompt}
            inputRef={composerInputRef}
            activeModel={activeModel}
            attachments={attachments}
            onAddAttachments={(files) => setAttachments((prev) => [...prev, ...files])}
            onRemoveAttachment={(id) => setAttachments((prev) => prev.filter((a) => a.id !== id))}
            enableBrowser={enableBrowser}
            onToggleBrowser={() => setEnableBrowser((v) => !v)}
            activePreset={activePreset}
            presets={presets}
            spaces={spaces}
            onSelectPreset={(preset) => void handleSelectPreset(preset)}
            onClearPreset={() => void handleClearPreset()}
            onOpenSkillsDrawer={openSkillsDrawerExclusive}
            onSelectSpace={(spaceId) => { setActiveSpaceId(spaceId); setSplitTab("browser"); setSplitOpen(true); }}
            isStreaming={isStreaming}
            isEnhancing={isEnhancing}
            harnessPhase={harnessPhase}
            phaseDetail={phaseDetail}
            onEnhancePrompt={() => void handleEnhancePrompt()}
            onSend={() => void handleSend()}
            onCancel={() => void handleCancel()}
            permissionMode={activePermissionMode}
            onChangePermissionMode={(mode) => void handleChangePermissionMode(mode)}
            dismissPopovers={anyDrawerOpen}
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
          sidebarOpen={sidebarOpen}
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
          activeConvId={activeConvId}
          workspaceCwd={activeWorkspaceCwd}
          workspaceBranch={activeWorkspaceBranch}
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
          pendingApprovals={[]}
          onResolveApproval={(reqId, approved, decision) => void handleResolveApproval(reqId, approved, decision)}
        />
      </div>

      {/* Floating Approval Banner (z-[70]) when any drawer or compact overlay covers the center docked bar */}
      {centerApprovalCovered && (
        <HitlApprovalBanner
          floating
          approvals={pendingApprovals}
          onResolve={(reqId, approved, decision) => void handleResolveApproval(reqId, approved, decision)}
        />
      )}

      <AppDrawers
        modelPaletteOpen={modelPaletteOpen}
        onCloseModelPalette={() => setModelPaletteOpen(false)}
        catalogModels={catalogModels}
        selectedModelId={selectedModelId}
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
        budgetDrawerOpen={budgetDrawerOpen}
        onCloseBudgetDrawer={() => setBudgetDrawerOpen(false)}
        activeConvId={activeConvId}
        treeView={treeView}
        onToggleMute={(msgId, muted) => void handleToggleMute(msgId, muted)}
        onCompactHistory={handleCompactHistory}
        onListCompactionSegments={handleListCompactionSegments}
        onRestoreCompactedSegment={handleRestoreCompactedSegment}
        sshDrawerOpen={sshDrawerOpen}
        onCloseSshDrawer={() => setSshDrawerOpen(false)}
        sshProfiles={sshProfiles}
        activeSshProfileId={activeSshProfileId}
        onSelectSshProfile={setActiveSshProfileId}
        onListSshConfigAliases={handleListSshConfigAliases}
        onSaveSshProfile={handleSaveSshProfile}
        onDeleteSshProfile={handleDeleteSshProfile}
        onConnectSshProfile={handleConnectSshProfile}
        onDisconnectSshProfile={handleDisconnectSshProfile}
        onExecuteSshCommand={handleExecuteSshCommand}
        onCancelActiveRun={activeRunId ? handleCancel : undefined}
        onFetchOffloadedRef={handleFetchOffloadedRef}
        settingsDrawerOpen={settingsDrawerOpen}
        onCloseSettingsDrawer={() => {
          setSettingsDrawerOpen(false);
          useChatStore.getState().clearPendingGatewaySend();
        }}
        settingsFocusApiKeyNonce={settingsFocusApiKeyNonce}
        showGatewaySendGuide={hasPendingGatewaySend}
        config={config}
        theme={theme}
        onThemeChange={setTheme}
        themePreset={preset}
        onThemePresetChange={setPreset}
        onSaveConfig={handleSaveConfig}
        onTestConnection={handleTestConnection}
        memoryDrawerOpen={memoryDrawerOpen}
        onCloseMemoryDrawer={() => setMemoryDrawerOpen(false)}
        rulesDrawerOpen={rulesDrawerOpen}
        onOpenRulesDrawer={openRulesDrawer}
        onCloseRulesDrawer={() => setRulesDrawerOpen(false)}
        rolesDrawerOpen={rolesDrawerOpen}
        onOpenRolesDrawer={openRolesDrawer}
        onCloseRolesDrawer={() => setRolesDrawerOpen(false)}
        pluginsDrawerOpen={pluginsDrawerOpen}
        onOpenPluginsDrawer={openPluginsDrawer}
        onClosePluginsDrawer={() => setPluginsDrawerOpen(false)}
        workspaceDrawerOpen={workspaceDrawerOpen}
        onCloseWorkspaceDrawer={() => setWorkspaceDrawerOpen(false)}
        workflowsDrawerOpen={workflowsDrawerOpen}
        onCloseWorkflowsDrawer={() => setWorkflowsDrawerOpen(false)}
        onSelectConversation={(id) => void loadConversationTree(id)}
        onWorkflowChanged={() => handleWorkflowChanged()}
        selectedPresetId={selectedPresetId}
        onApplySkill={handleApplySkillFromDrawer}
        onSkillsChanged={handleSkillsChanged}
        showToast={showToast}
        toast={toast}
        onDismissToast={() => setToast(null)}
        onInspectRun={(runId) => void openDiagnosticsForRun(runId)}
        onReportErrorView={handleReportErrorView}
        onOpenSettingsFromToast={openSettingsForGateway}
        onReportFromDiagnostics={handleReportFromDiagnostics}
        onInspectHotspot={handleInspectHotspot}
        onReportHotspot={handleReportHotspot}
        onOpenFeedbackInbox={handleOpenFeedbackInbox}
        webAuthNotice={webAuthNotice}
        onWebAuthUnlocked={() => { setToast(null); handleWebAuthUnlocked(); }}
      />
    </div>
  );
}
export default App;
