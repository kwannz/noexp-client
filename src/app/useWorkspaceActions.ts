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
import { logError } from "@/core/log";
import { processAttachmentFiles, readWorkspaceAttachment } from "@/features/chat/attachments";
import { forgetConversationSlideDrafts } from "@/core/slideDrafts";
import {
  useCallback,
  useEffect,
  useRef,
  type Dispatch,
  type SetStateAction,
} from "react";
import { parseAtMentions } from "@/core/atMentions";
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
  Skill,
} from "@/core/bindings";
import { refreshOpenChatTree } from "@/app/refreshChatTree";
import { useCompactionActions } from "@/app/useCompactionActions";
import { isCompactingByHand, parseCompactCommand, queuesForCompaction, useCompactionStore } from "@/core/compaction";
import { useConversationList } from "@/app/conversationList";
import { groupState, resolveGroupMode, useGroupStore } from "@/features/chat/groupStore";
import type { ArtifactPreview } from "@/core/artifacts";
import type { SplitPaneTab } from "@/core/layoutModel";
import { useI18n } from "@/core/i18n";
import { getActiveRunIdForConversation, useRunStore } from "@/core/runStore";
import { ipc, isGatewayConfigured } from "@/core/transport";
import { buildExportFilename, triggerTextDownload } from "@/ui/download";
import { parseAppError, type ShowToast } from "@/core/errors";
import {
  resolvePostDeleteAction,
  useSidebarStore,
} from "@/features/sidebar/store";
import {
  mainConversations,
  selectChatDraft,
  settleDraftSend,
  type SentDraft,
  shouldReuseEmptyConversation,
  useChatStore,
} from "@/features/chat/store";
import {
  insertRetryPlaceholderNode,
  insertSendPlaceholderNodes,
} from "@/app/runStreamBuffer";
import type { MainChatSelection } from "@/app/shellStore";
import { openSettingsForGateway } from "@/app/toolRegistry";


interface UseWorkspaceActionsParams {
  config: GlobalConfig | null;
  setConfig: Dispatch<SetStateAction<GlobalConfig | null>>;
  presets: Skill[];
  activeConvId: string | null;
  setMainSelection: Dispatch<SetStateAction<MainChatSelection>>;
  treeView: ConversationTreeView | null;
  setTreeView: (update: SetStateAction<ConversationTreeView | null>, conversationId?: string) => void;
  selectedPresetId: string | null;
  setSelectedPresetId: Dispatch<SetStateAction<string | null>>;
  setPrompt: Dispatch<SetStateAction<string>>;
  setAttachments: Dispatch<SetStateAction<Attachment[]>>;
  spaces: BrowserSpaceState[];
  setSpaces: Dispatch<SetStateAction<BrowserSpaceState[]>>;
  /** Reads the open browser sessions again; a failure is shown in the browser pane. */
  loadSpaces: () => Promise<void>;
  setActiveSpaceId: (spaceId: string) => void;
  setLastExecResult: (result: BrowserExecResult) => void;
  choosePreview: (artifact: ArtifactPreview) => void;
  forgetPreview: (conversationId: string) => void;
  setSplitTab: Dispatch<SetStateAction<SplitPaneTab>>;
  setSplitOpen: Dispatch<SetStateAction<boolean>>;
  setPendingApprovals: Dispatch<SetStateAction<AskRequest[]>>;
  handleSyncModels: (silent?: boolean) => Promise<void>;
  resetCatalog: (config: GlobalConfig) => void;
  focusComposer: () => void;
  showToast: ShowToast;
}

