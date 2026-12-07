/**
 * 职责：统一管理会话生命周期、消息发送/重试/取消、上下文压缩、工作区状态/权限切换、工作流审批与浏览器空间动作。
 * 边界与依赖：归属 `src/app/` 编排层，组合 `@/core/transport`、`@/core/runStore` 与各 feature store，供 `App.tsx` 与 `ChatWorkspace.tsx` 消费。
 * 核心不变量/约束：草稿仅在 IPC 接受后清理（D-02）；网关未配置时暂存待发草稿并引导设置；并发导航使用递增代数防乱序覆盖。
 */
import { useCallback, useEffect, useMemo, useRef, useState, type Dispatch, type SetStateAction } from "react";
import { parseAtMentions } from "@/core/atMentions";
import type { ArtifactPreview } from "@/core/artifacts";
import type {
  AskDecision, AskRequest, Attachment, BrowserAction, BrowserExecResult, BrowserSpaceState,
  CompactionSegment, Conversation, ConversationTreeView, ConversationWorkspaceCreatedPayload,
  GlobalConfig, PermissionMode, Skill, WorkflowState,
} from "@/core/bindings";
import { isCompactingByHand, parseCompactCommand, queuesForCompaction, useCompactionStore } from "@/core/compaction";
import { parseAppError, type ShowToast } from "@/core/errors";
import { parseHistoryCommand } from "@/core/historyCommands";
import { useI18n } from "@/core/i18n";
import { formatGatewayHost } from "@/ui/format";
import type { SplitPaneTab } from "@/core/layoutModel";
import { logError, logWarn } from "@/core/log";
import { cyclePermissionMode } from "@/core/permissionHelpers";
import { getActiveRunIdForConversation, useRunStore } from "@/core/runStore";
import { selectEnabledSystemSkills, useSystemSkillsCatalog } from "@/core/systemSkillsCatalog";
import { forgetConversationSlideDrafts } from "@/core/slideDrafts";
import { ipc, isGatewayConfigured } from "@/core/transport";
import { buildExportFilename, triggerTextDownload } from "@/ui/download";
import { isImeComposing } from "@/ui/ime";
import { useConversationList } from "@/app/conversationList";
import { refreshOpenChatTree } from "@/app/refreshChatTree";
import { insertRetryPlaceholderNode, insertSendPlaceholderNodes } from "@/app/runStreamBuffer";
import type { MainChatSelection } from "@/app/shellStore";
import { useLayoutStore } from "@/core/layoutStore";
import { openSettingsForGateway } from "@/app/toolRegistry";
import { useCompactionActions } from "@/app/useCompactionActions";
import { processAttachmentFiles, readWorkspaceAttachment } from "@/features/chat/attachments";
import { groupState, resolveGroupMode, useGroupStore } from "@/features/chat/groupStore";
import {
  mainConversations, selectChatDraft, settleDraftSend,
  shouldReuseEmptyConversation, useChatStore, type SentDraft,
} from "@/features/chat/store";
import { useReviewStore } from "@/features/review/store";
import { resolvePostDeleteAction, useSidebarStore } from "@/features/sidebar/store";
import { useWorkflowStore } from "@/features/workflows/store";
import { useWorkspaceSnapshot, useWorkspaceStore } from "@/features/workspace/store";

export const GROUNDING_WARNINGS_STORAGE_KEY = "noexp-grounding-warnings-v1";
const MAX_PERSISTED_GROUNDING_MESSAGES = 200;

interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

function getDefaultStorage(): StorageLike | null {
  try { return typeof window !== "undefined" && window.localStorage ? window.localStorage : null; }
  catch (err) { logWarn("grounding", "local_storage_unavailable", err); return null; }
}

export function loadPersistedGroundingWarnings(storage: StorageLike | null = getDefaultStorage()): Record<string, string[]> {
  if (!storage) return {};
  try {
    const raw = storage.getItem(GROUNDING_WARNINGS_STORAGE_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const out: Record<string, string[]> = {};
    for (const [msgId, list] of Object.entries(parsed)) {
      if (!msgId.trim() || !Array.isArray(list)) continue;
      const clean = list.filter((item): item is string => typeof item === "string" && item.trim().length > 0);
      if (clean.length > 0) out[msgId] = clean;
    }
    return out;
  } catch (err) {
    logWarn("grounding", "load_persisted_warnings_failed", err);
    return {};
  }
}

export function savePersistedGroundingWarnings(
  warningsByMessage: Record<string, string[]>,
  storage: StorageLike | null = getDefaultStorage(),
  maxEntries = MAX_PERSISTED_GROUNDING_MESSAGES,
): Record<string, string[]> {
  const entries = Object.entries(warningsByMessage).filter(([id, list]) => id.trim().length > 0 && list.length > 0);
  const bounded = Object.fromEntries(entries.length > maxEntries ? entries.slice(entries.length - maxEntries) : entries);
  if (storage) {
    try { storage.setItem(GROUNDING_WARNINGS_STORAGE_KEY, JSON.stringify(bounded)); }
    catch (err) { logWarn("grounding", "persist_warnings_failed", err); }
  }
  return bounded;
}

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
  loadSpaces: () => Promise<void>;
  setActiveSpaceId: (spaceId: string) => void;
  setLastExecResult: (result: BrowserExecResult) => void;
  choosePreview: (artifact: ArtifactPreview) => void;
  forgetPreview: (conversationId: string) => void;
  anyDrawerOpen: boolean;
  isCompactViewport: boolean;
  splitOpen: boolean;
  splitTab: SplitPaneTab;
  setSplitTab: Dispatch<SetStateAction<SplitPaneTab>>;
  setSplitOpen: Dispatch<SetStateAction<boolean>>;
  setSidebarOpen: (open: boolean) => void;
  closeAllOverlays: () => void;
  setPendingApprovals: Dispatch<SetStateAction<AskRequest[]>>;
  handleSyncModels: (silent?: boolean) => Promise<void>;
  resetCatalog: (config: GlobalConfig) => void;
  focusComposer: () => void;
  showToast: ShowToast;
}

