/**
 * 职责：单会话聊天工作区组装（主会话与侧聊共用），衔接消息流、内联错误恢复、审批横幅、压缩提示、编辑器与空态引导页。
 * 边界与依赖：归属 `src/app/`，编排 `@/features/chat/*`、`@/features/preview/*`、`@/core/account/*` 与 `@/core/runStore`。
 * 核心不变量/约束：草稿与附件按会话隔离持久化；网关拒绝错误原位展示恢复动作与一键重试，零重复状态轮询。
 */
import { useMemo, type ReactNode, type RefObject } from "react";
import type { NoexpAccount } from "@/core/account/useNoexpAccount";
import type { ArtifactPreview } from "@/core/artifacts";
import type { AskRequest, BrowserSpaceState, GlobalConfig, GroupBot, ModelSpec, PermissionMode, RunUsagePayload, Skill } from "@/core/bindings";
import { selectConversationRunView, useRunStore } from "@/core/runStore";
import { selectEnabledSystemSkills, useSystemSkillsCatalog } from "@/core/systemSkillsCatalog";
import { useI18n } from "@/core/i18n";
import { ChatStream } from "@/features/chat/ChatStream";
import { Composer } from "@/features/chat/Composer";
import { nextReasoningEffort, type PiSlashCommandId } from "@/features/chat/composerPiHelpers";
import { extractDelegateCardsFromContent, replyDeckArtifact, replyNarrationArtifact } from "@/features/chat/delegateEvidence";
import { MessageQueueBar } from "@/features/chat/MessageQueueBar";
import { PiSessionFooter } from "@/features/chat/PiSessionFooter";
import { videoStudioArtifact } from "@/features/preview/localVideo";
import { transcriptionStudioArtifact } from "@/features/preview/transcription";
import { UsageMeter } from "@/features/chat/UsageMeter";
import { selectChatDraft, useChatStore } from "@/features/chat/store";
import { useDraftPersistence } from "@/features/chat/useDraftPersistence";
import { useAttachmentsAtReload } from "@/features/chat/attachmentsAtReload";
import { CompactionIndicator } from "@/features/context/CompactionIndicator";
import { GroupRoomEmptyState } from "@/features/chat/GroupMembersBar";
import { useGroupStore } from "@/features/chat/groupStore";
import { AskBanner } from "@/features/ask/AskBanner";
import { executePiSlashCommand } from "@/app/piSlashCommand";
import { refreshOpenChatTree } from "@/app/refreshChatTree";
import { useQueueState } from "@/app/useQueueState";
import type { useWorkspaceActions } from "@/app/useWorkspaceActions";
import { ipc } from "@/core/transport";
import { copyToClipboard } from "@/ui/utils";

type Actions = Pick<ReturnType<typeof useWorkspaceActions>,
  "handleSend" | "handleCancel" | "handleRetryWithModel" | "handleToggleMute" | "handleDeleteMessage" | "handleEnhancePrompt" |
  "handleSwitchBranch" | "handleSelectPreset" | "handleResolveApproval" | "handleAppendToDraft" | "handleCancelCompaction">;

interface ChatWorkspaceProps {
  models: ModelSpec[];
  welcomeActions?: () => ReactNode;
  welcomeSecondary?: ReactNode;
  conversationId: string | null;
  actions: Actions;
  account?: NoexpAccount;
  config: GlobalConfig | null;
  presets: Skill[];
  spaces: BrowserSpaceState[];
  selectedPresetId?: string | null;
  gatewayConnected: boolean;
  gatewayHostLabel: string;
  dismissPopovers: boolean;
  usage: RunUsagePayload | null;
  approvals: AskRequest[];
  groundingWarningsByMessage: Record<string, string[]>;
  inputRef?: RefObject<HTMLTextAreaElement>;
  autoFocus?: boolean;
  workflowPlanSlot?: ReactNode;
  onForkFromMessage?: (id: string) => void;
  onReturnToParent?: (text: string) => void;
  onPreviewArtifact: (artifact: ArtifactPreview) => void;
  onOpenSettings: () => void;
  onOpenSkillsDrawer: (conversationId: string | null) => void;
  onOpenWorkflows?: () => void;
  onRunWorkflow?: (conversationId: string) => void;
  onSelectSpace?: (id: string) => void;
  onChangePermissionMode?: (mode: PermissionMode) => void;
  onMentionBot?: (name: string) => void;
  onOpenBotHomeChat?: (bot: GroupBot) => void;
  onManageGroupRoom?: () => void;
  workspaceBranch?: string | null;
  onOpenModelPalette?: () => void;
  onNewChat?: () => void;
  showToast: Parameters<typeof useQueueState>[0]["showToast"];
}

