/**
 * 职责：对话消息编辑器（自适应高度输入框、`@`/`/` 提及与命令菜单、文件拖拽/粘贴/工作区附件、提示词润色对比、权限与推理强度控制）。
 * 边界与依赖：归属 `src/features/chat/`，依赖 `@/core/*`、`@/ui/*` 与同模块辅助组件，零跨 feature 引用。
 * 核心不变量/约束：设备文件与工作区文件共用单一校验入口（CREAO-02）；`Shift+Tab` 循环权限模式；零 `as` 断言。
 */
import React, { useEffect, useId, useMemo, useRef, useState } from "react";
import {
  AtSign, FileCode2, Globe, Sparkles, Upload, X,
} from "lucide-react";
import { formatAtomicRoleToken, M6_ROLE_CARDS, removeAtomicRoleTokenBeforeCursor } from "@/core/atMentions";
import type {
  Attachment, BrowserSpaceState, GroupBot, ModelSpec, PermissionMode, PiDiscoveredSkill, ReasoningEffort, RunPhase, Skill, SystemSkillSummary,
} from "@/core/bindings";
import { describeAppError, describeErrorSummary } from "@/core/errors";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";
import { useI18n } from "@/core/i18n";
import { cyclePermissionMode } from "@/core/permissionHelpers";
import {
  filterAndSortSystemSkills, findComposerTrigger, matchesSkillQuery, mergeSkillIntoDraft,
  partitionSkillsByPriority, sanitizeSkillSlug, stripSkillQueryPrefix, type ComposerTrigger,
} from "@/core/skillHelpers";
import { isImeComposing } from "@/ui/ime";
import { PRESS_TRANSITION } from "@/ui/motion";
import { Badge, Button, Tooltip } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import { AtMentionMenu, type MentionItem } from "@/features/chat/AtMentionMenu";
import { processAttachmentFiles, readFileAsAttachment, workspaceFileAttachment, type FileLike } from "@/features/chat/attachments";
import { parseBotProfileMeta } from "@/features/chat/groupBotMeta";
import { ComposerActions, ComposerSubmitControls } from "@/features/chat/ComposerActions";
import { composerCommands, findDraftCommand } from "@/features/chat/composerCommands";
import {
  filterSkillSlashMatches, nextReasoningEffort, parseUserBashDraft, PI_SLASH_COMMANDS, type PiSlashCommandId,
} from "@/features/chat/composerPiHelpers";
import { useWorkspaceMentions, workspaceMentionItems } from "./workspaceMentions";
import { useMcpMentionTools } from "@/features/chat/mcpMentions";
import { PermissionModePill, QuickSkillPicker } from "@/features/chat/QuickSkillPicker";
import { ReasoningEffortPill } from "@/features/chat/ReasoningEffortPill";
import { selectChatDraft, useChatStore } from "@/features/chat/store";

import { ComposerBanners } from "./ComposerBanners";

export const nextPermissionMode = cyclePermissionMode;

type ComposerInlineNotice = { kind: "command" | "skill"; text: string } | null;

interface ComposerProps {
  model?: ModelSpec;
  conversationId?: string | null;
  workspaceFolder?: string | null;
  value: string;
  onChange: (val: string) => void;
  inputRef?: React.RefObject<HTMLTextAreaElement>;
  autoFocus?: boolean;
  attachments: Attachment[];
  onAddAttachments: (files: Attachment[]) => void;
  onRemoveAttachment: (id: string) => void;
  enableBrowser: boolean;
  onToggleBrowser: () => void;
  presets: Skill[];
  systemSkills?: SystemSkillSummary[];
  spaces: BrowserSpaceState[];
  activePreset: Skill | null;
  onSelectPreset: (preset: Skill) => void;
  onClearPreset: () => void;
  onOpenSkillsDrawer?: () => void;
  onOpenSlides?: () => void;
  onOpenNarration?: () => void;
  onOpenVideo?: () => void;
  onOpenTranscription?: () => void;
  onDraftImage?: () => void;
  onOpenWorkflows?: () => void;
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
  onFollowUpNow?: () => void;
  onDequeueToDraft?: () => void;
  onRunUserBash?: (command: string, excludeFromContext: boolean) => void;
  onPiSlashCommand?: (command: PiSlashCommandId) => void;
  queueSlot?: React.ReactNode;
  usageSlot?: React.ReactNode;
  onCancel: () => void;
  dismissPopovers?: boolean;
  groupBots?: GroupBot[];
}

