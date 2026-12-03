import { useMemo, type ReactNode, type RefObject } from "react";
import type { ArtifactPreview } from "@/core/artifacts";
import type { AskRequest, BrowserSpaceState, GlobalConfig, PermissionMode, RunUsagePayload, Skill } from "@/core/bindings";
import { selectConversationRunView, useRunStore } from "@/core/runStore";
import { useI18n } from "@/core/i18n";
import { ChatStream } from "@/features/chat/ChatStream";
import { Composer } from "@/features/chat/Composer";
import { extractDelegateCardsFromContent, replyDeckArtifact, replyNarrationArtifact } from "@/features/chat/delegateEvidence";
import { MessageQueueBar } from "@/features/chat/MessageQueueBar";
import { videoStudioArtifact } from "@/features/preview/localVideo";
import { transcriptionStudioArtifact } from "@/features/preview/transcription";
import { UsageMeter } from "@/features/chat/UsageMeter";
import { selectChatDraft, useChatStore } from "@/features/chat/store";
import { useDraftPersistence } from "@/features/chat/useDraftPersistence";
import { useAttachmentsAtReload } from "@/features/chat/attachmentsAtReload";
import { CompactionIndicator } from "@/features/context/CompactionIndicator";
import { useGroupStore } from "@/features/chat/groupStore";
import { AskBanner } from "@/features/ask/AskBanner";
import { useQueueState } from "@/app/useQueueState";
import type { useWorkspaceActions } from "@/app/useWorkspaceActions";

type Actions = Pick<ReturnType<typeof useWorkspaceActions>,
  "handleSend" | "handleCancel" | "handleRetryWithModel" | "handleToggleMute" | "handleEnhancePrompt" |
  "handleSwitchBranch" | "handleSelectPreset" | "handleResolveApproval" | "handleAppendToDraft" | "handleCancelCompaction">;

interface ChatWorkspaceProps {
  /** The empty-chat home's starting points, given this chat's own openers (CREAO-17: the video studio). */
  welcomeActions?: (open: { video?: () => void }) => ReactNode;
  /** Subtle secondary actions shown at the bottom of the empty-chat home (e.g. group / side chat). */
  welcomeSecondary?: ReactNode;
  conversationId: string | null;
  actions: Actions;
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
  inputRef?: RefObject<HTMLTextAreaElement | null>;
  autoFocus?: boolean;
  workflowPlanSlot?: ReactNode;
  onForkFromMessage?: (id: string) => void;
  onReturnToParent?: (text: string) => void;
  onPreviewArtifact: (artifact: ArtifactPreview) => void;
  onOpenSettings: () => void;
  onOpenSkillsDrawer: (conversationId: string | null) => void;
  /** CREAO-03: `/workflow` in the composer. */
  onOpenWorkflows?: () => void;
  /** CREAO-12: `/workflow run` in the composer runs this conversation's approved plan. */
  onRunWorkflow?: (conversationId: string) => void;
  onSelectSpace?: (id: string) => void;
  onChangePermissionMode?: (mode: PermissionMode) => void;
  showToast: Parameters<typeof useQueueState>[0]["showToast"];
}

