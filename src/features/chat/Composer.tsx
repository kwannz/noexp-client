import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircle, ArrowUp, AtSign, Check, FileCode2, Globe, Loader2, Mic, MicOff,
  Paperclip, RotateCcw, Sparkles, Square, Upload, Wand2, X, Zap,
} from "lucide-react";
import type {
  Attachment, BrowserSpaceState, GroupBot, RunPhase, PermissionMode, ReasoningEffort, Skill,
} from "@/core/bindings";
import {
  formatAtomicRoleToken, M6_ROLE_CARDS, removeAtomicRoleTokenBeforeCursor,
} from "@/core/atMentions";
import { translatePreset, useI18n } from "@/core/i18n";
import { cyclePermissionMode } from "@/core/permissionHelpers";
import { mergeSkillIntoDraft } from "@/core/skillHelpers";
import { isImeComposing } from "@/ui/ime";
import { getRunPhaseLabel, shouldShowComposerPhaseChip } from "@/ui/phase";
import { cn } from "@/ui/utils";
import { Badge, Tooltip } from "@/ui/primitives";
import { AtMentionMenu, type MentionItem } from "@/features/chat/AtMentionMenu";
import { PermissionModePill, QuickSkillPicker } from "@/features/chat/QuickSkillPicker";
import { ReasoningEffortPill } from "@/features/chat/ReasoningEffortPill";
import { selectChatDraft, useChatStore } from "@/features/chat/store";
import { processAttachmentFiles, readFileAsAttachment } from "@/features/chat/attachments";
import {
  createVoiceMergeState, mergeVoiceRecognitionResults,
  type SpeechResultItemLike, type VoiceMergeState,
} from "@/features/chat/voiceMerge";

export const nextPermissionMode = cyclePermissionMode;

interface ComposerProps {
  conversationId?: string | null;
  value: string;
  onChange: (val: string) => void;
  inputRef?: React.RefObject<HTMLTextAreaElement | null>;
  autoFocus?: boolean;
  attachments: Attachment[];
  onAddAttachments: (files: Attachment[]) => void;
  onRemoveAttachment: (id: string) => void;
  enableBrowser: boolean;
  onToggleBrowser: () => void;
  presets: Skill[];
  spaces: BrowserSpaceState[];
  activePreset: Skill | null;
  onSelectPreset: (preset: Skill) => void;
  onClearPreset: () => void;
  onOpenSkillsDrawer?: () => void;
  onSelectSpace?: (spaceId: string) => void;
  permissionMode?: PermissionMode;
  onChangePermissionMode?: (mode: PermissionMode) => void;
  reasoningEffort?: ReasoningEffort;
  onChangeReasoningEffort?: (effort: ReasoningEffort) => void;
  isStreaming: boolean;
  isEnhancing: boolean;
  harnessPhase: RunPhase;
  phaseDetail: string | null;
  onEnhancePrompt: () => void;
  onSend: () => void;
  onQueueSend?: () => void;
  onInjectNow?: () => void;
  queueSlot?: React.ReactNode;
  usageSlot?: React.ReactNode;
  onCancel: () => void;
  dismissPopovers?: boolean;
  /** GC-01 group members offered first in the @ menu. */
  groupBots?: GroupBot[];
}

interface SpeechRecognitionLike {
  continuous: boolean;
  interimResults: boolean;
  lang: string;
  onresult: ((ev: { results: ArrayLike<SpeechResultItemLike> }) => void) | null;
  onerror: (() => void) | null;
  onend: (() => void) | null;
  start: () => void;
  stop: () => void;
}

function getSpeechRecognitionCtor(): (new () => SpeechRecognitionLike) | null {
  if (typeof window === "undefined") return null;
  const w = window as unknown as Record<string, unknown>;
  const ctor = w.SpeechRecognition ?? w.webkitSpeechRecognition;
  return typeof ctor === "function"
    ? (ctor as new () => SpeechRecognitionLike)
    : null;
}