export function useWorkspaceActions(p: UseWorkspaceActionsParams) {
  const {
    config, setConfig, presets, activeConvId, setMainSelection, treeView, setTreeView,
    selectedPresetId, setSelectedPresetId, setPrompt, setAttachments, spaces, setSpaces,
    loadSpaces, setActiveSpaceId, setLastExecResult, choosePreview, forgetPreview,
    anyDrawerOpen, splitOpen, splitTab, setSplitTab, setSplitOpen,
    setPendingApprovals, handleSyncModels, resetCatalog,
    focusComposer, showToast,
  } = p;
  const { t } = useI18n();
  const compaction = useCompactionActions({ setTreeView, showToast });
  const sending = useRef(new Set<string | null>());
  const updateDraft = useChatStore((state) => state.updateDraft);
  const navigation = useRef(0);
  const creatingChat = useRef<{
    origin: string | null; skillId: string | null; forceNew: boolean; workspaceRoot: string | null; request: Promise<string | null>;
  } | null>(null);
  const activeConvIdRef = useRef(activeConvId);
  activeConvIdRef.current = activeConvId;
  const showToastRef = useRef(showToast);
  showToastRef.current = showToast;

  useEffect(() => {
    useChatStore.getState().setGatewayConfigured(isGatewayConfigured(config));
  }, [config]);

  const refreshConversations = useCallback(async () => {
    try { return (await useConversationList.getState().refresh()).conversations; }
    catch (err) { showToast(err, "error"); return []; }
  }, [showToast]);

  const loadConversationTree = useCallback(async (conversationId: string, activate = true) => {
    if (activate) useLayoutStore.getState().setActivePage(null);
    const intent = activate ? ++navigation.current : navigation.current;
    if (!activate && activeConvIdRef.current !== conversationId) return false;
    const pending: MainChatSelection | null = activate ? { phase: "loading", id: activeConvIdRef.current } : null;
    if (pending) setMainSelection(pending);
    try {
      const view = activate ? await ipc.getConversationTree(conversationId) : await refreshOpenChatTree(conversationId);
      if (!view || intent !== navigation.current || (!activate && activeConvIdRef.current !== conversationId)) return false;
      setTreeView(view);
      if (activate) {
        activeConvIdRef.current = conversationId;
        setMainSelection({ phase: "ready", id: conversationId });
      }
      setSelectedPresetId(view.conversation.skillId);
      return true;
    } catch (err) {
      if (intent === navigation.current && (activate || activeConvIdRef.current === conversationId)) showToast(err, "error");
      if (pending) {
        setMainSelection((cur) => (cur === pending ? (pending.id ? { phase: "ready", id: pending.id } : { phase: "failed", id: null, error: err }) : cur));
      }
      return false;
    }
  }, [setMainSelection, setSelectedPresetId, setTreeView, showToast]);

  const refreshConversationAndList = useCallback(async (id: string) => {
    await Promise.all([loadConversationTree(id, false), refreshConversations()]);
  }, [loadConversationTree, refreshConversations]);

  const handleNewChat = useCallback(async (skillId: string | null = null, forceNew = false, workspaceRoot: string | null = null) => {
    useLayoutStore.getState().setActivePage(null);
    if (!forceNew && workspaceRoot === null && shouldReuseEmptyConversation(treeView, skillId)) {
      focusComposer();
      return treeView?.conversation.id ?? null;
    }
    const origin = activeConvIdRef.current;
    const existing = creatingChat.current;
    if (existing && existing.origin === origin && existing.skillId === skillId && existing.forceNew === forceNew && existing.workspaceRoot === workspaceRoot) {
      return existing.request;
    }
    const intent = ++navigation.current;
    const pending: MainChatSelection = { phase: "loading", id: origin };
    setMainSelection(pending);
    const request = (async () => {
      try {
        const preset = presets.find((item) => item.id === skillId) ?? null;
        const created = await ipc.createConversation({ title: preset ? `${preset.title} Session` : t("chat.newChatTitle"), skillId, workspaceRoot });
        await refreshConversations();
        if (intent !== navigation.current || origin !== activeConvIdRef.current) return created.id;
        if (!(await loadConversationTree(created.id))) return created.id;
        setSelectedPresetId(skillId);
        if (preset?.enabledTools.includes("ego_lite_browser")) updateDraft(created.id, { enableBrowser: true });
        focusComposer();
        return created.id;
      } catch (err) {
        setMainSelection((cur) => (cur === pending ? (origin ? { phase: "ready", id: origin } : { phase: "failed", id: null, error: err }) : cur));
        showToast(err, "error");
        return null;
      }
    })();
    creatingChat.current = { origin, skillId, forceNew, workspaceRoot, request };
    return request.finally(() => { if (creatingChat.current?.request === request) creatingChat.current = null; });
  }, [focusComposer, loadConversationTree, presets, refreshConversations, setMainSelection, setSelectedPresetId, showToast, t, treeView, updateDraft]);
  const handleNewChatRef = useRef(handleNewChat);
  handleNewChatRef.current = handleNewChat;

  const handleAllocateSpace = useCallback(async (profileId?: string | null): Promise<BrowserSpaceState | null> => {
    try {
      const created = await ipc.allocateBrowserSpace(activeConvId, profileId ?? null);
      setSpaces((prev) => (prev.some((s) => s.spaceId === created.spaceId) ? prev : [...prev, created]));
      setActiveSpaceId(created.spaceId);
      return created;
    } catch (err) { showToast(err, "error"); return null; }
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
      } catch (err) { showToast(err, "error"); return; }
    }
    if (conversationId === activeConvIdRef.current) focusComposer();
  };

  const handleCompactHistory = (instructions: string | null = null, conversationId = activeConvId) => compaction.compact(conversationId, instructions);
  const handleCancelCompaction = (conversationId: string) => compaction.cancel(conversationId);

  const handleListCompactionSegments = useCallback(async (conversationId: string): Promise<CompactionSegment[]> => {
    try { return await ipc.listCompactionSegments(conversationId); }
    catch (err) { showToast(err, "error"); return []; }
  }, [showToast]);

  const handleRestoreCompactedSegment = useCallback(async (segmentId: string): Promise<boolean> => {
    const convId = activeConvIdRef.current;
    if (!convId) return false;
    try {
      setTreeView(await ipc.restoreCompactedSegment({ conversationId: convId, segmentId }));
      showToast(t("budget.compactionRestoredToast"));
      return true;
    } catch (err) { showToast(err, "error"); return false; }
  }, [setTreeView, showToast, t]);

  const handleDeleteConversation = async (id: string) => {
    const store = useSidebarStore.getState();
    const title = store.titleHints[id] ?? (treeView?.conversation.id === id ? treeView.conversation.title : null) ?? "Conversation";
    const wasActive = activeConvIdRef.current === id;
    const conversationList = useConversationList.getState();
    const pickNextAction = async (deletedId: string, activeId: string | null, query: string, remaining: Conversation[]) => {
      const remainingUnfiltered = remaining.length === 0 && query.trim()
        ? mainConversations(await conversationList.listAll()).filter((c) => c.id !== deletedId) : undefined;
      return resolvePostDeleteAction({ deletedId, activeConvId: activeId, searchQuery: query, remainingInCurrentView: remaining, remainingUnfiltered });
    };

    try {
      const listed = await conversationList.refresh();
      if (wasActive) {
        const action = await pickNextAction(id, activeConvIdRef.current, listed.query, listed.conversations.filter((c) => c.id !== id));
        if (action.type === "select") await loadConversationTree(action.conversationId);
        else { setMainSelection({ phase: "ready", id: null }); setTreeView(null, id); }
      }
    } catch (err) { showToast(err, "error"); return; }

    store.stageDelete({
      id, title, wasActive,
      onRestore: async () => {
        await refreshConversations();
        if (wasActive) await loadConversationTree(id);
        showToast("Conversation restored");
      },
      onCommit: async () => {
        try {
          await ipc.deleteConversation(id);
          useGroupStore.getState().clearGroup(id);
          forgetPreview(id);
          try { forgetConversationSlideDrafts(id); }
          catch (err) { logError("slides", "forget_drafts_failed", err); showToast(err, "error"); }
          const { query: liveQuery, conversations: remaining } = await conversationList.refresh();
          if (wasActive && activeConvIdRef.current === null && !selectChatDraft(useChatStore.getState(), null).text.trim()) {
            const action = await pickNextAction(id, id, liveQuery, remaining);
            if (action.type === "select") await loadConversationTree(action.conversationId);
            else if (action.type === "create-new") await handleNewChatRef.current(null);
          }
        } catch (err) { showToast(err, "error"); await refreshConversations(); }
      },
    });
  };

  const handleRenameConversation = async (id: string, title: string) => {
    try {
      const updated = await ipc.renameConversation(id, title);
      if (!updated) return;
      await refreshConversations();
      setTreeView((prev) => (prev ? { ...prev, conversation: { ...prev.conversation, title: updated.title } } : prev), id);
      showToast("Thread renamed");
    } catch (err) { showToast(err, "error"); }
  };

  const handleExportConversation = async (id: string) => {
    try {
      const view = await ipc.getConversationTree(id);
      const mdLines = [`# ${view.conversation.title}`, "", `> Model: ${view.conversation.activeModel} · Exported ${new Date().toISOString()}`, ""];
      for (const msg of view.activePath) mdLines.push(`## ${msg.role === "user" ? "User" : msg.model ?? "Assistant"}`, "", msg.content, "");
      const filename = buildExportFilename(view.conversation.title, "md", { fallback: "noexp-conversation", uniqueSuffix: view.conversation.id.slice(0, 8) });
      triggerTextDownload(mdLines.join("\n"), filename, "text/markdown;charset=utf-8");
      showToast("Exported conversation as Markdown");
    } catch (err) { showToast(err, "error"); }
  };

  const handleAskFixError = (errorSummary: string, owner = activeConvId) => {
    updateDraft(owner, { text: t("studio.fixErrorPrompt", { error: errorSummary }) });
    if (owner === activeConvId) focusComposer();
  };

  const handleAppendToDraft = (text: string, owner = activeConvId) => {
    updateDraft(owner, (cur) => ({ text: cur.text.trim() ? `${cur.text.trimEnd()}\n\n${text}` : text }));
    if (owner === activeConvId) focusComposer();
  };

  const handleAttachWorkspaceFile = async (relPath: string, owner: string): Promise<string[]> => {
    const existing = selectChatDraft(useChatStore.getState(), owner).attachments;
    const { accepted, errors } = await processAttachmentFiles([{ name: relPath, type: "text/plain", size: 0 }], existing, () => readWorkspaceAttachment(owner, relPath, t));
    if (accepted.length > 0) updateDraft(owner, (cur) => ({ attachments: [...cur.attachments, ...accepted] }));
    return errors;
  };

  const queueUntilCompacted = async (owner: string, content: string, attachments: Attachment[], sentDraft: SentDraft | null) => {
    try {
      await settleDraftSend(owner, sentDraft, ipc.enqueueMessage({ conversationId: owner, content, attachments }));
      showToast(t("toast.compactionQueued"));
    } catch (err) { showToast(err, "error"); }
  };

  const handleSend = async (
    overrideText?: string,
    options?: {
      conversationId?: string | null; returnToParent?: boolean; overrideConfig?: GlobalConfig;
      overrideAttachments?: Attachment[]; clearDraftOnSuccess?: boolean;
    },
  ) => {
    const owner = options?.conversationId === undefined ? activeConvId : options.conversationId;
    const draft = selectChatDraft(useChatStore.getState(), owner);
    const isOverrideSend = options?.clearDraftOnSuccess ? false : overrideText !== undefined;
    const content = (overrideText ?? draft.text).trim();
    const sentAttachments = options?.overrideAttachments ?? (isOverrideSend ? [] : draft.attachments);
    if (!content && sentAttachments.length === 0) return;

    const historyCommand = isOverrideSend ? null : parseHistoryCommand(content);
    if (historyCommand) {
      if (!owner) { showToast(t("toast.historyNoConversation"), "error"); return; }
      if (sending.current.has(owner)) { showToast(t("toast.historyPending")); return; }
      sending.current.add(owner);
      let applied = false;
      try {
        await (historyCommand === "undo" ? ipc.undoTurn(owner) : ipc.redoTurn(owner));
        applied = true;
        await Promise.all([
          refreshOpenChatTree(owner),
          useWorkspaceStore.getState().refreshStatus(owner),
          useReviewStore.getState().owner === owner ? useReviewStore.getState().refresh(owner) : Promise.resolve(),
        ]);
        showToast(t(historyCommand === "undo" ? "toast.historyUndone" : "toast.historyRedone"));
      } catch (err) { showToast(err, "error"); }
      finally {
        if (applied) updateDraft(owner, (cur) => ({ text: cur.text === draft.text ? "" : cur.text }));
        sending.current.delete(owner);
      }
      return;
    }

    const group = groupState(owner);
    const compactCommand = isOverrideSend ? null : parseCompactCommand(content);
    if (compactCommand) {
      if (!isGatewayConfigured(config) && !isGatewayConfigured(options?.overrideConfig ?? null)) {
        openSettingsForGateway();
        return;
      }
      if (owner && group.activeRoundId) {
        showToast(t("toast.compactionWaitBeforeSend"));
        return;
      }
      if (await handleCompactHistory(compactCommand.instructions, owner)) {
        updateDraft(owner, (cur) => ({ text: cur.text === draft.text ? "" : cur.text }));
      }
      return;
    }
    const sentDraft: SentDraft | null = isOverrideSend ? null : { text: draft.text, content, attachments: sentAttachments };
    if (owner && queuesForCompaction(isCompactingByHand(useCompactionStore.getState(), owner))) {
      if (group.bots.length > 0) showToast(t("toast.compactionWaitBeforeSend"));
      else await queueUntilCompacted(owner, content, sentAttachments, sentDraft);
      return;
    }

    if (!isGatewayConfigured(config) && !isGatewayConfigured(options?.overrideConfig ?? null)) {
      if (overrideText !== undefined && !draft.text.trim() && !options?.returnToParent) updateDraft(owner, { text: content });
      useChatStore.getState().setPendingGatewaySend({
        conversationId: owner, content, attachments: sentAttachments, returnToParent: options?.returnToParent, isOverride: isOverrideSend,
      });
      openSettingsForGateway();
      return;
    }

    if (owner && group.bots.length > 0 && !options?.returnToParent) {
      if (sending.current.has(owner) || group.activeRoundId) return;
      sending.current.add(owner);
      try {
        updateDraft(owner, (d) => ({ scrollSignal: d.scrollSignal + 1 }));
        const started = await ipc.sendGroupMessage({
          conversationId: owner,
          content,
          mode: resolveGroupMode(content, group),
          attachments: sentAttachments,
        });
        useGroupStore.getState().patch(owner, { activeRoundId: started.roundId, lastRound: null });
        if (!isOverrideSend) {
          updateDraft(owner, (cur) => ({
            text: cur.text.trim() === content && cur.text === draft.text ? "" : cur.text,
            attachments: cur.attachments.filter((item) => !sentAttachments.some((sent) => sent.id === item.id)),
            enhancedSnapshot: null,
          }));
        }
        await refreshOpenChatTree(owner);
        void refreshConversations();
      } catch (err) { showToast(err, "error"); }
      finally { sending.current.delete(owner); }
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
        createdConv = await ipc.createConversation({ title: content.slice(0, 44) || t("chat.newChatTitle"), skillId });
        convId = createdConv.id;
        setMainSelection({ phase: "ready", id: convId });
      }
      const model = createdConv?.activeModel ?? tree?.conversation.activeModel ?? null;
      const activePath = tree?.activePath ?? [];
      const parentId = activePath.length > 0 ? activePath[activePath.length - 1].id : null;
      useChatStore.getState().setTurnError(convId, null);
      updateDraft(convId, (d) => ({ scrollSignal: d.scrollSignal + 1 }));

      const enabledSystemSkills = selectEnabledSystemSkills(useSystemSkillsCatalog.getState().catalog);
      const knownSkills = enabledSystemSkills.length > 0
        ? [...presets, ...enabledSystemSkills.map((s) => ({ id: s.id, title: s.name, explicitOnly: true }))]
        : presets;
      const parsedMentions = options?.returnToParent ? { directDelegations: [], preloadSkills: [] } : parseAtMentions(content, knownSkills);
      const started = await settleDraftSend(owner, sentDraft, ipc.sendMessage({
        conversationId: convId, parentId, content, model, skillId, attachments: sentAttachments,
        enableThinking: reasoningEffort !== "default", enableBrowser: draft.enableBrowser, reasoningEffort,
        directDelegations: parsedMentions.directDelegations, preloadSkills: parsedMentions.preloadSkills,
      }));

      if (!owner || useChatStore.getState().trees[convId]) {
        setTreeView((prev) => insertSendPlaceholderNodes(prev, {
          conversation: createdConv, conversationId: convId, parentId,
          userMessageId: started.userMessageId ?? null, assistantMessageId: started.assistantMessageId,
          userContent: content, attachments: sentAttachments, model: model ?? "",
        }), convId);
      }
      useRunStore.getState().onSendResponse({ runId: started.runId, conversationId: convId, assistantMessageId: started.assistantMessageId });
      if (options?.returnToParent) showToast(t("side.sent"));
      void refreshConversations();
    } catch (err) {
      if (owner && queuesForCompaction(false, parseAppError(err).code)) await queueUntilCompacted(owner, content, sentAttachments, sentDraft);
      else if (owner) {
        useChatStore.getState().setTurnError(owner, err);
        if (activeConvIdRef.current !== owner) showToast(err, "error");
      } else {
        showToast(err, "error");
      }
    } finally {
      if (!queueForParent) sending.current.delete(owner);
    }
  };

  const handleRetryWithModel = async (assistantMessageId: string, owner = activeConvId) => {
    if (!owner) return;
    if (!isGatewayConfigured(config)) { openSettingsForGateway(); return; }
    try {
      const state = useChatStore.getState();
      const draft = selectChatDraft(state, owner);
      const reasoningEffort = draft.reasoningEffort ?? state.trees[owner]?.conversation.reasoningEffort ?? config?.defaultReasoningEffort ?? "default";
      state.setTurnError(owner, null);
      updateDraft(owner, (d) => ({ scrollSignal: d.scrollSignal + 1 }));
      const model = state.trees[owner]?.conversation.activeModel ?? (await ipc.getConversationTree(owner)).conversation.activeModel;
      const started = await ipc.retryMessageWithModel({
        conversationId: owner, targetAssistantId: assistantMessageId, model,
        enableThinking: reasoningEffort !== "default", enableBrowser: draft.enableBrowser, reasoningEffort,
      });
      setTreeView((prev) => insertRetryPlaceholderNode(prev, {
        conversationId: owner, targetAssistantId: assistantMessageId, assistantMessageId: started.assistantMessageId, model,
      }), owner);
      useRunStore.getState().onSendResponse({ runId: started.runId, conversationId: owner, assistantMessageId: started.assistantMessageId });
    } catch (err) {
      useChatStore.getState().setTurnError(owner, err);
      showToast(err, "error");
    }
  };

  const handleCancel = async (owner = activeConvIdRef.current) => {
    const roundId = groupState(owner).activeRoundId;
    if (owner && roundId) {
      try { if (!(await ipc.cancelGroupRound(roundId))) useGroupStore.getState().patch(owner, { activeRoundId: null }); }
      catch (err) { showToast(err, "error"); }
      return;
    }
    const targetRunId = getActiveRunIdForConversation(owner);
    if (!targetRunId) return;
    try { if (!(await ipc.cancelRun(targetRunId))) useRunStore.getState().markUnconfirmedStop(targetRunId); }
    catch (err) { useRunStore.getState().markUnconfirmedStop(targetRunId); showToast(err, "error"); }
  };

  const handleSwitchBranch = async (parentId: string, childId: string, owner = activeConvId) => {
    if (!owner) return;
    try { setTreeView(await ipc.switchBranch({ conversationId: owner, parentId, childId })); }
    catch (err) { showToast(err, "error"); }
  };

  const handleToggleMute = async (messageId: string, muted: boolean, owner = activeConvId) => {
    if (!owner) return;
    try {
      const budget = await ipc.setMessageMuted({ conversationId: owner, messageId, muted });
      setTreeView((prev) => {
        const target = prev?.nodes[messageId];
        if (!prev || !target) return prev;
        const updated = { ...target, mutedFromContext: muted };
        return { ...prev, budget, nodes: { ...prev.nodes, [messageId]: updated }, activePath: prev.activePath.map((n) => (n.id === messageId ? updated : n)) };
      }, owner);
    } catch (err) { showToast(err, "error"); }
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
      showToast(res.model.trim().length > 0 ? "Prompt polished via gateway" : "Prompt structured");
      if (owner === activeConvIdRef.current) focusComposer();
    } catch (err) { showToast(err, "error"); }
    finally { updateDraft(owner, { enhancing: false }); }
  };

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
        await handleSyncModels(false);
        const refreshed = await ipc.getConfig().catch(() => saved);
        setConfig(refreshed);
        for (const pending of useChatStore.getState().takeConfiguredGatewaySends(refreshed)) {
          void handleSend(pending.content, {
            conversationId: pending.conversationId, returnToParent: pending.returnToParent,
            overrideConfig: refreshed, overrideAttachments: pending.attachments, clearDraftOnSuccess: !pending.isOverride,
          });
        }
      }
      return true;
    } catch (err) { return { error: err }; }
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
    } catch (err) { showToast(err, "error"); }
  };

  const handleRunBrowserActions = async (spaceId: string, actions: BrowserAction[], taskDoneCleanup: boolean): Promise<BrowserExecResult> => {
    const result = await ipc.executeBrowserScript({ conversationId: activeConvId, spaceId, actions, taskDoneCleanup });
    setLastExecResult(result);
    void loadSpaces();
    return result;
  };

  const handlePickBrowserElement = async (spaceId: string): Promise<void> => {
    try {
      const picked = await ipc.pickBrowserElement(spaceId);
      if (picked.cancelled) { showToast(t("browser.ego.pickElementCancelled"), "info"); return; }
      const quote = picked.untrustedQuote?.trim();
      if (quote) setPrompt((prev) => (prev.trim() ? `${prev.trimEnd()}\n\n${quote}` : quote));
      const shot = picked.screenshotBase64;
      if (shot && shot.length > 0) {
        const cleanTag = (picked.tag ?? "node").replace(/[^a-z0-9_-]/gi, "") || "node";
        setAttachments((prev) => [...prev, {
          id: `picked-el-${Date.now()}`, kind: "image", name: `element-${cleanTag}.png`, mimeType: "image/png",
          dataUrlOrPath: `data:image/png;base64,${shot}`, sizeBytes: Math.floor((shot.length * 3) / 4),
        }]);
      }
      focusComposer();
      showToast(t("browser.ego.pickElementAttached"), "info");
    } catch (err) { showToast(err, "error"); }
  };

  const handleResolveApproval = async (requestId: string, approved: boolean, decision?: AskDecision): Promise<boolean> => {
    try {
      await ipc.resolveAsk({ requestId, approved, note: null, decision: decision ?? null });
      setPendingApprovals((prev) => prev.filter((item) => item.requestId !== requestId));
      showToast(approved ? t("ask.approvedToast") : t("ask.declinedToast"), "info");
      return true;
    } catch (err) { showToast(err, "error"); return false; }
  };

  const handleWorkspaceCreated = useCallback((event: ConversationWorkspaceCreatedPayload) => {
    const store = useWorkspaceStore.getState();
    const trees = useChatStore.getState().trees;
    const owner = trees[event.conversationId]?.conversation.workspaceOwnerId ?? event.conversationId;
    const recipients = new Set([event.conversationId]);
    for (const { conversation } of Object.values(trees)) {
      if ((conversation.workspaceOwnerId ?? conversation.id) === owner) recipients.add(conversation.id);
    }
    for (const id of recipients) {
      if (!store.recordCreation(id, event.workspaceRoot)) continue;
      void store.refreshStatus(id);
      void refreshOpenChatTree(id).catch((err) => showToastRef.current(err, "error"));
    }
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void ipc.listen("conversation:workspace_created", (ev) => { if (!disposed) handleWorkspaceCreated(ev); }).then(
      (stop) => { if (disposed) stop(); else unlisten = stop; },
      (reason: unknown) => { if (!disposed) showToastRef.current(reason, "error"); },
    );
    return () => { disposed = true; unlisten?.(); };
  }, [handleWorkspaceCreated]);

  const { status: workspaceStatus } = useWorkspaceSnapshot(activeConvId);
  const refreshWorkspaceStatus = useWorkspaceStore((s) => s.refreshStatus);
  const workflowByConversation = useWorkflowStore((s) => s.workflowByConversation);
  const workflowMutating = useWorkflowStore((s) => s.mutating);
  const refreshWorkflow = useWorkflowStore((s) => s.refreshWorkflow);
  const approveWorkflowPlan = useWorkflowStore((s) => s.approveWorkflowPlan);
  const runApprovedWorkflow = useWorkflowStore((s) => s.runApprovedWorkflow);
  const advanceWorkflowStage = useWorkflowStore((s) => s.advanceWorkflowStage);
  const [groundingWarningsByMessage, setGroundingWarningsByMessage] = useState<Record<string, string[]>>(() => loadPersistedGroundingWarnings());
  const activeWorkflow: WorkflowState | null = activeConvId ? (workflowByConversation[activeConvId] ?? null) : null;

  useEffect(() => { if (activeConvId) void refreshWorkflow(activeConvId); }, [activeConvId, refreshWorkflow]);

  const handleGroundingWarnings = useCallback((messageId: string, warnings: string[]) => {
    if (!messageId) return;
    const clean = warnings.filter((w) => typeof w === "string" && w.trim().length > 0);
    setGroundingWarningsByMessage((prev) => {
      if (clean.length === 0) {
        if (!(messageId in prev)) return prev;
        const rest = { ...prev };
        delete rest[messageId];
        return savePersistedGroundingWarnings(rest);
      }
      return savePersistedGroundingWarnings({ ...prev, [messageId]: clean });
    });
  }, []);

  const handleRunFinishedForConv = useCallback((conversationId: string) => {
    void refreshWorkflow(conversationId);
    void refreshWorkspaceStatus(conversationId);
  }, [refreshWorkflow, refreshWorkspaceStatus]);

  const handleWorkflowChanged = useCallback((_workflow?: WorkflowState) => {
    if (!activeConvId) return;
    void refreshConversationAndList(activeConvId);
    void refreshWorkspaceStatus(activeConvId);
  }, [activeConvId, refreshConversationAndList, refreshWorkspaceStatus]);

  const handleApproveInlinePlan = useCallback(async () => {
    if (!activeWorkflow) return;
    const updated = await approveWorkflowPlan(activeWorkflow);
    if (updated) { handleWorkflowChanged(updated); showToast(t("wf.planApprovedNotice")); }
    else showToast(useWorkflowStore.getState().error, "error");
  }, [activeWorkflow, approveWorkflowPlan, handleWorkflowChanged, showToast, t]);

  const handleRunApprovedPlan = useCallback(async (conversationId: string): Promise<"review" | "handled"> => {
    if (!isGatewayConfigured(config)) { openSettingsForGateway(); return "handled"; }
    const plan = await refreshWorkflow(conversationId);
    if (!plan) { showToast(useWorkflowStore.getState().error, "error"); return "handled"; }
    if (plan.stage !== "execute") { showToast(t("wf.runNeedsApproval"), "info"); return "review"; }
    if (!(await runApprovedWorkflow(plan))) { showToast(useWorkflowStore.getState().error, "error"); return "review"; }
    showToast(t("wf.runStarted"));
    return "handled";
  }, [config, refreshWorkflow, runApprovedWorkflow, showToast, t]);

  const handleCancelInlinePlan = useCallback(async () => {
    if (!activeConvId) return;
    const updated = await advanceWorkflowStage(activeConvId, "cancelled");
    if (updated) handleWorkflowChanged(updated);
  }, [activeConvId, advanceWorkflowStage, handleWorkflowChanged]);

  const activePermissionMode: PermissionMode = treeView?.conversation.permissionMode ?? config?.defaultPermissionMode ?? "collaborate";
  const workspaceConversation = treeView?.conversation.id === activeConvId ? treeView.conversation : null;
  const activeWorkspaceCwd = workspaceStatus?.worktreePath || workspaceStatus?.rootPath || workspaceConversation?.worktreePath || workspaceConversation?.workspaceRoot || null;
  const activeWorkspaceBranch = workspaceStatus?.branch ?? null;
  const gatewayConnected = useMemo(() => isGatewayConfigured(config), [config]);
  const gatewayHostLabel = useMemo(() => formatGatewayHost(config?.gatewayBaseUrl), [config?.gatewayBaseUrl]);

  const handleChangePermissionMode = useCallback(async (nextMode: PermissionMode) => {
    const targetId = activeConvId ?? (await handleNewChat());
    if (!targetId) return;
    try {
      await ipc.setConversationPermission(targetId, nextMode);
      await refreshConversationAndList(targetId);
      showToast(t("perm.cycleTooltip", { mode: t(`perm.mode.${nextMode}`) }));
    } catch (err) { showToast(err, "error"); }
  }, [activeConvId, handleNewChat, refreshConversationAndList, showToast, t]);

  const handleDeleteMessage = useCallback(async (messageId: string, owner = activeConvId) => {
    if (!owner) return;
    try {
      const deleted = await ipc.deleteMessageNode(owner, messageId);
      if (deleted) {
        await refreshOpenChatTree(owner);
        void refreshConversations();
      }
    } catch (err) { showToast(err, "error"); }
  }, [activeConvId, refreshConversations, refreshOpenChatTree, showToast]);

  const handleToggleSplit = useCallback((requestedTab?: SplitPaneTab) => {
    const openSplit = (tabToOpen: SplitPaneTab) => {
      useLayoutStore.getState().setActivePage(null);
      setSplitTab(tabToOpen);
      setSplitOpen(true);
      if (tabToOpen === "browser" && spaces.length === 0) void handleAllocateSpace();
    };
    if (!requestedTab) {
      if (splitOpen) setSplitOpen(false);
      else openSplit(splitTab);
    } else if (splitOpen && splitTab === requestedTab) {
      setSplitOpen(false);
    } else {
      openSplit(requestedTab);
    }
  }, [handleAllocateSpace, setSplitOpen, setSplitTab, spaces.length, splitOpen, splitTab]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (isImeComposing(e) || anyDrawerOpen || !activeConvId) return;
      if (e.key.toLowerCase() !== "m" || !e.altKey || e.metaKey || e.ctrlKey || e.shiftKey) return;
      const target = e.target instanceof HTMLElement ? e.target : null;
      if (target && (target.tagName === "TEXTAREA" || target.tagName === "INPUT" || target.tagName === "SELECT" || target.isContentEditable)) return;
      e.preventDefault();
      void handleChangePermissionMode(cyclePermissionMode(activePermissionMode));
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [activeConvId, activePermissionMode, anyDrawerOpen, handleChangePermissionMode]);

  return {
    refreshConversations, loadConversationTree, handleNewChat,
    handleAllocateSpace, handleSelectPreset,
    handleCompactHistory, handleCancelCompaction, handleListCompactionSegments, handleRestoreCompactedSegment,
    handleDeleteConversation, handleRenameConversation, handleExportConversation,
    handleAskFixError, handleAppendToDraft, handleAttachWorkspaceFile, handleSend, handleRetryWithModel, handleCancel,
    handleSwitchBranch, handleToggleMute, handleDeleteMessage, handleEnhancePrompt, handleSaveConfig, handlePreviewArtifact,
    handleReleaseSpace, handleRunBrowserActions, handlePickBrowserElement, handleResolveApproval,
    handleWorkspaceCreated, activePermissionMode, activeWorkspaceCwd, activeWorkspaceBranch,
    activeWorkflow, workflowMutating, groundingWarningsByMessage, gatewayConnected, gatewayHostLabel,
    handleChangePermissionMode, handleToggleSplit, handleGroundingWarnings,
    handleRunFinishedForConv, handleWorkflowChanged, handleApproveInlinePlan, handleRunApprovedPlan, handleCancelInlinePlan,
  };
}