export function useWorkspaceActions({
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
}: UseWorkspaceActionsParams) {
  const { t } = useI18n();
  const compaction = useCompactionActions({ setTreeView, showToast });
  const sending = useRef(new Set<string | null>());
  const updateDraft = useChatStore((state) => state.updateDraft);
  const navigation = useRef(0);
  const creatingChat = useRef<{ origin: string | null; skillId: string | null; forceNew: boolean; workspaceRoot: string | null; request: Promise<string | null> } | null>(null);
  const activeConvIdRef = useRef(activeConvId);
  activeConvIdRef.current = activeConvId;

  useEffect(() => {
    useChatStore.getState().setGatewayConfigured(isGatewayConfigured(config));
  }, [config]);

  const refreshConversations = useCallback(
    async () => {
      try {
        return (await useConversationList.getState().refresh()).conversations;
      } catch (err) {
        showToast(err, "error");
        return [];
      }
    },
    [showToast],
  );

  const loadConversationTree = useCallback(
    async (conversationId: string, activate = true) => {
      const intent = activate ? ++navigation.current : navigation.current;
      if (!activate && activeConvIdRef.current !== conversationId) return false;
      const pending = activate ? { phase: "loading" as const, id: activeConvIdRef.current } : null;
      if (pending) setMainSelection(pending);
      try {
        const view = activate ? await ipc.getConversationTree(conversationId) : await refreshOpenChatTree(conversationId);
        if (!view) return false;
        if (intent !== navigation.current || (!activate && activeConvIdRef.current !== conversationId)) return false;
        setTreeView(view);
        if (activate) {
          activeConvIdRef.current = conversationId;
          setMainSelection({ phase: "ready", id: conversationId });
        }
        setSelectedPresetId(view.conversation.skillId);
        return true;
      } catch (err) {
        if (intent === navigation.current && (activate || activeConvIdRef.current === conversationId)) showToast(err, "error");
        if (pending) setMainSelection((current) => current === pending
          ? pending.id ? { phase: "ready", id: pending.id } : { phase: "failed", id: null, error: err }
          : current);
        return false;
      }
    },
    [
      setMainSelection,
      setSelectedPresetId,
      setTreeView,
      showToast,
    ],
  );

  const handleNewChat = useCallback(
    /** `workspaceRoot` starts the conversation bound to that folder (a workspace's own new-chat action). */
    async (skillId: string | null = null, forceNew = false, workspaceRoot: string | null = null) => {
      if (!forceNew && workspaceRoot === null && shouldReuseEmptyConversation(treeView, skillId)) {
        focusComposer();
        return treeView?.conversation.id ?? null;
      }
      const origin = activeConvIdRef.current;
      const existing = creatingChat.current;
      if (existing && existing.origin === origin && existing.skillId === skillId && existing.forceNew === forceNew && existing.workspaceRoot === workspaceRoot) return existing.request;
      const intent = ++navigation.current;
      const pending = { phase: "loading" as const, id: origin };
      setMainSelection(pending);
      const request = (async () => {
        try {
          const preset = presets.find((p) => p.id === skillId) ?? null;
          const created = await ipc.createConversation({
            title: preset ? `${preset.title} Session` : t("chat.newChatTitle"),
            skillId,
            workspaceRoot,
          });
          await refreshConversations();
          if (intent !== navigation.current || origin !== activeConvIdRef.current) return created.id;
          if (!await loadConversationTree(created.id)) return created.id;
          setSelectedPresetId(skillId);
          if (preset?.enabledTools.includes("ego_lite_browser")) {
            updateDraft(created.id, { enableBrowser: true });
          }
          focusComposer();
          return created.id;
        } catch (err) {
          setMainSelection((current) => current === pending
            ? origin ? { phase: "ready", id: origin } : { phase: "failed", id: null, error: err }
            : current);
          showToast(err, "error");
          return null;
        }
      })();
      creatingChat.current = { origin, skillId, forceNew, workspaceRoot, request };
      return request.finally(() => { if (creatingChat.current?.request === request) creatingChat.current = null; });
    },
    [
      focusComposer,
      setMainSelection,
      loadConversationTree,
      presets,
      refreshConversations,
      updateDraft,
      setSelectedPresetId,
      showToast,
      t,
      treeView,
    ],
  );
  const handleNewChatRef = useRef(handleNewChat);
  handleNewChatRef.current = handleNewChat;

  const handleAllocateSpace = useCallback(
    async (profileId?: string | null): Promise<BrowserSpaceState | null> => {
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
        return created;
      } catch (err) {
        showToast(err, "error");
        return null;
      }
    }, [activeConvId, setActiveSpaceId, setSpaces, showToast]);

  const handleSelectPreset = async (preset: Skill | null, conversationId = activeConvId) => {
    if (conversationId === activeConvId) setSelectedPresetId(preset?.id ?? null);
    if (preset?.enabledTools.includes("ego_lite_browser")) {
      updateDraft(conversationId, { enableBrowser: true });
      if (conversationId === activeConvId) {
        setSplitOpen(true);
        setSplitTab("browser");
        if (spaces.length === 0) void handleAllocateSpace();
      }
    }
    if (conversationId) {
      try {
        await ipc.updateConversationSkill({ conversationId, skillId: preset?.id ?? null });
        await refreshOpenChatTree(conversationId);
      } catch (err) {
        showToast(err, "error");
        return;
      }
    }
    if (conversationId === activeConvIdRef.current) focusComposer();
  };

  const handleClearPreset = () => handleSelectPreset(null);

  // The compact button and `/compact [instructions]` share this one entry (CTX-UX-01).
  const handleCompactHistory = (instructions: string | null = null, conversationId = activeConvId) =>
    compaction.compact(conversationId, instructions);
  const handleCancelCompaction = (conversationId: string) => compaction.cancel(conversationId);

  const handleListCompactionSegments = useCallback(
    async (conversationId: string): Promise<CompactionSegment[]> => {
      try {
        return await ipc.listCompactionSegments(conversationId);
      } catch (err) {
        showToast(err, "error");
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
        showToast(err, "error");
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
    const conversationList = useConversationList.getState();

    // The sidebar hides the staged chat itself; the remaining list decides what to open next.
    try {
      const listed = await conversationList.refresh();
      const currentQuery = listed.query;
      const remainingInCurrentView = listed.conversations.filter((c) => c.id !== id);

      if (wasActive) {
        const remainingUnfiltered =
          remainingInCurrentView.length === 0 && currentQuery.trim()
            ? mainConversations(await conversationList.listAll()).filter((c) => c.id !== id)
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
          setMainSelection({ phase: "ready", id: null });
          setTreeView(null, id);
        }
      }
    } catch (err) {
      showToast(err, "error");
      return;
    }

    store.stageDelete({
      id,
      title,
      wasActive,
      onRestore: async () => {
        await refreshConversations();
        if (wasActive) {
          await loadConversationTree(id);
        }
        showToast("Conversation restored");
      },
      onCommit: async () => {
        try {
          await ipc.deleteConversation(id);
          forgetPreview(id);
          // CREAO-05: slide drafts copy the conversation's replies onto this device; they go with it.
          try {
            forgetConversationSlideDrafts(id);
          } catch (err) {
            logError("slides", "forget_drafts_failed", err);
            showToast(err, "error");
          }
          const { query: liveQuery, conversations: remaining } = await conversationList.refresh();
          if (
            wasActive &&
            activeConvIdRef.current === null &&
            !selectChatDraft(useChatStore.getState(), null).text.trim()
          ) {
            const remainingUnfiltered =
              remaining.length === 0 && liveQuery.trim()
                ? mainConversations(await conversationList.listAll())
                : undefined;
            const action = resolvePostDeleteAction({
              deletedId: id,
              activeConvId: id,
              searchQuery: liveQuery,
              remainingInCurrentView: remaining,
              remainingUnfiltered,
            });
            if (action.type === "select") {
              await loadConversationTree(action.conversationId);
            } else if (action.type === "create-new") {
              await handleNewChatRef.current(null);
            }
          }
        } catch (err) {
          showToast(err, "error");
          await refreshConversations();
        }
      },
    });
  };

  const handleRenameConversation = async (id: string, title: string) => {
    try {
      const updated = await ipc.renameConversation(id, title);
      if (updated) {
        await refreshConversations();
        setTreeView((prev) => prev
          ? { ...prev, conversation: { ...prev.conversation, title: updated.title } }
          : prev, id);
        showToast("Thread renamed");
      }
    } catch (err) {
      showToast(err, "error");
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
      showToast(err, "error");
    }
  };

  const handleAskFixError = (errorSummary: string, owner = activeConvId) => {
    updateDraft(owner, { text: t("studio.fixErrorPrompt", { error: errorSummary }) });
    if (owner === activeConvId) focusComposer();
  };

  /** Adds text after the owner's draft, keeping what the user already typed (CREAO-05 slide decks). */
  const handleAppendToDraft = (text: string, owner = activeConvId) => {
    updateDraft(owner, (current) => ({
      text: current.text.trim() ? current.text.trimEnd() + "\n\n" + text : text,
    }));
    if (owner === activeConvId) focusComposer();
  };

  /**
   * CREAO-07: the Files tool's "Attach to chat". The file is read again from disk and added to the
   * owner's draft under the composer's limits (count, size, text check); returns why it was not.
   */
  const handleAttachWorkspaceFile = async (relPath: string, owner: string): Promise<string[]> => {
    const existing = selectChatDraft(useChatStore.getState(), owner).attachments;
    const { accepted, errors } = await processAttachmentFiles([{ name: relPath, type: "text/plain", size: 0 }], existing,
      () => readWorkspaceAttachment(owner, relPath, t));
    if (accepted.length > 0) updateDraft(owner, (current) => ({ attachments: [...current.attachments, ...accepted] }));
    return errors;
  };

  /** Puts a message in the queue the compaction by hand sends when it ends; the draft clears once queued. */
  const queueUntilCompacted = async (
    owner: string, content: string, attachments: Attachment[], sentDraft: SentDraft | null,
  ) => {
    try {
      await settleDraftSend(owner, sentDraft, ipc.enqueueMessage({ conversationId: owner, content, attachments }));
      showToast(t("toast.compactionQueued"));
    } catch (err) {
      showToast(err, "error");
    }
  };

  const handleSend = async (
    overrideText?: string,
    options?: {
      conversationId?: string | null;
      returnToParent?: boolean;
      overrideConfig?: GlobalConfig;
      overrideAttachments?: Attachment[];
      clearDraftOnSuccess?: boolean;
    },
  ) => {
    const owner = options?.conversationId === undefined ? activeConvId : options.conversationId;
    const state = useChatStore.getState();
    const draft = selectChatDraft(state, owner);
    const isOverrideSend = options?.clearDraftOnSuccess
      ? false
      : overrideText !== undefined;
    const content = (overrideText ?? draft.text).trim();
    const sentAttachments =
      options?.overrideAttachments ?? (isOverrideSend ? [] : draft.attachments);
    if (!content && sentAttachments.length === 0) return;

    // `/compact [instructions]` compacts instead of sending (pi): the draft clears at once, and
    // the compaction itself stops a reply that is still running.
    const compactCommand = isOverrideSend ? null : parseCompactCommand(content);
    if (compactCommand) {
      updateDraft(owner, (current) => ({ text: current.text === draft.text ? "" : current.text }));
      await handleCompactHistory(compactCommand.instructions, owner);
      return;
    }
    const group = groupState(owner);
    const sentDraft: SentDraft | null = isOverrideSend ? null : { text: draft.text, content, attachments: sentAttachments };
    // pi `queueCompactionMessage`: while compacting by hand, input waits in the message queue and
    // is sent when the compaction ends. Group conversations have no queue (GC-02).
    if (owner && queuesForCompaction(isCompactingByHand(useCompactionStore.getState(), owner))) {
      if (group.bots.length > 0) showToast(t("toast.compactionWaitBeforeSend"));
      else await queueUntilCompacted(owner, content, sentAttachments, sentDraft);
      return;
    }

    // Pre-flight gateway check (M4 / Card 1 Item 8b): never pop an error toast;
    // preserve draft + attachments, open Settings with API key focused, and auto-send on save.
    if (
      !isGatewayConfigured(config) &&
      !isGatewayConfigured(options?.overrideConfig ?? null)
    ) {
      if (overrideText !== undefined && !draft.text.trim() && !options?.returnToParent) {
        updateDraft(owner, { text: content });
      }
      useChatStore.getState().setPendingGatewaySend({
        conversationId: owner,
        content,
        attachments: sentAttachments,
        returnToParent: options?.returnToParent,
        isOverride: isOverrideSend,
      });
      openSettingsForGateway();
      return;
    }

    // GC-01: a conversation with group members is answered by them, not by a single run.
    if (owner && group.bots.length > 0 && !options?.returnToParent) {
      if (sentAttachments.length > 0) {
        showToast(t("group.attachmentsUnsupported"), "error");
        return;
      }
      if (sending.current.has(owner) || group.activeRoundId) return;
      sending.current.add(owner);
      try {
        updateDraft(owner, (d) => ({ scrollSignal: d.scrollSignal + 1 }));
        const started = await ipc.sendGroupMessage({ conversationId: owner, content, mode: resolveGroupMode(content, group) });
        useGroupStore.getState().patch(owner, { activeRoundId: started.roundId, lastRound: null });
        if (!isOverrideSend) {
          updateDraft(owner, (current) => ({
            text: current.text.trim() === content && current.text === draft.text ? "" : current.text,
            enhancedSnapshot: null,
          }));
        }
        await refreshOpenChatTree(owner);
        void refreshConversations();
      } catch (err) {
        showToast(err, "error");
      } finally {
        sending.current.delete(owner);
      }
      return;
    }

    const sendPending = sending.current.has(owner);
    const queueForParent = owner && options?.returnToParent && (sendPending || getActiveRunIdForConversation(owner));
    if (sendPending && !queueForParent) return;

    try {
      if (queueForParent) {
        await ipc.enqueueMessage({ conversationId: owner, content, attachments: sentAttachments });
        showToast(t("side.queued"));
        return;
      }
      sending.current.add(owner);
      const tree = owner ? useChatStore.getState().trees[owner] ?? await ipc.getConversationTree(owner) : null;
      const skillId = tree ? tree.conversation.skillId : selectedPresetId;
      const reasoningEffort = draft.reasoningEffort ?? tree?.conversation.reasoningEffort ?? config?.defaultReasoningEffort ?? "default";
      let convId = owner;
      let createdConv: Conversation | null = null;
      if (!convId) {
        const created = await ipc.createConversation({
          title: content.slice(0, 44) || t("chat.newChatTitle"),
          skillId,
        });
        createdConv = created;
        convId = created.id;
        setMainSelection({ phase: "ready", id: convId });
      }
      // GW-MODELS: every turn runs on the conversation's own model.
      const model = createdConv?.activeModel ?? tree?.conversation.activeModel ?? null;

      const activePath = tree?.activePath ?? [];
      const parentId =
        activePath.length > 0 ? activePath[activePath.length - 1].id : null;

      updateDraft(convId, (d) => ({ scrollSignal: d.scrollSignal + 1 }));

      const parsedMentions = options?.returnToParent
        ? { directDelegations: [], preloadSkills: [] }
        : parseAtMentions(content, presets);
      // Only clear the user's draft & attachments AFTER IPC send succeeds (D-02)
      // and never wipe the draft when sending a quick-starter override prompt (D-03).
      const started = await settleDraftSend(owner, sentDraft, ipc.sendMessage({
        conversationId: convId,
        parentId,
        content,
        model,
        skillId,
        attachments: sentAttachments,
        enableThinking: reasoningEffort !== "default",
        enableBrowser: draft.enableBrowser,
        reasoningEffort,
        directDelegations: parsedMentions.directDelegations,
        preloadSkills: parsedMentions.preloadSkills,
      }));

      // M13 #8: Insert user + assistant placeholder nodes synchronously upon send_message
      // response so early run:delta chunks are never dropped waiting for getConversationTree.
      const target = convId;
      if (!owner || useChatStore.getState().trees[target]) setTreeView((prev) =>
        insertSendPlaceholderNodes(prev, {
          conversation: createdConv,
          conversationId: target,
          parentId,
          userMessageId: started.userMessageId ?? null,
          assistantMessageId: started.assistantMessageId,
          userContent: content,
          attachments: sentAttachments,
          model: model ?? "",
        }), target,
      );

      useRunStore.getState().onSendResponse({
        runId: started.runId,
        conversationId: convId,
        assistantMessageId: started.assistantMessageId,
      });

      if (options?.returnToParent) showToast(t("side.sent"));
      void refreshConversations();
    } catch (err) {
      // A compaction by hand began after the check above (CTX-029): queue it like the check would.
      if (owner && queuesForCompaction(false, parseAppError(err).code)) {
        await queueUntilCompacted(owner, content, sentAttachments, sentDraft);
      } else {
        showToast(err, "error");
      }
    } finally {
      if (!queueForParent) sending.current.delete(owner);
    }
  };

  const handleRetryWithModel = async (
    assistantMessageId: string, owner = activeConvId,
  ) => {
    if (!owner) return;
    if (!isGatewayConfigured(config)) {
      openSettingsForGateway();
      return;
    }
    try {
      const state = useChatStore.getState();
      const draft = selectChatDraft(state, owner);
      const reasoningEffort = draft.reasoningEffort ?? state.trees[owner]?.conversation.reasoningEffort ?? config?.defaultReasoningEffort ?? "default";
      updateDraft(owner, (d) => ({ scrollSignal: d.scrollSignal + 1 }));
      const model = state.trees[owner]?.conversation.activeModel ?? (await ipc.getConversationTree(owner)).conversation.activeModel;
      const started = await ipc.retryMessageWithModel({
        conversationId: owner,
        targetAssistantId: assistantMessageId,
        model,
        enableThinking: reasoningEffort !== "default",
        enableBrowser: draft.enableBrowser,
        reasoningEffort,
      });
      setTreeView((prev) =>
        insertRetryPlaceholderNode(prev, {
          conversationId: owner,
          targetAssistantId: assistantMessageId,
          assistantMessageId: started.assistantMessageId,
          model,
        }), owner,
      );
      useRunStore.getState().onSendResponse({
        runId: started.runId,
        conversationId: owner,
        assistantMessageId: started.assistantMessageId,
      });
    } catch (err) {
      showToast(err, "error");
    }
  };

  const handleCancel = async (owner = activeConvIdRef.current) => {
    const roundId = groupState(owner).activeRoundId;
    if (owner && roundId) {
      try {
        if (!(await ipc.cancelGroupRound(roundId))) useGroupStore.getState().patch(owner, { activeRoundId: null });
      } catch (err) {
        showToast(err, "error");
      }
      return;
    }
    const targetRunId = getActiveRunIdForConversation(owner);
    if (!targetRunId) return;
    try {
      const ok = await ipc.cancelRun(targetRunId);
      if (!ok) {
        useRunStore.getState().markUnconfirmedStop(targetRunId);
      }
    } catch (err) {
      // M4: Even if cancel_run fails, immediately mark stopped (unconfirmed) so the user is never locked out.
      useRunStore.getState().markUnconfirmedStop(targetRunId);
      showToast(err, "error");
    }
  };

  const handleSwitchBranch = async (parentId: string, childId: string, owner = activeConvId) => {
    if (!owner) return;
    try {
      const view = await ipc.switchBranch({
        conversationId: owner,
        parentId,
        childId,
      });
      setTreeView(view);
    } catch (err) {
      showToast(err, "error");
    }
  };

  const handleToggleMute = async (messageId: string, muted: boolean, owner = activeConvId) => {
    if (!owner) return;
    try {
      const budget = await ipc.setMessageMuted({
        conversationId: owner,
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
      }, owner);
    } catch (err) {
      showToast(err, "error");
    }
  };

  const handleEnhancePrompt = async (owner = activeConvId) => {
    const state = useChatStore.getState();
    const draft = selectChatDraft(state, owner);
    const rawPrompt = draft.text;
    if (!rawPrompt.trim() || draft.enhancing) return;
    updateDraft(owner, { enhancing: true });
    try {
      const res = await ipc.enhancePrompt({
        rawPrompt,
        skillId: owner ? state.trees[owner]?.conversation.skillId ?? null : selectedPresetId,
        modelId: owner ? state.trees[owner]?.conversation.activeModel ?? null : null,
      });
      if (selectChatDraft(useChatStore.getState(), owner).text !== rawPrompt) return;
      updateDraft(owner, {
        text: res.enhancedPrompt,
        enhancedSnapshot: res.enhancedPrompt === rawPrompt ? null : {
          originalPrompt: rawPrompt, enhancedPrompt: res.enhancedPrompt, usedGateway: res.model.trim().length > 0,
        },
      });
      showToast(
        res.model.trim().length > 0
          ? "Prompt polished via gateway"
          : "Prompt structured",
      );
      if (owner === activeConvIdRef.current) focusComposer();
    } catch (err) {
      showToast(err, "error");
    } finally {
      updateDraft(owner, { enhancing: false });
    }
  };

  // The Settings drawer shows a refused save in place (UX-KEY-1), so no toast repeats it.
  const handleSaveConfig = async (next: GlobalConfig): Promise<true | { error: unknown }> => {
    try {
      const saved = await ipc.saveConfig(next);
      setConfig(saved);
      resetCatalog(saved);
      const configured = isGatewayConfigured(saved);
      useChatStore.getState().setGatewayConfigured(configured);
      if (activeConvId) {
        const budget = await ipc.getTokenBudget(activeConvId);
        setTreeView((prev) => (prev ? { ...prev, budget } : prev), activeConvId);
      }
      showToast(t("toast.settingsSaved"));
      if (configured) {
        void handleSyncModels(false);
        for (const pending of useChatStore.getState().takeConfiguredGatewaySends(saved)) {
          void handleSend(pending.content, {
            conversationId: pending.conversationId,
            returnToParent: pending.returnToParent,
            overrideConfig: saved,
            overrideAttachments: pending.attachments,
            clearDraftOnSuccess: !pending.isOverride,
          });
        }
      }
      return true;
    } catch (err) {
      return { error: err };
    }
  };

  const handlePreviewArtifact = (nextArtifact: ArtifactPreview) => {
    choosePreview(nextArtifact);
    setSplitTab("preview");
    setSplitOpen(true);
  };

  const handleReleaseSpace = async (spaceId: string) => {
    try {
      await ipc.releaseBrowserSpace(spaceId);
      setSpaces((prev) => prev.filter((space) => space.spaceId !== spaceId));
    } catch (err) {
      showToast(err, "error");
    }
  };

  const handleRunBrowserActions = async (
    spaceId: string,
    actions: BrowserAction[],
    taskDoneCleanup: boolean,
  ): Promise<BrowserExecResult> => {
    const result = await ipc.executeBrowserScript({
      conversationId: activeConvId,
      spaceId,
      actions,
      taskDoneCleanup,
    });
    setLastExecResult(result);
    void loadSpaces();
    return result;
  };

  const handlePickBrowserElement = async (spaceId: string): Promise<void> => {
    try {
      const picked = await ipc.pickBrowserElement(spaceId);
      if (picked.cancelled) {
        showToast(t("browser.ego.pickElementCancelled"), "info");
        return;
      }
      const quote = picked.untrustedQuote?.trim();
      if (quote) {
        setPrompt((prev) => (prev.trim() ? `${prev.trimEnd()}\n\n${quote}` : quote));
      }
      if (picked.screenshotBase64 && picked.screenshotBase64.length > 0) {
        const cleanTag = (picked.tag ?? "node").replace(/[^a-z0-9_-]/gi, "") || "node";
        const att: Attachment = {
          id: `picked-el-${Date.now()}`,
          kind: "image",
          name: `element-${cleanTag}.png`,
          mimeType: "image/png",
          dataUrlOrPath: `data:image/png;base64,${picked.screenshotBase64}`,
          sizeBytes: Math.floor((picked.screenshotBase64.length * 3) / 4),
        };
        setAttachments((prev) => [...prev, att]);
      }
      focusComposer();
      showToast(t("browser.ego.pickElementAttached"), "info");
    } catch (err) {
      showToast(err, "error");
    }
  };

  const handleResolveApproval = async (
    requestId: string,
    approved: boolean,
    decision?: AskDecision,
  ): Promise<boolean> => {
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
        approved ? t("ask.approvedToast") : t("ask.declinedToast"),
        "info",
      );
      return true;
    } catch (err) {
      showToast(err, "error");
      return false;
    }
  };

  return {
    refreshConversations, loadConversationTree, handleNewChat,
    handleAllocateSpace, handleSelectPreset, handleClearPreset,
    handleCompactHistory, handleCancelCompaction, handleListCompactionSegments, handleRestoreCompactedSegment,
    handleDeleteConversation, handleRenameConversation, handleExportConversation,
    handleAskFixError, handleAppendToDraft, handleAttachWorkspaceFile, handleSend, handleRetryWithModel, handleCancel,
    handleSwitchBranch, handleToggleMute,
    handleEnhancePrompt, handleSaveConfig, handlePreviewArtifact,
    handleReleaseSpace, handleRunBrowserActions, handlePickBrowserElement,
    handleResolveApproval,
  };
}
