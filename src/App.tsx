/**
 * 职责：应用顶层装配壳（双区域响应式布局、初始会话引导、快捷键、抽屉服务注入与审批浮层）。
 * 边界与依赖：连接 `src/app/*` 编排钩子、`src/core/*` 状态与各 `src/features/*` 视图，自身不承载领域细节逻辑。
 * 核心不变量/约束：零固定左侧聊天假设（M17）；语言切换不重跑启动引导；同一标签页刷新恢复当前会话（CREAO-11）。
 */
import { useCallback, useEffect, useMemo, useRef, useState, type SetStateAction } from "react";
import { formatAccountMoney, signInPending } from "@/core/account/accountFlow";
import { useNoexpAccount } from "@/core/account/useNoexpAccount";
import type { ArtifactPreview } from "@/core/artifacts";
import type { Attachment, Conversation, ConversationTreeView, GlobalConfig, GroupBot, Skill } from "@/core/bindings";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { canSwapPanels, isCenterApprovalCovered } from "@/core/layoutModel";
import { useLayoutStore } from "@/core/layoutStore";
import { logError, logWarn } from "@/core/log";
import { copyToClipboard } from "@/ui/utils";
import { loopbackPreviewUrl } from "@/core/loopbackPreview";
import { getActiveRunIdForConversation, selectRunningConversationIds, useRunStore } from "@/core/runStore";
import { useSkillsCatalog } from "@/core/skillsCatalog";
import { useSystemSkillsCatalog } from "@/core/systemSkillsCatalog";
import { keepSlideDraftsOf } from "@/core/slideDrafts";
import { readTabValue, writeTabValue } from "@/core/tabStorage";
import { useTheme } from "@/core/theme";
import { ipc, isGatewayConfigured, isTauriRuntime } from "@/core/transport";
import { EntityPages, useEntityNavigation } from "@/app/EntityPages";
import { SidebarRail } from "@/app/SidebarRail";
import { AppDrawers } from "@/app/AppDrawers";
import { useBrowserWorkspaceState } from "@/app/browserWorkspaceState";
import { ChatWorkspace } from "@/app/ChatWorkspace";
import { useConversationList } from "@/app/conversationList";
import { DualRegionContainer } from "@/app/DualRegionContainer";
import { LanModeNotice } from "@/app/LanModeNotice";
import { useShellStore, useShowToast } from "@/app/shellStore";
import { SidebarFooter, SidebarToolRows } from "@/app/SidebarNav";
import { AskBanner } from "@/features/ask/AskBanner";
import { FANOUT_LAUNCH_TAB, SplitWorkspace } from "@/app/SplitWorkspace";
import { StaleBuildBanner } from "@/app/StaleBuildBanner";
import { inspectRun } from "@/app/diagnosticsRouting";
import { closeTool, openTool, requestCloseTool } from "@/app/toolRegistry";
import { ToolServicesContext, type ToolServices } from "@/app/toolServices";
import { TopNav } from "@/app/TopNav";
import { useGlobalShortcuts } from "@/app/useGlobalShortcuts";
import { useLayoutOverlays } from "@/app/useLayoutOverlays";
import { useModelCatalog } from "@/app/useModelCatalog";
import { usePreviewSelection } from "@/app/usePreviewSelection";
import { useRunEvents } from "@/app/useRunEvents";
import { useSideChat } from "@/app/useSideChat";
import { useWebSessionBridge } from "@/app/useWebSessionBridge";
import { useWorkspaceActions } from "@/app/useWorkspaceActions";
import { WorkspaceEnvironment } from "@/app/WorkspaceEnvironment";
import { showMainWelcome, WorkspaceHomeActions } from "@/app/WorkspaceHome";
import { WorkspacePanelHeader } from "@/app/WorkspacePanelHeader";
import { WorktreeCleanupNotice } from "@/app/WorktreeCleanupNotice";
import { AskLoadError } from "@/features/ask/AskLoadError";
import { usePendingAsks } from "@/features/ask/store";
import { keepAttachmentCountsOf } from "@/features/chat/attachmentsAtReload";
import { extractDelegateCardsFromContent, replyDeckArtifact } from "@/features/chat/delegateEvidence";
import { GroupMembersBar } from "@/features/chat/GroupMembersBar";
import { GroupRoomModal } from "@/features/chat/GroupRoomModal";
import { encodeBotProfileMeta, parseBotProfileMeta, savedBotProfileFromGroupBot, upsertSavedBotProfile } from "@/features/chat/groupBotMeta";
import { useGroupStore } from "@/features/chat/groupStore";
import { videoStudioArtifact } from "@/features/preview/localVideo";
import { mainConversations, selectChatDraft, useChatStore } from "@/features/chat/store";
import { ComputerControlIndicator } from "@/features/computer/ComputerControlIndicator";
import { FanoutComparisonBar } from "@/features/fanout/FanoutComparisonBar";
import { FanoutLauncherModal } from "@/features/fanout/FanoutLauncherModal";
import { GlobalSearch } from "@/features/sidebar/GlobalSearch";
import { Sidebar } from "@/features/sidebar/Sidebar";
import { useSshStore } from "@/features/ssh/store";
import { PlanApprovalCard } from "@/features/workflows/PlanApprovalCard";

const OPEN_CHAT_KEY = "noexp-tab-open-chat";

