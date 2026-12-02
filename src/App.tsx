import { logError } from "@/core/log";
import { keepSlideDraftsOf } from "@/core/slideDrafts";
import { readTabValue, writeTabValue } from "@/core/tabStorage";
import { useBrowserWorkspaceState } from "@/app/browserWorkspaceState";
import { WorkspacePanelHeader } from "@/app/WorkspacePanelHeader";
import { useCallback, useEffect, useMemo, useRef, useState, type SetStateAction } from "react";
import type {
  Attachment,
  ConversationTreeView,
  Skill,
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
import { StaleBuildBanner } from "@/app/StaleBuildBanner";
import { WorktreeCleanupNotice } from "@/app/WorktreeCleanupNotice";
import { AppDrawers } from "@/app/AppDrawers";
import { useShellStore, useShowToast } from "@/app/shellStore";
import { closeTool, openTool } from "@/app/toolRegistry";
import { ToolServicesContext, type ToolServices } from "@/app/toolServices";
import { ComputerControlIndicator } from "@/features/computer/ComputerControlIndicator";
import { DualRegionContainer } from "@/app/DualRegionContainer";
import { useGlobalShortcuts } from "@/app/useGlobalShortcuts";
import { useRunEvents } from "@/app/useRunEvents";
import { useLayoutOverlays } from "@/app/useLayoutOverlays";
import { isCenterApprovalCovered } from "@/core/layoutModel";
import { useModelCatalog } from "@/app/useModelCatalog";
import { useWebSessionBridge } from "@/app/useWebSessionBridge";
import { useCodeWorkspaceActions } from "@/app/useCodeWorkspaceActions";
import { useWorkspaceActions } from "@/app/useWorkspaceActions";
import { TopNav } from "@/app/TopNav";
import { SidebarFooter, SidebarMoreMenu, SidebarToolRows } from "@/app/SidebarNav";
import { LanModeNotice } from "@/app/LanModeNotice";
import { Sidebar } from "@/features/sidebar/Sidebar";
import { GlobalSearch } from "@/features/sidebar/GlobalSearch";
import { useSshStore } from "@/features/ssh/store";
import { loopbackPreviewUrl } from "@/core/loopbackPreview";
import { ChatWorkspace } from "@/app/ChatWorkspace";
import { usePreviewSelection } from "@/app/usePreviewSelection";
import { useSideChat } from "@/app/useSideChat";
import { useConversationList } from "@/app/conversationList";
import { mainConversations, selectChatDraft, useChatStore } from "@/features/chat/store";
import { keepAttachmentCountsOf } from "@/features/chat/attachmentsAtReload";
import { WorkspaceEnvironment } from "@/app/WorkspaceEnvironment";
import { PlanApprovalCard } from "@/features/workflows/PlanApprovalCard";
import { usePendingAsks } from "@/features/ask/store";
import { AskLoadError } from "@/features/ask/AskLoadError";
import { FanoutComparisonBar } from "@/features/fanout/FanoutComparisonBar";
import { GroupMembersBar } from "@/features/chat/GroupMembersBar";
import { useGroupStore } from "@/features/chat/groupStore";
import { FanoutLauncherModal } from "@/features/fanout/FanoutLauncherModal";
import {
  AskBanner,
  FANOUT_LAUNCH_TAB,
  SplitWorkspace,
} from "@/app/SplitWorkspace";

/** CREAO-11: the main chat this tab shows, so a reload of the same tab reopens it. */
const OPEN_CHAT_KEY = "noexp-tab-open-chat";

export function App() {
  const { t } = useI18n();
  const { theme, resolvedTheme, preset, setTheme, setPreset, toggleQuickTheme } =
    useTheme();

  // Core domain state
  const config = useShellStore((s) => s.config);
  const setConfig = useShellStore((s) => s.setConfig);
  const presets = useSkillsCatalog((s) => s.skills);
  const conversations = useConversationList((s) => s.conversations);
  const searchQuery = useConversationList((s) => s.query);
  const setSearchQuery = useConversationList((s) => s.setQuery);
  const listedQuery = useConversationList((s) => s.listedQuery);
  const searchFailure = useConversationList((s) => s.failure);
  const mainSelection = useShellStore((s) => s.mainSelection);
  const setMainSelection = useShellStore((s) => s.setMainSelection);
  const activeConvId = mainSelection.id;
  const bootstrapError = mainSelection.phase === "failed" ? describeAppError(mainSelection.error, t) : null;
  const selectionRef = useRef(mainSelection);
  selectionRef.current = mainSelection;
  const activeConvIdRef = useRef<string | null>(null);
  activeConvIdRef.current = activeConvId;
  const openChatMemoryFailed = useRef(false);
  useEffect(() => {
    if (mainSelection.phase !== "ready" || !mainSelection.id) return;
    if (writeTabValue(OPEN_CHAT_KEY, mainSelection.id) || openChatMemoryFailed.current) return;
    openChatMemoryFailed.current = true;
    useShellStore.getState().notify("info", t("app.tabMemoryFailed"));
  }, [mainSelection, t]);
  const treeView = useChatStore((state) => activeConvId ? state.trees[activeConvId] ?? null : null);
  const setTreeView = useCallback((update: SetStateAction<ConversationTreeView | null>, conversationId?: string) => {
    const id = conversationId ?? (typeof update === "function" ? activeConvIdRef.current : update?.conversation.id ?? activeConvIdRef.current);
    if (id) useChatStore.getState().updateTree(update, id);
  }, []);
  const [selectedPresetId, setSelectedPresetId] = useState<string | null>(null);
  const skillsOwner = useShellStore((s) => s.skillsOwner);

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
    toggleModelPalette,
    toggleSidebar,
  } = useLayoutOverlays();

  // Right split pane & SSH data
  const {
    spaces, setSpaces, spacesError, loadSpaces, activeSpaceId, setActiveSpaceId, lastExecResult, setLastExecResult,
  } = useBrowserWorkspaceState(
    activeConvId, treeView?.conversation.id === activeConvId ? treeView.conversation.browserSpaceId ?? null : null,
  );
  const pendingApprovals = usePendingAsks((s) => s.asks);
  const setPendingApprovals = usePendingAsks((s) => s.setAsks);
  // A local web server shown in the preview. `owner` is the task whose terminal printed it, so it
  // stays with that task; a forwarded SSH port has no owner and shows for every task.
  const [localPreview, setLocalPreview] = useState<{ url: string; owner: string | null } | null>(null);
  const localPreviewUrl = localPreview && (localPreview.owner === null || localPreview.owner === activeConvId)
    ? localPreview.url : null;

  const [fanoutLauncherOpen, setFanoutLauncherOpen] = useState(false);
  const [folderPickerOpen, setFolderPickerOpen] = useState(false);
  // CREAO-01: the global search dialog edits the conversation list's query; closing it clears the query.
  const [searchOpen, setSearchOpen] = useState(false);
  const focusComposer = useCallback(() => {
    requestAnimationFrame(() => composerInputRef.current?.focus());
  }, []);

  const showToast = useShowToast();
  // On a narrow screen the sidebar is a drawer that closes when a tool opens; the tool's dialog then
  // returns focus to the TopNav control that opened the sidebar (CREAO-UI-01).
  const handOffSidebarFocus = useCallback(() => {
    if (!isCompactViewport) return;
    document.querySelector<HTMLElement>('[data-testid="topnav-sidebar-toggle"]')?.focus({ preventScroll: true });
  }, [isCompactViewport]);

  const { models, isSyncingModels, catalogStatus, catalogError, handleSyncModels, resetCatalog } =
    useModelCatalog(showToast);
  // GW-MODELS: the model shown and changed is the open chat's own; with no chat, the default.
  const activeModelId = treeView?.conversation.activeModel ?? config?.defaultModel ?? null;
  const activeModel = models.find((model) => model.id === activeModelId) ?? null;

  const showPreviewError = useCallback((err: unknown) => showToast(err, "error"), [showToast]);
  const { owner: previewOwnerId, versions: conversationArtifacts, artifact, autoOwner, studios, choose: choosePreview,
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
    loadSpaces,
    setActiveSpaceId,
    setLastExecResult,
    choosePreview, forgetPreview,
    setSplitTab,
    setSplitOpen,
    setPendingApprovals,
    handleSyncModels,
    resetCatalog,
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
    handleAppendToDraft,
    handleAttachWorkspaceFile,
    handleSend,
    handleSaveConfig,
    handleReleaseSpace,
    handleRunBrowserActions,
    handlePickBrowserElement,
    handleResolveApproval,
  } = actions;

  const { bootstrapNonce, reloadSession } = useWebSessionBridge({
    activeConvIdRef,
    loadSpaces,
  });

  const openSkillsFor = (owner: string | null) => {
    useShellStore.getState().setSkillsOwner(owner);
    openTool("skills");
  };
  const skillsOwnerIsCurrent = mainSelection.phase === "ready" && (skillsOwner === activeConvId || (skillsOwner !== null && skillsOwner === sideId));
  useEffect(() => {
    if (activeDrawer === "skills" && !skillsOwnerIsCurrent) closeTool();
  }, [activeDrawer, skillsOwnerIsCurrent]);

  const handleApplySkillFromDrawer = (skill: Skill) => {
    if (!skillsOwnerIsCurrent) return;
    void handleSelectPreset(skill, skillsOwner);
    closeTool();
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
        showToast(err, "error");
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
        showToast(err, "error");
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
        // Browser sessions, waiting requests and SSH servers each keep their own read error
        // and retry, so one failed list never blocks startup or shows as an empty list.
        const [cfg, , convs] =
          await Promise.all([
            ipc.getConfig(),
            useSkillsCatalog.getState().refresh(),
            useConversationList.getState().listAll(),
            useConversationList.getState().refresh(),
            loadSpaces(),
            usePendingAsks.getState().load(),
            useSshStore.getState().load(),
          ]);
        if (!mounted) return;
        setConfig(cfg);
        resetCatalog(cfg);
        reconcilePreviews(convs);
        // CREAO-05: drop slide drafts of conversations deleted since (also from another client).
        try {
          keepSlideDraftsOf(convs.map((chat) => chat.id));
        } catch (err) {
          logError("slides", "prune_drafts_failed", err);
          showToastRef.current(err, "error");
        }
        // CREAO-11: and this tab's attachment counts of those conversations.
        keepAttachmentCountsOf(convs.map((chat) => chat.id));

        if (isGatewayConfigured(cfg)) {
          void handleSyncModelsRef.current(true);
        }

        const roots = mainConversations(convs);
        if (roots.length > 0) {
          // CREAO-11: a reload of the same tab reopens the chat it showed, while that chat still exists.
          const wanted = startingSelection.id ?? readTabValue<string>(OPEN_CHAT_KEY);
          const preserved = roots.find((c) => c.id === wanted);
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
          setMainSelection((selected) => selected === startingSelection && selected.phase === "loading"
            ? { phase: "failed", id: null, error: err } : selected);
          showToastRef.current(err, "error");
        }
      }
    })();

    return () => {
      mounted = false;
    };
  }, [bootstrapNonce, loadSpaces, resetCatalog]);

  // Search filter — skip initial mount and locale changes
  useEffect(() => {
    if (searchQuery === prevSearchQueryRef.current) return;
    prevSearchQueryRef.current = searchQuery;
    const timer = window.setTimeout(() => {
      void refreshConversationsRef.current();
    }, 150);
    return () => window.clearTimeout(timer);
  }, [searchQuery]);

  const handleShortcutNewChat = useCallback(
    async () => { await handleNewChat(null); },
    [handleNewChat],
  );

  const openSearch = useCallback(() => {
    closeAllOverlays();
    setSearchOpen(true);
  }, [closeAllOverlays]);
  const closeSearch = useCallback(() => {
    setSearchOpen(false);
    if (!useConversationList.getState().query) return;
    // Show the whole list again at once instead of the filtered one for the debounce delay.
    prevSearchQueryRef.current = "";
    setSearchQuery("");
    void refreshConversationsRef.current();
  }, [setSearchQuery]);

  useGlobalShortcuts({
    searchOpen,
    onOpenSearch: openSearch,
    modelPaletteOpen,
    setModelPaletteOpen,
    activeDrawer,
    onCloseDrawer: closeTool,
    isCompactViewport,
    splitOpen: isCompactViewport ? pane !== "chat" && !sidebarOpen : dockOpen,
    setSplitOpen: () => { setNarrowActivePane("chat"); focusComposer(); },
    sidebarOpen,
    setSidebarOpen,
    toggleModelPalette,
    toggleSidebar,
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
    handleRunApprovedPlan,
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
    showToast,
    approvalDeclinedText: t("toast.approvalRejected"),
    onGroundingWarnings: handleGroundingWarnings,
    onRunFinishedForConv: handleRunFinishedForConv,
  });

  const remoteHost = useSshStore((s) => (activeConvId ? s.profiles.find((p) => p.id === s.bindings[activeConvId]) : undefined) ?? null);
  const remoteEnvironment = useMemo(() => remoteHost && {
    profileId: remoteHost.id, label: remoteHost.label, dir: remoteHost.remoteDir ?? null,
    ready: remoteHost.state === "connected" || remoteHost.state === "direct_available",
  }, [remoteHost]);
  const openForwardPreview = useCallback((localPort: number) => {
    // GOV-046: the preview frames only loopback addresses with an explicit port.
    const url = loopbackPreviewUrl(`http://127.0.0.1:${localPort}`);
    if (!url) { showToast(t("env.previewRefused", { port: localPort }), "error"); return; }
    setLocalPreview({ url, owner: null });
    setSplitTab("preview");
    setSplitOpen(true);
  }, [showToast, t, setSplitTab, setSplitOpen]);
  // A preview writes into the draft of the conversation it came from and shows that conversation.
  const draftForPreviewOwner = (write: (owner: string | null) => void) => {
    const owner = artifact?.conversationId ?? activeConvId;
    write(owner);
    if (owner && owner !== activeConvId) void side.open({ childId: owner });
    else if (isCompactViewport) setNarrowActivePane("chat");
  };
  const approvalConversationIds = useMemo(
    () => new Set(pendingApprovals.map((req) => req.conversationId).filter(Boolean)),
    [pendingApprovals],
  );
  const centerApprovalCovered = isCenterApprovalCovered(anyDrawerOpen || modelPaletteOpen, isCompactViewport, pane === "workspace", sidebarOpen);

  const visibleApprovals = new Set(isCompactViewport
    ? [pane === "chat" ? activeConvId : pane === "side" ? sideId : null] : [activeConvId, sideId]);
  const floatingApprovals = pendingApprovals.filter((ask) => centerApprovalCovered || !visibleApprovals.has(ask.conversationId));

  // What the drawer tools need from App's own hooks (UI-04); their data comes from the stores.
  const toolServices: ToolServices = {
    catalog: { models, status: catalogStatus, error: catalogError, syncing: isSyncingModels, sync: () => handleSyncModels(false) },
    activeModelId,
    selectModel: (modelId) => void handleSelectModel(modelId),
    theme: { preference: theme, setPreference: setTheme, preset, setPreset },
    saveConfig: handleSaveConfig,
    selectedPresetId,
    applySkill: handleApplySkillFromDrawer,
    toggleMute: (messageId, muted) => void actions.handleToggleMute(messageId, muted),
    compactHistory: (instructions) => handleCompactHistory(instructions),
    listCompactionSegments: handleListCompactionSegments,
    restoreCompactedSegment: handleRestoreCompactedSegment,
    workflowChanged: () => handleWorkflowChanged(),
  };

  return (
    <ToolServicesContext.Provider value={toolServices}>
    <div className="h-dvh w-screen flex flex-col bg-canvas text-ink-primary overflow-hidden">
      {/* App-wide notices; the top bar sits in the center column (CREAO-UI-01) */}
      <LanModeNotice />
      <StaleBuildBanner />
      <WorktreeCleanupNotice />
      {config?.gatewayMigrationNotice && <div role="status" className="flex items-center justify-between gap-2 bg-subtle px-4 py-2 text-xs text-ink-secondary">
        <span>{t("settings.gatewayMigrated")}</span>
        <button type="button" onClick={() => openTool("settings")} className="text-accent-warm">{t("settings.title")}</button>
      </div>}

      {searchOpen && (
        <GlobalSearch
          query={searchQuery}
          onQueryChange={setSearchQuery}
          conversations={conversations}
          loading={listedQuery !== searchQuery}
          error={searchFailure?.query === searchQuery ? searchFailure.error : null}
          onRetry={() => void refreshConversations()}
          onClose={closeSearch}
          onOpenConversation={(id) => {
            void loadConversationTree(id);
            if (isCompactViewport) setSidebarOpen(false);
          }}
          onNewChat={() => {
            void handleNewChat();
            if (isCompactViewport) setSidebarOpen(false);
          }}
        />
      )}

      {/* Main Dual-Region Responsive Workspace (M17: zero fixed-left chat assumptions) */}
      <div className="flex-1 min-h-0 flex overflow-hidden relative">
        {(() => {
          const sidebarNode = (
            <Sidebar
              open={sidebarOpen}
              side={sidebarSide}
              isOverlay={isCompactViewport}
              onCloseOverlay={() => setSidebarOpen(false)}
              onCollapse={toggleSidebar}
              nav={<>
                <SidebarToolRows beforeOpen={handOffSidebarFocus} />
                <SidebarMoreMenu beforeOpen={handOffSidebarFocus} side={sidebarSide}
                  onFlipSide={isCompactViewport ? undefined : flipSidebarSide}
                  onResetLayout={isCompactViewport ? undefined : resetLayout} />
              </>}
              footer={<SidebarFooter beforeOpen={handOffSidebarFocus} />}
              conversations={conversations}
              activeConversationId={activeConvId}
              runningConversationIds={runningConversationIds}
              approvalConversationIds={approvalConversationIds}
              searchQuery={searchQuery}
              onOpenSearch={openSearch}
              onSelectConversation={(id) => void loadConversationTree(id)}
              onNewChat={() => void handleNewChat()}
              onNewChatInWorkspace={(root) => void handleNewChat(null, false, root)}
              onDeleteConversation={(id) => void handleDeleteConversation(id)}
              onRenameConversation={(id, title) =>
                void handleRenameConversation(id, title)
              }
              onExportConversation={(id) => void handleExportConversation(id)}
              onUpdateConversationTags={handleUpdateConversationTags}
            />
          );
          const allowSwap = canSwapPanels(viewportTier) && dockOpen;
          const commonChat = {
            actions, config, presets, spaces, gatewayConnected, gatewayHostLabel, groundingWarningsByMessage, showToast,
            dismissPopovers: anyDrawerOpen || modelPaletteOpen,
            approvals: centerApprovalCovered ? [] : pendingApprovals,
            onPreviewArtifact: (artifact: ArtifactPreview) => { setLocalPreview(null); actions.handlePreviewArtifact(artifact); },
            onOpenSettings: () => openTool("settings"),
            onOpenSkillsDrawer: openSkillsFor,
            onOpenWorkflows: () => {
              useLayoutStore.getState().setTasksTab("workflows");
              openTool("tasks");
            },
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
                  swapTestId="chat-swap-btn" actions={<>
                    <button type="button" disabled={mainSelection.phase !== "ready" || !activeConvId} onClick={() => {
                      if (activeConvId) useGroupStore.getState().patch(activeConvId, { editing: true });
                    }} className="rounded-md px-2 py-1 text-xs text-ink-secondary hover:bg-subtle">{t("group.title")}</button>
                    <button type="button" disabled={mainSelection.phase !== "ready" || !activeConvId || side.isOpening} onClick={() => void side.open()}
                      className="rounded-md px-2 py-1 text-xs text-ink-secondary hover:bg-subtle">{t("side.open")}</button>
                  </>}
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
                onOpenForwardPreview={openForwardPreview}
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
              {mainSelection.phase === "ready" && <GroupMembersBar key={activeConvId ?? ""} conversationId={activeConvId} models={models} className="mx-3 mt-2" />}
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
                onRunWorkflow={(id) => void handleRunApprovedPlan(id).then((next) => {
                  if (next === "review") commonChat.onOpenWorkflows();
                })}
                welcomeActions={welcome ? (open) => <WorkspaceHomeActions bound={Boolean(activeWorkspaceCwd)} onVideo={open.video}
                  onFiles={() => {
                    if (!activeWorkspaceCwd) { setFolderPickerOpen(true); return; }
                    setSplitTab("files"); setSplitOpen(true);
                  }}
                  onWorkflow={commonChat.onOpenWorkflows}
                  onSkills={() => openSkillsFor(activeConvId)}
                  onBrowser={() => { setSplitTab("browser"); setSplitOpen(true); }} /> : undefined}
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
              focusFallback={() => composerInputRef.current}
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
              onFileAttach={handleAttachWorkspaceFile}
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
              spacesError={spacesError}
              onRetrySpaces={loadSpaces}
              activeSpaceId={activeSpaceId}
              onSelectSpace={setActiveSpaceId}
              onAllocateSpace={handleAllocateSpace}
              onReleaseSpace={handleReleaseSpace}
              onRunBrowserActions={handleRunBrowserActions}
              onPickBrowserElement={handlePickBrowserElement}
              lastExecResult={lastExecResult}
              artifact={artifact}
              artifacts={conversationArtifacts}
              videoConversations={studios}
              onSelectArtifact={(next) => {
                setLocalPreview(null);
                choosePreview(next);
              }}
              onAskFixError={(error) => draftForPreviewOwner((owner) => handleAskFixError(error, owner))}
              onAppendToDraft={(text) => draftForPreviewOwner((owner) => handleAppendToDraft(text, owner))}
              localPreviewUrl={localPreviewUrl}
              onOpenLocalPreview={(owner, url) => setLocalPreview({ url, owner })}
              onCloseLocalPreview={() => setLocalPreview(null)}
              remote={remoteEnvironment}
              pendingApprovals={[]}
              onResolveApproval={handleResolveApproval}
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
              <div className="flex-1 min-w-0 flex flex-col">
            <TopNav
              sidebarOpen={sidebarOpen}
              sidebarSide={sidebarSide}
              compactViewport={isCompactViewport}
              onToggleSidebar={toggleSidebar}
              activeModelId={activeModelId}
              activeModel={activeModel}
              modelCatalogStatus={catalogStatus}
              modelCount={models.length}
              onToggleModelPalette={toggleModelPalette}
              hasMessages={(treeView?.activePath.length ?? 0) > 0}
              splitOpen={splitOpen && (!isCompactViewport || pane === "workspace")}
              hasReadyArtifact={artifact !== null}
              onToggleSplit={() => handleToggleSplit()}
              config={config}
              gatewayConnected={gatewayConnected}
              resolvedTheme={resolvedTheme}
              onToggleQuickTheme={toggleQuickTheme}
              pendingApprovalCount={pendingApprovals.length}
            />
              <div className="flex-1 min-h-0 flex overflow-hidden relative">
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
              </div>
              </div>
              {sidebarSide === "right" && sidebarNode}
            </>
          );
        })()}
      </div>

      {/* Floating Approval Banner (z-[60]) when right split pane is collapsed OR any z-50 drawer is open */}
      <AskBanner
        floating
        approvals={floatingApprovals}
        onResolve={handleResolveApproval}
      />
      <AskLoadError />

      <ComputerControlIndicator />

      <AppDrawers />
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
    </ToolServicesContext.Provider>
  );
}
export default App;