export function ChatWorkspace({
  models,
  welcomeActions,
  welcomeSecondary,
  conversationId, actions, account, config, presets, spaces, selectedPresetId, gatewayConnected, gatewayHostLabel,
  dismissPopovers, usage, approvals, groundingWarningsByMessage, inputRef, autoFocus, workflowPlanSlot,
  onForkFromMessage, onReturnToParent, onPreviewArtifact, onOpenSettings, onOpenSkillsDrawer, onOpenWorkflows, onRunWorkflow, onSelectSpace, onChangePermissionMode,
  onMentionBot, onOpenBotHomeChat, onManageGroupRoom, workspaceBranch = null, onOpenModelPalette, onNewChat, showToast,
}: ChatWorkspaceProps) {
  const tree = useChatStore((state) => conversationId ? state.trees[conversationId] : null);
  const turnError = useChatStore((state) => (conversationId ? state.turnErrors[conversationId] ?? null : null));
  const draft = useChatStore((state) => selectChatDraft(state, conversationId));
  const updateDraft = useChatStore((state) => state.updateDraft);
  const group = useGroupStore((state) => (conversationId ? state.groups[conversationId] : undefined));
  const roundRunning = Boolean(group?.activeRoundId);
  const isGroup = (group?.bots.length ?? 0) > 0;
  const runs = useRunStore((s) => s.runs);
  const latest = useRunStore((s) => s.latestRunIdByConversation);
  const run = useMemo(() => selectConversationRunView(runs, latest, conversationId), [runs, latest, conversationId]);
  const systemCatalog = useSystemSkillsCatalog((s) => s.catalog);
  const enabledSystemSkills = useMemo(() => selectEnabledSystemSkills(systemCatalog), [systemCatalog]);
  const queue = useQueueState({ activeConvId: conversationId, activeRunId: run.activeRunId, showToast });
  const activePreset = presets.find((p) => p.id === (tree?.conversation.skillId ?? selectedPresetId)) ?? null;
  const setText = (text: string) => updateDraft(conversationId, { text });
  const send = (text?: string, clearDraftOnSuccess = false) => actions.handleSend(text, { conversationId, clearDraftOnSuccess });

  const { t } = useI18n();
  const latestReply = [...(tree?.activePath ?? [])].reverse().find((message) => message.role === "assistant");
  const latestReplyText = latestReply && latestReply.id !== run.streamingMessageId
    ? extractDelegateCardsFromContent(latestReply.content, latestReply.id).remainingText : "";
  const openLatestReplyDeck = latestReply && latestReplyText.trim()
    ? () => onPreviewArtifact(replyDeckArtifact(latestReply, latestReplyText, t("slides.title"))) : undefined;
  const openLatestReplyNarration = latestReply && latestReplyText.trim()
    ? () => onPreviewArtifact(replyNarrationArtifact(latestReply, latestReplyText, t("narration.title"))) : undefined;
  const openVideoStudio = conversationId
    ? () => onPreviewArtifact(videoStudioArtifact(conversationId, t("video.title"))) : undefined;
  const openTranscription = conversationId
    ? () => onPreviewArtifact(transcriptionStudioArtifact(conversationId, t("transcription.title"))) : undefined;
  const draftImage = () => actions.handleAppendToDraft(t("composer.imageDraftPrompt"), conversationId);
  useDraftPersistence(conversationId, {
    onReplacedOtherEdit: () => showToast(t("chat.draftReplacedElsewhere")),
    onSaveFailed: (err) => showToast(err, "error"),
    onUnsavedAtClose: () => showToast(t("chat.draftNotSavedAtClose")),
  });
  useAttachmentsAtReload(conversationId, draft.attachments.length,
    (count) => showToast(t("chat.attachmentsLostAtReload", { count })),
    () => showToast(t("app.tabMemoryFailed")));

  const lastPathNode = tree?.activePath[tree.activePath.length - 1] ?? null;
  const errorMessageId = typeof turnError === "object" && turnError !== null && "messageId" in turnError && typeof turnError.messageId === "string"
    ? turnError.messageId
    : null;
  const retryAssistantId = errorMessageId && tree?.nodes[errorMessageId]?.role === "assistant"
    ? errorMessageId
    : lastPathNode?.role === "assistant" ? lastPathNode.id : null;
  const canRetryTurn = Boolean(retryAssistantId || (lastPathNode?.role === "user" && lastPathNode.content.trim()));

  const handleRetryTurn = () => {
    if (retryAssistantId) {
      void actions.handleRetryWithModel(retryAssistantId, conversationId);
    } else if (lastPathNode?.role === "user" && lastPathNode.content.trim()) {
      void send(lastPathNode.content);
    }
  };

  const handleRecoverySignIn = () => {
    const devName = account?.status?.suggestedDeviceName?.trim() || t("account.defaultDeviceName");
    if (account && account.local && !account.status?.signedIn) {
      void account.startSignIn(devName);
      return;
    }
    if (account && account.local && account.status?.setupNeeded) {
      void account.setup(devName);
      return;
    }
    onOpenSettings();
  };

  const ownerApprovals = approvals.filter((item) => item.conversationId === conversationId);
  const effectiveModelId = tree?.conversation.activeModel ?? config?.defaultModel ?? "";
  const activeModel = models.find((model) => model.id === effectiveModelId);
  const effectiveReasoningEffort = draft.reasoningEffort ?? tree?.conversation.reasoningEffort ?? config?.defaultReasoningEffort ?? "default";
  const effectivePermissionMode = tree?.conversation.permissionMode ?? config?.defaultPermissionMode ?? "collaborate";
  const workspaceFolder = tree?.conversation.worktreePath || tree?.conversation.workspaceRoot || null;

  const handleDequeueToDraft = () => {
    if (!conversationId) return;
    void queue.handleClearQueue().then((restored) => {
      if (restored.length === 0) return;
      updateDraft(conversationId, (current) => ({
        text: [...restored, current.text.trim()].filter(Boolean).join("\n\n"),
      }));
      inputRef?.current?.focus();
    });
  };

  const handleRunUserBash = (command: string, excludeFromContext: boolean) => {
    if (!conversationId) return;
    void ipc.runUserBash({ conversationId, command, excludeFromContext })
      .then(() => refreshOpenChatTree(conversationId))
      .catch((err) => {
        const prefix = excludeFromContext ? "!!" : "!";
        updateDraft(conversationId, (cur) => (cur.text.trim() ? {} : { text: `${prefix}${command}` }));
        showToast(err, "error");
      });
  };

  const handlePiSlashCommand = (cmd: PiSlashCommandId) => {
    void executePiSlashCommand(cmd, {
      conversationId,
      latestReplyText,
      effectiveModelId,
      activeModel,
      effectiveReasoningEffort,
      contextTokens: usage?.contextTokens ?? tree?.budget?.totalContextTokens ?? 0,
      contextWindow: usage?.contextWindow ?? tree?.budget?.contextWindow ?? activeModel?.contextWindow ?? 0,
      onNewChat,
      onOpenModelPalette,
      updateReasoningEffort: (reasoningEffort) => updateDraft(conversationId, { reasoningEffort }),
      copyText: copyToClipboard,
      exportHtml: (id) => ipc.exportPiSessionHtml(id),
      t,
      showToast,
    });
  };

  const quiet = tree && run.harnessPhase === "idle" && !ownerApprovals.length && !tree.interruptedRuns.length && !workflowPlanSlot && turnError == null;
  const emptyView = welcomeActions ? "examples" : quiet ? (tree.conversation.parentConversationId ? "side" : "main") : null;
  const stream = <ChatStream emptyView={emptyView} conversationId={conversationId} activePath={tree?.activePath ?? []} nodes={tree?.nodes ?? {}}
      activePreset={activePreset} streamingMessageId={run.streamingMessageId} harnessPhase={run.harnessPhase} phaseDetail={run.phaseDetail}
      hasApiKey={gatewayConnected} gatewayLabel={gatewayHostLabel} scrollSignal={draft.scrollSignal}
      interruptedRuns={tree?.interruptedRuns} groundingWarningsByMessage={groundingWarningsByMessage}
      contextEndMessageId={tree?.conversation.contextEndMessageId} workflowPlanSlot={workflowPlanSlot}
      turnError={turnError} purchaseUrl={account?.status?.pages.purchase ?? null}
      onDismissTurnError={() => useChatStore.getState().setTurnError(conversationId, null)}
      onRecoverySignIn={handleRecoverySignIn}
      onRetryTurn={canRetryTurn ? handleRetryTurn : undefined}
      onContinueInterruptedRun={(text) => void send(text)} onOpenSettings={onOpenSettings}
      onSwitchBranch={(parent, child) => void actions.handleSwitchBranch(parent, child, conversationId)}
      onRetryWithModel={(id) => void actions.handleRetryWithModel(id, conversationId)} onForkFromMessage={onForkFromMessage}
      onReturnToParent={onReturnToParent} onToggleMute={(id, muted) => void actions.handleToggleMute(id, muted, conversationId)}
      onDeleteMessage={(id) => void actions.handleDeleteMessage(id, conversationId)}
      onPreviewArtifact={(artifact) => onPreviewArtifact({ ...artifact, conversationId: conversationId ?? undefined })} onQuickPrompt={(text) => {
        if (!gatewayConnected) setText(text);
        void send(text, !gatewayConnected);
        inputRef?.current?.focus();
      }} />;
  const showGroupEmpty = isGroup && (tree?.activePath.length ?? 0) === 0 && !roundRunning && !ownerApprovals.length && turnError == null;
  return <>
    {welcomeActions ? <h1 className="workspace-home-title">{t("home.question")}</h1> : showGroupEmpty ? (
      <div className="flex-1 min-h-0 overflow-y-auto px-4">
        <GroupRoomEmptyState
          roomTitle={tree?.conversation.title ?? ""}
          bots={group?.bots ?? []}
          onMentionBot={onMentionBot}
          onOpenBotHomeChat={onOpenBotHomeChat}
          onManageRoom={onManageGroupRoom}
        />
      </div>
    ) : stream}
    <AskBanner approvals={ownerApprovals} docked
      onResolve={actions.handleResolveApproval} />
    <CompactionIndicator conversationId={conversationId} activeRunId={run.activeRunId}
      onStop={(id) => void actions.handleCancelCompaction(id)} />
    <Composer conversationId={conversationId}
      workspaceFolder={tree?.conversation.worktreePath || tree?.conversation.workspaceRoot || null} value={draft.text} onChange={setText} inputRef={inputRef} autoFocus={autoFocus}
      dismissPopovers={dismissPopovers} attachments={draft.attachments}
      onAddAttachments={(files) => updateDraft(conversationId, (current) => ({ attachments: [...current.attachments, ...files] }))}
      onRemoveAttachment={(id) => updateDraft(conversationId, (current) => ({ attachments: current.attachments.filter((item) => item.id !== id) }))}
      enableBrowser={draft.enableBrowser} onToggleBrowser={() => updateDraft(conversationId, (current) => ({ enableBrowser: !current.enableBrowser }))}
      activePreset={activePreset} presets={presets} systemSkills={enabledSystemSkills} spaces={spaces.filter((space) => space.conversationId === conversationId)}
      onSelectPreset={(preset) => void actions.handleSelectPreset(preset, conversationId)}
      onClearPreset={() => void actions.handleSelectPreset(null, conversationId)} onOpenSkillsDrawer={() => onOpenSkillsDrawer(conversationId)}
      onOpenSlides={openLatestReplyDeck} onOpenNarration={openLatestReplyNarration} onOpenVideo={openVideoStudio} onOpenTranscription={openTranscription} onDraftImage={draftImage} onOpenWorkflows={onOpenWorkflows}
      onRunWorkflow={conversationId && onRunWorkflow ? () => onRunWorkflow(conversationId) : undefined}
      onSelectSpace={onSelectSpace} isStreaming={run.isStreaming || roundRunning} isEnhancing={draft.enhancing}
      groupBots={group?.bots}
      harnessPhase={turnError != null && run.harnessPhase === "failed" ? "idle" : run.harnessPhase} phaseDetail={run.phaseDetail}
      onEnhancePrompt={() => void actions.handleEnhancePrompt(conversationId)} onSend={() => void send()}
      onQueueSend={isGroup ? undefined : () => void queue.handleEnqueue(draft.text, draft.attachments).then((ok) => {
        if (ok) updateDraft(conversationId, (current) => ({
          text: current.text === draft.text ? "" : current.text,
          attachments: current.attachments.filter((item) => !draft.attachments.some((sent) => sent.id === item.id)),
        }));
      })}
      onInjectNow={isGroup ? undefined : () => void queue.handleInjectDraft(draft.text, "steer").then((ok) => {
        if (ok) updateDraft(conversationId, (current) => ({ text: current.text === draft.text ? "" : current.text }));
      })}
      onFollowUpNow={isGroup ? undefined : () => void queue.handleInjectDraft(draft.text, "follow_up").then((ok) => {
        if (ok) updateDraft(conversationId, (current) => ({ text: current.text === draft.text ? "" : current.text }));
      })}
      onDequeueToDraft={isGroup ? undefined : handleDequeueToDraft}
      onRunUserBash={isGroup || !conversationId ? undefined : handleRunUserBash}
      onPiSlashCommand={handlePiSlashCommand}
      queueSlot={<MessageQueueBar queue={queue.queue} isStreaming={run.isStreaming} onUpdate={queue.handleUpdateQueued}
        onDelete={queue.handleDeleteQueued} onInjectNow={queue.handleInjectQueuedItem} onResume={queue.handleResumeQueue}
        onClear={async () => { await queue.handleClearQueue(); }} />}
      usageSlot={<UsageMeter usage={usage} />} onCancel={() => void actions.handleCancel(conversationId)}
      permissionMode={effectivePermissionMode}
      onChangePermissionMode={onChangePermissionMode}
      reasoningEffort={effectiveReasoningEffort}
      model={activeModel}
      onChangeReasoningEffort={(reasoningEffort) => updateDraft(conversationId, { reasoningEffort })} />
    {!welcomeActions && (
      <PiSessionFooter
        workspaceFolder={workspaceFolder}
        workspaceBranch={workspaceBranch}
        permissionMode={effectivePermissionMode}
        model={activeModel}
        modelId={effectiveModelId}
        reasoningEffort={effectiveReasoningEffort}
        budget={tree?.budget ?? null}
        usage={usage}
        queuedCount={queue.queue?.items.filter((i) => i.status === "pending").length ?? 0}
        onCycleReasoningEffort={() => updateDraft(conversationId, { reasoningEffort: nextReasoningEffort(effectiveReasoningEffort, activeModel) })}
        onOpenModelPalette={onOpenModelPalette}
      />
    )}
    {welcomeActions && (
      <div className="workspace-home-shortcuts">
        {welcomeActions()}
        {welcomeSecondary && <div className="workspace-home-secondary">{welcomeSecondary}</div>}
      </div>
    )}
  </>;
}
