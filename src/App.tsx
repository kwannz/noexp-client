import { useBrowserWorkspaceState } from "@/app/browserWorkspaceState";
import { WorkspacePanelHeader } from "@/app/WorkspacePanelHeader";
import { useCallback, useEffect, useMemo, useRef, useState, type SetStateAction } from "react";
import type {
  AskRequest,
  Attachment,
  BrowserSpaceState,
  ConversationTreeView,
  GlobalConfig,
  Skill,
  SshHostSummary,
} from "@/core/bindings";
import type { ArtifactPreview } from "@/core/artifacts";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import {
  selectRunningConversationIds,
  useRunStore,
} from "@/core/runStore";
import { ipc, isGatewayConfigured } from "@/core/transport";
import { showMainWelcome, WorkspaceHomeActions } from "@/app/WorkspaceHome";
import { useLayoutStore } from "@/core/layoutStore";
import { useSkillsCatalog } from "@/core/skillsCatalog";
import { canSwapPanels } from "@/core/layoutModel";
import { useTheme } from "@/core/theme";
import { extractErrorMessage } from "@/ui/utils";
import { type ToastMessage } from "@/app/ErrorToast";
import { requestSettingsClose } from "@/features/settings/SettingsDrawer";
import { AppDrawers } from "@/app/AppDrawers";
import { DualRegionContainer } from "@/app/DualRegionContainer";
import { useGlobalShortcuts } from "@/app/useGlobalShortcuts";
import { useRunEvents } from "@/app/useRunEvents";
import { useLayoutOverlays } from "@/app/useLayoutOverlays";
import { isCenterApprovalCovered } from "@/core/layoutModel";
import { useModelCatalog } from "@/app/useModelCatalog";
import { useWebSessionBridge } from "@/app/useWebSessionBridge";
import { useCodeWorkspaceActions } from "@/app/useCodeWorkspaceActions";
import { useWorkspaceActions, type MainChatSelection } from "@/app/useWorkspaceActions";
import { TopNav } from "@/app/TopNav";
import { Sidebar } from "@/features/sidebar/Sidebar";
import { ChatWorkspace } from "@/app/ChatWorkspace";
import { usePreviewSelection } from "@/app/usePreviewSelection";
import { useSideChat } from "@/app/useSideChat";
import { useConversationList } from "@/app/conversationList";
import { mainConversations, selectChatDraft, useChatStore } from "@/features/chat/store";
import { WorkspaceEnvironment } from "@/app/WorkspaceEnvironment";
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
  const { theme, resolvedTheme, preset, setTheme, setPreset, toggleQuickTheme } =
    useTheme();

  // Core domain state
  const [config, setConfig] = useState<GlobalConfig | null>(null);
  const presets = useSkillsCatalog((s) => s.skills);
  const conversations = useConversationList((s) => s.conversations);
  const searchQuery = useConversationList((s) => s.query);
  const setSearchQuery = useConversationList((s) => s.setQuery);
  const [mainSelection, setMainSelection] = useState<MainChatSelection>({ phase: "loading", id: null });
  const activeConvId = mainSelection.id;
  const bootstrapError = mainSelection.phase === "failed" ? describeAppError(mainSelection.error, t) : null;
  const selectionRef = useRef(mainSelection);
  selectionRef.current = mainSelection;
  const activeConvIdRef = useRef<string | null>(null);
  activeConvIdRef.current = activeConvId;
  const treeView = useChatStore((state) => activeConvId ? state.trees[activeConvId] ?? null : null);
  const setTreeView = useCallback((update: SetStateAction<ConversationTreeView | null>, conversationId?: string) => {
    const id = conversationId ?? (typeof update === "function" ? activeConvIdRef.current : update?.conversation.id ?? activeConvIdRef.current);
    if (id) useChatStore.getState().updateTree(update, id);
  }, []);
  const [selectedPresetId, setSelectedPresetId] = useState<string | null>(null);
  const [skillsOwner, setSkillsOwner] = useState<string | null>(null);
  const drawerSkillId = useChatStore((state) => skillsOwner ? state.trees[skillsOwner]?.conversation.skillId ?? null : selectedPresetId);

  // Composer state
  const draft = useChatStore((state) => selectChatDraft(state, activeConvId));
  const prompt = draft.text;
  const updateDraft = useChatStore((state) => state.updateDraft);
  const setPrompt = useCallback((update: SetStateAction<string>) => {
    updateDraft(activeConvId, (d) => ({ text: typeof update === "function" ? update(d.text) : update }));
  }, [activeConvId, updateDraft]);
  const setAttachments = useCallback((update: SetStateAction<Attachment[]>) => {
    updateDraft(activeConvId, (d) => ({ attachments: typeof update === "function" ? update(d.attachments) : update }));
  }, [activeConvId, updateDraft]);
  const composerInputRef = useRef<HTMLTextAreaElement | null>(null);

  // Streaming & Run Lifecycle state (single source of truth driven by sequenced backend events, M4)
  const runStoreRuns = useRunStore((s) => s.runs);
  const runningConversationIds = useMemo(
    () => selectRunningConversationIds(runStoreRuns),
    [runStoreRuns],
  );
  const sideInputRef = useRef<HTMLTextAreaElement | null>(null);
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
  const { spaces, setSpaces, activeSpaceId, setActiveSpaceId, lastExecResult, setLastExecResult } = useBrowserWorkspaceState(
    activeConvId, treeView?.conversation.id === activeConvId ? treeView.conversation.browserSpaceId ?? null : null,
  );
  const [pendingApprovals, setPendingApprovals] = useState<AskRequest[]>([]);
  const [sshProfiles, setSshProfiles] = useState<SshHostSummary[]>([]);
  const [activeSshProfileId, setActiveSshProfileId] = useState<string | null>(null);
  // A local web server shown in the preview. `owner` is the task whose terminal printed it, so it
  // stays with that task; a forwarded SSH port has no owner and shows for every task.
  const [localPreview, setLocalPreview] = useState<{ url: string; owner: string | null } | null>(null);
  const localPreviewUrl = localPreview && (localPreview.owner === null || localPreview.owner === activeConvId)
    ? localPreview.url : null;

  // Non-disruptive toast state (auto-dismiss & hover pause owned by ErrorToast)
  const [toast, setToast] = useState<ToastMessage | null>(null);
  const toastSeqRef = useRef(0);
  const [fanoutLauncherOpen, setFanoutLauncherOpen] = useState(false);
  const [folderPickerOpen, setFolderPickerOpen] = useState(false);
  const [settingsFocusApiKeyNonce, setSettingsFocusApiKeyNonce] = useState(0);
  const hasPendingGatewaySend = useChatStore((s) => Object.keys(s.pendingGatewaySends).length > 0);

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

  const { models, isSyncingModels, catalogStatus, catalogError, handleSyncModels, resetCatalog } =
    useModelCatalog(showToast);
  // GW-MODELS: the model shown and changed is the open chat's own; with no chat, the default.
  const activeModelId = treeView?.conversation.activeModel ?? config?.defaultModel ?? null;
  const activeModel = models.find((model) => model.id === activeModelId) ?? null;

  const showPreviewError = useCallback((err: unknown) => showToast(extractErrorMessage(err), "error", { err }), [showToast]);
  const { owner: previewOwnerId, versions: conversationArtifacts, artifact, autoOwner, choose: choosePreview,
    forget: forgetPreview, reconcile: reconcilePreviews } = usePreviewSelection(activeConvId, showPreviewError);
  const autoPreviewOwnerRef = useRef(autoOwner);
  autoPreviewOwnerRef.current = autoOwner;
  const side = useSideChat(activeConvId, showToast);
  const sideId = side.current?.id ?? null;
  const sideAvailable = !!sideId || side.isOpening;
  const pane = narrowActivePane === "side" && !sideAvailable ? "chat" : narrowActivePane;
  const dockOpen = splitOpen || sideAvailable;
  const overlaysCoverChat = anyDrawerOpen || modelPaletteOpen || (isCompactViewport && sidebarOpen);
  useEffect(() => {
    useChatStore.getState().retainTrees([activeConvId, sideId, previewOwnerId, ...runningConversationIds]);
  }, [activeConvId, sideId, previewOwnerId, runningConversationIds]);
  const actions = useWorkspaceActions({
    config,
    setConfig,
    presets,
    activeConvId,
    setMainSelection,
    treeView,
    setTreeView,
    selectedPresetId,
    setSelectedPresetId,
    setPrompt,
    setAttachments,
    spaces,
    setSpaces,
    setActiveSpaceId,
    setLastExecResult,
    choosePreview, forgetPreview,
    setSplitTab,
    setSplitOpen,
    setPendingApprovals,
    setSshProfiles,
    activeSshProfileId,
    setActiveSshProfileId,
    handleSyncModels,
    resetCatalog,
    onOpenSettingsForGateway: openSettingsForGateway,
    focusComposer,
    showToast,
  });

  const {
    refreshConversations,
    loadConversationTree,
    handleNewChat,
    handleAllocateSpace,
    handleSelectPreset,
    handleCompactHistory,
    handleListCompactionSegments,
    handleRestoreCompactedSegment,
    handleDeleteConversation,
    handleRenameConversation,
    handleExportConversation,
    handleAskFixError,
    handleSend,
    handleSaveConfig,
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
  } = actions;

  const {
    webAuthNotice,
    bootstrapNonce,
    reloadSession,
    handleReportErrorView,
    handleReportFromDiagnostics,
    handleReportHotspot,
    handleInspectHotspot,
    handleOpenFeedbackInbox,
  } = useWebSessionBridge({
    activeConvIdRef,
    setPendingApprovals,
    setSpaces,
  });

  const openSkillsFor = (owner: string | null) => {
    setSkillsOwner(owner);
    openDrawerExclusive("skills");
  };
  const skillsOwnerIsCurrent = mainSelection.phase === "ready" && (skillsOwner === activeConvId || (skillsOwner !== null && skillsOwner === sideId));
  useEffect(() => {
    if (activeDrawer === "skills" && !skillsOwnerIsCurrent) handleCloseDrawer();
  }, [activeDrawer, skillsOwnerIsCurrent, handleCloseDrawer]);

  const handleApplySkillFromDrawer = (skill: Skill) => {
    if (!skillsOwnerIsCurrent) return;
    void handleSelectPreset(skill, skillsOwner);
    handleCloseDrawer();
    if (skillsOwner && skillsOwner === sideId && isCompactViewport) setNarrowActivePane("side");
  };

  const handleSelectModel = useCallback(
    async (modelId: string) => {
      const convId = activeConvIdRef.current;
      if (!convId) return;
      try {
        const updated = await ipc.updateConversationModel(convId, modelId);
        if (!updated) return;
        useConversationList.getState().patch(updated.id, updated);
        setTreeView((prev) =>
          prev && prev.conversation.id === updated.id
            ? { ...prev, conversation: updated }
            : prev,
        );
        showToast(t("models.switchedToast", { model: models.find((m) => m.id === modelId)?.name ?? modelId }));
      } catch (err) {
        showToast(extractErrorMessage(err), "error", { err });
      }
    },
    [models, setTreeView, showToast, t],
  );

  const handleUpdateConversationTags = useCallback(
    async (convId: string, tags: string[]) => {
      try {
        const updated = await ipc.updateConversationTags(convId, tags);
        useConversationList.getState().patch(updated.id, updated);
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
    const startingSelection = selectionRef.current;
    (async () => {
      try {
        const [cfg, , convs, , spcs, approvals, sshList] =
          await Promise.all([
            ipc.getConfig(),
            useSkillsCatalog.getState().refresh(),
            useConversationList.getState().listAll(),
            useConversationList.getState().refresh(),
            ipc.listBrowserSpaces().catch(() => [] as BrowserSpaceState[]),
            ipc.listPendingAsks().catch(() => [] as AskRequest[]),
            ipc.listSshProfiles().catch(() => [] as SshHostSummary[]),
          ]);
        if (!mounted) return;
        setConfig(cfg);
        resetCatalog(cfg);
        reconcilePreviews(convs);
        setSpaces(spcs);
        setPendingApprovals(approvals);
        setSshProfiles(sshList);
        if (sshList[0]) setActiveSshProfileId(sshList[0].id);

        if (isGatewayConfigured(cfg)) {
          void handleSyncModelsRef.current(true);
        }

        const roots = mainConversations(convs);
        if (roots.length > 0) {
          const preserved = roots.find((c) => c.id === startingSelection.id);
          const targetConvId = preserved ? preserved.id : roots[0].id;
          const view = await ipc.getConversationTree(targetConvId);
          if (!mounted || selectionRef.current !== startingSelection) return;
          setTreeView(view);
          setMainSelection({ phase: "ready", id: targetConvId });
          setSelectedPresetId(view.conversation.skillId);
        } else {
          const first = await ipc.createConversation({
            title: tRef.current("chat.newChatTitle"),
            skillId: null,
          });
          if (!mounted) return;
          await useConversationList.getState().refresh();
          const view = await ipc.getConversationTree(first.id);
          if (!mounted || selectionRef.current !== startingSelection) return;
          setTreeView(view);
          setMainSelection({ phase: "ready", id: first.id });
        }
      } catch (err) {
        if (mounted) {
          const error = extractErrorMessage(err);
          setMainSelection((selected) => selected === startingSelection && selected.phase === "loading"
            ? { phase: "failed", id: null, error: err } : selected);
          showToastRef.current(error, "error", { err });
        }
      }
    })();

    return () => {
      mounted = false;
    };
  }, [bootstrapNonce, resetCatalog]);

  // Search filter — skip initial mount, locale changes, and locked Web auth state
  useEffect(() => {
    if (searchQuery === prevSearchQueryRef.current) return;
    prevSearchQueryRef.current = searchQuery;
    if (webAuthNotice) return;
    const timer = window.setTimeout(() => {
      void refreshConversationsRef.current();
    }, 150);
    return () => window.clearTimeout(timer);
  }, [searchQuery, webAuthNotice]);

  const handleShortcutNewChat = useCallback(
    async () => { await handleNewChat(null); },
    [handleNewChat],
  );

  const toggleSettingsDrawer = useCallback(
    () => activeDrawer === "settings" ? requestSettingsClose() : toggleDrawerExclusive("settings"),
    [activeDrawer, toggleDrawerExclusive],
  );

  useGlobalShortcuts({
    modelPaletteOpen,
    setModelPaletteOpen,
    activeDrawer,
    onCloseDrawer: handleCloseDrawer,
    isCompactViewport,
    splitOpen: isCompactViewport ? pane !== "chat" && !sidebarOpen : dockOpen,
    setSplitOpen: () => { setNarrowActivePane("chat"); focusComposer(); },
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
    handleChangePermissionMode,
    handleToggleSplit,
    handleGroundingWarnings,
    handleRunFinishedForConv,
    handleWorkflowChanged,
    handleApproveInlinePlan,
    handleCancelInlinePlan,
    handleWorkspaceCreated,
  } = useCodeWorkspaceActions({
    activeConvId,
    treeView,
    config,
    anyDrawerOpen,
    isCompactViewport,
    splitOpen: splitOpen && (!isCompactViewport || pane === "workspace"),
    splitTab,
    spacesCount: spaces.length,
    setSplitTab,
    setSplitOpen,
    setSidebarOpen,
    closeAllOverlays,
    handleAllocateSpace,
    onRefreshConversation: async (id) => { await Promise.all([loadConversationTree(id, false), refreshConversations()]); },
    showToast,
  });

  const usageByConversation = useRunEvents({
    activeConvIdRef,
    setTreeView,
    setConfig,
    autoPreviewOwnerRef,
    setSplitTab,
    setSplitOpen,
    setPendingApprovals,
    setSpaces,
    setSshProfiles,
    showToast,
    approvalDeclinedText: t("toast.approvalRejected"),
    onGroundingWarnings: handleGroundingWarnings,
    onRunFinishedForConv: handleRunFinishedForConv,
  });

  const activeSshProfile = useMemo(
    () => sshProfiles.find((p) => p.id === activeSshProfileId) ?? sshProfiles[0] ?? null,
    [sshProfiles, activeSshProfileId],
  );
  const approvalConversationIds = useMemo(
    () => new Set(pendingApprovals.map((req) => req.conversationId).filter(Boolean)),
    [pendingApprovals],
  );
  const centerApprovalCovered = isCenterApprovalCovered(anyDrawerOpen || modelPaletteOpen, isCompactViewport, pane === "workspace", sidebarOpen);

  const visibleApprovals = new Set(isCompactViewport
    ? [pane === "chat" ? activeConvId : pane === "side" ? sideId : null] : [activeConvId, sideId]);
  const floatingApprovals = pendingApprovals.filter((ask) => centerApprovalCovered || !visibleApprovals.has(ask.conversationId));

  return (
    <div className="h-dvh w-screen flex flex-col bg-canvas text-ink-primary overflow-hidden">
      {/* 52px Frosted-Glass Top Navbar */}
      {config?.gatewayMigrationNotice && <div role="status" className="flex items-center justify-between gap-2 bg-subtle px-4 py-2 text-xs text-ink-secondary">
        <span>{t("settings.gatewayMigrated")}</span>
        <button type="button" onClick={() => openDrawerExclusive("settings")} className="text-accent-warm">{t("settings.title")}</button>
      </div>}
      <TopNav
        sidebarOpen={sidebarOpen}
        sidebarSide={sidebarSide}
        onToggleSidebar={toggleSidebar}
        activeModelId={activeModelId}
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
        onToggleSkills={() => { setSkillsOwner(activeConvId); toggleDrawerExclusive("skills"); }}
        tasksOpen={activeDrawer === "tasks"}
        onToggleTasks={() => toggleDrawerExclusive("tasks")}
        pluginsOpen={activeDrawer === "plugins"}
        onTogglePluginsDrawer={() => toggleDrawerExclusive("plugins")}
        diagnosticsOpen={activeDrawer === "diagnostics"}
        onToggleDiagnostics={toggleDiagnosticsDrawer}
        activeSshProfile={activeSshProfile}
        sshOpen={activeDrawer === "ssh"}
        onToggleSshDrawer={() => toggleDrawerExclusive("ssh")}
        splitOpen={splitOpen && (!isCompactViewport || pane === "workspace")}
        hasReadyArtifact={artifact !== null}
        onToggleSplit={() => handleToggleSplit()}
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
              runningConversationIds={runningConversationIds}
              approvalConversationIds={approvalConversationIds}
              onOpenMemoryDrawer={() => openDrawerExclusive("memory")}
              onOpenPluginsDrawer={() => openDrawerExclusive("plugins")}
              onOpenSshDrawer={() => openDrawerExclusive("ssh")}
              searchQuery={searchQuery}
              onSearchChange={setSearchQuery}
              onSelectConversation={(id) => void loadConversationTree(id)}
              onNewChat={() => void handleNewChat()}
              onNewChatInWorkspace={(root) => void handleNewChat(null, false, root)}
              onDeleteConversation={(id) => void handleDeleteConversation(id)}
              onRenameConversation={(id, title) =>
                void handleRenameConversation(id, title)
              }
              onExportConversation={(id) => void handleExportConversation(id)}
              onUpdateConversationTags={handleUpdateConversationTags}
              onOpenSkillsDrawer={() => openSkillsFor(activeConvId)}
            />
          );
          const allowSwap = canSwapPanels(viewportTier) && dockOpen;
          const commonChat = {
            actions, config, presets, spaces, gatewayConnected, gatewayHostLabel, groundingWarningsByMessage, showToast,
            dismissPopovers: anyDrawerOpen || modelPaletteOpen,
            approvals: centerApprovalCovered ? [] : pendingApprovals,
            onPreviewArtifact: (artifact: ArtifactPreview) => { setLocalPreview(null); actions.handlePreviewArtifact(artifact); },
            onOpenSettings: () => openDrawerExclusive("settings"),
            onOpenSkillsDrawer: openSkillsFor,
          };
          const welcome = showMainWelcome({
            tree: treeView, owner: activeConvId, ready: mainSelection.phase === "ready",
            running: activeConvId !== null && runningConversationIds.has(activeConvId),
            approval: pendingApprovals.length > 0 || activeWorkflow?.stage === "awaiting_approval",
            toolsOpen: dockOpen,
          });
          const chatPane = (
            <main
              key="panel-chat"
              data-workspace-home={welcome || undefined}
              style={{ contain: "layout style" }}
              className="flex-1 min-w-0 h-full flex flex-col bg-canvas workspace-ambient relative"
            >
              <WorkspacePanelHeader compact canSwap={allowSwap} onSwap={swapPanels}
                  swapTestId="chat-swap-btn" actions={
                    <button type="button" disabled={mainSelection.phase !== "ready" || !activeConvId || side.isOpening} onClick={() => void side.open()}
                      className="rounded-md px-2 py-1 text-xs text-ink-secondary hover:bg-subtle">{t("side.open")}</button>
                  }
                  onPointerDown={allowSwap ? (e) => startPanelHeaderDrag(layout.placement.chat, e) : undefined}>
                  <span className="text-[11.5px] font-medium text-ink-secondary truncate">
                    {treeView?.conversation.title || t("layout.chatPaneTitle")}
                  </span>
                </WorkspacePanelHeader>
              <WorkspaceEnvironment welcome={welcome}
                onWorkspaceCreated={handleWorkspaceCreated}
                conversationId={activeConvId} workspaceRoot={activeWorkspaceCwd} folderPickerOpen={folderPickerOpen}
                onFolderPickerChange={setFolderPickerOpen}
                onRequireConversation={async (forceNew = false) => forceNew ? await handleNewChat(null, true) : activeConvId || await handleNewChat()}
                onWorkspaceChanged={(id) => { void loadConversationTree(id, false); }}
                onOpenPane={(tab) => { setSplitTab(tab); setSplitOpen(true); }}
                onOpenFanout={() => setFanoutLauncherOpen(true)}
              />
              {!splitOpen && (
                <FanoutComparisonBar
                  conversationId={activeConvId}
                  onWorkspaceMutated={() => {
                    if (activeConvId) void loadConversationTree(activeConvId, false);
                  }}
                  className="mx-3 mt-2"
                />
              )}
              {mainSelection.phase === "loading" ? (
                <div role="status" className="flex flex-1 items-center justify-center text-sm text-ink-secondary">{t("common.loading")}</div>
              ) : bootstrapError ? (
                <div role="alert" className="m-auto flex max-w-md flex-col items-center gap-3 p-4 text-center text-sm">
                  <p>{bootstrapError.summary}</p>
                  <p className="text-ink-secondary">{bootstrapError.nextStep}</p>
                  <button type="button" className="rounded-md border border-hairline px-3 py-1" onClick={() => {
                    setMainSelection({ phase: "loading", id: null });
                    reloadSession();
                  }}>{t("chat.retry")}</button>
                </div>
              ) : <ChatWorkspace key={activeConvId ?? ""} {...commonChat} conversationId={activeConvId}
                welcomeActions={welcome ? <WorkspaceHomeActions bound={Boolean(activeWorkspaceCwd)}
                  onFiles={() => {
                    if (!activeWorkspaceCwd) { setFolderPickerOpen(true); return; }
                    setSplitTab("files"); setSplitOpen(true);
                  }}
                  onWorkflow={() => {
                    useLayoutStore.getState().setTasksTab("workflows");
                    openDrawerExclusive("tasks");
                  }} /> : undefined}
                selectedPresetId={selectedPresetId} inputRef={composerInputRef}
                autoFocus={isCompactViewport && pane === "chat" && !overlaysCoverChat}
                usage={activeConvId ? usageByConversation[activeConvId] ?? null : null}
                onForkFromMessage={(messageId) => void side.open({ messageId })}
                onSelectSpace={(id) => { setActiveSpaceId(id); setSplitTab("browser"); setSplitOpen(true); }}
                onChangePermissionMode={(mode) => void handleChangePermissionMode(mode)}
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
              />}
            </main>
          );

          const workspacePane = (
            <SplitWorkspace
              key="panel-workspace"
              open={splitOpen && (!isCompactViewport || pane === "workspace")}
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
              onTabChange={setSplitTab}
              onClose={() => setSplitOpen(false)}
              onBrowserNotice={showToast}
              activeConvId={activeConvId}
              workspaceCwd={activeWorkspaceCwd}
              workspaceBranch={activeWorkspaceBranch}
              permissionMode={activePermissionMode}
              onOpenFolder={() => setFolderPickerOpen(true)}
              sideConversationId={side.isOpening ? null : sideId}
              onFileReference={(reference, owner) => {
                const toSide = owner === sideId;
                updateDraft(owner, (draft) => ({ text: draft.text ? `${draft.text}\n${reference}` : reference }));
                if (isCompactViewport) setNarrowActivePane(toSide ? "side" : "chat");
                const input = toSide ? sideInputRef : composerInputRef;
                requestAnimationFrame(() => input.current?.focus());
              }}
              onSendReviewAnnotations={(formatted) => {
                void handleSend(formatted);
                focusComposer();
              }}
              onReviewWorkspaceMutated={() => {
                if (activeConvId) {
                  void loadConversationTree(activeConvId, false);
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
                setLocalPreview(null);
                choosePreview(next);
              }}
              onAskFixError={(error) => {
                const owner = artifact?.conversationId ?? activeConvId;
                handleAskFixError(error, owner);
                if (owner && owner !== activeConvId) void side.open({ childId: owner });
                else if (isCompactViewport) setNarrowActivePane("chat");
              }}
              localPreviewUrl={localPreviewUrl}
              onOpenLocalPreview={(owner, url) => setLocalPreview({ url, owner })}
              onCloseLocalPreview={() => setLocalPreview(null)}
              pendingApprovals={[]}
              onResolveApproval={(reqId, approved, decision) =>
                void handleResolveApproval(reqId, approved, decision)
              }
              fanoutBar={
                <FanoutComparisonBar
                  conversationId={activeConvId}
                  onWorkspaceMutated={() => {
                    if (activeConvId) void loadConversationTree(activeConvId, false);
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
                narrowActivePane={pane}
                showPaneSwitcher={mainSelection.phase === "ready"}
                onNarrowPaneChange={(next) => {
                  if (next === "side" && !side.current) { void side.open(); return; }
                  setNarrowActivePane(next);
                  if (next === "chat") focusComposer();
                  if (next === "side") requestAnimationFrame(() => sideInputRef.current?.focus());
                }}
                regionsContainerRef={regionsContainerRef}
                isDraggingSplit={isDraggingSplit}
                dragSwapTargetRegion={dragSwapTargetRegion}
                onStartSplitDrag={startSplitDrag}
                onResetSplitWidth={resetSplitWidth}
                chatPane={chatPane}
                workspacePane={workspacePane}
                openSideAction={activeConvId && mainSelection.phase === "ready" &&
                  <button type="button" onClick={() => void side.open()} className="shrink-0 border-t border-hairline bg-surface px-3 py-2 text-left text-xs text-ink-secondary hover:bg-subtle">{t("side.open")}</button>}
                sidePane={side.current ? <section aria-label={t("side.title")} className="flex h-full w-full min-w-0 flex-col bg-canvas">
                    <div className="flex h-10 shrink-0 items-center gap-2 border-b border-hairline px-2 text-xs">
                      <strong className="shrink-0">{t("side.title")}</strong>
                      <select aria-label={t("side.history")} value={side.current.id} disabled={side.isOpening}
                        onChange={(e) => void side.open({ childId: e.target.value })} className="min-w-0 flex-1 rounded bg-surface">
                        {side.current.children.map((child) => (
                          <option key={child.id} value={child.id}>{child.title.replace(/ \(Fork\)$/, ` · ${t("side.title")}`)}</option>
                        ))}
                      </select>
                      <button type="button" disabled={side.isOpening} className="shrink-0 hover:text-ink-primary"
                        onClick={() => void side.open({ create: true })}>{t("side.new")}</button>
                      <button type="button" aria-label={t("side.close")} className="shrink-0 px-1 text-base" onClick={() => { side.close(); setNarrowActivePane("chat"); focusComposer(); }}>×</button>
                    </div>
                    <ChatWorkspace key={side.current.id} {...commonChat} conversationId={side.current.id}
                      inputRef={sideInputRef} autoFocus={isCompactViewport && pane === "side" && !overlaysCoverChat}
                      usage={usageByConversation[side.current.id] ?? null}
                      onReturnToParent={(text) => void actions.handleSend(text, { conversationId: activeConvId, returnToParent: true })} />
                  </section> : side.isOpening && <div role="status" className="m-auto p-4 text-xs text-ink-secondary">{t("common.loading")}</div>}
              />
              {sidebarSide === "right" && sidebarNode}
            </>
          );
        })()}
      </div>

      {/* Floating Approval Banner (z-[60]) when right split pane is collapsed OR any z-50 drawer is open */}
      {floatingApprovals.length > 0 && (
        <AskBanner
          floating
          approvals={floatingApprovals}
          onResolve={(reqId, approved, decision) => void handleResolveApproval(reqId, approved, decision)}
        />
      )}

      <AppDrawers
        onCloseDrawer={handleCloseDrawer}
        onOpenRulesDrawer={() => openDrawerExclusive("rules")}
        onOpenRolesDrawer={() => openDrawerExclusive("roles")}
        onOpenPluginsDrawer={() => openDrawerExclusive("plugins")}
        catalogModels={models}
        activeModelId={activeModelId}
        canChooseModel={activeConvId !== null}
        onSelectModel={(modelId) => void handleSelectModel(modelId)}
        modelCatalogStatus={catalogStatus}
        modelCatalogError={catalogError}
        onOpenSettings={() => openDrawerExclusive("settings")}
        onSyncModels={() => handleSyncModels(false)}
        isSyncingModels={isSyncingModels}
        activeConvId={activeConvId}
        treeView={treeView}
        onToggleMute={(msgId, muted) => void actions.handleToggleMute(msgId, muted)}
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
          setLocalPreview({ url: `http://127.0.0.1:${localPort}`, owner: null });
          setSplitTab("preview");
          setSplitOpen(true);
          handleCloseDrawer();
        }}
        onExecuteSshCommand={handleExecuteSshCommand}
        onFetchOffloadedRef={handleFetchOffloadedRef}
        settingsFocusApiKeyNonce={settingsFocusApiKeyNonce}
        showGatewaySendGuide={hasPendingGatewaySend}
        config={config}
        theme={theme}
        onThemeChange={setTheme}
        themePreset={preset}
        onThemePresetChange={setPreset}
        onSaveConfig={handleSaveConfig}
        onTestConnection={ipc.testGatewayConnection}
        onWorkflowChanged={() => handleWorkflowChanged()}
        selectedPresetId={drawerSkillId}
        onApplySkill={handleApplySkillFromDrawer}
        showToast={showToast}
        toast={toast}
        onDismissToast={() => setToast(null)}
        onInspectRun={openDiagnosticsForRun}
        onReportErrorView={handleReportErrorView}
        onOpenSettingsFromToast={openSettingsForGateway}
        onReportFromDiagnostics={handleReportFromDiagnostics}
        onInspectHotspot={handleInspectHotspot}
        onReportHotspot={handleReportHotspot}
        onOpenFeedbackInbox={handleOpenFeedbackInbox}
        webAuthNotice={webAuthNotice}
        onWebAuthUnlocked={() => { setToast(null); reloadSession(); }}
      />
      <FanoutLauncherModal
        open={fanoutLauncherOpen}
        conversationId={activeConvId}
        initialPrompt={prompt}
        hasGitWorkspace={Boolean(activeWorkspaceCwd && activeWorkspaceBranch)}
        models={models}
        conversationModelId={treeView?.conversation.activeModel ?? null}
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