export function ChatWorkspace({
  welcomeActions,
  welcomeSecondary,
  conversationId, actions, config, presets, spaces, selectedPresetId, gatewayConnected, gatewayHostLabel,
  dismissPopovers, usage, approvals, groundingWarningsByMessage, inputRef, autoFocus, workflowPlanSlot,
  onForkFromMessage, onReturnToParent, onPreviewArtifact, onOpenSettings, onOpenSkillsDrawer, onOpenWorkflows, onRunWorkflow, onSelectSpace, onChangePermissionMode, showToast,
}: ChatWorkspaceProps) {
  const tree = useChatStore((state) => conversationId ? state.trees[conversationId] : null);
  const draft = useChatStore((state) => selectChatDraft(state, conversationId));
  const updateDraft = useChatStore((state) => state.updateDraft);
  const group = useGroupStore((state) => (conversationId ? state.groups[conversationId] : undefined));
  const roundRunning = Boolean(group?.activeRoundId);
  // Queued and injected messages start single-assistant runs, which a group does not use.
  const isGroup = (group?.bots.length ?? 0) > 0;
  const runs = useRunStore((s) => s.runs);
  const latest = useRunStore((s) => s.latestRunIdByConversation);
  const run = useMemo(() => selectConversationRunView(runs, latest, conversationId), [runs, latest, conversationId]);
  const queue = useQueueState({ activeConvId: conversationId, activeRunId: run.activeRunId, showToast });
  const activePreset = presets.find((p) => p.id === (tree?.conversation.skillId ?? selectedPresetId)) ?? null;
  const setText = (text: string) => updateDraft(conversationId, { text });
  const send = (text?: string, clearDraftOnSuccess = false) => actions.handleSend(text, { conversationId, clearDraftOnSuccess });

  const { t } = useI18n();
  // CREAO-03: `/slide` opens the latest finished reply on this branch as a deck, when it shows text.
  const latestReply = [...(tree?.activePath ?? [])].reverse().find((message) => message.role === "assistant");
  const latestReplyText = latestReply && latestReply.id !== run.streamingMessageId
    ? extractDelegateCardsFromContent(latestReply.content, latestReply.id).remainingText : "";
  const openLatestReplyDeck = latestReply && latestReplyText.trim()
    ? () => onPreviewArtifact(replyDeckArtifact(latestReply, latestReplyText, t("slides.title"))) : undefined;
  // CREAO-09: `/narrate` opens the same reply in the narration tool.
  const openLatestReplyNarration = latestReply && latestReplyText.trim()
    ? () => onPreviewArtifact(replyNarrationArtifact(latestReply, latestReplyText, t("narration.title"))) : undefined;
  // CREAO-08: `/video` opens this conversation's local video studio in Preview.
  const openVideoStudio = conversationId
    ? () => onPreviewArtifact(videoStudioArtifact(conversationId, t("video.title"))) : undefined;
  // CREAO-15: `/transcribe` opens this conversation's offline transcription tool in Preview.
  const openTranscription = conversationId
    ? () => onPreviewArtifact(transcriptionStudioArtifact(conversationId, t("transcription.title"))) : undefined;
  // CREAO-13: `/image` adds the request for SVG artwork after the draft, through the one draft-append path.
  const draftImage = () => actions.handleAppendToDraft(t("composer.imageDraftPrompt"), conversationId);
  useDraftPersistence(conversationId, {
    onReplacedOtherEdit: () => showToast(t("chat.draftReplacedElsewhere")),
    onSaveFailed: (err) => showToast(err, "error"),
    onUnsavedAtClose: () => showToast(t("chat.draftNotSavedAtClose")),
  });
  // CREAO-11: attached files live in this page's memory only; after a reload say how many are gone.
  useAttachmentsAtReload(conversationId, draft.attachments.length,
    (count) => showToast(t("chat.attachmentsLostAtReload", { count })),
    () => showToast(t("app.tabMemoryFailed")));
  const ownerApprovals = approvals.filter((item) => item.conversationId === conversationId);
  const quiet = tree && run.harnessPhase === "idle" && !ownerApprovals.length && !tree.interruptedRuns.length && !workflowPlanSlot;
  const emptyView = welcomeActions ? "examples" : quiet ? (tree.conversation.parentConversationId ? "side" : "main") : null;
  const stream = <ChatStream emptyView={emptyView} conversationId={conversationId} activePath={tree?.activePath ?? []} nodes={tree?.nodes ?? {}}
      activePreset={activePreset} streamingMessageId={run.streamingMessageId} harnessPhase={run.harnessPhase}
      hasApiKey={gatewayConnected} gatewayLabel={gatewayHostLabel} scrollSignal={draft.scrollSignal}
      interruptedRuns={tree?.interruptedRuns} groundingWarningsByMessage={groundingWarningsByMessage}
      contextEndMessageId={tree?.conversation.contextEndMessageId} workflowPlanSlot={workflowPlanSlot}
      onContinueInterruptedRun={(text) => void send(text)} onOpenSettings={onOpenSettings}
      onSwitchBranch={(parent, child) => void actions.handleSwitchBranch(parent, child, conversationId)}
      onRetryWithModel={(id) => void actions.handleRetryWithModel(id, conversationId)} onForkFromMessage={onForkFromMessage}
      onReturnToParent={onReturnToParent} onToggleMute={(id, muted) => void actions.handleToggleMute(id, muted, conversationId)}
      onPreviewArtifact={(artifact) => onPreviewArtifact({ ...artifact, conversationId: conversationId ?? undefined })} onQuickPrompt={(text) => {
        if (!gatewayConnected) setText(text);
        void send(text, !gatewayConnected);
        inputRef?.current?.focus();
      }} />;
  return <>
    {welcomeActions ? <h1 className="workspace-home-title">{t("home.question")}</h1> : stream}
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
      activePreset={activePreset} presets={presets} spaces={spaces.filter((space) => space.conversationId === conversationId)}
      onSelectPreset={(preset) => void actions.handleSelectPreset(preset, conversationId)}
      onClearPreset={() => void actions.handleSelectPreset(null, conversationId)} onOpenSkillsDrawer={() => onOpenSkillsDrawer(conversationId)}
      onOpenSlides={openLatestReplyDeck} onOpenNarration={openLatestReplyNarration} onOpenVideo={openVideoStudio} onOpenTranscription={openTranscription} onDraftImage={draftImage} onOpenWorkflows={onOpenWorkflows}
      onRunWorkflow={conversationId && onRunWorkflow ? () => onRunWorkflow(conversationId) : undefined}
      onSelectSpace={onSelectSpace} isStreaming={run.isStreaming || roundRunning} isEnhancing={draft.enhancing}
      groupBots={group?.bots}
      harnessPhase={run.harnessPhase} phaseDetail={run.phaseDetail}
      onEnhancePrompt={() => void actions.handleEnhancePrompt(conversationId)} onSend={() => void send()}
      onQueueSend={isGroup ? undefined : () => void queue.handleEnqueue(draft.text, draft.attachments).then((ok) => {
        if (ok) updateDraft(conversationId, (current) => ({
          text: current.text === draft.text ? "" : current.text,
          attachments: current.attachments.filter((item) => !draft.attachments.some((sent) => sent.id === item.id)),
        }));
      })}
      onInjectNow={isGroup ? undefined : () => void queue.handleInjectDraft(draft.text).then((ok) => {
        if (ok) updateDraft(conversationId, (current) => ({ text: current.text === draft.text ? "" : current.text }));
      })}
      queueSlot={<MessageQueueBar queue={queue.queue} isStreaming={run.isStreaming} onUpdate={queue.handleUpdateQueued}
        onDelete={queue.handleDeleteQueued} onInjectNow={queue.handleInjectQueuedItem} onResume={queue.handleResumeQueue}
        onClear={queue.handleClearQueue} />}
      usageSlot={<UsageMeter usage={usage} />} onCancel={() => void actions.handleCancel(conversationId)}
      permissionMode={tree?.conversation.permissionMode ?? config?.defaultPermissionMode ?? "collaborate"}
      onChangePermissionMode={onChangePermissionMode}
      reasoningEffort={draft.reasoningEffort ?? tree?.conversation.reasoningEffort ?? config?.defaultReasoningEffort ?? "default"}
      onChangeReasoningEffort={(reasoningEffort) => updateDraft(conversationId, { reasoningEffort })} />
    {welcomeActions && <div className="workspace-home-shortcuts">
      {welcomeActions({ video: openVideoStudio })}
      <div className="workspace-home-secondary">
        {/* Connected, the top bar's pill names the gateway; only the missing setup is repeated here. */}
        {!gatewayConnected && <button type="button" onClick={onOpenSettings}>{t("chat.configureGatewayTitle")}</button>}
        {welcomeSecondary}
        <details><summary>{t("home.examples")}</summary>{stream}</details>
      </div>
    </div>}
  </>;
}
