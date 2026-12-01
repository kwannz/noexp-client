/**
 * Send-message main path (M12 #3):
 * 1. `src/features/chat/Composer.tsx` -> triggers `onSend` wired in `src/App.tsx`.
 * 2. `src/app/useWorkspaceActions.ts` (`handleSend`): checks `isGatewayConfigured`
 *    (if unconfigured, stashes draft in `src/features/chat/store.ts` and opens Settings),
 *    lazily creates a conversation if needed, invokes `ipc.sendMessage` in
 *    `src/core/transport/index.ts` (Tauri invoke or `src/core/transport/httpShell.ts`),
 *    clears draft after IPC acceptance, registers run in `src/core/runStore.ts`,
 *    and refreshes `ConversationTreeView`.
 * 3. `src/app/useRunEvents.ts` receives sequenced backend run events
 *    (`run:phase`/`delta`/`attempt_reset`/`done`/`error`) and updates
 *    `src/core/runStore.ts` + `treeView` until terminal.
 */
import {
  useCallback,
  useEffect,
  useRef,
  type Dispatch,
  type MutableRefObject,
  type SetStateAction,
} from "react";
import type {
  AskDecision,
  AskRequest,
  Attachment,
  BrowserAction,
  BrowserExecResult,
  BrowserSpaceState,
  CompactionSegment,
  Conversation,
  ConversationTreeView,
  GlobalConfig,
  ModelSpec,
  StoredOutput,
  Skill,
  SshConfigAlias,
  SshExecResult,
  SshHostConfig,
  SshHostSummary,
} from "@/core/bindings";
import type { ArtifactPreview } from "@/core/artifacts";
import { useI18n } from "@/core/i18n";
import { getActiveRunIdForConversation, useRunStore } from "@/core/runStore";
import { ipc, isGatewayConfigured } from "@/core/transport";
import { extractLatestPreviewableArtifact } from "@/core/markdown";
import { buildExportFilename, triggerTextDownload } from "@/ui/download";
import { extractErrorMessage } from "@/ui/utils";
import {
  resolvePostDeleteAction,
  useSidebarStore,
} from "@/features/sidebar/store";
import {
  resolvePostGatewaySaveSend,
  shouldReuseEmptyConversation,
  useChatStore,
} from "@/features/chat/store";
import {
  insertRetryPlaceholderNode,
  insertSendPlaceholderNodes,
} from "@/app/runStreamBuffer";

interface UseWorkspaceActionsParams {
  config: GlobalConfig | null;
  setConfig: Dispatch<SetStateAction<GlobalConfig | null>>;
  models: ModelSpec[];
  catalogModels: ModelSpec[];
  customModelsRef: MutableRefObject<ModelSpec[]>;
  isLiveSynced: boolean;
  presets: Skill[];
  searchQuery: string;
  activeConvId: string | null;
  setActiveConvId: Dispatch<SetStateAction<string | null>>;
  setConversations: Dispatch<SetStateAction<Conversation[]>>;
  treeView: ConversationTreeView | null;
  setTreeView: Dispatch<SetStateAction<ConversationTreeView | null>>;
  selectedModelId: string;
  setSelectedModelId: Dispatch<SetStateAction<string>>;
  selectedPresetId: string | null;
  setSelectedPresetId: Dispatch<SetStateAction<string | null>>;
  prompt: string;
  setPrompt: Dispatch<SetStateAction<string>>;
  attachments: Attachment[];
  setAttachments: Dispatch<SetStateAction<Attachment[]>>;
  enableThinking: boolean;
  enableBrowser: boolean;
  setEnableBrowser: Dispatch<SetStateAction<boolean>>;
  isEnhancing: boolean;
  setIsEnhancing: Dispatch<SetStateAction<boolean>>;
  setScrollSignal: Dispatch<SetStateAction<number>>;
  spaces: BrowserSpaceState[];
  setSpaces: Dispatch<SetStateAction<BrowserSpaceState[]>>;
  activeSpaceId: string | null;
  setActiveSpaceId: Dispatch<SetStateAction<string | null>>;
  setLastExecResult: Dispatch<SetStateAction<BrowserExecResult | null>>;
  setArtifact: Dispatch<SetStateAction<ArtifactPreview | null>>;
  setSplitTab: Dispatch<SetStateAction<"browser" | "preview" | "terminal">>;
  setSplitOpen: Dispatch<SetStateAction<boolean>>;
  setPendingApprovals: Dispatch<SetStateAction<AskRequest[]>>;
  setSshProfiles: Dispatch<SetStateAction<SshHostSummary[]>>;
  activeSshProfileId: string | null;
  setActiveSshProfileId: Dispatch<SetStateAction<string | null>>;
  handleSyncModels: (silent?: boolean) => Promise<void>;
  onOpenSettingsForGateway: () => void;
  focusComposer: () => void;
  showToast: (
    text: string,
    kind?: "info" | "error",
    meta?: { err?: unknown; runId?: string | null },
  ) => void;
}

