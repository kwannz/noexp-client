import React, { useEffect, useId, useMemo, useRef, useState } from "react";
import {
  AlertCircle, ArrowUp, AtSign, Check, FileCode2, Globe, Loader2,
  RotateCcw, Sparkles, Square, Upload, Wand2, X, Zap,
} from "lucide-react";
import type {
  Attachment, BrowserSpaceState, GroupBot, RunPhase, PermissionMode, ReasoningEffort, Skill,
} from "@/core/bindings";
import {
  formatAtomicRoleToken, M6_ROLE_CARDS, removeAtomicRoleTokenBeforeCursor,
} from "@/core/atMentions";
import { useI18n } from "@/core/i18n";
import { cyclePermissionMode } from "@/core/permissionHelpers";
import { parseCompactCommand } from "@/core/compaction";
import { findComposerTrigger, matchesSkillQuery, mergeSkillIntoDraft, type ComposerTrigger } from "@/core/skillHelpers";
import { isImeComposing } from "@/ui/ime";
import { getRunPhaseLabel, shouldShowComposerPhaseChip } from "@/ui/phase";
import { cn } from "@/ui/utils";
import { PRESS_TRANSITION } from "@/ui/motion";
import { Badge, Button, Tooltip } from "@/ui/primitives";
import { AtMentionMenu, type MentionItem } from "@/features/chat/AtMentionMenu";
import { PermissionModePill, QuickSkillPicker } from "@/features/chat/QuickSkillPicker";
import { ReasoningEffortPill } from "@/features/chat/ReasoningEffortPill";
import { composerCommands, findDraftCommand } from "@/features/chat/composerCommands";
import { selectChatDraft, useChatStore } from "@/features/chat/store";
import { processAttachmentFiles, readFileAsAttachment, type FileLike } from "@/features/chat/attachments";
import { ComposerActions } from "@/features/chat/ComposerActions";
import { useMcpMentionTools } from "@/features/chat/mcpMentions";
import { describeAppError } from "@/core/errors";

export const nextPermissionMode = cyclePermissionMode;