export function Composer({
  conversationId = null,
  value,
  onChange,
  inputRef,
  autoFocus,
  attachments,
  onAddAttachments,
  onRemoveAttachment,
  enableBrowser,
  onToggleBrowser,
  presets,
  spaces,
  activePreset,
  onSelectPreset,
  onClearPreset,
  onOpenSkillsDrawer,
  onSelectSpace,
  permissionMode = "collaborate",
  onChangePermissionMode,
  reasoningEffort = "default",
  onChangeReasoningEffort,
  isStreaming,
  isEnhancing,
  harnessPhase,
  phaseDetail,
  onEnhancePrompt,
  onSend,
  onQueueSend,
  onInjectNow,
  queueSlot,
  usageSlot,
  onCancel,
  groupBots = [],
  dismissPopovers = false,
}: ComposerProps) {
  const { t } = useI18n();
  const fileInputRef = useRef<HTMLInputElement>(null);
  const localTextareaRef = useRef<HTMLTextAreaElement>(null);
  const resolvedRef = inputRef ?? localTextareaRef;
  useEffect(() => {
    const input = resolvedRef.current;
    if (autoFocus && input) {
      input.focus({ preventScroll: true });
      input.setSelectionRange(input.value.length, input.value.length);
    }
  }, [autoFocus, resolvedRef]);
  const gatewayConfigured = useChatStore((s) => s.gatewayConfigured);
  const { stashedDraft, enhancedSnapshot } = useChatStore((state) => selectChatDraft(state, conversationId));
  const updateDraft = useChatStore((state) => state.updateDraft);
  const clearStashedDraft = () => updateDraft(conversationId, { stashedDraft: null });

  const [isDragOver, setIsDragOver] = useState(false);
  const [attachmentError, setAttachmentError] = useState<string | null>(null);
  const [mentionQuery, setMentionQuery] = useState<string | null>(null);
  const [mentionIndex, setMentionIndex] = useState(0);
  const [showEnhanceDiff, setShowEnhanceDiff] = useState(true);
  const [skillInjectNotice, setSkillInjectNotice] = useState<string | null>(
    null,
  );

  const handleQuickInjectSkill = (skill: Skill, inject: boolean) => {
    onSelectPreset(skill);
    if (inject) {
      const merged = mergeSkillIntoDraft(value, skill);
      onChange(merged.nextDraft);
      setSkillInjectNotice(
        merged.mode === "appended"
          ? t("composerSkill.appendedNotice", { title: skill.title })
          : t("composerSkill.populatedNotice", { title: skill.title }),
      );
    }
    resolvedRef.current?.focus();
  };

  // Voice dictation state (CREAO-style mic + live timer)
  const speechSupported = useMemo(() => getSpeechRecognitionCtor() !== null, []);
  const [isListening, setIsListening] = useState(false);
  const [voiceSecs, setVoiceSecs] = useState(0);
  const recognitionRef = useRef<SpeechRecognitionLike | null>(null);
  const latestValueRef = useRef(value);
  latestValueRef.current = value;
  const voiceMergeRef = useRef<VoiceMergeState>(createVoiceMergeState());

  useEffect(() => {
    const el = resolvedRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 192)}px`;
  }, [value, resolvedRef]);

  useEffect(() => {
    if (!isListening) {
      setVoiceSecs(0);
      return;
    }
    const timer = window.setInterval(() => setVoiceSecs((s) => s + 1), 1000);
    return () => window.clearInterval(timer);
  }, [isListening]);

  useEffect(() => {
    return () => {
      try {
        recognitionRef.current?.stop();
      } catch (err) {
        console.warn("[voice] failed to stop speech recognition on unmount:", err);
      }
    };
  }, []);

  const mentionItems = useMemo<MentionItem[]>(() => {
    if (mentionQuery === null) return [];
    const q = mentionQuery.toLowerCase();
    const list: MentionItem[] = [
      ...groupBots.map((bot) => ({
        id: `member:${bot.id}`,
        group: "members" as const,
        kind: "member" as const,
        label: bot.name,
        subtitle: bot.modelId,
        badge: t("composer.mentionGroup.members"),
        roleToken: `@${bot.name}`,
      })),
      ...M6_ROLE_CARDS.map((card) => {
        const name = t(card.nameKey);
        return {
          id: `role:${card.roleId}`,
          group: "roles" as const,
          kind: "role" as const,
          label: name,
          subtitle: t(card.descKey),
          badge: t(card.capsKey),
          roleToken: formatAtomicRoleToken(name),
        };
      }),
      ...presets.map((p) => ({
        id: `preset:${p.id}`,
        group: "skills" as const,
        kind: "preset" as const,
        label: p.title,
        subtitle: p.subtitle,
        badge: t("composer.mentionGroup.skills"),
        preset: p,
      })),
      ...spaces.map((s, i) => ({
        id: `space:${s.spaceId}`,
        group: "tools" as const,
        kind: "space" as const,
        label: t("browser.spaceNumber", { index: i + 1 }),
        subtitle: s.title || s.url,
        badge: t("composer.mentionGroup.tools"),
        spaceId: s.spaceId,
      })),
      {
        id: "tool:browser",
        group: "tools",
        kind: "tool",
        label: "ego lite",
        subtitle: enableBrowser
          ? t("composer.browserEnabled")
          : t("composer.browserEnable"),
        badge: t("composer.mentionGroup.tools"),
        tool: "browser",
      },
    ];
    if (!q) return list;
    return list.filter((item) =>
      `${item.id} ${item.label} ${item.subtitle} ${item.badge}`
        .toLowerCase()
        .includes(q),
    );
  }, [mentionQuery, groupBots, presets, spaces, enableBrowser, t]);

  useEffect(() => {
    if (mentionIndex >= mentionItems.length) {
      setMentionIndex(Math.max(0, mentionItems.length - 1));
    }
  }, [mentionItems.length, mentionIndex]);

  const updateMentionFromText = (nextVal: string, cursorPos?: number) => {
    const pos = cursorPos ?? nextVal.length;
    const before = nextVal.slice(0, pos);
    const match = /(?:^|\s)@([^\s@]*)$/.exec(before);
    if (match) {
      setMentionQuery(match[1] ?? "");
      setMentionIndex(0);
    } else {
      setMentionQuery(null);
    }
  };

  const applyMentionItem = (item: MentionItem) => {
    const el = resolvedRef.current;
    const pos = el?.selectionStart ?? value.length;
    const before = value.slice(0, pos);
    const after = value.slice(pos);
    const strippedBefore = before.replace(/(^|\s)@[^\s@]*$/, "$1");

    if ((item.kind === "role" || item.kind === "member") && item.roleToken) {
      const inserted = `${strippedBefore}${item.roleToken} `;
      onChange(`${inserted}${after}`);
      setMentionQuery(null);
      requestAnimationFrame(() => {
        el?.focus();
        el?.setSelectionRange(inserted.length, inserted.length);
      });
      return;
    }

    if (item.kind === "preset" && item.preset) {
      const inserted = `${strippedBefore}@${item.preset.id} `;
      onChange(`${inserted}${after}`);
      onSelectPreset(item.preset);
      setMentionQuery(null);
      requestAnimationFrame(() => {
        el?.focus();
        el?.setSelectionRange(inserted.length, inserted.length);
      });
      return;
    }

    onChange(`${strippedBefore}${after}`);
    setMentionQuery(null);
    if (item.kind === "space" && item.spaceId) {
      if (!enableBrowser) onToggleBrowser();
      onSelectSpace?.(item.spaceId);
    } else if (item.kind === "tool") {
      if (item.tool === "browser" && !enableBrowser) onToggleBrowser();
    }
    requestAnimationFrame(() => el?.focus());
  };

  const toggleVoiceInput = () => {
    if (isListening) {
      try {
        recognitionRef.current?.stop();
      } catch (err) {
        console.warn("[voice] failed to stop speech recognition:", err);
      }
      setIsListening(false);
      return;
    }
    const Ctor = getSpeechRecognitionCtor();
    if (!Ctor) return;
    const rec = new Ctor();
    rec.continuous = true;
    rec.interimResults = true;
    rec.lang = navigator.language || "en-US";
    voiceMergeRef.current = createVoiceMergeState();
    rec.onresult = (ev) => {
      const { nextValue, nextState } = mergeVoiceRecognitionResults(
        latestValueRef.current,
        ev.results,
        voiceMergeRef.current,
      );
      voiceMergeRef.current = nextState;
      latestValueRef.current = nextValue;
      onChange(nextValue);
    };
    rec.onerror = () => {
      voiceMergeRef.current = createVoiceMergeState();
      setIsListening(false);
    };
    rec.onend = () => {
      voiceMergeRef.current = createVoiceMergeState();
      setIsListening(false);
    };
    recognitionRef.current = rec;
    try {
      rec.start();
      setIsListening(true);
    } catch (err) {
      console.warn("[voice] failed to start speech recognition:", err);
      setIsListening(false);
    }
  };

  const handleFiles = async (files: File[]) => {
    if (files.length === 0) return;
    const { accepted, errors } = await processAttachmentFiles(
      files,
      attachments,
      readFileAsAttachment,
    );
    if (accepted.length > 0) {
      onAddAttachments(accepted);
    }
    if (errors.length > 0) {
      setAttachmentError(errors.join(" "));
    } else {
      setAttachmentError(null);
    }
  };

  const handlePaste = async (e: React.ClipboardEvent<HTMLTextAreaElement>) => {
    const items = Array.from(e.clipboardData.items);
    const imageFiles: File[] = [];
    for (const item of items) {
      if (item.type.startsWith("image/")) {
        const f = item.getAsFile();
        if (f) imageFiles.push(f);
      }
    }
    if (imageFiles.length > 0) {
      e.preventDefault();
      await handleFiles(imageFiles);
    }
  };

  const handleFileChange = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const files = Array.from(e.target.files ?? []);
    await handleFiles(files);
    e.target.value = "";
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (isImeComposing(e)) return;
    if (mentionQuery !== null && mentionItems.length > 0) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setMentionIndex((i) => (i + 1) % mentionItems.length);
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setMentionIndex(
          (i) => (i - 1 + mentionItems.length) % mentionItems.length,
        );
        return;
      }
      if (e.key === "Enter" || e.key === "Tab") {
        e.preventDefault();
        applyMentionItem(mentionItems[mentionIndex]);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setMentionQuery(null);
        return;
      }
    }

    if (e.key === "Backspace" && mentionQuery === null) {
      const el = resolvedRef.current;
      if (el && el.selectionStart === el.selectionEnd) {
        const removed = removeAtomicRoleTokenBeforeCursor(value, el.selectionStart);
        if (removed) {
          e.preventDefault();
          onChange(removed.nextValue);
          requestAnimationFrame(() => {
            el.setSelectionRange(removed.nextCursor, removed.nextCursor);
          });
          return;
        }
      }
    }

    if (e.key === "Tab" && e.shiftKey) {
      e.preventDefault();
      onChangePermissionMode?.(nextPermissionMode(permissionMode));
      return;
    }

    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      if (value.trim() || attachments.length > 0) {
        if (isStreaming) {
          onQueueSend?.();
        } else {
          onSend();
        }
      }
    }
  };

  const showPhaseChip = shouldShowComposerPhaseChip(harnessPhase, isStreaming);
  const phaseLabel = getRunPhaseLabel(harnessPhase, { t });

  const formattedVoiceTime = `${String(Math.floor(voiceSecs / 60)).padStart(2, "0")}:${String(voiceSecs % 60).padStart(2, "0")}`;

  return (
    <div className="workspace-composer shrink-0 px-3 sm:px-6 pb-3.5 sm:pb-4 pt-2 bg-gradient-to-t from-canvas via-canvas/95 to-transparent">
      <div className="mx-auto w-full max-w-[780px] relative">
        {/* M6 3-Section @ Mention Popover: Roles / Skills / Tools */}
        {mentionQuery !== null && mentionItems.length > 0 && (
          <AtMentionMenu
            items={mentionItems}
            activeIndex={mentionIndex}
            onHoverIndex={setMentionIndex}
            onSelect={applyMentionItem}
          />
        )}

        {/* Attachment Validation / Read Error Banner (D-13) */}
        {attachmentError && (
          <div
            role="alert"
            className="mb-2 flex items-start justify-between gap-2 rounded-xl bg-[var(--bg-danger-surface)] border border-accent-rose/40 px-3 py-2 text-[11.5px] text-accent-rose shadow-sm animate-surface-enter"
          >
            <div className="flex items-start gap-1.5 min-w-0">
              <AlertCircle className="h-3.5 w-3.5 shrink-0 mt-0.5" />
              <span className="leading-snug">{attachmentError}</span>
            </div>
            <button
              type="button"
              onClick={() => setAttachmentError(null)}
              aria-label="Dismiss attachment error"
              className="p-0.5 rounded text-accent-rose/80 hover:text-accent-rose transition-colors shrink-0"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        )}

        {/* Stashed Draft Restore Banner (D-03) */}
        {stashedDraft && (
          <div
            role="status"
            aria-live="polite"
            className="mb-2 flex items-center justify-between gap-2 rounded-xl bg-surface border border-accent-warm/40 px-3 py-1.5 text-[11.5px] shadow-sm animate-surface-enter"
          >
            <span className="text-ink-secondary truncate">
              {t("chat.previousDraftSaved")}
            </span>
            <div className="flex items-center gap-1.5 shrink-0">
              <button
                type="button"
                onClick={() => {
                  onChange(stashedDraft);
                  clearStashedDraft();
                  requestAnimationFrame(() => resolvedRef.current?.focus());
                }}
                className="inline-flex items-center gap-1 h-6 px-2 rounded-md bg-[var(--accent-warm-soft)] text-accent-warm font-medium hover:opacity-90 transition-opacity"
              >
                <RotateCcw className="h-3 w-3" />
                <span>{t("chat.restoreDraft")}</span>
              </button>
              <button
                type="button"
                onClick={clearStashedDraft}
                aria-label={t("common.close")}
                className="p-0.5 rounded text-ink-muted hover:text-ink-primary transition-colors"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </div>
          </div>
        )}

        {/* Prompt Enhancement Before/After Comparison Preview & Undo (Section 6.4 / T-08 / D-08) */}
        {enhancedSnapshot && (
          <div
            role="status"
            aria-live="polite"
            data-testid="enhance-compare-card"
            className="mb-2 rounded-xl bg-surface border border-accent-warm/40 px-3 py-2 text-[11.5px] shadow-sm animate-surface-enter space-y-2"
          >
            <div className="flex items-center justify-between gap-2">
              <span className="inline-flex items-center gap-1.5 text-ink-secondary truncate">
                <Wand2 className="h-3.5 w-3.5 text-accent-warm shrink-0" />
                <span className="truncate font-medium text-ink-primary">
                  {t("chat.promptEnhancedGateway")}
                </span>
              </span>
              <div className="flex items-center gap-1.5 shrink-0">
                <button
                  type="button"
                  onClick={() => setShowEnhanceDiff((prev) => !prev)}
                  className="inline-flex items-center h-6 px-2 rounded-md border border-hairline bg-elevated/60 text-ink-secondary hover:text-ink-primary transition-colors"
                >
                  {showEnhanceDiff ? t("chat.enhanceHideDiff") : t("chat.enhanceShowDiff")}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    onChange(enhancedSnapshot.originalPrompt);
                    updateDraft(conversationId, { enhancedSnapshot: null });
                    setShowEnhanceDiff(true);
                    requestAnimationFrame(() => resolvedRef.current?.focus());
                  }}
                  className="inline-flex items-center gap-1 h-6 px-2 rounded-md bg-[var(--accent-warm-soft)] text-accent-warm font-medium hover:opacity-90 transition-opacity"
                >
                  <RotateCcw className="h-3 w-3" />
                  <span>{t("chat.undoEnhance")}</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    updateDraft(conversationId, { enhancedSnapshot: null });
                    setShowEnhanceDiff(true);
                  }}
                  className="inline-flex items-center gap-1 h-6 px-2 rounded-md bg-subtle text-ink-primary hover:bg-elevated transition-colors"
                >
                  <Check className="h-3 w-3" />
                  <span>{t("chat.enhanceKeep")}</span>
                </button>
              </div>
            </div>
            {showEnhanceDiff && (
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-2 pt-1 border-t border-hairline">
                <div className="rounded-lg bg-subtle/60 border border-hairline px-2.5 py-1.5 min-w-0">
                  <div className="text-[10px] font-medium uppercase tracking-wider text-ink-muted mb-1">
                    {t("chat.enhanceCompareOriginal")}
                  </div>
                  <pre className="whitespace-pre-wrap break-words font-sans text-[11px] leading-relaxed text-ink-secondary max-h-28 overflow-y-auto">
                    {enhancedSnapshot.originalPrompt}
                  </pre>
                </div>
                <div className="rounded-lg bg-[var(--accent-warm-soft)]/30 border border-accent-warm/25 px-2.5 py-1.5 min-w-0">
                  <div className="text-[10px] font-medium uppercase tracking-wider text-accent-warm mb-1">
                    {t("chat.enhanceCompareImproved")}
                  </div>
                  <pre className="whitespace-pre-wrap break-words font-sans text-[11px] leading-relaxed text-ink-primary max-h-28 overflow-y-auto">
                    {enhancedSnapshot.enhancedPrompt}
                  </pre>
                </div>
              </div>
            )}
          </div>
        )}

        {/* Live Phase Status Chip */}
        {showPhaseChip && (
          <div className="mb-2 flex items-center justify-between px-1 animate-surface-enter">
            <div className="inline-flex items-center gap-2 rounded-full bg-surface border border-hairline px-2.5 py-1 text-[11px] shadow-sm">
              <span
                className={cn(
                  "h-1.5 w-1.5 rounded-full",
                  harnessPhase === "awaiting_approval"
                    ? "bg-accent-rose animate-pulse"
                    : harnessPhase === "failed" || harnessPhase === "cancelled"
                      ? "bg-accent-rose"
                      : harnessPhase === "interrupted"
                        ? "bg-accent-warm"
                        : "bg-accent-warm animate-breath-glow",
                )}
              />
              <span className="font-medium text-ink-primary">
                {phaseLabel}
              </span>
              {phaseDetail && phaseDetail !== "Generation cancelled by user" && (
                <span className="text-ink-muted truncate max-w-[340px]">
                  · {phaseDetail}
                </span>
              )}
            </div>
          </div>
        )}

        {/* R6 Queued Messages Bar (above Composer) */}
        {queueSlot}

        {/* Floating CREAO-style Composer Card with Drag-and-Drop */}
        <div
          onDragOver={(e) => {
            e.preventDefault();
            if (!isDragOver) setIsDragOver(true);
          }}
          onDragLeave={(e) => {
            if (!e.currentTarget.contains(e.relatedTarget as Node)) {
              setIsDragOver(false);
            }
          }}
          onDrop={(e) => {
            e.preventDefault();
            setIsDragOver(false);
            const files = Array.from(e.dataTransfer.files ?? []);
            void handleFiles(files);
          }}
          className={cn(
            "workspace-composer-card relative rounded-xl bg-surface border shadow-composer transition-colors duration-[150ms]",
            isDragOver
              ? "border-accent-warm ring-2 ring-accent-warm/25"
              : "border-hairline focus-within:border-strong",
          )}
        >
          {isDragOver && (
            <div className="pointer-events-none absolute inset-0 z-20 rounded-xl bg-surface/92 backdrop-blur-[2px] flex items-center justify-center gap-2 text-[13px] font-medium text-accent-warm">
              <Upload className="h-4 w-4" strokeWidth={1.5} />
              <span>{t("composer.dropFiles")}</span>
            </div>
          )}

          {/* Attached Image / File Preview Chips */}
          {attachments.length > 0 && (
            <div className="flex flex-wrap gap-2 px-3.5 pt-3">
              {attachments.map((att) => (
                <div
                  key={att.id}
                  className="group relative flex items-center gap-2 rounded-xl bg-elevated border border-hairline p-1.5 pr-7 animate-surface-enter"
                >
                  {att.kind === "image" ? (
                    <img
                      src={att.dataUrlOrPath}
                      alt={att.name}
                      className="h-9 w-9 rounded-lg object-cover"
                    />
                  ) : (
                    <div className="h-9 w-9 rounded-lg bg-surface border border-hairline flex items-center justify-center text-accent-cool">
                      <FileCode2 className="h-4 w-4" />
                    </div>
                  )}
                  <div className="max-w-[140px]">
                    <div className="text-[11.5px] font-medium text-ink-primary truncate">
                      {att.name}
                    </div>
                    <div className="font-mono text-[10px] tabular-nums text-ink-muted">
                      {(att.sizeBytes / 1024).toFixed(1)} KB
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => onRemoveAttachment(att.id)}
                    className="absolute right-1.5 top-1.5 p-0.5 rounded-full bg-surface text-ink-muted hover:text-ink-primary transition-colors"
                    aria-label="Remove attachment"
                  >
                    <X className="h-3 w-3" />
                  </button>
                </div>
              ))}
            </div>
          )}

          {/* Auto-growing Textarea */}
          <textarea
            ref={resolvedRef as React.RefObject<HTMLTextAreaElement>}
            rows={2}
            value={value}
            onChange={(e) => {
              onChange(e.target.value);
              updateMentionFromText(
                e.target.value,
                e.target.selectionStart ?? undefined,
              );
            }}
            onPaste={handlePaste}
            onKeyDown={handleKeyDown}
            placeholder={t("chat.placeholder")}
            className="w-full max-h-48 min-h-[56px] overflow-y-auto bg-transparent px-4 pt-3.5 pb-2 text-[14px] leading-relaxed text-ink-primary placeholder:text-ink-muted focus:outline-none resize-none"
          />

          {/* Bottom Controls Bar */}
          <div className="flex flex-wrap items-center justify-between gap-2 px-3 pb-2.5 pt-1">
            <div className="flex min-w-0 max-w-full flex-wrap items-center gap-1.5 [&>*]:shrink-0">
              <input
                ref={fileInputRef}
                type="file"
                accept="image/*,.txt,.md,.json,.ts,.tsx,.js,.jsx,.html,.css,.py,.rs,.yaml,.yml,.sql,.csv"
                multiple
                onChange={handleFileChange}
                className="hidden"
              />
              <Tooltip label={t("composer.attachTooltip")} side="top" align="start">
                <button
                  type="button"
                  onClick={() => fileInputRef.current?.click()}
                  className="inline-flex items-center justify-center h-7 w-7 rounded-[6px] text-ink-muted hover:text-ink-primary hover:bg-subtle transition-all duration-[140ms] active:scale-[0.95]"
                  aria-label={t("composer.attachAria")}
                >
                  <Paperclip className="h-3.5 w-3.5" strokeWidth={1.5} />
                </button>
              </Tooltip>

              <Tooltip label={t("composer.mentionTooltip")} side="top" align="start">
                <button
                  type="button"
                  onClick={() => {
                    const next = value && !value.endsWith(" ") ? `${value} @` : `${value}@`;
                    onChange(next);
                    setMentionQuery("");
                    requestAnimationFrame(() => resolvedRef.current?.focus());
                  }}
                  className="inline-flex items-center justify-center h-7 w-7 rounded-[6px] text-ink-muted hover:text-ink-primary hover:bg-subtle transition-all duration-[140ms] active:scale-[0.95]"
                  aria-label={t("composer.mentionAria")}
                >
                  <AtSign className="h-3.5 w-3.5" strokeWidth={1.5} />
                </button>
              </Tooltip>

              {/* ego lite Browser Toggle Pill */}
              <Tooltip label={t("composer.toggleBrowserTooltip")} side="top">
                <button
                  type="button"
                  aria-label={t("composer.toggleBrowserTooltip")}
                  aria-pressed={enableBrowser}
                  onClick={onToggleBrowser}
                  className={cn(
                    "inline-flex items-center gap-1.5 h-7 px-2 sm:px-2.5 rounded-[6px] text-[11.5px] font-medium border transition-all duration-[150ms] ease-spring active:scale-[0.97]",
                    enableBrowser
                      ? "bg-[var(--accent-cool-soft)] text-accent-cool border-accent-cool/35"
                      : "bg-elevated/60 text-ink-secondary border-hairline hover:text-ink-primary",
                  )}
                >
                  <Globe className="h-3.5 w-3.5" strokeWidth={1.5} />
                  <span className="hidden min-[400px]:inline">ego lite</span>
                </button>
              </Tooltip>

              <PermissionModePill
                mode={permissionMode}
                onChange={onChangePermissionMode}
                dismissSignal={dismissPopovers}
              />

              <ReasoningEffortPill
                effort={reasoningEffort}
                onChange={onChangeReasoningEffort}
              />

              <QuickSkillPicker
                presets={presets}
                onApplySkill={handleQuickInjectSkill}
                onOpenSkillsDrawer={onOpenSkillsDrawer}
                dismissSignal={dismissPopovers}
              />

              {/* Active Scenario Preset Badge */}
              {activePreset && (
                <Badge variant="warm" className="h-7 px-2 gap-1.5 text-[11px] animate-surface-enter">
                  <Sparkles className="h-3 w-3" />
                  <span className="truncate max-w-[120px]">
                    {translatePreset(activePreset, t).title}
                  </span>
                  <button type="button" onClick={onClearPreset} className="hover:opacity-75" aria-label={t("composer.removePresetAria")}>
                    <X className="h-3 w-3" />
                  </button>
                </Badge>
              )}
              {skillInjectNotice && (
                <span className="inline-flex items-center gap-1 text-[10.5px] text-accent-emerald">
                  <span className="truncate max-w-[200px]">{skillInjectNotice}</span>
                  <button type="button" onClick={() => setSkillInjectNotice(null)} aria-label={t("common.close")}><X className="h-2.5 w-2.5" /></button>
                </span>
              )}
            </div>

            {/* Right Actions: Usage Meter + Draft Estimate + Voice + Enhance + Send / Stop */}
            <div className="ml-auto flex max-w-full flex-wrap items-center justify-end gap-1.5 sm:gap-2 [&>*]:shrink-0">
              {usageSlot}
              {speechSupported && (
                <Tooltip
                  label={isListening ? t("composer.stopVoice") : t("composer.startVoice")}
                  side="top"
                  align="end"
                >
                  <button
                    type="button"
                    onClick={toggleVoiceInput}
                    aria-label={isListening ? t("composer.stopVoice") : t("composer.startVoice")}
                    className={cn(
                      "inline-flex items-center justify-center gap-1 h-8 rounded-lg border text-[11.5px] transition-all duration-[140ms] active:scale-[0.96]",
                      isListening
                        ? "px-2.5 bg-[var(--accent-rose-soft)] border-accent-rose/45 text-accent-rose"
                        : "w-8 bg-elevated/60 hover:bg-subtle border-hairline text-ink-secondary hover:text-ink-primary",
                    )}
                  >
                    {isListening ? (
                      <>
                        <MicOff className="h-3.5 w-3.5 animate-pulse" />
                        <span className="font-mono tabular-nums text-[11px]">{formattedVoiceTime}</span>
                      </>
                    ) : (
                      <Mic className="h-3.5 w-3.5" />
                    )}
                  </button>
                </Tooltip>
              )}

              <Tooltip label={t("composer.enhanceTooltip")} side="top" align="end">
                <button
                  type="button"
                  disabled={!value.trim() || isEnhancing || isStreaming}
                  onClick={onEnhancePrompt}
                  aria-label={t("composer.enhance")}
                  className="inline-flex items-center gap-1.5 h-8 px-2.5 rounded-lg bg-elevated/60 hover:bg-subtle border border-hairline text-[12px] text-ink-secondary hover:text-accent-warm disabled:opacity-40 transition-all duration-[140ms] active:scale-[0.97]"
                >
                  {isEnhancing ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin text-accent-warm" />
                  ) : (
                    <Wand2 className="h-3.5 w-3.5 text-accent-warm" />
                  )}
                  <span className="hidden sm:inline">{t("composer.enhance")}</span>
                </button>
              </Tooltip>

              {isStreaming ? (
                <div className="flex items-center gap-1.5">
                  {(value.trim() || attachments.length > 0) && onInjectNow && (
                    <Tooltip label={t("queue.injectNowTooltip")} side="top" align="end">
                      <button
                        type="button"
                        onClick={onInjectNow}
                        className="inline-flex items-center gap-1 h-8 px-2 rounded-lg bg-[var(--accent-cool-soft)] border border-accent-cool/35 text-accent-cool text-[11.5px] font-medium hover:opacity-90 transition-all duration-[140ms] active:scale-[0.96]"
                        aria-label={t("queue.injectNow")}
                      >
                        <Zap className="h-3.5 w-3.5" />
                        <span className="hidden sm:inline">{t("queue.injectNow")}</span>
                      </button>
                    </Tooltip>
                  )}
                  {(value.trim() || attachments.length > 0) && onQueueSend && (
                    <Tooltip label={t("queue.enqueueTooltip")} side="top" align="end">
                      <button
                        type="button"
                        onClick={onQueueSend}
                        className="inline-flex items-center justify-center h-8 w-8 rounded-lg bg-accent-warm text-accent-warm-ink hover:opacity-90 transition-all duration-[150ms] active:scale-[0.95]"
                        aria-label={t("queue.enqueueAria")}
                      >
                        <ArrowUp className="h-4 w-4 stroke-[2.2]" />
                      </button>
                    </Tooltip>
                  )}
                  <button
                    key="stop-btn"
                    type="button"
                    onClick={onCancel}
                    className="inline-flex items-center justify-center h-8 w-8 rounded-lg bg-[var(--accent-rose-soft)] border border-accent-rose/45 text-accent-rose hover:opacity-90 transition-all duration-[150ms] active:scale-[0.95] animate-icon-morph"
                    aria-label={t("composer.stopResponseAria")}
                  >
                    <Square className="h-3.5 w-3.5 fill-current" />
                  </button>
                </div>
              ) : (
                <button
                  key="send-btn"
                  type="button"
                  disabled={!value.trim() && attachments.length === 0}
                  onClick={onSend}
                  title={gatewayConfigured ? t("composer.sendMessageAria") : t("chat.gatewayRequiredSend")}
                  className={cn(
                    "inline-flex items-center justify-center h-8 w-8 rounded-lg hover:opacity-90 disabled:opacity-35 disabled:bg-subtle disabled:text-ink-muted transition-all duration-[150ms] active:scale-[0.95] animate-icon-morph",
                    gatewayConfigured
                      ? "bg-accent-warm text-accent-warm-ink"
                      : "bg-subtle text-ink-secondary border border-hairline",
                  )}
                  aria-label={t("composer.sendMessageAria")}
                >
                  <ArrowUp className="h-4 w-4 stroke-[2.2]" />
                </button>
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
