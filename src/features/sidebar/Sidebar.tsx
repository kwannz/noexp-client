import { useEffect, useMemo, useRef, useState } from "react";
import {
  BookOpen,
  Brain,
  Check,
  Code2,
  Download,
  GitBranch,
  Globe,
  Languages,
  Layers,
  MessageSquare,
  Pencil,
  Plug,
  Plus,
  RotateCcw,
  Search,
  ShieldCheck,
  Sparkles,
  Tag,
  Terminal,
  Trash2,
  X,
} from "lucide-react";
import type { Conversation, ScenarioPreset } from "@/core/bindings";
import {
  formatRelativeTimeLocalized,
  translatePreset,
  useI18n,
} from "@/core/i18n";
import { normalizeEntityTag } from "@/core/skillHelpers";
import { ipc } from "@/core/transport";
import { BrandMark } from "@/ui/BrandMark";
import { isImeComposing } from "@/ui/ime";
import { formatShortcut } from "@/ui/platform";
import { cn } from "@/ui/utils";
import { createRenameGuard } from "@/features/sidebar/renameGuard";
import { useSidebarStore } from "@/features/sidebar/store";

interface SidebarProps {
  open: boolean;
  isOverlay: boolean;
  onCloseOverlay: () => void;
  conversations: Conversation[];
  activeConversationId: string | null;
  runningConversationIds?: ReadonlySet<string>;
  approvalConversationIds?: ReadonlySet<string>;
  searchQuery: string;
  onSearchChange: (q: string) => void;
  onSelectConversation: (id: string) => void;
  onNewChat: (presetId?: string | null) => void;
  onRenameConversation: (id: string, title: string) => void;
  onExportConversation: (id: string) => void;
  onDeleteConversation: (id: string) => void;
  onUpdateConversationTags?: (id: string, tags: string[]) => Promise<void> | void;
  onOpenSkillsDrawer?: () => void;
  onOpenMemoryDrawer?: () => void;
  onOpenPluginsDrawer?: () => void;
  onOpenSshDrawer?: () => void;
  presets: ScenarioPreset[];
  activePresetId: string | null;
  onSelectPreset: (preset: ScenarioPreset) => void;
  onClearPreset: () => void;
}

function renderPresetIcon(icon: string) {
  switch (icon) {
    case "code":
      return <Code2 className="h-3.5 w-3.5 text-ink-muted" strokeWidth={1.5} />;
    case "shield":
      return <ShieldCheck className="h-3.5 w-3.5 text-ink-muted" strokeWidth={1.5} />;
    case "languages":
      return <Languages className="h-3.5 w-3.5 text-ink-muted" strokeWidth={1.5} />;
    case "layers":
      return <Layers className="h-3.5 w-3.5 text-ink-muted" strokeWidth={1.5} />;
    case "globe":
      return <Globe className="h-3.5 w-3.5 text-ink-muted" strokeWidth={1.5} />;
    default:
      return <Sparkles className="h-3.5 w-3.5 text-ink-muted" strokeWidth={1.5} />;
  }
}

function workspaceBasename(rawPath: string | null | undefined): string | null {
  if (!rawPath) return null;
  const trimmed = rawPath.replace(/[\\/]+$/, "");
  if (!trimmed) return null;
  const parts = trimmed.split(/[\\/]/);
  return parts[parts.length - 1] || null;
}