export function useWorkspaceActions({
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
  onOpenSettingsForGateway,
  focusComposer,
  showToast,
}: UseWorkspaceActionsParams) {
  const { t } = useI18n();
  const sendingRef = useRef(false);
  const searchQueryRef = useRef(searchQuery);
  searchQueryRef.current = searchQuery;
  const activeConvIdRef = useRef(activeConvId);
  activeConvIdRef.current = activeConvId;

  useEffect(() => {
    useChatStore.getState().setGatewayConfigured(isGatewayConfigured(config));
  }, [config]);

  const refreshConversations = useCallback(
    async (query: string = "") => {
      try {
        const list = await ipc.listConversations(query.trim() || null);
        setConversations(list);
        return list;
      } catch (err) {
        showToast(extractErrorMessage(err), "error", { err });
        return [];
      }
    },
    [setConversations, showToast],
  );

  const loadConversationTree = useCallback(
    async (conversationId: string) => {
      try {
        const view = await ipc.getConversationTree(conversationId);
        setTreeView(view);
        setActiveConvId(conversationId);
        setSelectedModelId(view.conversation.activeModel);
        setSelectedPresetId(view.conversation.skillId);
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
        showToast(extractErrorMessage(err), "error", { err });
      }
    },
    [
      setActiveConvId,
      setArtifact,
      setSelectedModelId,
      setSelectedPresetId,
      setTreeView,
      showToast,
    ],
  );

  const handleNewChat = useCallback(
    async (skillId: string | null = null) => {
      if (shouldReuseEmptyConversation(treeView, skillId)) {
        focusComposer();
        return;
      }
      try {
        const preset = presets.find((p) => p.id === skillId) ?? null;
        const presetModelAvailable =
          preset &&
          (!isLiveSynced ||
            models.some((m) => m.id === preset.defaultModel) ||
            customModelsRef.current.some((m) => m.id === preset.defaultModel));
        const model =
          (presetModelAvailable ? preset.defaultModel : null) ||
          selectedModelId ||
          config?.defaultModel ||
          models[0]?.id ||
          "";
        const created = await ipc.createConversation({
          title: preset ? `${preset.title} Session` : t("chat.newChatTitle"),
          model,
          skillId,
        });
        await refreshConversations(searchQuery);
        await loadConversationTree(created.id);
        setSelectedPresetId(skillId);
        if (preset?.enabledTools.includes("ego_lite_browser")) {
          setEnableBrowser(true);
        }
        focusComposer();
      } catch (err) {
        showToast(extractErrorMessage(err), "error", { err });
      }
    },
    [
      config?.defaultModel,
      customModelsRef,
      focusComposer,
      isLiveSynced,
      loadConversationTree,
      models,
      presets,
      refreshConversations,
      searchQuery,
      selectedModelId,
      setEnableBrowser,
      setSelectedPresetId,
      showToast,
      t,
      treeView,
    ],
  );
  const handleNewChatRef = useRef(handleNewChat);
  handleNewChatRef.current = handleNewChat;

  const handleAllocateSpace = useCallback(
    async (profileId?: string | null) => {
      try {
        const created = await ipc.allocateBrowserSpace(
          activeConvId,
          profileId ?? null,
        );
      setSpaces((prev) =>
        prev.some((s) => s.spaceId === created.spaceId)
          ? prev
          : [...prev, created],
      );
      setActiveSpaceId(created.spaceId);
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
    }
  }, [activeConvId, setActiveSpaceId, setSpaces, showToast]);

  const handleSelectPreset = async (preset: Skill) => {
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
        await ipc.updateConversationSkill({
          conversationId: activeConvId,
          skillId: preset.id,
        });
        const view = await ipc.getConversationTree(activeConvId);
        setTreeView(view);
      } catch (err) {
        showToast(extractErrorMessage(err), "error", { err });
      }
    }
    showToast(`Preset active: ${preset.title}`);
    focusComposer();
  };

  const handleClearPreset = async () => {
    setSelectedPresetId(null);
    if (activeConvId) {
      try {
        await ipc.updateConversationSkill({
          conversationId: activeConvId,
          skillId: null,
        });
        const view = await ipc.getConversationTree(activeConvId);
        setTreeView(view);
        showToast("Preset cleared");
      } catch (err) {
        showToast(extractErrorMessage(err), "error", { err });
      }
    }
    focusComposer();
  };

  const handleCompactHistory = async () => {
    if (!activeConvId) return;
    try {
      const view = await ipc.compactConversation(activeConvId);
      setTreeView(view);
      showToast(t("budget.compactedToast"));
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
    }
  };

  const handleListCompactionSegments = useCallback(
    async (conversationId: string): Promise<CompactionSegment[]> => {
      try {
        return await ipc.listCompactionSegments(conversationId);
      } catch (err) {
        showToast(extractErrorMessage(err), "error", { err });
        return [];
      }
    },
    [showToast],
  );

  const handleRestoreCompactedSegment = useCallback(
    async (segmentId: string): Promise<boolean> => {
      const convId = activeConvIdRef.current;
      if (!convId) return false;
      try {
        const view = await ipc.restoreCompactedSegment({
          conversationId: convId,
          segmentId,
        });
        setTreeView(view);
        showToast(t("budget.compactionRestoredToast"));
        return true;
      } catch (err) {
        showToast(extractErrorMessage(err), "error", { err });
        return false;
      }
    },
    [setTreeView, showToast, t],
  );

  const handleDeleteConversation = async (id: string) => {
    const store = useSidebarStore.getState();
    const title =
      store.titleHints[id] ??
      (treeView?.conversation.id === id ? treeView.conversation.title : null) ??
      "Conversation";
    const wasActive = activeConvIdRef.current === id;
    const currentQuery = searchQueryRef.current;

    // Fetch deterministic remaining list directly (never rely on side-effects
    // inside a React setState reducer, which can be deferred under React 18 batching).
    try {
      const remainingInCurrentView = (
        await ipc.listConversations(currentQuery.trim() || null)
      ).filter((c) => c.id !== id);
      setConversations(remainingInCurrentView);

      if (wasActive) {
        const remainingUnfiltered =
          remainingInCurrentView.length === 0 && currentQuery.trim()
            ? (await ipc.listConversations(null)).filter((c) => c.id !== id)
            : undefined;
        const action = resolvePostDeleteAction({
          deletedId: id,
          activeConvId: activeConvIdRef.current,
          searchQuery: currentQuery,
          remainingInCurrentView,
          remainingUnfiltered,
        });
        if (action.type === "select") {
          await loadConversationTree(action.conversationId);
        } else {
          // For both clear-active and pending create-new, hold empty view during
          // the undo window so clicking Undo leaves no orphan conversation.
          setActiveConvId(null);
          setTreeView(null);
          setArtifact(null);
        }
      }
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
      return;
    }

    store.stageDelete({
      id,
      title,
      wasActive,
      onRestore: async () => {
        await refreshConversations(searchQueryRef.current);
        if (wasActive) {
          await loadConversationTree(id);
        }
        showToast("Conversation restored");
      },
      onCommit: async () => {
        try {
          await ipc.deleteConversation(id);
          const liveQuery = searchQueryRef.current;
          const remaining = await refreshConversations(liveQuery);
          if (
            wasActive &&
            activeConvIdRef.current === null &&
            !useChatStore.getState().currentDraft.trim()
          ) {
            const remainingUnfiltered =
              remaining.length === 0 && liveQuery.trim()
                ? await ipc.listConversations(null)
                : undefined;
            const action = resolvePostDeleteAction({
              deletedId: id,
              activeConvId: id,
              searchQuery: liveQuery,
              remainingInCurrentView: remaining,
              remainingUnfiltered,
            });
            if (action.type === "create-new") {
              await handleNewChatRef.current(null);
            }
          }
        } catch (err) {
          showToast(extractErrorMessage(err), "error", { err });
          await refreshConversations(searchQueryRef.current);
        }
      },
    });
  };

  const handleRenameConversation = async (id: string, title: string) => {
    try {
      const updated = await ipc.renameConversation(id, title);
      if (updated) {
        await refreshConversations(searchQuery);
        if (activeConvId === id) {
          setTreeView((prev) =>
            prev
              ? {
                  ...prev,
                  conversation: { ...prev.conversation, title: updated.title },
                }
              : prev,
          );
        }
        showToast("Thread renamed");
      }
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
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
      const filename = buildExportFilename(view.conversation.title, "md", {
        fallback: "noexp-conversation",
        uniqueSuffix: view.conversation.id.slice(0, 8),
      });
      triggerTextDownload(
        mdLines.join("\n"),
        filename,
        "text/markdown;charset=utf-8",
      );
      showToast("Exported conversation as Markdown");
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
    }
  };

  const handleAskFixError = (errorSummary: string) => {
    setPrompt(
      `The Preview artifact threw this runtime error:\n\`\`\`\n${errorSummary}\n\`\`\`\nPlease fix it and return the updated complete artifact.`,
    );
    focusComposer();
  };

  const handleSend = async (
    overrideText?: string,
    options?: {
      overrideConfig?: GlobalConfig;
      overrideAttachments?: Attachment[];
      clearDraftOnSuccess?: boolean;
    },
  ) => {
    const isOverrideSend = options?.clearDraftOnSuccess
      ? false
      : overrideText !== undefined;
    const content = (overrideText ?? prompt).trim();
    const sentAttachments =
      options?.overrideAttachments ?? (isOverrideSend ? [] : [...attachments]);
    if (!content && sentAttachments.length === 0) return;

    // Pre-flight gateway check (M4 / Card 1 Item 8b): never pop an error toast;
    // preserve draft + attachments, open Settings with API key focused, and auto-send on save.
    if (
      !isGatewayConfigured(config) &&
      !isGatewayConfigured(options?.overrideConfig ?? null)
    ) {
      if (overrideText !== undefined && !prompt.trim()) {
        setPrompt(content);
      }
      useChatStore.getState().setPendingGatewaySend({
        content,
        attachments: sentAttachments,
        isOverride: isOverrideSend,
      });
      onOpenSettingsForGateway();
      return;
    }

    if (sendingRef.current) return;
    sendingRef.current = true;

    try {
      let convId = activeConvId;
      let createdConv: Conversation | null = null;
      if (!convId) {
        const created = await ipc.createConversation({
          title: content.slice(0, 44) || t("chat.newChatTitle"),
          model: selectedModelId,
          skillId: selectedPresetId,
        });
        createdConv = created;
        convId = created.id;
        setActiveConvId(convId);
      }

      const activePath = treeView?.activePath ?? [];
      const parentId =
        activePath.length > 0 ? activePath[activePath.length - 1].id : null;

      setScrollSignal((n) => n + 1);

      const started = await ipc.sendMessage({
        conversationId: convId,
        parentId,
        content,
        model: selectedModelId,
        skillId: selectedPresetId,
        attachments: sentAttachments,
        enableThinking,
        enableBrowser,
      });

      // Only clear the user's draft & attachments AFTER IPC send succeeds (D-02)
      // and never wipe the draft when sending a quick-starter override prompt (D-03).
      if (!isOverrideSend) {
        setPrompt("");
        setAttachments([]);
        useChatStore.getState().setEnhancedSnapshot(null);
      }

      // M13 #8: Insert user + assistant placeholder nodes synchronously upon send_message
      // response so early run:delta chunks are never dropped waiting for getConversationTree.
      setTreeView((prev) =>
        insertSendPlaceholderNodes(prev, {
          conversation: createdConv,
          conversationId: convId,
          parentId,
          userMessageId: started.userMessageId ?? null,
          assistantMessageId: started.assistantMessageId,
          userContent: content,
          attachments: sentAttachments,
          model: selectedModelId,
        }),
      );

      useRunStore.getState().onSendResponse({
        runId: started.runId,
        conversationId: convId,
        assistantMessageId: started.assistantMessageId,
      });

      void refreshConversations(searchQuery);
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
    } finally {
      sendingRef.current = false;
    }
  };

  const handleRetryWithModel = async (
    assistantMessageId: string,
    modelId: string,
  ) => {
    if (!activeConvId) return;
    if (!isGatewayConfigured(config)) {
      onOpenSettingsForGateway();
      return;
    }
    try {
      setSelectedModelId(modelId);
      setScrollSignal((n) => n + 1);
      const started = await ipc.retryMessageWithModel({
        conversationId: activeConvId,
        targetAssistantId: assistantMessageId,
        model: modelId,
        enableThinking,
        enableBrowser,
      });
      setTreeView((prev) =>
        insertRetryPlaceholderNode(prev, {
          conversationId: activeConvId,
          targetAssistantId: assistantMessageId,
          assistantMessageId: started.assistantMessageId,
          model: modelId,
        }),
      );
      useRunStore.getState().onSendResponse({
        runId: started.runId,
        conversationId: activeConvId,
        assistantMessageId: started.assistantMessageId,
      });
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
    }
  };

  const handleCancel = async () => {
    const targetRunId = getActiveRunIdForConversation(activeConvIdRef.current);
    if (!targetRunId) return;
    try {
      const ok = await ipc.cancelRun(targetRunId);
      if (!ok) {
        useRunStore.getState().markUnconfirmedStop(targetRunId);
      }
    } catch (err) {
      // M4: Even if cancel_run fails, immediately mark stopped (unconfirmed) so the user is never locked out.
      useRunStore.getState().markUnconfirmedStop(targetRunId);
      showToast(extractErrorMessage(err), "error", { err });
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
      showToast(extractErrorMessage(err), "error", { err });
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
      showToast(extractErrorMessage(err), "error", { err });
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
      showToast(extractErrorMessage(err), "error", { err });
    }
  };

  const handleEnhancePrompt = async () => {
    if (!prompt.trim() || isEnhancing) return;
    const rawPrompt = prompt;
    setIsEnhancing(true);
    try {
      const res = await ipc.enhancePrompt({
        rawPrompt,
        skillId: selectedPresetId,
        modelId: selectedModelId,
      });
      if (res.enhancedPrompt !== rawPrompt) {
        useChatStore.getState().setEnhancedSnapshot({
          originalPrompt: rawPrompt,
          enhancedPrompt: res.enhancedPrompt,
          usedGateway: res.model.trim().length > 0,
        });
      }
      setPrompt(res.enhancedPrompt);
      showToast(
        res.model.trim().length > 0
          ? "Prompt polished via gateway"
          : "Prompt structured",
      );
      focusComposer();
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
    } finally {
      setIsEnhancing(false);
    }
  };

  const handleSaveConfig = async (next: GlobalConfig): Promise<boolean> => {
    try {
      const saved = await ipc.saveConfig(next);
      setConfig(saved);
      const configured = isGatewayConfigured(saved);
      useChatStore.getState().setGatewayConfigured(configured);
      if (activeConvId) {
        const budget = await ipc.getTokenBudget(activeConvId);
        setTreeView((prev) => (prev ? { ...prev, budget } : prev));
      }
      showToast(t("toast.settingsSaved"));
      if (configured) {
        void handleSyncModels(false);
        const pending = resolvePostGatewaySaveSend(
          saved,
          useChatStore.getState().pendingGatewaySend,
        );
        if (pending) {
          useChatStore.getState().consumePendingGatewaySend();
          void handleSend(pending.content, {
            overrideConfig: saved,
            overrideAttachments: pending.attachments,
            clearDraftOnSuccess: !pending.isOverride,
          });
        }
      }
      return true;
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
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
      showToast(extractErrorMessage(err), "error", { err });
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
      showToast(extractErrorMessage(err), "error", { err });
      return null;
    }
  };

  // SSH Handlers
  const handleListSshConfigAliases = useCallback(async (): Promise<
    SshConfigAlias[]
  > => {
    try {
      return await ipc.listSshConfigAliases();
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
      return [];
    }
  }, [showToast]);

  const handleSaveSshProfile = async (profile: SshHostConfig) => {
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
      showToast(extractErrorMessage(err), "error", { err });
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
      showToast(extractErrorMessage(err), "error", { err });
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
      showToast(`SSH ${updated.label}: ${updated.state}`);
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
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
      showToast(extractErrorMessage(err), "error", { err });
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
      showToast(extractErrorMessage(err), "error", { err });
      return null;
    }
  };

  const handleFetchOffloadedRef = async (
    refId: string,
  ): Promise<StoredOutput | null> => {
    try {
      return await ipc.fetchStoredOutput(refId, activeConvId);
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
      return null;
    }
  };

  const handleResolveApproval = async (
    requestId: string,
    approved: boolean,
    decision?: AskDecision,
  ) => {
    try {
      await ipc.resolveAsk({
        requestId,
        approved,
        note: null,
        decision: decision ?? null,
      });
      setPendingApprovals((prev) =>
        prev.filter((p) => p.requestId !== requestId),
      );
      showToast(
        approved ? "Approved — continuing" : "Action declined",
        "info",
      );
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
    }
  };

  return {
    refreshConversations, loadConversationTree, handleNewChat,
    handleAllocateSpace, handleSelectPreset, handleClearPreset,
    handleCompactHistory, handleListCompactionSegments, handleRestoreCompactedSegment,
    handleDeleteConversation, handleRenameConversation, handleExportConversation,
    handleAskFixError, handleSend, handleRetryWithModel, handleCancel,
    handleSwitchBranch, handleForkFromMessage, handleToggleMute,
    handleEnhancePrompt, handleSaveConfig, handlePreviewArtifact,
    handleReleaseSpace, handleRunBrowserActions, handleListSshConfigAliases,
    handleSaveSshProfile, handleDeleteSshProfile, handleConnectSshProfile,
    handleDisconnectSshProfile, handleExecuteSshCommand,
    handleFetchOffloadedRef, handleResolveApproval,
  };
}
