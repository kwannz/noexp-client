import React, { useEffect, useId, useMemo, useRef, useState } from "react";
import {
  AtSign, FileCode2, Globe, Sparkles, Upload, X,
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
import { cn } from "@/ui/utils";
import { PRESS_TRANSITION } from "@/ui/motion";
import { Badge, Button, Tooltip } from "@/ui/primitives";
import { AtMentionMenu, type MentionItem } from "@/features/chat/AtMentionMenu";
import { PermissionModePill, QuickSkillPicker } from "@/features/chat/QuickSkillPicker";
import { ReasoningEffortPill } from "@/features/chat/ReasoningEffortPill";
import { composerCommands, findDraftCommand } from "@/features/chat/composerCommands";
import { selectChatDraft, useChatStore } from "@/features/chat/store";
import { processAttachmentFiles, readFileAsAttachment, type FileLike } from "@/features/chat/attachments";
import { ComposerActions, ComposerSubmitControls } from "@/features/chat/ComposerActions";
import { ComposerBanners } from "@/features/chat/ComposerBanners";
import { useMcpMentionTools } from "@/features/chat/mcpMentions";
import { describeAppError } from "@/core/errors";

export const nextPermissionMode = cyclePermissionMode;

type ComposerInlineNotice = { kind: "command" | "skill"; text: string } | null;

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
  const [mentionIndex, setMentionIndex] = useState(0);
  const [inlineNotice, setInlineNotice] = useState<ComposerInlineNotice>(null);

  const handleQuickInjectSkill = (skill: Skill, inject: boolean) => {
    onSelectPreset(skill);
    if (inject) {
      const merged = mergeSkillIntoDraft(value, skill);
      onChange(merged.nextDraft);
      setInlineNotice({
        kind: "skill",
        text: merged.mode === "appended"
          ? t("composerSkill.appendedNotice", { title: skill.title })
          : t("composerSkill.populatedNotice", { title: skill.title }),
      });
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
  }, [trigger, value, commands, groupBots, presets, spaces, mcp.tools, t]);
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
    setInlineNotice((prev) => (prev?.kind === "command" ? null : prev));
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
      setInlineNotice({
        kind: "command",
        text: t("composer.commandUnavailable", { command: found.command.name }),
      });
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

  return (
    <div className="workspace-composer relative z-20 shrink-0 px-3 sm:px-6 pb-3.5 sm:pb-4 pt-2 bg-gradient-to-t from-canvas via-canvas/95 to-transparent">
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

        <ComposerBanners
          attachmentError={attachmentError}
          onDismissAttachmentError={() => setAttachmentError(null)}
          stashedDraft={stashedDraft}
          onRestoreStashedDraft={() => {
            if (!stashedDraft) return;
            onChange(stashedDraft);
            clearStashedDraft();
            requestAnimationFrame(() => resolvedRef.current?.focus());
          }}
          onDismissStashedDraft={clearStashedDraft}
          enhancedSnapshot={enhancedSnapshot}
          onUndoEnhance={() => {
            if (!enhancedSnapshot) return;
            onChange(enhancedSnapshot.originalPrompt);
            updateDraft(conversationId, { enhancedSnapshot: null });
            requestAnimationFrame(() => resolvedRef.current?.focus());
          }}
          onKeepEnhance={() => updateDraft(conversationId, { enhancedSnapshot: null })}
          harnessPhase={harnessPhase}
          phaseDetail={phaseDetail}
          isStreaming={isStreaming}
        />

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
            "workspace-composer-card relative rounded-composer bg-surface border shadow-composer dark:shadow-[0_14px_34px_-14px_rgba(0,0,0,0.62),inset_0_1px_0_rgba(243,236,216,0.06)] transition-colors duration-fast",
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
            rows={1}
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
            className="w-full max-h-48 min-h-[3.25rem] overflow-y-auto bg-transparent px-4 pt-3.5 pb-1.5 text-sm leading-relaxed text-ink-primary placeholder:text-ink-muted focus:outline-none resize-none"
          />

          {/* Active Preset & Inline Notice Strip (kept separate so bottom row stays single-line) */}
          {(activePreset || inlineNotice) && (
            <div className="flex flex-wrap items-center gap-1.5 px-3.5 pb-1.5">
              {activePreset && (
                <Badge variant="warm" className="h-6 px-2 gap-1 text-[11px] animate-surface-enter">
                  <Sparkles className="h-3 w-3" />
                  <span className="truncate max-w-[140px]">
                    {activePreset.title}
                  </span>
                  <button type="button" onClick={onClearPreset} className="hover:opacity-75" aria-label={t("composer.removePresetAria")}>
                    <X className="h-3 w-3" />
                  </button>
                </Badge>
              )}
              {inlineNotice && (
                <span
                  role="status"
                  data-testid="composer-inline-notice"
                  className={cn(
                    "inline-flex items-center gap-1 text-[11px]",
                    inlineNotice.kind === "skill" ? "text-accent-emerald" : "text-ink-secondary",
                  )}
                >
                  <span className="truncate max-w-[260px]">{inlineNotice.text}</span>
                  <button type="button" onClick={() => setInlineNotice(null)} aria-label={t("common.close")}><X className="h-2.5 w-2.5" /></button>
                </span>
              )}
            </div>
          )}

          {/* Single-Row Bottom Controls Bar */}
          <div className="composer-bar flex items-center justify-between gap-1.5 px-2.5 pb-2.5 pt-0.5">
            <div
              data-testid="composer-left-controls"
              className="flex min-w-0 items-center gap-0.5 [&>*]:shrink-0"
            >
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
                  className="h-7 w-7 rounded-full text-ink-secondary hover:text-ink-primary"
                  aria-label={t("composer.mentionAria")}
                >
                  <AtSign className="h-3.5 w-3.5" strokeWidth={1.7} />
                </Button>
              </Tooltip>

              <span aria-hidden="true" className="mx-1 h-3.5 w-px bg-hairline shrink-0" />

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

              {/* ego lite Browser Toggle: compact icon when off, subtle cool pill when active */}
              <Tooltip label={t("composer.toggleBrowserTooltip")} side="top">
                <button
                  type="button"
                  aria-label={t("composer.toggleBrowserTooltip")}
                  aria-pressed={enableBrowser}
                  onClick={onToggleBrowser}
                  className={cn(
                    "inline-flex items-center justify-center h-7 rounded-lg text-xs font-medium duration-fast ease-spring active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
                    PRESS_TRANSITION,
                    enableBrowser
                      ? "gap-1 px-2 bg-[var(--accent-cool-soft)] text-accent-cool"
                      : "w-7 text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                  )}
                >
                  <Globe className="h-3.5 w-3.5 shrink-0" strokeWidth={1.6} />
                  {enableBrowser && <span className="composer-label">ego</span>}
                </button>
              </Tooltip>

              <QuickSkillPicker
                presets={presets}
                onApplySkill={handleQuickInjectSkill}
                onOpenSkillsDrawer={onOpenSkillsDrawer}
                dismissSignal={dismissPopovers}
              />
            </div>

            <ComposerSubmitControls
              hasText={Boolean(value.trim())}
              hasAttachments={attachments.length > 0}
              isStreaming={isStreaming}
              isEnhancing={isEnhancing}
              gatewayConfigured={gatewayConfigured}
              usageSlot={usageSlot}
              onEnhancePrompt={onEnhancePrompt}
              onSend={() => submitDraft(onSend)}
              onQueueSend={onQueueSend ? submitPrimaryDraft : undefined}
              onInjectNow={onInjectNow ? submitInjectDraft : undefined}
              onCancel={onCancel}
            />
          </div>
        </div>
      </div>
    </div>
  );
}