interface ComposerProps {
  conversationId?: string | null;
  /** CREAO-02: the folder bound to this chat (its worktree when it has one), for the + menu. */
  workspaceFolder?: string | null;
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
  /** CREAO-03: `/slide` opens the latest reply as a slide deck; offered only when given. */
  onOpenSlides?: () => void;
  /** CREAO-09: `/narrate` opens the latest reply in the narration tool; offered only when given. */
  onOpenNarration?: () => void;
  /** CREAO-08: `/video` opens the conversation's local video studio in Preview; offered only when given. */
  onOpenVideo?: () => void;
  /** CREAO-15: `/transcribe` opens the conversation's offline transcription tool in Preview; offered only when given. */
  onOpenTranscription?: () => void;
  /** CREAO-13: `/image` adds a request for SVG artwork to the draft. */
  onDraftImage?: () => void;
  /** CREAO-03: `/workflow` opens the workflows tab; offered only when given. */
  onOpenWorkflows?: () => void;
  /** CREAO-12: `/workflow run` runs this chat's approved plan; offered only when given. */
  onRunWorkflow?: () => void;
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

export function Composer({
  conversationId = null,
  workspaceFolder = null,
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
  onOpenSlides,
  onOpenNarration,
  onOpenVideo,
  onOpenTranscription,
  onDraftImage,
  onOpenWorkflows,
  onRunWorkflow,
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
  const menuId = useId();
  const fileInputRef = useRef<HTMLInputElement>(null);
  const localTextareaRef = useRef<HTMLTextAreaElement>(null);
  const resolvedRef = inputRef ?? localTextareaRef;
  useEffect(() => {
    if (!autoFocus) return;
    // After the commit, so a closing drawer has handed focus back to the control that opened it
    // (UI-04-REG); the composer only takes focus that no visible control holds. When the input
    // already has focus its caret and selection are the user's and stay as they are (FLAKY-SIDE-04).
    const frame = requestAnimationFrame(() => {
      const input = resolvedRef.current;
      const held = document.activeElement as HTMLElement | null;
      if (held === input) return;
      // Rendered boxes and computed visibility, not Element.checkVisibility: that is missing from
      // Safari/WKWebView before 17.4 (vite targets safari15; the desktop app uses the system WebView).
      const heldVisible = !!held && held.getClientRects().length > 0 && getComputedStyle(held).visibility === "visible";
      if (!input || (held && held !== document.body && heldVisible)) return;
      input.focus({ preventScroll: true });
      input.setSelectionRange(input.value.length, input.value.length);
    });
    return () => cancelAnimationFrame(frame);
  }, [autoFocus, resolvedRef]);
  const gatewayConfigured = useChatStore((s) => s.gatewayConfigured);
  const { stashedDraft, enhancedSnapshot } = useChatStore((state) => selectChatDraft(state, conversationId));
  const updateDraft = useChatStore((state) => state.updateDraft);
  const clearStashedDraft = () => updateDraft(conversationId, { stashedDraft: null });

  const [isDragOver, setIsDragOver] = useState(false);
  const [attachmentError, setAttachmentError] = useState<string | null>(null);
  const [trigger, setTrigger] = useState<ComposerTrigger | null>(null);
  const [commandNotice, setCommandNotice] = useState<string | null>(null);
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

  // The draft area grows with its text up to 192px. Its width changes with the layout (sidebar,
  // tool area, window size, fonts arriving), and a height measured at an earlier, narrower width
  // would stick, so it is measured again whenever the area's width changes, not only on input.
  useEffect(() => {
    const el = resolvedRef.current;
    if (!el) return;
    const fit = () => {
      el.style.height = "auto";
      el.style.height = `${Math.min(el.scrollHeight, 192)}px`;
    };
    fit();
    if (typeof ResizeObserver === "undefined") return;
    let width = el.getBoundingClientRect().width;
    const observer = new ResizeObserver(() => {
      const next = el.getBoundingClientRect().width;
      if (next === width) return;
      width = next;
      fit();
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [value, resolvedRef]);

  const commands = useMemo(
    () => composerCommands({ onOpenSlides, onOpenNarration, onOpenVideo, onOpenTranscription, onDraftImage, onOpenWorkflows, onRunWorkflow }),
    [onOpenSlides, onOpenNarration, onOpenVideo, onOpenTranscription, onDraftImage, onOpenWorkflows, onRunWorkflow],
  );
  const mcp = useMcpMentionTools(trigger?.marker === "@");
  const mentionItems = useMemo<MentionItem[]>(() => {
    if (!trigger) return [];
    const q = trigger.query.toLowerCase();
    if (trigger.marker === "/") {
      // CREAO-03: commands whose surface exists here, then the saved skills that match.
      return [
        // A command carried out on send is offered only where the draft it makes is carried out.
        ...commands.filter((c) => (c.run || c.sentWithDraft?.(`${value.slice(0, trigger.start)}${c.name} ${value.slice(trigger.end)}`))
          && c.name.startsWith(`/${q}`)).map((c) => ({
          id: `command:${c.name}`,
          group: "commands" as const,
          kind: "command" as const,
          label: c.name,
          subtitle: t(c.description),
          badge: t("composer.mentionGroup.commands"),
          run: c.run,
          // A command carried out on send is written into the draft, ready for its argument.
          insertText: c.sentWithDraft ? c.name : undefined,
        })),
        ...presets.filter((p) => matchesSkillQuery(p, q)).map((p) => ({
          id: `preset:${p.id}`,
          group: "skills" as const,
          kind: "preset" as const,
          label: p.title,
          subtitle: p.subtitle,
          badge: t("composer.mentionGroup.skills"),
          preset: p,
        })),
      ];
    }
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
      // CREAO-06: enabled MCP tools, by the name the model calls them.
      ...mcp.tools.map((tool) => ({
        id: `mcp:${tool.modelName}`,
        group: "tools" as const,
        kind: "mcp" as const,
        label: tool.modelName,
        subtitle: tool.description ? `${tool.pluginName} · ${tool.description}` : tool.pluginName,
        badge: t("composer.mentionKind.mcp"),
        insertText: tool.modelName,
      })),
    ];
    if (!q) return list;
    return list.filter((item) =>
      `${item.id} ${item.label} ${item.subtitle} ${item.badge}`
        .toLowerCase()
        .includes(q),
    );
  }, [trigger, value, commands, groupBots, presets, spaces, enableBrowser, mcp.tools, t]);
  const mcpStatus = trigger?.marker !== "@" ? null
    : mcp.error ? { text: t("composer.mcpError", { error: describeAppError(mcp.error, t).summary }), onRetry: mcp.retry }
    : mcp.loading ? { text: t("composer.mcpLoading") }
    : mcp.tools.length === 0 ? { text: t("composer.mcpEmpty") }
    : null;
  // The slash menu shows its empty state. An @ with no match shows nothing, so Escape, Enter and aria
  // stay off it, unless the MCP tools it may be looking for are still loading or failed (CREAO-06).
  const mcpPending = trigger?.marker === "@" && (mcp.loading || mcp.error != null);
  const menuShown = trigger !== null && (mentionItems.length > 0 || trigger.marker === "/" || mcpPending);

  useEffect(() => {
    if (mentionIndex >= mentionItems.length) {
      setMentionIndex(Math.max(0, mentionItems.length - 1));
    }
  }, [mentionItems.length, mentionIndex]);

  const updateMentionFromText = (nextVal: string, cursorPos?: number) => {
    setTrigger(findComposerTrigger(nextVal, cursorPos));
    setMentionIndex(0);
    setCommandNotice(null);
  };

  const applyMentionItem = (item: MentionItem) => {
    const el = resolvedRef.current;
    // The token under the caret now; a menu left from an earlier caret position changes nothing.
    const token = findComposerTrigger(value, el?.selectionStart ?? value.length);
    setTrigger(null);
    if (!token || !trigger || token.start !== trigger.start || token.marker !== trigger.marker) return;
    const strippedBefore = value.slice(0, token.start);
    const after = value.slice(token.end);

    const insertText = item.insertText ?? ((item.kind === "role" || item.kind === "member") ? item.roleToken : undefined);
    if (insertText) {
      // A tool name is not doubled-spaced when text already follows it; role tokens keep their space.
      const pad = item.kind === "mcp" && /^\s/.test(after) ? "" : " ";
      const inserted = `${strippedBefore}${insertText}${pad}`;
      onChange(`${inserted}${after}`);
      requestAnimationFrame(() => {
        el?.focus();
        el?.setSelectionRange(inserted.length, inserted.length);
      });
      return;
    }

    if (token.marker === "/") {
      // A slash choice consumes only its token: a command opens its surface, a skill is applied.
      onChange(`${strippedBefore}${after}`);
      if (item.run) item.run();
      else if (item.preset) onSelectPreset(item.preset);
      requestAnimationFrame(() => {
        el?.focus();
        el?.setSelectionRange(strippedBefore.length, strippedBefore.length);
      });
      return;
    }

    if (item.kind === "preset" && item.preset) {
      const inserted = `${strippedBefore}@${item.preset.id} `;
      onChange(`${inserted}${after}`);
      onSelectPreset(item.preset);
      requestAnimationFrame(() => {
        el?.focus();
        el?.setSelectionRange(inserted.length, inserted.length);
      });
      return;
    }

    onChange(`${strippedBefore}${after}`);
    if (item.kind === "space" && item.spaceId) {
      if (!enableBrowser) onToggleBrowser();
      onSelectSpace?.(item.spaceId);
    } else if (item.kind === "tool") {
      if (item.tool === "browser" && !enableBrowser) onToggleBrowser();
    }
    requestAnimationFrame(() => el?.focus());
  };

  /** The one attach path (CREAO-02): device files and workspace files meet the same limits. */
  const attachItems = async <T extends FileLike>(items: T[], read: (item: T) => Promise<Attachment>) => {
    const result = await processAttachmentFiles(items, attachments, read);
    if (result.accepted.length > 0) onAddAttachments(result.accepted);
    return result;
  };

  const handleFiles = async (files: File[]) => {
    if (files.length === 0) return;
    const { errors } = await attachItems(files, (file) => readFileAsAttachment(file, t));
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

  /** A line-start command runs locally and is never sent; anything else goes to `send`. */
  const submitDraft = (send: () => void) => {
    const found = findDraftCommand(value, commands, resolvedRef.current?.selectionStart ?? value.length);
    if (!found || found.command.sentWithDraft) { send(); return; }
    setTrigger(null);
    if (!found.command.run) {
      setCommandNotice(t("composer.commandUnavailable", { command: found.command.name }));
      return;
    }
    onChange(found.remainingDraft);
    found.command.run();
  };

  // `/compact` is a command, never a queued or injected message; the send path says to wait (CTX-UX-01).
  const submitPrimaryDraft = () =>
    submitDraft(() => (isStreaming && !parseCompactCommand(value) ? onQueueSend?.() : onSend()));
  const submitInjectDraft = () =>
    submitDraft(() => (parseCompactCommand(value) ? onSend() : onInjectNow?.()));

  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (isImeComposing(e)) return;
    if (menuShown && e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      setTrigger(null);
      return;
    }
    // An open slash menu with no match keeps Enter from sending the half-typed command.
    // An open @ menu with no match (MCP tools still loading or failed) keeps it too.
    if (menuShown && mentionItems.length === 0 && e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      return;
    }
    if (trigger && mentionItems.length > 0) {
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
      if (!e.shiftKey && (e.key === "Enter" || e.key === "Tab")) {
        e.preventDefault();
        applyMentionItem(mentionItems[mentionIndex]);
        return;
      }
    }

    if (e.key === "Backspace" && !trigger) {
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
        submitPrimaryDraft();
      }
    }
  };

  const showPhaseChip = shouldShowComposerPhaseChip(harnessPhase, isStreaming);
  const phaseLabel = getRunPhaseLabel(harnessPhase, { t });


  return (
    <div className="workspace-composer shrink-0 px-3 sm:px-6 pb-3.5 sm:pb-4 pt-2 bg-gradient-to-t from-canvas via-canvas/95 to-transparent">
      <div className="mx-auto w-full max-w-thread relative">
        {/* M6 3-Section @ Mention Popover: Roles / Skills / Tools */}
        {menuShown && trigger && (
          <AtMentionMenu
            id={menuId}
            title={t(trigger.marker === "/" ? "composer.slashHeader" : "composer.mentionHeader")}
            emptyLabel={trigger.marker === "/" ? t("composer.slashEmpty") : undefined}
            items={mentionItems}
            activeIndex={mentionIndex}
            onHoverIndex={setMentionIndex}
            onSelect={applyMentionItem}
            status={mcpStatus}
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
              aria-label={t("common.close")}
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
            "workspace-composer-card relative rounded-composer bg-surface border shadow-composer transition-colors duration-fast",
            isDragOver
              ? "border-accent-warm ring-2 ring-accent-warm/25"
              : "border-hairline focus-within:border-strong",
          )}
        >
          {isDragOver && (
            <div className="pointer-events-none absolute inset-0 z-20 rounded-composer bg-surface/92 backdrop-blur-[2px] flex items-center justify-center gap-2 text-[13px] font-medium text-accent-warm">
              <Upload className="h-4 w-4" strokeWidth={1.5} />
              <span>{t("composer.dropFiles")}</span>
            </div>
          )}

          {/* Attached Image / File Preview Chips */}
          {attachments.length > 0 && (
            <div className="flex flex-wrap gap-2 px-4 pt-3.5">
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
                    aria-label={t("composer.removeAttachmentAria")}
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
            aria-autocomplete="list"
            aria-controls={menuShown ? menuId : undefined}
            aria-activedescendant={trigger && mentionItems.length > 0 ? `${menuId}-${mentionIndex}` : undefined}
            onClick={(e) => updateMentionFromText(value, e.currentTarget.selectionStart)}
            // CREAO-06: leaving the draft closes the menu, so it never sits over a drawer with a stale
            // list; coming back to an @ opens it again with the plugin list read anew.
            onBlur={() => setTrigger(null)}
            onKeyUp={(e) => {
              if (["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key)) {
                updateMentionFromText(value, e.currentTarget.selectionStart);
              }
            }}
            onPaste={handlePaste}
            onKeyDown={handleKeyDown}
            placeholder={t("chat.placeholder")}
            className="w-full max-h-48 min-h-[3.5rem] overflow-y-auto bg-transparent px-5 pt-4 pb-2 text-sm leading-relaxed text-ink-primary placeholder:text-ink-muted focus:outline-none resize-none"
          />

          {/* Bottom Controls Bar */}
          <div className="composer-bar flex flex-wrap items-center justify-between gap-2 px-3 pb-3 pt-1">
            <div className="flex min-w-0 max-w-full flex-wrap items-center gap-1.5 [&>*]:shrink-0">
              <input
                ref={fileInputRef}
                type="file"
                multiple
                onChange={handleFileChange}
                className="hidden"
              />
              <ComposerActions conversationId={conversationId} workspaceFolder={workspaceFolder}
                attachmentCount={attachments.length} dismissSignal={dismissPopovers}
                onChooseLocal={() => fileInputRef.current?.click()} onAttachWorkspace={attachItems} />

              <Tooltip label={t("composer.mentionTooltip")} side="top" align="start">
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  onClick={() => {
                    const next = value && !value.endsWith(" ") ? `${value} @` : `${value}@`;
                    onChange(next);
                    updateMentionFromText(next);
                    requestAnimationFrame(() => resolvedRef.current?.focus());
                  }}
                  className="text-ink-muted"
                  aria-label={t("composer.mentionAria")}
                >
                  <AtSign className="h-4 w-4" strokeWidth={1.6} />
                </Button>
              </Tooltip>

              {/* ego lite Browser Toggle Pill */}
              <Tooltip label={t("composer.toggleBrowserTooltip")} side="top">
                <button
                  type="button"
                  aria-label={t("composer.toggleBrowserTooltip")}
                  aria-pressed={enableBrowser}
                  onClick={onToggleBrowser}
                  className={cn(
                    "inline-flex items-center gap-1.5 h-8 px-2 rounded-md text-xs font-medium duration-fast ease-spring active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
                    PRESS_TRANSITION,
                    enableBrowser
                      ? "bg-[var(--accent-cool-soft)] text-accent-cool"
                      : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                  )}
                >
                  <Globe className="h-3.5 w-3.5" strokeWidth={1.5} />
                  <span className="composer-label">ego lite</span>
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
                dismissSignal={dismissPopovers}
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
                    {activePreset.title}
                  </span>
                  <button type="button" onClick={onClearPreset} className="hover:opacity-75" aria-label={t("composer.removePresetAria")}>
                    <X className="h-3 w-3" />
                  </button>
                </Badge>
              )}
              {commandNotice && (
                <span role="status" className="inline-flex items-center gap-1 text-[10.5px] text-ink-secondary">
                  <span className="truncate max-w-[240px]">{commandNotice}</span>
                  <button type="button" onClick={() => setCommandNotice(null)} aria-label={t("common.close")}><X className="h-2.5 w-2.5" /></button>
                </span>
              )}
              {skillInjectNotice && (
                <span className="inline-flex items-center gap-1 text-[10.5px] text-accent-emerald">
                  <span className="truncate max-w-[200px]">{skillInjectNotice}</span>
                  <button type="button" onClick={() => setSkillInjectNotice(null)} aria-label={t("common.close")}><X className="h-2.5 w-2.5" /></button>
                </span>
              )}
            </div>

            {/* Right Actions: Usage Meter + Enhance + Send / Stop */}
            <div className="ml-auto flex max-w-full flex-wrap items-center justify-end gap-1.5 sm:gap-2 [&>*]:shrink-0">
              {usageSlot}
              <Tooltip label={t("composer.enhanceTooltip")} side="top" align="end">
                <button
                  type="button"
                  disabled={!value.trim() || isEnhancing || isStreaming}
                  onClick={onEnhancePrompt}
                  aria-label={t("composer.enhance")}
                  className={cn("inline-flex items-center gap-1.5 h-8 px-2 rounded-md hover:bg-subtle text-xs text-ink-secondary hover:text-ink-primary disabled:opacity-40 duration-fast active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30", PRESS_TRANSITION)}
                >
                  {isEnhancing ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin text-accent-warm" />
                  ) : (
                    <Wand2 className="h-3.5 w-3.5" />
                  )}
                  <span className="composer-label">{t("composer.enhance")}</span>
                </button>
              </Tooltip>

              {isStreaming ? (
                <div className="flex items-center gap-1.5">
                  {value.trim() && onInjectNow && (
                    <Tooltip label={t("queue.injectNowTooltip")} side="top" align="end">
                      <button
                        type="button"
                        onClick={submitInjectDraft}
                        className={cn("inline-flex items-center gap-1 h-8 px-2.5 rounded-full bg-[var(--accent-cool-soft)] text-accent-cool text-xs font-medium hover:opacity-90 duration-fast active:scale-[0.96]", PRESS_TRANSITION)}
                        aria-label={t("queue.injectNow")}
                      >
                        <Zap className="h-3.5 w-3.5" />
                        <span className="composer-label">{t("queue.injectNow")}</span>
                      </button>
                    </Tooltip>
                  )}
                  {(value.trim() || attachments.length > 0) && onQueueSend && (
                    <Tooltip label={t("queue.enqueueTooltip")} side="top" align="end">
                      <button
                        type="button"
                        onClick={submitPrimaryDraft}
                        className={cn("inline-flex items-center justify-center h-8 w-8 rounded-full bg-primary text-primary-ink hover:opacity-90 duration-fast active:scale-[0.95]", PRESS_TRANSITION)}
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
                    className={cn("inline-flex items-center justify-center h-8 w-8 rounded-full bg-[var(--accent-rose-soft)] border border-accent-rose/45 text-accent-rose hover:opacity-90 duration-fast active:scale-[0.95] animate-icon-morph", PRESS_TRANSITION)}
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
                  onClick={() => submitDraft(onSend)}
                  title={gatewayConfigured ? t("composer.sendMessageAria") : t("chat.gatewayRequiredSend")}
                  className={cn(
                    "inline-flex items-center justify-center h-8 w-8 rounded-full hover:opacity-90 disabled:hover:opacity-100 disabled:bg-elevated disabled:text-ink-muted disabled:border-transparent duration-fast active:scale-[0.95] animate-icon-morph",
                    "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
                    PRESS_TRANSITION,
                    gatewayConfigured
                      ? "bg-primary text-primary-ink"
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