export function Sidebar({
  open,
  isOverlay,
  onCloseOverlay,
  conversations,
  activeConversationId,
  runningConversationIds,
  approvalConversationIds,
  searchQuery,
  onSearchChange,
  onSelectConversation,
  onNewChat,
  onRenameConversation,
  onExportConversation,
  onDeleteConversation,
  onUpdateConversationTags,
  onOpenSkillsDrawer,
  onOpenMemoryDrawer,
  onOpenPluginsDrawer,
  onOpenSshDrawer,
  presets,
  activePresetId,
  onSelectPreset,
  onClearPreset,
}: SidebarProps) {
  const { t } = useI18n();
  const tp = t;
  const pendingDelete = useSidebarStore((s) => s.pendingDelete);
  const rememberTitle = useSidebarStore((s) => s.rememberTitle);
  const undoDelete = useSidebarStore((s) => s.undoDelete);
  const commitPendingDelete = useSidebarStore((s) => s.commitPendingDelete);
  const [activeTagFilter, setActiveTagFilter] = useState<string | null>(null);
  const [editingTagsId, setEditingTagsId] = useState<string | null>(null);
  const [tagInput, setTagInput] = useState("");
  const [tagOverrides, setTagOverrides] = useState<Record<string, string[]>>(
    {},
  );
  const getTagsForConv = (conv: Conversation): string[] =>
    tagOverrides[conv.id] ?? conv.tags ?? [];

  const allConversationTags = useMemo(() => {
    const set = new Set<string>();
    for (const c of conversations) {
      for (const tag of tagOverrides[c.id] ?? c.tags ?? []) {
        const norm = normalizeEntityTag(tag);
        if (norm) set.add(norm);
      }
    }
    return Array.from(set).sort();
  }, [conversations, tagOverrides]);

  const visibleConversations = useMemo(() => {
    let list = pendingDelete
      ? conversations.filter((c) => c.id !== pendingDelete.id)
      : conversations;
    if (activeTagFilter) {
      list = list.filter((c) =>
        (tagOverrides[c.id] ?? c.tags ?? []).includes(activeTagFilter),
      );
    }
    return list;
  }, [conversations, pendingDelete, activeTagFilter, tagOverrides]);

  const persistConvTags = async (convId: string, nextTags: string[]) => {
    setTagOverrides((prev) => ({ ...prev, [convId]: nextTags }));
    if (onUpdateConversationTags) {
      await onUpdateConversationTags(convId, nextTags);
    } else {
      try {
        await ipc.updateConversationTags(convId, nextTags);
      } catch (err) {
        console.warn("[sidebar] failed to update conversation tags:", err);
      }
    }
  };

  const handleAddConvTag = (conv: Conversation) => {
    const norm = normalizeEntityTag(tagInput);
    if (!norm) return;
    const current = getTagsForConv(conv);
    if (!current.includes(norm)) {
      void persistConvTags(conv.id, [...current, norm]);
    }
    setTagInput("");
  };

  const handleRemoveConvTag = (conv: Conversation, tag: string) => {
    const next = getTagsForConv(conv).filter((x) => x !== tag);
    void persistConvTags(conv.id, next);
  };
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editTitle, setEditTitle] = useState("");
  const renameGuardRef = useRef(createRenameGuard());
  const sidebarContainerRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    const el = sidebarContainerRef.current as (HTMLElement & { inert?: boolean }) | null;
    if (el) {
      el.inert = !open;
    }
  }, [open, isOverlay]);

  useEffect(() => {
    if (!confirmDeleteId) return;
    const timer = window.setTimeout(() => setConfirmDeleteId(null), 3200);
    return () => window.clearTimeout(timer);
  }, [confirmDeleteId]);

  const startRename = (id: string, currentTitle: string) => {
    renameGuardRef.current.begin();
    setEditingId(id);
    setEditTitle(currentTitle);
  };

  const cancelRename = () => {
    renameGuardRef.current.cancel();
    setEditingId(null);
  };

  const commitRename = (id: string) => {
    renameGuardRef.current.commitIfActive(id, editTitle, onRenameConversation);
    setEditingId(null);
  };

  const innerContent = (
    <div className="w-[264px] max-sm:w-full h-full flex flex-col bg-sidebar border-r border-hairline select-none">
      {/* Top Action: Brand (on overlay) + New Chat + Local Search */}
      <div className="p-3 space-y-2 border-b border-hairline">
        {isOverlay && (
          <div className="flex items-center justify-between px-0.5 pb-0.5">
            <BrandMark size={17} showWordmark />
            <button
              type="button"
              onClick={onCloseOverlay}
              aria-label={t("sidebar.closeAria")}
              className="h-7 w-7 flex items-center justify-center rounded-[6px] text-ink-secondary hover:text-ink-primary hover:bg-subtle transition-colors"
            >
              <X className="h-4 w-4" strokeWidth={1.5} />
            </button>
          </div>
        )}

        <button
          type="button"
          onClick={() => {
            onNewChat(null);
            if (isOverlay) onCloseOverlay();
          }}
          className="w-full flex items-center justify-between h-8 px-2.5 rounded-[6px] bg-surface hover:bg-elevated hover:border-strong border border-hairline text-[12.5px] font-medium text-ink-primary transition-all duration-[150ms] ease-spring active:scale-[0.98] group"
        >
          <span className="flex items-center gap-1.5">
            <Plus
              className="h-3.5 w-3.5 text-ink-muted group-hover:text-accent-warm transition-colors"
              strokeWidth={1.6}
            />
            {t("sidebar.newChat")}
          </span>
          <span className="font-mono text-[10px] text-ink-muted bg-canvas border border-hairline px-1.5 py-0.5 rounded-[4px]">
            {formatShortcut("⌘⇧O", "Ctrl+Shift+O")}
          </span>
        </button>

        {/* Local History Search */}
        <div className="relative">
          <Search
            className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-ink-muted"
            strokeWidth={1.5}
          />
          <input
            value={searchQuery}
            onChange={(e) => onSearchChange(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && searchQuery) {
                e.stopPropagation();
                onSearchChange("");
              }
            }}
            placeholder={t("sidebar.searchPlaceholder")}
            className="w-full h-8 pl-8 pr-7 rounded-[6px] bg-surface border border-hairline text-[12.5px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-strong transition-colors"
          />
          {searchQuery && (
            <button
              type="button"
              onClick={() => onSearchChange("")}
              aria-label={t("sidebar.clearSearchAria")}
              className="absolute right-2 top-1/2 -translate-y-1/2 p-0.5 rounded text-ink-muted hover:text-ink-primary transition-colors"
            >
              <X className="h-3.5 w-3.5" strokeWidth={1.5} />
            </button>
          )}
        </div>

        {/* Conversation Multi-Tag Filter Bar */}
        {allConversationTags.length > 0 && (
          <div className="flex flex-wrap items-center gap-1 pt-0.5">
            <button
              type="button"
              onClick={() => setActiveTagFilter(null)}
              className={cn(
                "rounded-[4px] border px-1.5 py-0.5 text-[10px] font-medium transition-colors",
                activeTagFilter === null
                  ? "border-accent-warm/50 bg-[var(--accent-warm-soft)] text-accent-warm"
                  : "border-hairline bg-surface text-ink-muted hover:text-ink-primary",
              )}
            >
              {tp("sidebarTags.allTags")}
            </button>
            {allConversationTags.map((tag) => (
              <button
                key={tag}
                type="button"
                onClick={() =>
                  setActiveTagFilter(activeTagFilter === tag ? null : tag)
                }
                className={cn(
                  "rounded-[4px] border px-1.5 py-0.5 font-mono text-[10px] transition-colors",
                  activeTagFilter === tag
                    ? "border-accent-cool/50 bg-[var(--accent-cool-soft)] text-accent-cool"
                    : "border-hairline bg-surface text-ink-muted hover:text-ink-primary",
                )}
              >
                #{tag}
              </button>
            ))}
          </div>
        )}
      </div>

      {/* Conversation / Worktree History List */}
      <div className="flex-1 overflow-y-auto px-2 py-2.5 space-y-0.5">
        <div className="px-2 pb-1.5 flex items-center justify-between">
          <span className="text-[10.5px] font-medium uppercase tracking-wider text-ink-muted">
            {t("sidebar.threads")}
          </span>
          <span className="font-mono text-[10.5px] tabular-nums text-ink-muted">
            {visibleConversations.length}
          </span>
        </div>

        {visibleConversations.length === 0 ? (
          <div className="px-3 py-8 text-center text-[12px] text-ink-muted">
            {activeTagFilter
              ? tp("sidebarTags.noTaggedThreads", { tag: activeTagFilter })
              : searchQuery.trim()
                ? t("sidebar.noMatchingThreads")
                : t("sidebar.noThreadsYet")}
          </div>
        ) : (
          visibleConversations.map((conv) => {
            const isActive = conv.id === activeConversationId;
            const isRunning = runningConversationIds?.has(conv.id) ?? false;
            const hasApproval = approvalConversationIds?.has(conv.id) ?? false;
            const isConfirming = confirmDeleteId === conv.id;
            const isEditing = editingId === conv.id;
            const convTags = getTagsForConv(conv);
            const isEditingTags = editingTagsId === conv.id;
            const wsLabel = workspaceBasename(
              conv.worktreePath ?? conv.workspaceRoot,
            );
            return (
              <div
                key={conv.id}
                onClick={() => {
                  if (isEditing) return;
                  setConfirmDeleteId(null);
                  onSelectConversation(conv.id);
                  if (isOverlay) onCloseOverlay();
                }}
                className={cn(
                  "group relative flex items-center justify-between gap-1.5 px-2.5 py-2 rounded-[6px] cursor-pointer transition-all duration-[140ms] ease-spring active:scale-[0.99] border",
                  isActive
                    ? "bg-elevated border-hairline border-l-2 border-l-accent-warm text-ink-primary"
                    : "bg-transparent border-transparent text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                )}
              >
                <div className="min-w-0 flex-1">
                  {isEditing ? (
                    <input
                      autoFocus
                      value={editTitle}
                      onClick={(e) => e.stopPropagation()}
                      onChange={(e) => setEditTitle(e.target.value)}
                      onBlur={() => commitRename(conv.id)}
                      onKeyDown={(e) => {
                        e.stopPropagation();
                        if (isImeComposing(e)) return;
                        if (e.key === "Enter") {
                          e.preventDefault();
                          commitRename(conv.id);
                        } else if (e.key === "Escape") {
                          e.preventDefault();
                          cancelRename();
                        }
                      }}
                      className="w-full h-6 px-1.5 rounded-[4px] bg-surface border border-accent-warm/60 text-[12.5px] text-ink-primary focus:outline-none"
                    />
                  ) : (
                    <div className="flex items-center gap-1.5">
                      {wsLabel ? (
                        <GitBranch
                          className={cn(
                            "h-3.5 w-3.5 shrink-0",
                            isActive ? "text-accent-warm" : "text-ink-muted",
                          )}
                          strokeWidth={1.5}
                        />
                      ) : (
                        <MessageSquare
                          className={cn(
                            "h-3.5 w-3.5 shrink-0",
                            isActive ? "text-accent-warm" : "text-ink-muted",
                          )}
                          strokeWidth={1.5}
                        />
                      )}
                      <span
                        onDoubleClick={(e) => {
                          e.stopPropagation();
                          startRename(conv.id, conv.title);
                        }}
                        className="text-[12.5px] font-medium truncate"
                      >
                        {conv.title}
                      </span>
                    </div>
                  )}
                  {(hasApproval || isRunning || wsLabel) && (
                    <div className="flex items-center gap-1.5 mt-0.5 pl-5 text-[10.5px] text-ink-secondary">
                      {hasApproval ? (
                        <>
                          <span className="h-1.5 w-1.5 rounded-full bg-accent-rose animate-pulse shrink-0" />
                          <span className="text-accent-rose font-medium shrink-0">
                            {t("sidebar.statusApproval")}
                          </span>
                          {wsLabel && <span className="text-ink-muted">·</span>}
                        </>
                      ) : isRunning ? (
                        <>
                          <span className="h-1.5 w-1.5 rounded-full bg-accent-warm animate-breath-glow shrink-0" />
                          <span className="text-accent-warm font-medium shrink-0">
                            {t("sidebar.statusRunning")}
                          </span>
                          {wsLabel && <span className="text-ink-muted">·</span>}
                        </>
                      ) : null}
                      {wsLabel && (
                        <span
                          className="font-mono truncate"
                          title={conv.worktreePath ?? conv.workspaceRoot ?? undefined}
                        >
                          {wsLabel}
                        </span>
                      )}
                    </div>
                  )}
                  <div className="flex items-center gap-1.5 mt-0.5 pl-5 text-[10.5px] text-ink-muted">
                    <span className="font-mono truncate max-w-[116px]">
                      {conv.activeModel}
                    </span>
                    <span>·</span>
                    <span className="tabular-nums shrink-0">
                      {formatRelativeTimeLocalized(conv.updatedAt, t)}
                    </span>
                  </div>
                  {(convTags.length > 0 || isEditingTags) && (
                    <div
                      className="mt-1 pl-5 flex flex-wrap items-center gap-1"
                      onClick={(e) => e.stopPropagation()}
                    >
                      {convTags.map((tag) => (
                        <span
                          key={tag}
                          className="inline-flex items-center gap-0.5 rounded-[4px] bg-surface border border-hairline px-1 py-0.2 font-mono text-[9.5px] text-ink-secondary"
                        >
                          <span>#{tag}</span>
                          {isEditingTags && (
                            <button
                              type="button"
                              onClick={() => handleRemoveConvTag(conv, tag)}
                              className="hover:text-accent-rose"
                            >
                              <X className="h-2.5 w-2.5" strokeWidth={1.5} />
                            </button>
                          )}
                        </span>
                      ))}
                      {isEditingTags && (
                        <input
                          autoFocus
                          value={tagInput}
                          onChange={(e) => setTagInput(e.target.value)}
                          onKeyDown={(e) => {
                            e.stopPropagation();
                            if (isImeComposing(e)) return;
                            if (e.key === "Enter") {
                              e.preventDefault();
                              handleAddConvTag(conv);
                            } else if (e.key === "Escape") {
                              e.preventDefault();
                              setEditingTagsId(null);
                              setTagInput("");
                            }
                          }}
                          placeholder={tp("sidebarTags.addPlaceholder")}
                          className="h-5 w-24 rounded-[4px] border border-accent-cool/50 bg-surface px-1.5 text-[10px] text-ink-primary focus:outline-none"
                        />
                      )}
                    </div>
                  )}
                </div>

                {/* Inline Rename / Export / Two-Click Delete */}
                {!isEditing &&
                  (isConfirming ? (
                    <div
                      className="flex items-center gap-0.5 shrink-0 animate-icon-morph"
                      onClick={(e) => e.stopPropagation()}
                    >
                      <button
                        type="button"
                        onClick={() => {
                          setConfirmDeleteId(null);
                          rememberTitle(conv.id, conv.title);
                          onDeleteConversation(conv.id);
                        }}
                        title={t("sidebar.confirmDelete")}
                        className="p-1 rounded-[4px] bg-[var(--accent-rose-soft)] text-accent-rose hover:opacity-90 transition-colors"
                        aria-label={t("sidebar.confirmDeleteAria")}
                      >
                        <Check className="h-3.5 w-3.5" strokeWidth={1.5} />
                      </button>
                      <button
                        type="button"
                        onClick={() => setConfirmDeleteId(null)}
                        title={t("sidebar.cancelDelete")}
                        className="p-1 rounded-[4px] text-ink-muted hover:text-ink-primary hover:bg-subtle transition-colors"
                        aria-label={t("sidebar.cancelDelete")}
                      >
                        <X className="h-3.5 w-3.5" strokeWidth={1.5} />
                      </button>
                    </div>
                  ) : (
                    <div
                      className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 [@media(hover:none)]:opacity-100 transition-opacity shrink-0"
                      onClick={(e) => e.stopPropagation()}
                    >
                      <button
                        type="button"
                        onClick={() => {
                          setEditingTagsId(isEditingTags ? null : conv.id);
                          setTagInput("");
                        }}
                        title={tp("sidebarTags.manageAria")}
                        className="p-1 rounded-[4px] hover:bg-subtle text-ink-muted hover:text-ink-primary transition-colors"
                        aria-label={tp("sidebarTags.manageAria")}
                      >
                        <Tag className="h-3 w-3" strokeWidth={1.5} />
                      </button>
                      <button
                        type="button"
                        onClick={() => startRename(conv.id, conv.title)}
                        title={t("sidebar.renameThread")}
                        className="p-1 rounded-[4px] hover:bg-subtle text-ink-muted hover:text-ink-primary transition-colors"
                        aria-label={t("sidebar.renameAria")}
                      >
                        <Pencil className="h-3 w-3" strokeWidth={1.5} />
                      </button>
                      <button
                        type="button"
                        onClick={() => onExportConversation(conv.id)}
                        title={t("sidebar.exportMarkdown")}
                        className="p-1 rounded-[4px] hover:bg-subtle text-ink-muted hover:text-ink-primary transition-colors"
                        aria-label={t("sidebar.exportAria")}
                      >
                        <Download className="h-3 w-3" strokeWidth={1.5} />
                      </button>
                      <button
                        type="button"
                        onClick={() => setConfirmDeleteId(conv.id)}
                        title={t("sidebar.deleteConversation")}
                        className="p-1 rounded-[4px] hover:bg-[var(--accent-rose-soft)] text-ink-muted hover:text-accent-rose transition-colors"
                        aria-label={t("sidebar.deleteConversation")}
                      >
                        <Trash2 className="h-3 w-3" strokeWidth={1.5} />
                      </button>
                    </div>
                  ))}
              </div>
            );
          })
        )}
      </div>

      {/* Undoable Pending Conversation Delete Banner (D-05) */}
      {pendingDelete && (
        <div
          role="status"
          aria-live="polite"
          className="mx-2 mb-2 px-2.5 py-2 rounded-[6px] bg-surface border border-accent-warm/40 flex items-center justify-between gap-2 text-[11.5px] shadow-sm animate-surface-enter"
        >
          <span className="text-ink-primary truncate min-w-0">
            {t("sidebar.deletedUndo", { title: pendingDelete.title })}
          </span>
          <div className="flex items-center gap-1 shrink-0">
            <button
              type="button"
              onClick={() => void undoDelete()}
              className="inline-flex items-center gap-1 h-6 px-2 rounded-[5px] bg-[var(--accent-warm-soft)] text-accent-warm font-medium hover:opacity-90 transition-opacity"
            >
              <RotateCcw className="h-3 w-3" strokeWidth={1.5} />
              <span>{t("sidebar.undo")}</span>
            </button>
            <button
              type="button"
              onClick={() => void commitPendingDelete()}
              aria-label={t("common.close")}
              className="p-1 rounded text-ink-muted hover:text-ink-primary hover:bg-subtle transition-colors"
            >
              <X className="h-3 w-3" strokeWidth={1.5} />
            </button>
          </div>
        </div>
      )}

      {/* Bottom Skills Presets + 2x2 Monochrome Utility Footer */}
      <div className="p-3 border-t border-hairline bg-sidebar space-y-2.5">
        {presets.length > 0 && (
          <div>
            <div className="flex items-center justify-between mb-1.5 px-0.5">
              <button
                type="button"
                onClick={() => onOpenSkillsDrawer?.()}
                className="text-[10.5px] font-medium uppercase tracking-wider text-ink-muted hover:text-ink-primary transition-colors"
              >
                {t("sidebar.skillsPresets")}
              </button>
              {activePresetId && (
                <button
                  type="button"
                  onClick={onClearPreset}
                  className="text-[10.5px] text-ink-secondary hover:text-accent-warm transition-colors"
                >
                  {t("common.clear")}
                </button>
              )}
            </div>

            <div className="grid grid-cols-2 gap-1.5">
              {presets.slice(0, 4).map((preset) => {
                const mounted = activePresetId === preset.id;
                const localized = translatePreset(preset, t);
                return (
                  <button
                    key={preset.id}
                    type="button"
                    aria-pressed={mounted}
                    onClick={() => {
                      if (mounted) onClearPreset();
                      else onSelectPreset(preset);
                      if (isOverlay) onCloseOverlay();
                    }}
                    className={cn(
                      "flex flex-col items-start text-left p-2 rounded-[6px] border transition-all duration-[150ms] ease-spring active:scale-[0.97]",
                      mounted
                        ? "bg-surface border-accent-warm/50 shadow-sm"
                        : "bg-surface/65 border-hairline hover:bg-surface hover:border-strong",
                    )}
                  >
                    <div className="flex items-center justify-between w-full mb-1">
                      {renderPresetIcon(preset.icon)}
                      {mounted && (
                        <span className="h-1.5 w-1.5 rounded-full bg-accent-warm" />
                      )}
                    </div>
                    <span className="text-[11.5px] font-medium text-ink-primary leading-tight line-clamp-1">
                      {localized.title}
                    </span>
                    <span className="text-[10px] text-ink-muted leading-snug mt-0.5 line-clamp-1">
                      {localized.subtitle}
                    </span>
                  </button>
                );
              })}
            </div>
          </div>
        )}

        {/* Quick 2x2 Utility Footer (Skills, Memory, Plugins, SSH) */}
        {(onOpenSkillsDrawer ||
          onOpenMemoryDrawer ||
          onOpenPluginsDrawer ||
          onOpenSshDrawer) && (
          <div className="pt-2 border-t border-hairline grid grid-cols-2 gap-1.5">
            {onOpenSkillsDrawer && (
              <button
                type="button"
                onClick={() => {
                  onOpenSkillsDrawer();
                  if (isOverlay) onCloseOverlay();
                }}
                className="flex items-center gap-1.5 h-7 px-2 rounded-[6px] text-[11.5px] font-medium text-ink-secondary hover:text-ink-primary hover:bg-surface border border-transparent hover:border-hairline transition-colors"
              >
                <BookOpen className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />
                <span className="truncate">{t("sidebar.quickSkills")}</span>
              </button>
            )}
            {onOpenMemoryDrawer && (
              <button
                type="button"
                onClick={() => {
                  onOpenMemoryDrawer();
                  if (isOverlay) onCloseOverlay();
                }}
                className="flex items-center gap-1.5 h-7 px-2 rounded-[6px] text-[11.5px] font-medium text-ink-secondary hover:text-ink-primary hover:bg-surface border border-transparent hover:border-hairline transition-colors"
              >
                <Brain className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />
                <span className="truncate">{t("sidebar.quickMemory")}</span>
              </button>
            )}
            {onOpenPluginsDrawer && (
              <button
                type="button"
                onClick={() => {
                  onOpenPluginsDrawer();
                  if (isOverlay) onCloseOverlay();
                }}
                className="flex items-center gap-1.5 h-7 px-2 rounded-[6px] text-[11.5px] font-medium text-ink-secondary hover:text-ink-primary hover:bg-surface border border-transparent hover:border-hairline transition-colors"
              >
                <Plug className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />
                <span className="truncate">{t("sidebar.quickPlugins")}</span>
              </button>
            )}
            {onOpenSshDrawer && (
              <button
                type="button"
                onClick={() => {
                  onOpenSshDrawer();
                  if (isOverlay) onCloseOverlay();
                }}
                className="flex items-center gap-1.5 h-7 px-2 rounded-[6px] text-[11.5px] font-medium text-ink-secondary hover:text-ink-primary hover:bg-surface border border-transparent hover:border-hairline transition-colors"
              >
                <Terminal className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />
                <span className="truncate">{t("sidebar.quickSsh")}</span>
              </button>
            )}
          </div>
        )}
      </div>
    </div>
  );

  if (isOverlay) {
    return (
      <div
        ref={(node) => {
          sidebarContainerRef.current = node;
        }}
        className={cn(
          "fixed inset-x-0 top-[52px] bottom-0 z-40 flex transition-opacity duration-[200ms] ease-apple-out",
          open
            ? "opacity-100 pointer-events-auto"
            : "opacity-0 pointer-events-none",
        )}
        aria-hidden={!open}
        {...(!open ? { inert: "" } : {})}
      >
        <div
          className="absolute inset-0 bg-[var(--bg-backdrop)] backdrop-blur-[2px]"
          onMouseDown={onCloseOverlay}
        />
        <aside
          className={cn(
            "relative z-10 h-full w-[264px] max-sm:w-full shadow-popover transition-transform duration-[240ms] ease-spring",
            open ? "translate-x-0" : "-translate-x-full",
          )}
        >
          {innerContent}
        </aside>
      </div>
    );
  }

  return (
    <aside
      ref={sidebarContainerRef}
      aria-hidden={!open}
      {...(!open ? { inert: "" } : {})}
      className={cn(
        "shrink-0 h-full overflow-hidden transition-[width,opacity] duration-[240ms] ease-spring",
        open ? "w-[264px] opacity-100" : "w-0 opacity-0 pointer-events-none",
      )}
    >
      <div
        className={cn(
          "w-[264px] h-full transition-transform duration-[240ms] ease-spring",
          open ? "translate-x-0" : "-translate-x-3",
        )}
      >
        {innerContent}
      </div>
    </aside>
  );
}