export function Composer({
  model,
  conversationId = null, workspaceFolder, value, onChange, inputRef, autoFocus,
  attachments, onAddAttachments, onRemoveAttachment, enableBrowser, onToggleBrowser,
  presets, systemSkills = [], spaces, activePreset, onSelectPreset, onClearPreset, onOpenSkillsDrawer,
  onOpenSlides, onOpenNarration, onOpenVideo, onOpenTranscription, onDraftImage,
  onOpenWorkflows, onRunWorkflow, onSelectSpace, permissionMode = "collaborate",
  onChangePermissionMode, reasoningEffort = "default", onChangeReasoningEffort,
  isStreaming, isEnhancing, harnessPhase, phaseDetail, onEnhancePrompt, onSend,
  onQueueSend, onInjectNow, onFollowUpNow, onDequeueToDraft, onRunUserBash, onPiSlashCommand,
  queueSlot, usageSlot, onCancel, groupBots = [], dismissPopovers = false,
}: ComposerProps) {
  const { t } = useI18n();
  const menuId = useId();
  const fileInputRef = useRef<HTMLInputElement>(null);
  const localTextareaRef = useRef<HTMLTextAreaElement>(null);
  const resolvedRef = inputRef ?? localTextareaRef;

  useEffect(() => {
    if (!autoFocus) return;
    const frame = requestAnimationFrame(() => {
      const input = resolvedRef.current;
      const held = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      if (held === input) return;
      const heldVisible = Boolean(held && held.getClientRects().length > 0 && getComputedStyle(held).visibility === "visible");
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
  const [discoveredSkills, setDiscoveredSkills] = useState<PiDiscoveredSkill[]>([]);
  const skillsCacheKeyRef = useRef<string | null>(null);

  const hasOpenTrigger = trigger !== null;
  useEffect(() => {
    if (!hasOpenTrigger) return;
    const cacheKey = `${conversationId ?? ""}\0${workspaceFolder ?? ""}`;
    if (skillsCacheKeyRef.current === cacheKey) return;
    let active = true;
    void ipc.listPiSkills(conversationId)
      .then((items) => {
        if (!active) return;
        skillsCacheKeyRef.current = cacheKey;
        setDiscoveredSkills(items);
      })
      .catch((err) => logWarn("composer", "list_pi_skills_failed", err));
    return () => { active = false; };
  }, [hasOpenTrigger, conversationId, workspaceFolder]);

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
    let fitFrame = 0;
    const observer = new ResizeObserver(() => {
      const next = el.getBoundingClientRect().width;
      if (next !== width) {
        width = next;
        cancelAnimationFrame(fitFrame);
        fitFrame = requestAnimationFrame(fit);
      }
    });
    observer.observe(el);
    return () => { cancelAnimationFrame(fitFrame); observer.disconnect(); };
  }, [value, resolvedRef]);

  const isGroup = groupBots.length > 0;
  const commands = useMemo(
    () => composerCommands({
      onOpenSlides, onOpenNarration, onOpenVideo, onOpenTranscription, onDraftImage, onOpenWorkflows, onRunWorkflow,
      isGroup, workspaceFolder, permissionMode,
    }),
    [onOpenSlides, onOpenNarration, onOpenVideo, onOpenTranscription, onDraftImage, onOpenWorkflows, onRunWorkflow, isGroup, workspaceFolder, permissionMode],
  );
  const mcp = useMcpMentionTools(trigger?.marker === "@");
  const workspace = useWorkspaceMentions(conversationId, workspaceFolder ?? null, trigger?.marker === "@");
  const mentionOwner = useRef({ conversationId, workspaceFolder: workspaceFolder ?? null });
  mentionOwner.current = { conversationId, workspaceFolder: workspaceFolder ?? null };
  const [readingMention, setReadingMention] = useState(false);
  const mentionRequest = useRef(0);
  useEffect(() => {
    mentionRequest.current += 1;
    setReadingMention(false);
    return () => { mentionRequest.current += 1; };
  }, [conversationId, workspaceFolder]);

  const mentionItems = useMemo<MentionItem[]>(() => {
    if (!trigger) return [];
    const q = trigger.query.toLowerCase();
    const { portableSkills, availableSystemSkills } = partitionSkillsByPriority(presets, discoveredSkills, systemSkills);
    const skillToItem = (p: Skill): MentionItem => ({
      id: `preset:${p.id}`, group: "skills", kind: "preset", label: p.title, subtitle: p.subtitle, badge: t("composer.mentionGroup.skills"), preset: p, target: { kind: "skill", id: p.id },
    });
    const systemSkillToItem = (s: SystemSkillSummary, token: string): MentionItem => ({
      id: `system-skill:${s.id}`,
      group: "skills",
      kind: "systemSkill",
      label: token,
      subtitle: s.description,
      badge: t("composer.mentionKind.systemSkill"),
      insertText: token,
    });
    if (trigger.marker === "/") {
      if (q.startsWith("skill:")) {
        const sq = q.slice("skill:".length);
        const piEntries = filterSkillSlashMatches(sq, presets, portableSkills);
        const entryToItem = (entry: (typeof piEntries)[number]): MentionItem => ({
          id: `skill-slash:${entry.id}`,
          group: "skills",
          kind: "command",
          label: `/skill:${entry.name}`,
          subtitle: entry.description,
          badge: entry.scope,
          insertText: `/skill:${entry.name}`,
          preset: entry.preset,
        });
        const managedItems = piEntries.filter((entry) => entry.preset !== undefined).map(entryToItem);
        const portableItems = piEntries.filter((entry) => entry.preset === undefined).map(entryToItem);
        const systemItems = filterAndSortSystemSkills(availableSystemSkills, sq, sq ? 8 : 6)
          .map((s) => systemSkillToItem(s, s.slashCommand));
        return [...managedItems, ...portableItems, ...systemItems];
      }
      const piItems: MentionItem[] = onPiSlashCommand
        ? PI_SLASH_COMMANDS.filter((c) => c.name.startsWith(`/${q}`)).map((c): MentionItem => ({
            id: `pi-command:${c.name}`,
            group: "commands",
            kind: "command",
            label: c.name,
            subtitle: t(c.description),
            badge: t("composer.mentionGroup.commands"),
            run: () => onPiSlashCommand(c.id),
          }))
        : [];
      return [
        ...commands.filter((c) => (c.run || c.sentWithDraft?.(`${value.slice(0, trigger.start)}${c.name} ${value.slice(trigger.end)}`)) && c.name.startsWith(`/${q}`))
          .map((c): MentionItem => ({
            id: `command:${c.name}`, group: "commands", kind: "command", label: c.name, subtitle: t(c.description),
            badge: t("composer.mentionGroup.commands"), run: c.run, insertText: c.sentWithDraft ? c.name : undefined,
          })),
        ...piItems,
        ...presets.filter((p) => matchesSkillQuery(p, q)).map(skillToItem),
        ...filterAndSortSystemSkills(availableSystemSkills, q, q ? 8 : 6)
          .map((s) => systemSkillToItem(s, s.slashCommand)),
      ];
    }
    const filterByQuery = (items: MentionItem[]): MentionItem[] =>
      q ? items.filter((item) => `${item.id} ${item.label} ${item.subtitle}`.toLowerCase().includes(q)) : items;
    const beforeSkills = filterByQuery([
      ...groupBots
        .filter((bot) => !parseBotProfileMeta(bot.role).paused)
        .map((bot): MentionItem => {
          const meta = parseBotProfileMeta(bot.role);
          return {
            id: `member:${bot.id}`, group: "members", kind: "member", label: bot.name, subtitle: meta.specialty || bot.modelId,
            badge: t("composer.mentionGroup.members"), roleToken: `@${bot.name}`,
          };
        }),
      ...M6_ROLE_CARDS.map((card): MentionItem => {
        const name = t(card.nameKey);
        return { id: `role:${card.roleId}`, group: "roles", kind: "role", label: name, subtitle: t(card.descKey), badge: t(card.capsKey), roleToken: formatAtomicRoleToken(name), target: { kind: "role", id: card.roleId } };
      }),
    ]);
    const skillQuery = stripSkillQueryPrefix(q);
    const matchedPresetsAt = presets
      .filter((p) => !skillQuery || matchesSkillQuery(p, skillQuery) || sanitizeSkillSlug(p.id).includes(skillQuery))
      .map(skillToItem);
    const matchedPortableAt = portableSkills
      .filter((d) => !skillQuery || d.name.toLowerCase().includes(skillQuery) || sanitizeSkillSlug(d.name).includes(skillQuery) || d.description.toLowerCase().includes(skillQuery))
      .slice(0, 6)
      .map((d): MentionItem => ({
        id: `portable-skill:${d.scope}:${d.name}`,
        group: "skills",
        kind: "command",
        label: `@skill:${d.name}`,
        subtitle: d.description,
        badge: d.scope,
        insertText: `@skill:${d.name}`,
      }));
    const matchedSystemAt = filterAndSortSystemSkills(availableSystemSkills, q, 6)
      .map((s) => systemSkillToItem(s, `@skill:${s.id}`));
    const afterSystem = filterByQuery([
      ...spaces.map((s, i): MentionItem => ({
        id: `space:${s.spaceId}`, group: "tools", kind: "space", label: t("browser.spaceNumber", { index: i + 1 }), subtitle: s.title || s.url, badge: t("composer.mentionGroup.tools"), spaceId: s.spaceId,
      })),
      ...mcp.tools.map((tool): MentionItem => ({
        id: `mcp:${tool.modelName}`, group: "tools", kind: "mcp", label: tool.modelName,
        subtitle: tool.description ? `${tool.pluginName} · ${tool.description}` : tool.pluginName, badge: t("composer.mentionKind.mcp"), insertText: tool.modelName, target: { kind: "mcpTool", name: tool.modelName },
      })),
    ]);
    return [...(workspaceFolder ? workspaceMentionItems(workspace.targets, q, t) : []), ...beforeSkills, ...matchedPresetsAt, ...matchedPortableAt, ...matchedSystemAt, ...afterSystem];
  }, [trigger, value, commands, groupBots, presets, systemSkills, discoveredSkills, onPiSlashCommand, spaces, mcp.tools, workspace.targets, workspaceFolder, t]);

  const mcpStatus = trigger?.marker !== "@" ? null
    : mcp.error ? { text: t("composer.mcpError", { error: describeAppError(mcp.error, t).summary }), onRetry: mcp.retry }
      : mcp.loading ? { text: t("composer.mcpLoading") }
        : mcp.tools.length === 0 ? { text: t("composer.mcpEmpty") } : null;
  const workspaceStatus = trigger?.marker !== "@" ? null
    : workspace.error ? { text: describeAppError(workspace.error, t).summary, onRetry: workspace.retry }
      : readingMention ? { text: t("composer.mentionReading") }
        : workspace.loading ? { text: t("composer.mentionLoading") }
          : workspace.truncated ? { text: t("composer.mentionTruncated") } : null;
  const mcpPending = trigger?.marker === "@" && (mcp.loading || mcp.error != null || workspace.loading || workspace.error != null);
  const menuShown = trigger !== null && (mentionItems.length > 0 || trigger.marker === "/" || mcpPending);

  useEffect(() => {
    if (mentionIndex >= mentionItems.length) setMentionIndex(Math.max(0, mentionItems.length - 1));
  }, [mentionItems.length, mentionIndex]);

  const updateMentionFromText = (nextVal: string, cursorPos?: number) => {
    setTrigger(findComposerTrigger(nextVal, cursorPos));
    setMentionIndex(0);
    setInlineNotice((prev) => (prev?.kind === "command" ? null : prev));
  };

  const applyMentionItem = (item: MentionItem) => {
    const el = resolvedRef.current;
    const token = findComposerTrigger(value, el?.selectionStart ?? value.length);
    setTrigger(null);
    if (!token || !trigger || token.start !== trigger.start || token.marker !== trigger.marker) return;
    const strippedBefore = value.slice(0, token.start);
    const after = value.slice(token.end);
    const focusAt = (pos: number) => requestAnimationFrame(() => { el?.focus(); el?.setSelectionRange(pos, pos); });

    if ((item.kind === "file" || item.kind === "folder" || item.kind === "diff") && item.target && conversationId) {
      if (readingMention) return;
      const owner = conversationId;
      const request = ++mentionRequest.current;
      const isCurrent = () => mentionOwner.current.conversationId === owner
        && mentionOwner.current.workspaceFolder === (workspaceFolder ?? null) && mentionRequest.current === request;
      onChange(`${strippedBefore}${after}`);
      focusAt(strippedBefore.length);
      setReadingMention(true);
      setAttachmentError(null);
      void ipc.readWorkspaceMention(owner, item.target).then(async (file) => {
        if (!isCurrent()) return;
        const attachment = workspaceFileAttachment(file, t);
        const result = await processAttachmentFiles([{ name: file.relPath, type: "text/plain", size: attachment.sizeBytes }], attachments, async () => attachment);
        if (!isCurrent()) return;
        if (result.errors.length) { setAttachmentError(result.errors.join(" ")); return; }
        onAddAttachments(result.accepted);
      }).catch((err: unknown) => { if (isCurrent()) setAttachmentError(describeErrorSummary(err, t)); })
        .finally(() => { if (isCurrent()) setReadingMention(false); });
      return;
    }
    const insertText = item.insertText ?? (item.kind === "role" || item.kind === "member" ? item.roleToken : undefined);
    if (insertText) {
      const inserted = `${strippedBefore}${insertText}${item.kind === "mcp" && /^\s/.test(after) ? "" : " "}`;
      onChange(`${inserted}${after}`);
      focusAt(inserted.length);
      return;
    }
    if (token.marker === "/") {
      onChange(`${strippedBefore}${after}`);
      if (item.run) item.run();
      else if (item.preset) onSelectPreset(item.preset);
      focusAt(strippedBefore.length);
      return;
    }
    if (item.kind === "preset" && item.preset) {
      const inserted = `${strippedBefore}@${item.preset.id} `;
      onChange(`${inserted}${after}`);
      onSelectPreset(item.preset);
      focusAt(inserted.length);
      return;
    }
    onChange(`${strippedBefore}${after}`);
    if (item.kind === "space" && item.spaceId) {
      if (!enableBrowser) onToggleBrowser();
      onSelectSpace?.(item.spaceId);
    }
    focusAt(strippedBefore.length);
  };

  const attachItems = async <T extends FileLike>(items: T[], read: (item: T) => Promise<Attachment>) => {
    const result = await processAttachmentFiles(items, attachments, read);
    if (result.accepted.length > 0) onAddAttachments(result.accepted);
    return result;
  };

  const handleFiles = async (files: File[]) => {
    if (files.length === 0) return;
    const { errors } = await attachItems(files, (file) => readFileAsAttachment(file, t));
    setAttachmentError(errors.length > 0 ? errors.join(" ") : null);
  };

  const handlePaste = async (e: React.ClipboardEvent<HTMLTextAreaElement>) => {
    const imageFiles = Array.from(e.clipboardData.items)
      .filter((item) => item.type.startsWith("image/"))
      .map((item) => item.getAsFile())
      .filter((f): f is File => f !== null);
    if (imageFiles.length > 0) {
      e.preventDefault();
      await handleFiles(imageFiles);
    }
  };

  const submitDraft = (send: () => void) => {
    if (readingMention) return;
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

  const parsedBash = useMemo(() => (onRunUserBash && !isGroup && !isStreaming ? parseUserBashDraft(value) : null), [onRunUserBash, isGroup, isStreaming, value]);
  const controlCommand = commands.some((command) => command.sentWithDraft?.(value));
  const submitPrimaryDraft = () => {
    if (parsedBash && onRunUserBash) {
      onChange("");
      onRunUserBash(parsedBash.command, parsedBash.excludeFromContext);
      return;
    }
    if (onPiSlashCommand) {
      const trimmed = value.trim().toLowerCase();
      const piCmd = PI_SLASH_COMMANDS.find((c) => c.name === trimmed);
      if (piCmd) {
        setTrigger(null);
        onChange("");
        onPiSlashCommand(piCmd.id);
        return;
      }
    }
    submitDraft(() => {
      if (isStreaming && !controlCommand) {
        if (onInjectNow && value.trim().length > 0 && attachments.length === 0) onInjectNow();
        else onQueueSend?.();
      } else {
        onSend();
      }
    });
  };
  const submitFollowUpDraft = () => submitDraft(() => {
    if (onFollowUpNow && value.trim().length > 0 && attachments.length === 0) onFollowUpNow();
    else onQueueSend?.();
  });
  const submitInjectDraft = () => submitDraft(() => (controlCommand ? onSend() : onInjectNow?.()));

  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (isImeComposing(e)) return;
    if (menuShown && e.key === "Escape") { e.preventDefault(); e.stopPropagation(); setTrigger(null); return; }
    if (menuShown && mentionItems.length === 0 && e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      if (findDraftCommand(value, commands, resolvedRef.current?.selectionStart ?? value.length)) {
        setTrigger(null);
        if (e.altKey && isStreaming) submitFollowUpDraft();
        else submitPrimaryDraft();
      }
      return;
    }
    if (trigger && mentionItems.length > 0) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        setMentionIndex((i) => (i + (e.key === "ArrowDown" ? 1 : -1) + mentionItems.length) % mentionItems.length);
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
          requestAnimationFrame(() => el.setSelectionRange(removed.nextCursor, removed.nextCursor));
          return;
        }
      }
    }
    if (e.key === "Tab" && e.shiftKey) {
      e.preventDefault();
      if (onChangeReasoningEffort) onChangeReasoningEffort(nextReasoningEffort(reasoningEffort, model));
      else onChangePermissionMode?.(nextPermissionMode(permissionMode));
      return;
    }
    if (e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && e.key.toLowerCase() === "m") {
      e.preventDefault();
      onChangePermissionMode?.(nextPermissionMode(permissionMode));
      return;
    }
    if (e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && e.key === "ArrowUp" && onDequeueToDraft) {
      e.preventDefault();
      onDequeueToDraft();
      return;
    }
    if (e.key === "Enter" && e.altKey && !e.shiftKey && isStreaming) {
      e.preventDefault();
      if (value.trim() || attachments.length > 0) submitFollowUpDraft();
      return;
    }
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      if (value.trim() || attachments.length > 0) {
        submitPrimaryDraft();
      }
    }
  };

  const atMenuOpenBelow =
    typeof window !== "undefined" &&
    resolvedRef.current !== null &&
    resolvedRef.current.getBoundingClientRect().top < window.innerHeight * 0.48;

  return (
    <div className="workspace-composer relative z-20 shrink-0 px-3 sm:px-6 pb-3.5 sm:pb-4 pt-2 bg-gradient-to-t from-canvas via-canvas/95 to-transparent">
      <div className="mx-auto w-full max-w-thread relative">
        {menuShown && trigger && (
          <AtMentionMenu id={menuId} title={t(trigger.marker === "/" ? "composer.slashHeader" : "composer.mentionHeader")}
            emptyLabel={trigger.marker === "/" ? t("composer.slashEmpty") : undefined}
            items={mentionItems} activeIndex={mentionIndex} onHoverIndex={setMentionIndex} onSelect={applyMentionItem}
            status={workspaceStatus ?? mcpStatus} openBelow={atMenuOpenBelow} />
        )}

        {parsedBash && (
          <div
            data-testid="composer-user-bash-badge"
            className="mb-1.5 inline-flex items-center gap-1.5 rounded-md border border-hairline bg-surface px-2.5 py-1 text-[11px] font-mono text-ink-secondary"
          >
            <span className={cn("h-1.5 w-1.5 rounded-full", parsedBash.excludeFromContext ? "bg-ink-muted" : "bg-accent-warm")} />
            <span>{t(parsedBash.excludeFromContext ? "composer.piBashExcluded" : "composer.piBashInContext")}</span>
          </div>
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

        {queueSlot}

        <div
          onDragOver={(e) => { e.preventDefault(); if (!isDragOver) setIsDragOver(true); }}
          onDragLeave={(e) => { if (!(e.relatedTarget instanceof Node) || !e.currentTarget.contains(e.relatedTarget)) setIsDragOver(false); }}
          onDrop={(e) => { e.preventDefault(); setIsDragOver(false); void handleFiles(Array.from(e.dataTransfer.files ?? [])); }}
          className={cn(
            "workspace-composer-card relative rounded-composer bg-surface border shadow-composer dark:shadow-[0_14px_34px_-14px_rgba(0,0,0,0.62),inset_0_1px_0_rgba(243,236,216,0.06)] transition-colors duration-fast",
            isDragOver
              ? "border-accent-warm ring-2 ring-accent-warm/25"
              : "border-hairline focus-within:border-[#c8c3ba]",
          )}
        >
          {isDragOver && (
            <div className="pointer-events-none absolute inset-0 z-20 rounded-composer bg-surface/92 backdrop-blur-[2px] flex items-center justify-center gap-2 text-[13px] font-medium text-accent-warm">
              <Upload className="h-4 w-4" strokeWidth={1.5} /><span>{t("composer.dropFiles")}</span>
            </div>
          )}

          {attachments.length > 0 && (
            <div className="flex flex-wrap gap-2 px-4 pt-3.5">
              {attachments.map((att) => (
                <div key={att.id} className="group relative flex items-center gap-2 rounded-xl bg-elevated border border-hairline p-1.5 pr-7 animate-surface-enter">
                  {att.kind === "image" ? (
                    <img src={att.dataUrlOrPath} alt={att.name} className="h-9 w-9 rounded-lg object-cover" />
                  ) : (
                    <div className="h-9 w-9 rounded-lg bg-surface border border-hairline flex items-center justify-center text-accent-cool">
                      <FileCode2 className="h-4 w-4" />
                    </div>
                  )}
                  <div className="max-w-[140px]">
                    <div className="text-[11.5px] font-medium text-ink-primary truncate">{att.name}</div>
                    <div className="font-mono text-[10px] tabular-nums text-ink-muted">{(att.sizeBytes / 1024).toFixed(1)} KB</div>
                  </div>
                  <button type="button" onClick={() => onRemoveAttachment(att.id)} aria-label={t("composer.removeAttachmentAria")}
                    className="absolute right-1.5 top-1.5 p-0.5 rounded-full bg-surface text-ink-muted hover:text-ink-primary transition-colors">
                    <X className="h-3 w-3" />
                  </button>
                </div>
              ))}
            </div>
          )}

          {/* Auto-growing Textarea */}
          <textarea
            ref={resolvedRef}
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
            onBlur={() => setTrigger(null)}
            onKeyUp={(e) => {
              if (["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key)) {
                updateMentionFromText(value, e.currentTarget.selectionStart);
              }
            }}
            onPaste={handlePaste}
            onKeyDown={handleKeyDown}
            placeholder={groupBots.length > 0 ? t("group.composerPlaceholder") : t("chat.placeholder")}
            className="w-full max-h-48 min-h-[3.25rem] overflow-y-auto bg-transparent px-4 pt-3.5 pb-1.5 text-sm leading-relaxed text-ink-primary placeholder:text-ink-muted focus:outline-none resize-none"
          />

          {/* Active Preset & Inline Notice Strip (kept separate so bottom row stays single-line) */}
          {(activePreset || inlineNotice || readingMention) && (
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
              {readingMention && <span role="status" className="text-xs text-ink-muted">{t("composer.mentionReading")} <button type="button" onClick={() => { mentionRequest.current += 1; setReadingMention(false); }}>{t("common.cancel")}</button></span>}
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
                onChange={(e) => { void handleFiles(Array.from(e.target.files ?? [])); e.target.value = ""; }}
                className="hidden"
              />
              <ComposerActions conversationId={conversationId} workspaceFolder={workspaceFolder ?? null}
                attachmentCount={attachments.length} dismissSignal={dismissPopovers}
                onChooseLocal={() => fileInputRef.current?.click()} onAttachWorkspace={attachItems} />

              <Tooltip label={t("composer.mentionTooltip")} side="top" align="start">
                <Button type="button" variant="ghost" size="icon"
                  onClick={() => {
                    const next = value && !/\s$/.test(value) ? `${value} @` : `${value}@`;
                    onChange(next);
                    updateMentionFromText(next, next.length);
                    requestAnimationFrame(() => {
                      const el = resolvedRef.current;
                      if (!el) return;
                      el.focus();
                      el.setSelectionRange(next.length, next.length);
                    });
                  }}
                  className="h-7 w-7 rounded-full text-ink-secondary hover:text-ink-primary"
                  aria-label={t("composer.mentionAria")}
                >
                  <AtSign className="h-3.5 w-3.5" strokeWidth={1.7} />
                </Button>
              </Tooltip>

              <span aria-hidden="true" className="mx-1 h-3.5 w-px bg-hairline shrink-0" />

              <span className="[&_[data-permission-mode='yolo']]:bg-stone-100 [&_[data-permission-mode='yolo']]:text-stone-700 [&_[data-permission-mode='yolo']]:dark:bg-stone-800 [&_[data-permission-mode='yolo']]:dark:text-stone-200">
                <PermissionModePill mode={permissionMode} onChange={onChangePermissionMode} dismissSignal={dismissPopovers} />
              </span>
              {model?.kind === "image" ? (
                <span data-testid="composer-image-mode-badge" className="inline-flex h-7 items-center rounded-lg bg-[var(--accent-cool-soft)] px-2 text-xs font-medium text-accent-cool">
                  {t("composer.imageModeBadge")}
                </span>
              ) : (
                <ReasoningEffortPill
                  model={model}
                  effort={reasoningEffort}
                  onChange={onChangeReasoningEffort}
                  dismissSignal={dismissPopovers}
                />
              )}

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