export function App() {
  const { t, locale } = useI18n();
  const { theme, resolvedTheme, preset, setTheme, setPreset, toggleQuickTheme } = useTheme();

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

  const treeView = useChatStore((state) => (activeConvId ? state.trees[activeConvId] ?? null : null));
  const hasActiveTurnError = useChatStore((state) => Boolean(activeConvId && state.turnErrors[activeConvId] != null));
  const setTreeView = useCallback((update: SetStateAction<ConversationTreeView | null>, conversationId?: string) => {
    const id = conversationId ?? (typeof update === "function" ? activeConvIdRef.current : update?.conversation.id ?? activeConvIdRef.current);
    if (id) useChatStore.getState().updateTree(update, id);
  }, []);
  const [selectedPresetId, setSelectedPresetId] = useState<string | null>(null);
  const skillsOwner = useShellStore((s) => s.skillsOwner);

  const draft = useChatStore((state) => selectChatDraft(state, activeConvId));
  const updateDraft = useChatStore((state) => state.updateDraft);
  const setPrompt = useCallback((update: SetStateAction<string>) => {
    updateDraft(activeConvId, (d) => ({ text: typeof update === "function" ? update(d.text) : update }));
  }, [activeConvId, updateDraft]);
  const setAttachments = useCallback((update: SetStateAction<Attachment[]>) => {
    updateDraft(activeConvId, (d) => ({ attachments: typeof update === "function" ? update(d.attachments) : update }));
  }, [activeConvId, updateDraft]);
  const composerInputRef = useRef<HTMLTextAreaElement>(null);
  const sideInputRef = useRef<HTMLTextAreaElement>(null);

  const runStoreRuns = useRunStore((s) => s.runs);
  const runningConversationIds = useMemo(() => selectRunningConversationIds(runStoreRuns), [runStoreRuns]);

  const {
    viewportTier, layout, narrowActivePane, setNarrowActivePane, regionsContainerRef, isCompactViewport,
    sidebarOpen, sidebarSide, setSidebarOpen, flipSidebarSide, swapPanels, resetLayout,
    splitOpen, setSplitOpen, splitTab, setSplitTab, isDraggingSplit, dragSwapTargetRegion,
    startSplitDrag, startPanelHeaderDrag, resetSplitWidth,
    activeDrawer, modelPaletteOpen, setModelPaletteOpen, anyDrawerOpen,
    closeAllOverlays, toggleModelPalette, toggleSidebar,
  } = useLayoutOverlays();

  const {
    spaces, setSpaces, spacesError, loadSpaces, activeSpaceId, setActiveSpaceId, lastExecResult, setLastExecResult,
  } = useBrowserWorkspaceState(activeConvId, treeView?.conversation.id === activeConvId ? treeView.conversation.browserSpaceId ?? null : null);
  const entityPageOpen = useEntityNavigation(mainSelection.phase === "ready");
  const activePage = useLayoutStore((s) => s.activePage);
  const pendingApprovals = usePendingAsks((s) => s.asks);
  const setPendingApprovals = usePendingAsks((s) => s.setAsks);
  const [localPreview, setLocalPreview] = useState<{ url: string; owner: string | null } | null>(null);
  const localPreviewUrl = localPreview && (localPreview.owner === null || localPreview.owner === activeConvId) ? localPreview.url : null;
  const [fanoutLauncherOpen, setFanoutLauncherOpen] = useState(false);
  const [folderPickerOpen, setFolderPickerOpen] = useState(false);
  const [groupCreateOpen, setGroupCreateOpen] = useState(false);
  const [searchOpen, setSearchOpen] = useState(false);
  const focusComposer = useCallback(() => {
    requestAnimationFrame(() => {
      const el = composerInputRef.current;
      if (!el || document.activeElement === el) return;
      el.focus();
      const end = el.value.length;
      el.setSelectionRange(end, end);
    });
  }, []);
  const showToast = useShowToast();

  const handOffSidebarFocus = useCallback(() => {
    if (!isCompactViewport) return;
    document.querySelector<HTMLElement>('[data-testid="topnav-sidebar-toggle"]')?.focus({ preventScroll: true });
  }, [isCompactViewport]);

  const { models, isSyncingModels, catalogStatus, catalogError, handleSyncModels, resetCatalog } = useModelCatalog(showToast);
  const activeModelId = treeView?.conversation.activeModel ?? config?.defaultModel ?? null;
  const activeModel = models.find((model) => model.id === activeModelId) ?? null;

  const showPreviewError = useCallback((err: unknown) => showToast(err, "error"), [showToast]);
  const {
    owner: previewOwnerId, versions: conversationArtifacts, artifact, autoOwner, studios,
    choose: choosePreview, forget: forgetPreview, reconcile: reconcilePreviews,
  } = usePreviewSelection(activeConvId, showPreviewError);
  const autoPreviewOwnerRef = useRef(autoOwner);
  autoPreviewOwnerRef.current = autoOwner;

  const side = useSideChat(activeConvId, showToast);
  const sideId = side.current?.id ?? null;
  const sideAvailable = Boolean(sideId) || side.isOpening;
  const pane = narrowActivePane === "side" && !sideAvailable ? "chat" : narrowActivePane;
  const dockOpen = splitOpen || sideAvailable;
  const effectiveSplitOpen = splitOpen && (!isCompactViewport || pane === "workspace");
  const overlaysCoverChat = anyDrawerOpen || modelPaletteOpen || (isCompactViewport && sidebarOpen);

  useEffect(() => {
    useChatStore.getState().retainTrees([activeConvId, sideId, previewOwnerId, ...runningConversationIds]);
  }, [activeConvId, sideId, previewOwnerId, runningConversationIds]);

  const actions = useWorkspaceActions({
    config, setConfig, presets, activeConvId, setMainSelection, treeView, setTreeView,
    selectedPresetId, setSelectedPresetId, setPrompt, setAttachments,
    spaces, setSpaces, loadSpaces, setActiveSpaceId, setLastExecResult,
    choosePreview, forgetPreview, anyDrawerOpen, isCompactViewport,
    splitOpen: effectiveSplitOpen, splitTab, setSplitTab, setSplitOpen,
    setSidebarOpen, closeAllOverlays, setPendingApprovals, handleSyncModels, resetCatalog,
    focusComposer, showToast,
  });
  const actionsRef = useRef(actions);
  actionsRef.current = actions;

  const account = useNoexpAccount(true, useCallback((next: GlobalConfig) => {
    setConfig(next);
    const configured = isGatewayConfigured(next);
    useChatStore.getState().setGatewayConfigured(configured);
    if (configured) {
      void handleSyncModels(true);
      for (const pending of useChatStore.getState().takeConfiguredGatewaySends(next)) {
        void actionsRef.current.handleSend(pending.content, {
          conversationId: pending.conversationId,
          returnToParent: pending.returnToParent,
          overrideConfig: next,
          overrideAttachments: pending.attachments,
          clearDraftOnSuccess: !pending.isOverride,
        });
      }
    }
  }, [handleSyncModels, setConfig]));

  const { bootstrapNonce, reloadSession } = useWebSessionBridge({ activeConvIdRef, loadSpaces });

  const openSkillsFor = (owner: string | null) => {
    openTool("skills");
    useShellStore.getState().setSkillsOwner(owner);
  };
  const skillsOwnerIsCurrent = mainSelection.phase === "ready" && (skillsOwner === activeConvId || (skillsOwner !== null && skillsOwner === sideId));
  useEffect(() => {
    if (activePage === "skills" && !skillsOwnerIsCurrent) useLayoutStore.getState().setActivePage(null);
  }, [activePage, skillsOwnerIsCurrent]);

  const handleApplySkillFromDrawer = (skill: Skill) => {
    const targetOwner = skillsOwnerIsCurrent ? skillsOwner : activeConvId;
    if (mainSelection.phase !== "ready") return;
    void actions.handleSelectPreset(skill, targetOwner);
    useLayoutStore.getState().setActivePage(null);
    if (targetOwner && targetOwner === sideId && isCompactViewport) setNarrowActivePane("side");
  };

  const handleUseSystemSkillFromDrawer = (slashCommand: string) => {
    const targetOwner = skillsOwnerIsCurrent ? skillsOwner : activeConvId;
    if (mainSelection.phase !== "ready") return;
    const prefix = `${slashCommand.trim()} `;
    updateDraft(targetOwner, (cur) => {
      if (!cur.text.trim()) return { text: prefix };
      if (cur.text.startsWith(prefix)) return { text: cur.text };
      return { text: `${prefix}${cur.text}` };
    });
    useLayoutStore.getState().setActivePage(null);
    if (targetOwner && targetOwner === sideId) {
      if (isCompactViewport) setNarrowActivePane("side");
      requestAnimationFrame(() => {
        const el = sideInputRef.current;
        if (!el) return;
        el.focus();
        el.setSelectionRange(el.value.length, el.value.length);
      });
    } else {
      if (isCompactViewport) setNarrowActivePane("chat");
      focusComposer();
    }
  };

  const patchConversation = useCallback((updated: Conversation) => {
    useConversationList.getState().patch(updated.id, updated);
    setTreeView((prev) => (prev && prev.conversation.id === updated.id ? { ...prev, conversation: updated } : prev));
  }, [setTreeView]);

  const handleSelectModel = useCallback(async (modelId: string, convIdOverride?: string | null) => {
    const convId = convIdOverride ?? activeConvIdRef.current;
    if (!convId) return;
    try {
      const updated = await ipc.updateConversationModel(convId, modelId);
      if (!updated) return;
      patchConversation(updated);
      showToast(t("models.switchedToast", { model: models.find((m) => m.id === modelId)?.name ?? modelId }));
    } catch (err) {
      showToast(err, "error");
    }
  }, [models, patchConversation, showToast, t]);

  const handleUpdateConversationTags = useCallback(async (convId: string, tags: string[]) => {
    try {
      patchConversation(await ipc.updateConversationTags(convId, tags));
    } catch (err) {
      showToast(err, "error");
    }
  }, [patchConversation, showToast]);

  const tRef = useRef(t);
  tRef.current = t;
  const handleSyncModelsRef = useRef(handleSyncModels);
  handleSyncModelsRef.current = handleSyncModels;
  const showToastRef = useRef(showToast);
  showToastRef.current = showToast;
  const refreshConversationsRef = useRef(actions.refreshConversations);
  refreshConversationsRef.current = actions.refreshConversations;
  const prevSearchQueryRef = useRef(searchQuery);

  useEffect(() => {
    let mounted = true;
    const startingSelection = selectionRef.current;
    (async () => {
      try {
        const [cfg, , convs] = await Promise.all([
          ipc.getConfig().then((c) => {
            if (mounted) {
              setConfig(c);
              resetCatalog(c);
            }
            return c;
          }),
          useSkillsCatalog.getState().refresh(),
          useConversationList.getState().listAll(),
          useConversationList.getState().refresh(),
          loadSpaces(),
          usePendingAsks.getState().load(),
          useSshStore.getState().load(),
          useSystemSkillsCatalog.getState().ensureLoaded(),
        ]);
        if (!mounted) return;
        reconcilePreviews(convs);
        const ids = convs.map((chat) => chat.id);
        try {
          keepSlideDraftsOf(ids);
        } catch (err) {
          logError("slides", "prune_drafts_failed", err);
          showToastRef.current(err, "error");
        }
        keepAttachmentCountsOf(ids);
        if (isGatewayConfigured(cfg)) void handleSyncModelsRef.current(true);

        const roots = mainConversations(convs);
        if (roots.length > 0) {
          const wanted = startingSelection.id ?? readTabValue<string>(OPEN_CHAT_KEY);
          const targetConvId = roots.find((c) => c.id === wanted)?.id ?? roots[0].id;
          const view = await ipc.getConversationTree(targetConvId);
          if (!mounted || selectionRef.current !== startingSelection) return;
          setTreeView(view);
          setMainSelection({ phase: "ready", id: targetConvId });
          setSelectedPresetId(view.conversation.skillId);
        } else {
          const first = await ipc.createConversation({ title: tRef.current("chat.newChatTitle"), skillId: null });
          if (!mounted) return;
          await useConversationList.getState().refresh();
          const view = await ipc.getConversationTree(first.id);
          if (!mounted || selectionRef.current !== startingSelection) return;
          setTreeView(view);
          setMainSelection({ phase: "ready", id: first.id });
        }
      } catch (err) {
        if (!mounted) return;
        setMainSelection((sel) => sel === startingSelection && sel.phase === "loading" ? { phase: "failed", id: null, error: err } : sel);
        showToastRef.current(err, "error");
      }
    })();
    return () => { mounted = false; };
  }, [bootstrapNonce, loadSpaces, reconcilePreviews, resetCatalog, setConfig, setMainSelection, setTreeView]);

  useEffect(() => {
    if (searchQuery === prevSearchQueryRef.current) return;
    prevSearchQueryRef.current = searchQuery;
    const timer = window.setTimeout(() => void refreshConversationsRef.current(), 150);
    return () => window.clearTimeout(timer);
  }, [searchQuery]);

  const openSearch = useCallback(() => {
    closeAllOverlays();
    setSearchOpen(true);
  }, [closeAllOverlays]);
  const closeSearch = useCallback(() => {
    setSearchOpen(false);
    if (!useConversationList.getState().query) return;
    prevSearchQueryRef.current = "";
    setSearchQuery("");
    void refreshConversationsRef.current();
  }, [setSearchQuery]);

  const handleCycleModel = useCallback((delta: 1 | -1) => {
    const chatModels = models.filter((m) => m.kind === "chat");
    if (chatModels.length < 2) return;
    const idx = chatModels.findIndex((m) => m.id === activeModelId);
    const next = chatModels[(Math.max(0, idx) + delta + chatModels.length) % chatModels.length];
    if (next) void handleSelectModel(next.id);
  }, [models, activeModelId, handleSelectModel]);

  const handleCopyLastReply = useCallback(() => {
    const path = treeView?.activePath ?? [];
    const lastAssistant = [...path].reverse().find((m) => m.role === "assistant" && m.content.trim().length > 0);
    if (!lastAssistant) {
      showToast(t("chat.piCopyNoReply"), "info");
      return;
    }
    const clean = extractDelegateCardsFromContent(lastAssistant.content, lastAssistant.id).remainingText.trim() || lastAssistant.content;
    void copyToClipboard(clean)
      .then((ok) => {
        if (ok) showToast(t("chat.piCopiedReply"));
        else showToast(t("chat.piCopyFailed"), "error");
      })
      .catch((err) => {
        logWarn("shortcuts", "copy_last_reply_failed", err);
        showToast(t("chat.piCopyFailed"), "error");
      });
  }, [treeView?.activePath, showToast, t]);

  const handleEscapeStreaming = useCallback(() => {
    if (!activeConvId || !runningConversationIds.has(activeConvId)) return;
    const convId = activeConvId;
    void ipc.clearRunQueue(convId)
      .then((res) => {
        if (res.restoredMessages.length > 0) {
          updateDraft(convId, (current) => ({
            text: [...res.restoredMessages, current.text.trim()].filter(Boolean).join("\n\n"),
          }));
        }
      })
      .catch((err) => logWarn("shortcuts", "clear_run_queue_on_escape_failed", err))
      .finally(() => {
        void actions.handleCancel(convId);
      });
  }, [activeConvId, runningConversationIds, updateDraft, actions.handleCancel]);

  useGlobalShortcuts({
    searchOpen, onOpenSearch: openSearch, modelPaletteOpen, setModelPaletteOpen,
    activeDrawer, activePage, onCloseDrawer: requestCloseTool, isCompactViewport,
    splitOpen: isCompactViewport ? pane !== "chat" && !sidebarOpen : dockOpen,
    setSplitOpen: () => { setSplitOpen(false); setNarrowActivePane("chat"); focusComposer(); },
    sidebarOpen, setSidebarOpen, toggleModelPalette, toggleSidebar,
    onNewChat: useCallback(async () => { await actions.handleNewChat(null); }, [actions.handleNewChat]),
    onSwapPanels: swapPanels,
    onToggleToolOutputs: useCallback(() => useChatStore.getState().toggleToolOutputsExpanded(), []),
    onToggleThinkingBlocks: useCallback(() => useChatStore.getState().toggleThinkingBlocksExpanded(), []),
    onCycleModel: handleCycleModel,
    onCopyLastReply: handleCopyLastReply,
    onEscapeStreaming: activeConvId && runningConversationIds.has(activeConvId) ? handleEscapeStreaming : undefined,
  });

  const usageByConversation = useRunEvents({
    activeConvIdRef, setTreeView, autoPreviewOwnerRef, setSplitTab, setSplitOpen,
    setPendingApprovals, setSpaces, showToast, approvalDeclinedText: t("toast.approvalRejected"),
    onGroundingWarnings: actions.handleGroundingWarnings,
    onRunFinishedForConv: actions.handleRunFinishedForConv,
  });

  const remoteHost = useSshStore((s) => (activeConvId ? s.profiles.find((p) => p.id === s.bindings[activeConvId]) : undefined) ?? null);
  const remoteEnvironment = useMemo(() => remoteHost && {
    profileId: remoteHost.id, label: remoteHost.label, dir: remoteHost.remoteDir ?? null,
    ready: remoteHost.state === "connected" || remoteHost.state === "direct_available",
  }, [remoteHost]);

  const openForwardPreview = useCallback((localPort: number) => {
    const url = loopbackPreviewUrl(`http://127.0.0.1:${localPort}`);
    if (!url) { showToast(t("env.previewRefused", { port: localPort }), "error"); return; }
    setLocalPreview({ url, owner: null });
    setSplitTab("preview");
    setSplitOpen(true);
  }, [showToast, t, setSplitTab, setSplitOpen]);

  const draftForPreviewOwner = (write: (owner: string | null) => void) => {
    const owner = artifact?.conversationId ?? activeConvId;
    write(owner);
    if (owner && owner !== activeConvId) void side.open({ childId: owner });
    else if (isCompactViewport) setNarrowActivePane("chat");
  };

  const approvalConversationIds = useMemo(() => new Set(pendingApprovals.map((req) => req.conversationId).filter(Boolean)), [pendingApprovals]);
  const centerApprovalCovered = isCenterApprovalCovered(anyDrawerOpen || modelPaletteOpen, isCompactViewport, pane === "workspace", sidebarOpen);
  const visibleApprovals = new Set(isCompactViewport ? [pane === "chat" ? activeConvId : pane === "side" ? sideId : null] : [activeConvId, sideId]);
  const floatingApprovals = pendingApprovals.filter((ask) => centerApprovalCovered || !visibleApprovals.has(ask.conversationId));

  const toolServices: ToolServices = {
    account,
    catalog: { models, status: catalogStatus, error: catalogError, syncing: isSyncingModels, sync: () => handleSyncModels(false) },
    activeModelId,
    selectModel: (modelId) => void handleSelectModel(modelId),
    theme: { preference: theme, setPreference: setTheme, preset, setPreset },
    saveConfig: actions.handleSaveConfig,
    selectedPresetId,
    applySkill: handleApplySkillFromDrawer,
    useSystemSkill: handleUseSystemSkillFromDrawer,
    toggleMute: (messageId, muted) => void actions.handleToggleMute(messageId, muted),
    compactHistory: (instructions) => actions.handleCompactHistory(instructions),
    listCompactionSegments: actions.handleListCompactionSegments,
    restoreCompactedSegment: actions.handleRestoreCompactedSegment,
    workflowChanged: () => actions.handleWorkflowChanged(),
  };

  const allowSwap = canSwapPanels(viewportTier) && dockOpen;
  const commonChat = {
    actions, account, config, presets, spaces, showToast, models,
    gatewayConnected: actions.gatewayConnected,
    gatewayHostLabel: actions.gatewayHostLabel,
    groundingWarningsByMessage: actions.groundingWarningsByMessage,
    dismissPopovers: anyDrawerOpen || modelPaletteOpen,
    approvals: centerApprovalCovered ? [] : pendingApprovals,
    onPreviewArtifact: (next: ArtifactPreview) => { setLocalPreview(null); actions.handlePreviewArtifact(next); },
    onOpenSettings: () => openTool("settings"),
    onOpenSkillsDrawer: openSkillsFor,
    onOpenWorkflows: () => { useLayoutStore.getState().setTasksTab("workflows"); openTool("tasks"); },
    workspaceBranch: actions.activeWorkspaceBranch,
    onOpenModelPalette: () => setModelPaletteOpen(true),
    onNewChat: () => void actions.handleNewChat(null),
  };
  const activeGroupBots = useGroupStore((s) => (activeConvId ? s.groups[activeConvId]?.bots : undefined));
  const activeGroupBotCount = Math.max(activeGroupBots?.length ?? 0, treeView?.conversation.groupBotCount ?? 0);
  const isGroupRoom = activeGroupBotCount > 0;
  const welcome = showMainWelcome({
    tree: treeView, owner: activeConvId, ready: mainSelection.phase === "ready",
    running: activeConvId !== null && runningConversationIds.has(activeConvId),
    pendingApprovals, activeWorkflow: actions.activeWorkflow,
    toolsOpen: dockOpen, hasTurnError: hasActiveTurnError,
    isGroupRoom, groupBotCount: activeGroupBotCount,
  });
  const sidebarAccountSummary = useMemo(() => {
    const status = account.status;
    const signingIn = Boolean(account.signIn && signInPending(account.signIn.phase));
    const onSignIn = () => {
      void account.startSignIn(status?.suggestedDeviceName?.trim() || t("account.defaultDeviceName"));
    };
    const onCancelSignIn = () => {
      void account.cancel();
    };
    const onRegister = () => {
      if (isTauriRuntime()) {
        void ipc.openNoexpPage("register").catch((err) => showToast(err, "error"));
      }
    };
    const registerUrl = status?.pages.register ?? null;
    if (!status?.signedIn) {
      return {
        signedIn: false,
        email: null,
        balanceLabel: null,
        canSignIn: account.local,
        signingIn,
        busy: account.busy,
        registerUrl,
        onSignIn,
        onCancelSignIn,
        onRegister,
      };
    }
    const usd = account.summary?.balance;
    const balanceLabel = typeof usd === "number" && Number.isFinite(usd)
      ? formatAccountMoney(usd, account.summary?.currency ?? "USD", locale)
      : null;
    return {
      signedIn: true,
      email: account.summary?.email?.trim() || null,
      balanceLabel,
      canSignIn: account.local,
      signingIn,
      busy: account.busy,
      registerUrl,
      onSignIn,
      onCancelSignIn,
      onRegister,
    };
  }, [account, locale, showToast, t]);

  const handleCreateGroupRoom = useCallback(async (title: string, bots: GroupBot[]) => {
    const primaryModel = bots[0]?.modelId || activeModelId || undefined;
    const conv = await ipc.createConversation({ title, model: primaryModel });
    try {
      const saved = await ipc.saveGroupBots(conv.id, bots);
      useGroupStore.getState().patch(conv.id, { bots: saved, loaded: true, editing: false });
      useLayoutStore.getState().setActivePage(null);
      await actions.refreshConversations();
      await actions.loadConversationTree(conv.id);
    } catch (err) {
      try { await ipc.deleteConversation(conv.id); } catch (cleanupErr) { logError("group", "rollback_orphan_room_failed", cleanupErr); }
      throw err;
    }
  }, [activeModelId, actions]);

  const handleOpenBotHomeChat = useCallback(async (bot: GroupBot) => {
    try {
      const meta = parseBotProfileMeta(bot.role);
      const existingHomeId = meta.homeConversationId?.trim();
      if (existingHomeId) {
        const known = conversations.some((item) => item.id === existingHomeId);
        if (known) {
          useLayoutStore.getState().setActivePage(null);
          await actions.loadConversationTree(existingHomeId);
          return;
        }
        try {
          await ipc.getConversationTree(existingHomeId);
          useLayoutStore.getState().setActivePage(null);
          await actions.loadConversationTree(existingHomeId);
          return;
        } catch (err) {
          logError("group", "bot_home_chat_missing", err);
        }
      }
      const conv = await ipc.createConversation({
        title: `${bot.name} · Home`,
        model: bot.modelId || activeModelId || undefined,
      });
      if (activeConvId) {
        const currentBots = useGroupStore.getState().groups[activeConvId]?.bots ?? [];
        if (currentBots.some((item) => item.id === bot.id)) {
          const nextBots = currentBots.map((item) => item.id === bot.id
            ? { ...item, role: encodeBotProfileMeta({ ...parseBotProfileMeta(item.role), homeConversationId: conv.id }) }
            : item);
          const updatedTarget = nextBots.find((item) => item.id === bot.id);
          if (updatedTarget) {
            upsertSavedBotProfile(savedBotProfileFromGroupBot(updatedTarget));
          }
          try {
            const saved = await ipc.saveGroupBots(activeConvId, nextBots);
            useGroupStore.getState().patch(activeConvId, { bots: saved, loaded: true });
          } catch (err) {
            logError("group", "persist_bot_home_chat_failed", err);
          }
        }
      }
      useLayoutStore.getState().setActivePage(null);
      await actions.refreshConversations();
      await actions.loadConversationTree(conv.id);
    } catch (err) {
      showToast(err, "error");
    }
  }, [activeConvId, activeModelId, actions, conversations, showToast]);

  const handleSelectMediaAction = useCallback((action: "image" | "video" | "slides") => {
    useLayoutStore.getState().setActivePage(null);
    if (action === "image") {
      void (async () => {
        const targetId = (!activeConvId || isGroupRoom) ? await actions.handleNewChat() : activeConvId;
        const firstImage = models.find((m) => m.kind === "image");
        if (firstImage && targetId) {
          await handleSelectModel(firstImage.id, targetId);
          focusComposer();
        } else {
          toggleModelPalette();
        }
      })();
      return;
    }
    if (action === "video") {
      void (async () => {
        const targetId = activeConvId ?? await actions.handleNewChat();
        if (!targetId) return;
        setLocalPreview(null);
        actions.handlePreviewArtifact(videoStudioArtifact(targetId, t("video.title")));
      })();
      return;
    }
    const latestReply = [...(treeView?.activePath ?? [])].reverse().find((m) => m.role === "assistant");
    const latestReplyText = latestReply ? extractDelegateCardsFromContent(latestReply.content, latestReply.id).remainingText : "";
    if (latestReply && latestReplyText.trim()) {
      setLocalPreview(null);
      actions.handlePreviewArtifact(replyDeckArtifact(latestReply, latestReplyText, t("slides.title")));
      return;
    }
    actions.handleAppendToDraft(t("composer.commandSlides"), activeConvId);
    focusComposer();
  }, [activeConvId, actions, focusComposer, handleSelectModel, isGroupRoom, models, t, toggleModelPalette, treeView]);

  const insertBotMention = useCallback((name: string) => {
    updateDraft(activeConvId, (d) => {
      const prefix = d.text.length === 0 ? "" : /\s$/.test(d.text) ? d.text : `${d.text} `;
      return { text: `${prefix}@${name} ` };
    });
    focusComposer();
  }, [activeConvId, focusComposer, updateDraft]);

  const sidebarNode = !isCompactViewport && !sidebarOpen ? (
    <SidebarRail
      side={sidebarSide}
      onExpand={() => setSidebarOpen(true)}
      onNewChat={() => { closeTool(); void actions.handleNewChat(); }}
      onOpenSearch={openSearch}
      onCreateGroupRoom={() => { closeTool(); setGroupCreateOpen(true); }}
      accountSummary={sidebarAccountSummary}
    />
  ) : (
    <Sidebar
      open={sidebarOpen} side={sidebarSide} isOverlay={isCompactViewport}
      onFlipSide={isCompactViewport ? undefined : flipSidebarSide}
      onCloseOverlay={() => setSidebarOpen(false)} onCollapse={toggleSidebar}
      nav={<SidebarToolRows beforeOpen={handOffSidebarFocus} />}
      footer={<SidebarFooter beforeOpen={handOffSidebarFocus} accountSummary={sidebarAccountSummary} />}
      conversations={conversations} activeConversationId={activeConvId}
      runningConversationIds={runningConversationIds} approvalConversationIds={approvalConversationIds}
      searchQuery={searchQuery} onOpenSearch={openSearch}
      onSelectConversation={(id) => { useLayoutStore.getState().setActivePage(null); void actions.loadConversationTree(id); }}
      onNewChat={() => void actions.handleNewChat()}
      onCreateGroupRoom={() => setGroupCreateOpen(true)}
      onNewChatInWorkspace={(root) => void actions.handleNewChat(null, false, root)}
      onDeleteConversation={(id) => void actions.handleDeleteConversation(id)}
      onRenameConversation={(id, title) => void actions.handleRenameConversation(id, title)}
      onExportConversation={(id) => void actions.handleExportConversation(id)}
      onUpdateConversationTags={handleUpdateConversationTags}
    />
  );

  const chatActions = <>
          <button type="button" disabled={mainSelection.phase !== "ready" || !activeConvId}
            onClick={() => { if (activeConvId) useGroupStore.getState().patch(activeConvId, { editing: true }); }}
            className="rounded-md px-2 py-1 text-xs text-ink-secondary hover:bg-subtle">{t("group.title")}</button>
          <button type="button" disabled={mainSelection.phase !== "ready" || !activeConvId || side.isOpening}
            onClick={() => void side.open()}
            className="rounded-md px-2 py-1 text-xs text-ink-secondary hover:bg-subtle">{t("side.open")}</button>
        </>;
  const chatPane = (
    <main key="panel-chat" aria-label={treeView?.conversation.title || t("layout.chatPaneTitle")} data-workspace-home={welcome || undefined} style={{ contain: "layout style" }}
      className="flex-1 min-w-0 h-full flex flex-col bg-canvas workspace-ambient relative">
      {!welcome && (!isGroupRoom || allowSwap) && <WorkspacePanelHeader compact canSwap={allowSwap} onSwap={swapPanels} swapTestId="chat-swap-btn"
        onPointerDown={allowSwap ? (e) => startPanelHeaderDrag(layout.placement.chat, e) : undefined}
        actions={chatActions}>
        <span className="text-[11.5px] font-medium text-ink-secondary truncate">
          {treeView?.conversation.title || t("layout.chatPaneTitle")}
        </span>
      </WorkspacePanelHeader>}
      {mainSelection.phase === "ready" && (
        <GroupMembersBar
          key={`group-${activeConvId ?? ""}`}
          conversationId={activeConvId}
          roomTitle={treeView?.conversation.title}
          models={models}
          defaultModelId={activeModelId}
          className="mx-3 mt-2"
          onMentionBot={insertBotMention}
          onRenameRoom={(title) => (activeConvId ? actions.handleRenameConversation(activeConvId, title) : Promise.resolve())}
          onDeleteGroupRoom={(id) => void actions.handleDeleteConversation(id)}
          onOpenBotHomeChat={(bot) => void handleOpenBotHomeChat(bot)}
          onBotsSaved={() => {
            if (activeConvId) {
              const count = useGroupStore.getState().groups[activeConvId]?.bots.length ?? 0;
              setTreeView((prev) => (prev && prev.conversation.id === activeConvId
                ? { ...prev, conversation: { ...prev.conversation, groupBotCount: count } }
                : prev));
            }
            void actions.refreshConversations();
          }}
        />
      )}
      {(!isGroupRoom || Boolean(actions.activeWorkspaceCwd) || folderPickerOpen) && (
        <WorkspaceEnvironment welcome={welcome} onWorkspaceCreated={actions.handleWorkspaceCreated}
          conversationId={activeConvId} workspaceRoot={actions.activeWorkspaceCwd}
          folderPickerOpen={folderPickerOpen} onFolderPickerChange={setFolderPickerOpen}
          onRequireConversation={async (forceNew = false) => forceNew ? await actions.handleNewChat(null, true) : activeConvId || await actions.handleNewChat()}
          onWorkspaceChanged={(id) => void actions.loadConversationTree(id, false)}
          onOpenPane={(tab) => { setSplitTab(tab); setSplitOpen(true); }}
          onOpenFanout={() => setFanoutLauncherOpen(true)} onOpenForwardPreview={openForwardPreview} />
      )}
      {!splitOpen && (
        <FanoutComparisonBar conversationId={activeConvId} className="mx-3 mt-2"
          onWorkspaceMutated={() => { if (activeConvId) void actions.loadConversationTree(activeConvId, false); }} />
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
          }}>{t("common.retry")}</button>
        </div>
      ) : (
        <ChatWorkspace key={`chat-${activeConvId ?? ""}`} {...commonChat} conversationId={activeConvId}
          onRunWorkflow={(id) => void actions.handleRunApprovedPlan(id).then((next) => { if (next === "review") commonChat.onOpenWorkflows(); })}
          onMentionBot={insertBotMention}
          onOpenBotHomeChat={(bot) => void handleOpenBotHomeChat(bot)}
          onManageGroupRoom={() => { if (activeConvId) useGroupStore.getState().patch(activeConvId, { editing: true }); }}
          welcomeActions={welcome ? () => (
            <WorkspaceHomeActions conversationId={activeConvId} bound={Boolean(actions.activeWorkspaceCwd)}
              account={account} config={config}
              isGroupRoom={isGroupRoom} groupBotCount={activeGroupBotCount}
              activeSkill={presets.find((p) => p.id === (treeView?.conversation.skillId ?? selectedPresetId)) ?? null}
              onSaveConfig={actions.handleSaveConfig}
              onApplySkill={(skill) => void actions.handleSelectPreset(skill, activeConvId)}
              onFiles={() => {
                if (!actions.activeWorkspaceCwd) { setFolderPickerOpen(true); return; }
                setSplitTab("files"); setSplitOpen(true);
              }}
              onBrowser={() => actions.handleToggleSplit("browser")}
              onComputer={() => { setSplitTab("desktop"); setSplitOpen(true); }}
              onWorkflow={commonChat.onOpenWorkflows}
              onOpenDiagnostics={() => inspectRun(getActiveRunIdForConversation(activeConvId), activeConvId)}
              onOpenSettings={commonChat.onOpenSettings}
              showToast={showToast} />
          ) : undefined}
          welcomeSecondary={welcome ? chatActions : undefined}
          selectedPresetId={selectedPresetId} inputRef={composerInputRef}
          autoFocus={isCompactViewport && pane === "chat" && !overlaysCoverChat}
          usage={activeConvId ? usageByConversation[activeConvId] ?? null : null}
          onForkFromMessage={(messageId) => void side.open({ messageId })}
          onSelectSpace={(id) => { setActiveSpaceId(id); setSplitTab("browser"); setSplitOpen(true); }}
          onChangePermissionMode={(mode) => void actions.handleChangePermissionMode(mode)}
          workflowPlanSlot={actions.activeWorkflow?.conversationId === activeConvId && actions.activeWorkflow.stage === "awaiting_approval" ? (
            <PlanApprovalCard workflow={actions.activeWorkflow} busy={actions.workflowMutating}
              onApprove={() => void actions.handleApproveInlinePlan()} onCancel={() => void actions.handleCancelInlinePlan()} />
          ) : undefined} />
      )}
    </main>
  );

  const workspacePane = (
    <SplitWorkspace key="panel-workspace" open={effectiveSplitOpen} isOverlay={isCompactViewport}
      region={layout.placement.workspace} canSwap={allowSwap} isDragging={isDraggingSplit}
      onSwapPanels={swapPanels} onResetLayout={resetLayout}
      onHeaderPointerDown={(e) => startPanelHeaderDrag(layout.placement.workspace, e)}
      resolvedTheme={resolvedTheme} tab={splitTab} onTabChange={setSplitTab} onClose={() => setSplitOpen(false)}
      focusFallback={() => composerInputRef.current} onBrowserNotice={showToast}
      activeConvId={activeConvId} workspaceCwd={actions.activeWorkspaceCwd}
      workspaceBranch={actions.activeWorkspaceBranch} permissionMode={actions.activePermissionMode}
      onOpenFolder={() => setFolderPickerOpen(true)} sideConversationId={side.isOpening ? null : sideId}
      onFileReference={(reference, owner) => {
        const toSide = owner === sideId;
        updateDraft(owner, (d) => ({ text: d.text ? `${d.text}\n${reference}` : reference }));
        if (isCompactViewport) setNarrowActivePane(toSide ? "side" : "chat");
        const input = toSide ? sideInputRef : composerInputRef;
        requestAnimationFrame(() => input.current?.focus());
      }}
      onFileAttach={actions.handleAttachWorkspaceFile}
      onSendReviewAnnotations={(formatted) => { void actions.handleSend(formatted); focusComposer(); }}
      onReviewWorkspaceMutated={() => {
        if (activeConvId) { void actions.loadConversationTree(activeConvId, false); actions.handleWorkflowChanged(); }
      }}
      spaces={spaces} spacesError={spacesError} onRetrySpaces={loadSpaces}
      activeSpaceId={activeSpaceId} onSelectSpace={setActiveSpaceId}
      onAllocateSpace={actions.handleAllocateSpace} onReleaseSpace={actions.handleReleaseSpace}
      onRunBrowserActions={actions.handleRunBrowserActions} onPickBrowserElement={actions.handlePickBrowserElement}
      lastExecResult={lastExecResult} artifact={artifact} artifacts={conversationArtifacts}
      videoConversations={studios} onSelectArtifact={(next) => { setLocalPreview(null); choosePreview(next); }}
      onAskFixError={(error) => draftForPreviewOwner((owner) => actions.handleAskFixError(error, owner))}
      onAppendToDraft={(text) => draftForPreviewOwner((owner) => actions.handleAppendToDraft(text, owner))}
      localPreviewUrl={localPreviewUrl}
      onOpenLocalPreview={(owner, url) => setLocalPreview({ url, owner })}
      onCloseLocalPreview={() => setLocalPreview(null)}
      remote={remoteEnvironment}
      fanoutBar={
        <FanoutComparisonBar conversationId={activeConvId}
          onWorkspaceMutated={() => { if (activeConvId) void actions.loadConversationTree(activeConvId, false); }} />
      } />
  );

  return (
    <ToolServicesContext.Provider value={toolServices}>
      <div className="h-dvh w-screen flex flex-col bg-canvas text-ink-primary overflow-hidden">
        <LanModeNotice />
        <StaleBuildBanner />
        <WorktreeCleanupNotice />
        {config?.gatewayMigrationNotice && (
          <div role="status" className="flex items-center justify-between gap-2 bg-subtle px-4 py-2 text-xs text-ink-secondary">
            <span>{t("settings.gatewayMigrated")}</span>
            <button type="button" onClick={() => openTool("settings")} className="text-accent-warm">{t("settings.title")}</button>
          </div>
        )}
        {searchOpen && (
          <GlobalSearch query={searchQuery} onQueryChange={setSearchQuery} conversations={conversations}
            loading={listedQuery !== searchQuery} error={searchFailure?.query === searchQuery ? searchFailure.error : null}
            onRetry={() => void actions.refreshConversations()} onClose={closeSearch}
            onOpenConversation={(id) => { useLayoutStore.getState().setActivePage(null); void actions.loadConversationTree(id); if (isCompactViewport) setSidebarOpen(false); }}
            onNewChat={() => { void actions.handleNewChat(); if (isCompactViewport) setSidebarOpen(false); }} />
        )}

        <div className="flex-1 min-h-0 flex overflow-hidden relative">
          {sidebarSide === "left" && sidebarNode}
          <div className="flex-1 min-w-0 flex flex-col">
            <TopNav sidebarOpen={sidebarOpen} sidebarSide={sidebarSide} compactViewport={isCompactViewport}
              onToggleSidebar={toggleSidebar} activeModelId={activeModelId} activeModel={activeModel}
              modelCatalogStatus={catalogStatus} modelCount={models.length} onToggleModelPalette={toggleModelPalette}
              hasMessages={(treeView?.activePath.length ?? 0) > 0} splitOpen={effectiveSplitOpen}
              hasReadyArtifact={artifact !== null} onToggleSplit={() => actions.handleToggleSplit()}
              config={config} gatewayConnected={actions.gatewayConnected} resolvedTheme={resolvedTheme}
              onToggleQuickTheme={toggleQuickTheme} pendingApprovalCount={pendingApprovals.length} account={account}
              usage={activeConvId ? usageByConversation[activeConvId] ?? null : null}
              isWelcomeHome={welcome} isGroupRoom={isGroupRoom}
              onSelectMediaAction={handleSelectMediaAction}
              onShowAsk={(id) => { closeTool(); useLayoutStore.getState().setActivePage(null); void actions.loadConversationTree(id); if (isCompactViewport) setNarrowActivePane("chat"); }} />
            <div className={entityPageOpen ? "min-h-0 flex-1 overflow-hidden" : "hidden"}><EntityPages /></div>
            <div className={entityPageOpen ? "hidden" : "flex-1 min-h-0 flex overflow-hidden relative"}>
              <DualRegionContainer layout={layout} splitOpen={splitOpen} isCompactViewport={isCompactViewport}
                narrowActivePane={pane} showPaneSwitcher={mainSelection.phase === "ready"}
                onNarrowPaneChange={(next) => {
                  if (next === "side" && !side.current) { void side.open(); return; }
                  setNarrowActivePane(next);
                  if (next === "chat") focusComposer();
                  if (next === "side") requestAnimationFrame(() => sideInputRef.current?.focus());
                }}
                regionsContainerRef={regionsContainerRef} isDraggingSplit={isDraggingSplit}
                dragSwapTargetRegion={dragSwapTargetRegion} onStartSplitDrag={startSplitDrag}
                onResetSplitWidth={resetSplitWidth} chatPane={chatPane} workspacePane={workspacePane}
                sidePane={side.current ? (
                  <section aria-label={t("side.title")} className="flex h-full w-full min-w-0 flex-col bg-canvas">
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
                      <button type="button" aria-label={t("side.close")} className="shrink-0 px-1 text-base"
                        onClick={() => { side.close(); setNarrowActivePane("chat"); focusComposer(); }}>×</button>
                    </div>
                    <ChatWorkspace key={side.current.id} {...commonChat} conversationId={side.current.id}
                      inputRef={sideInputRef} autoFocus={isCompactViewport && pane === "side" && !overlaysCoverChat}
                      usage={usageByConversation[side.current.id] ?? null}
                      onReturnToParent={(text) => void actions.handleSend(text, { conversationId: activeConvId, returnToParent: true })} />
                  </section>
                ) : side.isOpening && <div role="status" className="m-auto p-4 text-xs text-ink-secondary">{t("common.loading")}</div>} />
            </div>
          </div>
          {sidebarSide === "right" && sidebarNode}
        </div>

        <AskBanner floating approvals={floatingApprovals} onResolve={actions.handleResolveApproval} />
        <AskLoadError />
        <ComputerControlIndicator />
        <AppDrawers />
        <FanoutLauncherModal open={fanoutLauncherOpen} conversationId={activeConvId} initialPrompt={draft.text}
          hasGitWorkspace={Boolean(actions.activeWorkspaceCwd && actions.activeWorkspaceBranch)}
          models={models} conversationModelId={treeView?.conversation.activeModel ?? null}
          onClose={() => setFanoutLauncherOpen(false)}
          onStarted={() => { setSplitTab(FANOUT_LAUNCH_TAB); setSplitOpen(true); }} />
        <GroupRoomModal
          open={groupCreateOpen}
          mode="create"
          models={models}
          defaultModelId={activeModelId}
          onClose={() => setGroupCreateOpen(false)}
          onCreateRoom={handleCreateGroupRoom}
        />
      </div>
    </ToolServicesContext.Provider>
  );
}
export default App;
