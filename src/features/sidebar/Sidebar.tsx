/**
 * 职责：会话历史与导航侧边栏（按工作区分组、多标签筛选/编辑、行内安全重命名、Markdown 导出、两步确认删除与撤销窗口）。
 * 边界与依赖：归属 `src/features/sidebar/`，依赖 `./store`、`./renameGuard`、`@/core/skillHelpers` 与 `@/ui/*`。
 * 核心不变量/约束：折叠态设置 `inert` 阻断焦点；`Escape` 取消重命名时通过 `renameGuard` 阻止失焦误提交；零 `as` 断言。
 */
import { useCallback, useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import {
  Check, ChevronDown, Download, FolderOpen, GitBranch, MessageSquare,
  PanelLeft, PanelLeftClose, PanelRight, PanelRightClose, Pencil, Plus, RotateCcw, Search, Tag, Trash2, Users, X,
} from "lucide-react";
import type { Conversation } from "@/core/bindings";
import { formatRelativeTimeLocalized, useI18n } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { normalizeEntityTag } from "@/core/skillHelpers";
import { ipc } from "@/core/transport";
import { BrandMark } from "@/ui/BrandMark";
import { isImeComposing } from "@/ui/ime";
import { PRESS_TRANSITION } from "@/ui/motion";
import { formatShortcut } from "@/ui/platform";
import { Button, useDismissPopover } from "@/ui/primitives";
import { sidebarRowClass } from "@/ui/sidebarRow";
import { cn } from "@/ui/utils";
import { createRenameGuard } from "@/features/sidebar/renameGuard";
import { useSidebarStore } from "@/features/sidebar/store";

interface SidebarProps {
  open: boolean;
  side?: "left" | "right";
  isOverlay: boolean;
  onCloseOverlay: () => void;
  onCollapse?: () => void;
  onFlipSide?: () => void;
  nav?: ReactNode;
  footer?: ReactNode;
  conversations: Conversation[];
  activeConversationId: string | null;
  runningConversationIds?: ReadonlySet<string>;
  approvalConversationIds?: ReadonlySet<string>;
  searchQuery: string;
  onOpenSearch: () => void;
  onSelectConversation: (id: string) => void;
  onNewChat: () => void;
  onCreateGroupRoom?: () => void;
  onNewChatInWorkspace: (workspaceRoot: string) => void;
  onRenameConversation: (id: string, title: string) => void;
  onExportConversation: (id: string) => void;
  onDeleteConversation: (id: string) => void;
  onUpdateConversationTags?: (id: string, tags: string[]) => Promise<void> | void;
}

function workspaceBasename(rawPath: string | null | undefined): string | null {
  if (!rawPath) return null;
  const trimmed = rawPath.replace(/[\\/]+$/, "");
  if (!trimmed) return null;
  const parts = trimmed.split(/[\\/]/);
  return parts[parts.length - 1] || null;
}

const owningWorkspace = (conv: Conversation): string | null => conv.workspaceRoot?.trim() || conv.worktreePath?.trim() || null;

function groupByWorkspace(conversations: Conversation[]): { root: string | null; items: Conversation[] }[] {
  const groups = new Map<string | null, Conversation[]>();
  for (const conv of conversations) {
    const root = owningWorkspace(conv);
    const items = groups.get(root);
    if (items) items.push(conv);
    else groups.set(root, [conv]);
  }
  return Array.from(groups, ([root, items]) => ({ root, items }));
}

export function Sidebar({
  open, side = "left", isOverlay, onCloseOverlay, onCollapse, onFlipSide, nav, footer,
  conversations, activeConversationId, runningConversationIds, approvalConversationIds,
  searchQuery, onOpenSearch, onSelectConversation, onNewChat, onCreateGroupRoom, onNewChatInWorkspace,
  onRenameConversation, onExportConversation, onDeleteConversation, onUpdateConversationTags,
}: SidebarProps) {
  const { t } = useI18n();
  const pendingDelete = useSidebarStore((s) => s.pendingDelete);
  const rememberTitle = useSidebarStore((s) => s.rememberTitle);
  const undoDelete = useSidebarStore((s) => s.undoDelete);
  const commitPendingDelete = useSidebarStore((s) => s.commitPendingDelete);

  const [activeTagFilter, setActiveTagFilter] = useState<string | null>(null);
  const [editingTagsId, setEditingTagsId] = useState<string | null>(null);
  const [tagInput, setTagInput] = useState("");
  const [tagOverrides, setTagOverrides] = useState<Record<string, string[]>>({});
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editTitle, setEditTitle] = useState("");
  const renameGuardRef = useRef(createRenameGuard());
  const tagEditorRef = useRef<HTMLDivElement>(null);
  const sidebarContainerRef = useRef<HTMLElement | null>(null);
  const [roomsCollapsed, setRoomsCollapsed] = useState(false);
  const [threadsCollapsed, setThreadsCollapsed] = useState(false);
  const roomsListId = useId();
  const threadsListId = useId();

  const bindContainerRef = useCallback((node: HTMLElement | null) => {
    sidebarContainerRef.current = node;
    if (node) node.inert = !open;
  }, [open]);

  useEffect(() => {
    if (sidebarContainerRef.current) sidebarContainerRef.current.inert = !open;
  }, [open, isOverlay]);

  useDismissPopover(editingTagsId !== null, () => { setEditingTagsId(null); setTagInput(""); }, tagEditorRef);

  useEffect(() => {
    if (!confirmDeleteId) return;
    const timer = window.setTimeout(() => setConfirmDeleteId(null), 3200);
    return () => window.clearTimeout(timer);
  }, [confirmDeleteId]);

  const getTagsForConv = (conv: Conversation): string[] => tagOverrides[conv.id] ?? conv.tags ?? [];
  const listedConversations = useMemo(
    () => (pendingDelete ? conversations.filter((c) => c.id !== pendingDelete.id) : conversations),
    [conversations, pendingDelete],
  );
  const allConversationTags = useMemo(() => {
    const set = new Set<string>();
    for (const c of listedConversations) {
      for (const tag of tagOverrides[c.id] ?? c.tags ?? []) {
        const norm = normalizeEntityTag(tag);
        if (norm) set.add(norm);
      }
    }
    return Array.from(set).sort();
  }, [listedConversations, tagOverrides]);

  const groupConversations = useMemo(
    () => listedConversations.filter((c) => (c.groupBotCount ?? 0) > 0),
    [listedConversations],
  );
  const directConversations = useMemo(() => {
    const direct = listedConversations.filter((c) => (c.groupBotCount ?? 0) === 0);
    return activeTagFilter ? direct.filter((c) => (tagOverrides[c.id] ?? c.tags ?? []).includes(activeTagFilter)) : direct;
  }, [listedConversations, activeTagFilter, tagOverrides]);
  const workspaceGroups = useMemo(() => groupByWorkspace(directConversations), [directConversations]);
  const showWorkspaceHeaders = workspaceGroups.some((group) => group.root !== null);

  const persistConvTags = async (convId: string, nextTags: string[]) => {
    const hadPrevious = Object.prototype.hasOwnProperty.call(tagOverrides, convId);
    const previousTags = tagOverrides[convId];
    setTagOverrides((prev) => ({ ...prev, [convId]: nextTags }));
    const rollback = () => {
      setTagOverrides((prev) => {
        if (hadPrevious && previousTags !== undefined) return { ...prev, [convId]: previousTags };
        const next = { ...prev };
        delete next[convId];
        return next;
      });
    };
    try {
      if (onUpdateConversationTags) {
        await onUpdateConversationTags(convId, nextTags);
      } else {
        await ipc.updateConversationTags(convId, nextTags);
      }
    } catch (err) {
      rollback();
      logWarn("sidebar", "update_conversation_tags_failed", err);
    }
  };

  const handleAddConvTag = (conv: Conversation) => {
    const norm = normalizeEntityTag(tagInput);
    if (!norm) return;
    const current = getTagsForConv(conv);
    if (!current.includes(norm)) void persistConvTags(conv.id, [...current, norm]);
    setTagInput("");
  };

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

  const CollapseIcon = side === "right" ? PanelRightClose : PanelLeftClose;
  const FlipIcon = side === "right" ? PanelLeft : PanelRight;

  const innerContent = (
    <div className={cn("w-sidebar max-sm:w-[min(20rem,86vw)] h-full flex flex-col bg-sidebar border-hairline select-none", side === "right" ? "border-l" : "border-r")}>
      <div className="h-12 shrink-0 flex items-center justify-between pl-3.5 pr-2">
        <BrandMark size={17} showWordmark />
        <div className="flex items-center gap-0.5">
          <Button type="button" variant="ghost" size="icon" onClick={onOpenSearch} aria-label={t("sidebar.searchAria")} aria-haspopup="dialog"
            aria-keyshortcuts={formatShortcut("Meta+Shift+F", "Control+Shift+F")}
            title={`${t("sidebar.searchAria")} · ${formatShortcut("⌘⇧F", "Ctrl+Shift+F")}`} className="text-ink-sidebar">
            <Search className="h-4 w-4" strokeWidth={1.6} />
          </Button>
          {!isOverlay && onFlipSide && (
            <Button type="button" variant="ghost" size="icon" data-testid="sidebar-flip-side" onClick={onFlipSide}
              aria-label={t("layout.flipSidebar")} title={t("layout.flipSidebar")} className="text-ink-sidebar">
              <FlipIcon className="h-4 w-4" strokeWidth={1.6} />
            </Button>
          )}
          {isOverlay ? (
            <Button type="button" variant="ghost" size="icon" onClick={onCloseOverlay} aria-label={t("sidebar.closeAria")} className="text-ink-sidebar">
              <X className="h-4 w-4" strokeWidth={1.6} />
            </Button>
          ) : onCollapse && (
            <Button type="button" variant="ghost" size="icon" onClick={onCollapse} aria-label={t("nav.hideSidebar")} title={t("nav.hideSidebar")} className="text-ink-sidebar">
              <CollapseIcon className="h-4 w-4" strokeWidth={1.6} />
            </Button>
          )}
        </div>
      </div>

      <div className="flex-1 min-h-0 overflow-y-auto px-2 pb-2">
        <nav aria-label={t("sidebar.navAria")} className="space-y-0.5 pt-1">
          <button type="button" onClick={() => { onNewChat(); if (isOverlay) onCloseOverlay(); }}
            aria-label={t("sidebar.newChat")} aria-keyshortcuts={formatShortcut("Meta+Shift+O", "Control+Shift+O")}
            className={sidebarRowClass(false, "text-ink-sidebar-active")}>
            <span className="grid h-5 w-5 shrink-0 place-items-center rounded-md bg-elevated text-ink-primary">
              <Plus className="h-3.5 w-3.5" strokeWidth={1.8} />
            </span>
            <span className="min-w-0 flex-1 truncate">{t("sidebar.newChat")}</span>
            <kbd className="font-mono text-xs text-ink-muted opacity-0 group-hover:opacity-100 group-focus-visible:opacity-100 transition-opacity">
              {formatShortcut("⌘⇧O", "Ctrl+Shift+O")}
            </kbd>
          </button>
          {nav}
        </nav>

        <div className="mt-4 mb-1 flex items-center justify-between pl-2 pr-1">
          <button type="button" onClick={() => setRoomsCollapsed((v) => !v)} aria-expanded={!roomsCollapsed} aria-controls={roomsListId}
            className="inline-flex items-center gap-1 rounded-md py-0.5 text-xs text-ink-muted hover:text-ink-sidebar-active focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30 transition-colors">
            <span>{t("sidebar.rooms")}</span>
            <ChevronDown className={cn("h-3.5 w-3.5 transition-transform duration-fast", roomsCollapsed && "-rotate-90")} strokeWidth={1.6} />
          </button>
          <div className="flex items-center gap-1">
            {groupConversations.length > 0 && (
              <span className="font-display text-xs tabular-nums text-ink-muted">{groupConversations.length}</span>
            )}
            {onCreateGroupRoom && (
              <button type="button" data-testid="sidebar-create-group" onClick={() => { onCreateGroupRoom(); if (isOverlay) onCloseOverlay(); }}
                title={t("sidebar.createRoom")} aria-label={t("sidebar.createRoom")}
                className="p-0.5 rounded-[4px] text-ink-muted hover:text-ink-primary hover:bg-subtle transition-colors">
                <Plus className="h-3.5 w-3.5" strokeWidth={1.6} />
              </button>
            )}
          </div>
        </div>

        <div id={roomsListId} hidden={roomsCollapsed} className="space-y-0.5">
          {groupConversations.length === 0 ? (
            onCreateGroupRoom ? (
              <button type="button" onClick={() => { onCreateGroupRoom(); if (isOverlay) onCloseOverlay(); }}
                className={sidebarRowClass(false, "text-ink-muted hover:text-ink-sidebar-active")}>
                <Users className="h-3.5 w-3.5 shrink-0" strokeWidth={1.6} aria-hidden="true" />
                <span className="min-w-0 flex-1 truncate">{t("sidebar.createRoom")}</span>
              </button>
            ) : null
          ) : (
            groupConversations.map((conv) => {
              const isActive = conv.id === activeConversationId;
              const isRunning = runningConversationIds?.has(conv.id) ?? false;
              const hasApproval = approvalConversationIds?.has(conv.id) ?? false;
              const isConfirming = confirmDeleteId === conv.id;
              const isEditing = editingId === conv.id;
              const selectRoom = () => {
                if (isEditing) return;
                setConfirmDeleteId(null);
                onSelectConversation(conv.id);
                if (isOverlay) onCloseOverlay();
              };
              return (
                <div key={conv.id} tabIndex={isEditing ? -1 : 0} aria-current={isActive ? "page" : undefined}
                  data-testid={`sidebar-room-${conv.id}`}
                  onClick={selectRoom}
                  onKeyDown={(e) => {
                    if (isEditing || e.target !== e.currentTarget || (e.key !== "Enter" && e.key !== " ")) return;
                    e.preventDefault();
                    selectRoom();
                  }}
                  className={cn(
                    "group relative flex items-center justify-between gap-1.5 px-2 py-1.5 rounded-md cursor-pointer duration-fast ease-spring active:scale-[0.99] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
                    PRESS_TRANSITION,
                    isActive ? "bg-sidebar-active text-ink-sidebar-active" : "text-ink-sidebar hover:bg-sidebar-hover hover:text-ink-sidebar-active",
                  )}>
                  <div className="min-w-0 flex-1">
                    {isEditing ? (
                      <input autoFocus value={editTitle} onClick={(e) => e.stopPropagation()} onChange={(e) => setEditTitle(e.target.value)}
                        onBlur={() => commitRename(conv.id)}
                        onKeyDown={(e) => {
                          e.stopPropagation();
                          if (isImeComposing(e)) return;
                          if (e.key === "Enter") { e.preventDefault(); commitRename(conv.id); }
                          else if (e.key === "Escape") { e.preventDefault(); cancelRename(); }
                        }}
                        className="w-full h-6 px-1.5 rounded-sm bg-surface border border-strong text-sm text-ink-primary focus:outline-none" />
                    ) : (
                      <div className="flex items-center gap-2">
                        <Users className={cn("h-3.5 w-3.5 shrink-0", isActive ? "text-accent-warm" : "text-ink-muted")} strokeWidth={1.6} />
                        <span onDoubleClick={(e) => { e.stopPropagation(); startRename(conv.id, conv.title); }} className={cn("text-sm truncate", isActive && "font-medium")}>
                          {conv.title}
                        </span>
                      </div>
                    )}
                    <div className="flex items-center gap-1.5 mt-0.5 pl-[1.375rem] text-xs text-ink-muted">
                      {hasApproval ? (
                        <span className="h-1.5 w-1.5 rounded-full bg-accent-rose animate-pulse shrink-0" />
                      ) : isRunning ? (
                        <span className="h-1.5 w-1.5 rounded-full bg-accent-warm animate-breath-glow shrink-0" />
                      ) : null}
                      <span className="truncate">{t("sidebar.roomMembers", { count: conv.groupBotCount ?? 0 })}</span>
                      <span>·</span>
                      <span className="tabular-nums shrink-0">{formatRelativeTimeLocalized(conv.updatedAt, t)}</span>
                    </div>
                  </div>
                  {!isEditing && (isConfirming ? (
                    <div className="flex items-center gap-0.5 shrink-0 animate-icon-morph" onClick={(e) => e.stopPropagation()}>
                      <button type="button" onClick={() => { setConfirmDeleteId(null); rememberTitle(conv.id, conv.title); onDeleteConversation(conv.id); }}
                        title={t("sidebar.confirmDelete")} aria-label={t("sidebar.confirmDeleteAria")}
                        className="p-1 rounded-[4px] bg-[var(--accent-rose-soft)] text-accent-rose hover:opacity-90 transition-colors">
                        <Check className="h-3.5 w-3.5" strokeWidth={1.5} />
                      </button>
                      <button type="button" onClick={() => setConfirmDeleteId(null)} title={t("sidebar.cancelDelete")} aria-label={t("sidebar.cancelDelete")}
                        className="p-1 rounded-[4px] text-ink-muted hover:text-ink-primary hover:bg-subtle transition-colors">
                        <X className="h-3 w-3" strokeWidth={1.5} />
                      </button>
                    </div>
                  ) : (
                    <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 [@media(hover:none)]:opacity-100 transition-opacity shrink-0" onClick={(e) => e.stopPropagation()}>
                      <button type="button" onClick={() => startRename(conv.id, conv.title)}
                        title={t("sidebar.renameThread")} aria-label={t("sidebar.renameAria")}
                        className="p-1 rounded-[4px] hover:bg-subtle text-ink-muted hover:text-ink-primary transition-colors">
                        <Pencil className="h-3 w-3" strokeWidth={1.5} />
                      </button>
                      <button type="button" onClick={() => setConfirmDeleteId(conv.id)}
                        title={t("sidebar.deleteConversation")} aria-label={t("sidebar.deleteConversation")}
                        className="p-1 rounded-[4px] hover:bg-[var(--accent-rose-soft)] text-ink-muted hover:text-accent-rose transition-colors">
                        <Trash2 className="h-3 w-3" strokeWidth={1.5} />
                      </button>
                    </div>
                  ))}
                </div>
              );
            })
          )}
        </div>

        <div className="mt-4 mb-1 flex items-center justify-between pl-2 pr-1">
          <button type="button" onClick={() => setThreadsCollapsed((v) => !v)} aria-expanded={!threadsCollapsed} aria-controls={threadsListId}
            className="inline-flex items-center gap-1 rounded-md py-0.5 text-xs text-ink-muted hover:text-ink-sidebar-active focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30 transition-colors">
            <span>{t("sidebar.threads")}</span>
            <ChevronDown className={cn("h-3.5 w-3.5 transition-transform duration-fast", threadsCollapsed && "-rotate-90")} strokeWidth={1.6} />
          </button>
          <span className="font-display text-xs tabular-nums text-ink-muted">{directConversations.length}</span>
        </div>

        {!threadsCollapsed && allConversationTags.length > 0 && (
          <div className="flex flex-wrap items-center gap-1 px-1 pb-1.5">
            <button type="button" onClick={() => setActiveTagFilter(null)}
              className={cn(
                "rounded-[4px] border px-1.5 py-0.5 text-[10px] font-medium transition-colors",
                activeTagFilter === null ? "border-accent-warm/50 bg-[var(--accent-warm-soft)] text-accent-warm" : "border-hairline bg-surface text-ink-muted hover:text-ink-primary",
              )}>
              {t("sidebarTags.allTags")}
            </button>
            {allConversationTags.map((tag) => (
              <button key={tag} type="button" onClick={() => setActiveTagFilter(activeTagFilter === tag ? null : tag)}
                className={cn(
                  "rounded-[4px] border px-1.5 py-0.5 font-mono text-[10px] transition-colors",
                  activeTagFilter === tag ? "border-accent-cool/50 bg-[var(--accent-cool-soft)] text-accent-cool" : "border-hairline bg-surface text-ink-muted hover:text-ink-primary",
                )}>
                #{tag}
              </button>
            ))}
          </div>
        )}

        <div id={threadsListId} hidden={threadsCollapsed} className="space-y-0.5">
          {directConversations.length === 0 ? (
            <div className="px-3 py-6 text-center text-sm text-ink-muted">
              {activeTagFilter ? t("sidebarTags.noTaggedThreads", { tag: activeTagFilter }) : t(searchQuery.trim() ? "sidebar.noMatchingThreads" : "sidebar.noThreadsYet")}
            </div>
          ) : (
            workspaceGroups.map(({ root, items }) => {
              const rootLabel = root ? workspaceBasename(root) ?? root : t("sidebar.noWorkspace");
              return (
                <section key={root ?? ""} aria-label={showWorkspaceHeaders ? rootLabel : undefined} className="space-y-0.5">
                  {showWorkspaceHeaders && (
                    <div className="flex items-center gap-1.5 px-2 pt-2 pb-1 text-xs font-medium text-ink-sidebar">
                      <FolderOpen className="h-3.5 w-3.5 shrink-0 text-ink-muted" strokeWidth={1.5} />
                      <span className="min-w-0 flex-1 truncate" title={root ?? undefined}>{rootLabel}</span>
                      {root && (
                        <button type="button" onClick={() => { onNewChatInWorkspace(root); if (isOverlay) onCloseOverlay(); }}
                          title={t("sidebar.newChatInWorkspace", { name: rootLabel })} aria-label={t("sidebar.newChatInWorkspace", { name: rootLabel })}
                          className="p-1 rounded-[4px] text-ink-muted hover:text-ink-primary hover:bg-subtle transition-colors">
                          <Plus className="h-3.5 w-3.5" strokeWidth={1.6} />
                        </button>
                      )}
                    </div>
                  )}
                  {items.map((conv) => {
                    const isActive = conv.id === activeConversationId;
                    const isRunning = runningConversationIds?.has(conv.id) ?? false;
                    const hasApproval = approvalConversationIds?.has(conv.id) ?? false;
                    const isConfirming = confirmDeleteId === conv.id;
                    const isEditing = editingId === conv.id;
                    const convTags = getTagsForConv(conv);
                    const isEditingTags = editingTagsId === conv.id;
                    const wsLabel = showWorkspaceHeaders ? workspaceBasename(conv.worktreePath) : workspaceBasename(conv.worktreePath ?? conv.workspaceRoot);
                    const RowIcon = wsLabel ? GitBranch : MessageSquare;
                    const selectRow = () => {
                      if (isEditing) return;
                      setConfirmDeleteId(null);
                      onSelectConversation(conv.id);
                      if (isOverlay) onCloseOverlay();
                    };

                    return (
                      <div key={conv.id} tabIndex={isEditing ? -1 : 0} aria-current={isActive ? "page" : undefined}
                        onClick={selectRow}
                        onKeyDown={(e) => {
                          if (isEditing || e.target !== e.currentTarget || (e.key !== "Enter" && e.key !== " ")) return;
                          e.preventDefault();
                          selectRow();
                        }}
                        className={cn(
                          "group relative flex items-center justify-between gap-1.5 px-2 py-1.5 rounded-md cursor-pointer duration-fast ease-spring active:scale-[0.99] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
                          PRESS_TRANSITION,
                          isActive ? "bg-sidebar-active text-ink-sidebar-active" : "text-ink-sidebar hover:bg-sidebar-hover hover:text-ink-sidebar-active",
                        )}>
                        <div className="min-w-0 flex-1">
                          {isEditing ? (
                            <input autoFocus value={editTitle} onClick={(e) => e.stopPropagation()} onChange={(e) => setEditTitle(e.target.value)}
                              onBlur={() => commitRename(conv.id)}
                              onKeyDown={(e) => {
                                e.stopPropagation();
                                if (isImeComposing(e)) return;
                                if (e.key === "Enter") { e.preventDefault(); commitRename(conv.id); }
                                else if (e.key === "Escape") { e.preventDefault(); cancelRename(); }
                              }}
                              className="w-full h-6 px-1.5 rounded-sm bg-surface border border-strong text-sm text-ink-primary focus:outline-none" />
                          ) : (
                            <div className="flex items-center gap-2">
                              <RowIcon className={cn("h-3.5 w-3.5 shrink-0", isActive ? "text-ink-sidebar-active" : "text-ink-muted")} strokeWidth={1.5} />
                              <span onDoubleClick={(e) => { e.stopPropagation(); startRename(conv.id, conv.title); }} className={cn("text-sm truncate", isActive && "font-medium")}>
                                {conv.title}
                              </span>
                            </div>
                          )}

                          {(hasApproval || isRunning || wsLabel) && (
                            <div className="flex items-center gap-1.5 mt-0.5 pl-[1.375rem] text-xs text-ink-secondary">
                              {hasApproval ? (
                                <>
                                  <span className="h-1.5 w-1.5 rounded-full bg-accent-rose animate-pulse shrink-0" />
                                  <span className="text-accent-rose font-medium shrink-0">{t("sidebar.statusApproval")}</span>
                                  {wsLabel && <span className="text-ink-muted">·</span>}
                                </>
                              ) : isRunning ? (
                                <>
                                  <span className="h-1.5 w-1.5 rounded-full bg-accent-warm animate-breath-glow shrink-0" />
                                  <span className="text-accent-warm font-medium shrink-0">{t("sidebar.statusRunning")}</span>
                                  {wsLabel && <span className="text-ink-muted">·</span>}
                                </>
                              ) : null}
                              {wsLabel && <span className="font-mono truncate" title={conv.worktreePath ?? conv.workspaceRoot ?? undefined}>{wsLabel}</span>}
                            </div>
                          )}

                          <div className="flex items-center gap-1.5 mt-0.5 pl-[1.375rem] text-xs text-ink-muted">
                            <span className="truncate max-w-[7.5rem]">{conv.activeModel}</span><span>·</span>
                            <span className="tabular-nums shrink-0">{formatRelativeTimeLocalized(conv.updatedAt, t)}</span>
                          </div>

                          {(convTags.length > 0 || isEditingTags) && (
                            <div ref={isEditingTags ? tagEditorRef : undefined} className="mt-1 pl-5 flex flex-wrap items-center gap-1" onClick={(e) => e.stopPropagation()}>
                              {convTags.map((tag) => (
                                <span key={tag} className="inline-flex items-center gap-0.5 rounded-[4px] bg-surface border border-hairline px-1 py-0.2 font-mono text-[9.5px] text-ink-secondary">
                                  <span>#{tag}</span>
                                  {isEditingTags && (
                                    <button type="button" onClick={() => void persistConvTags(conv.id, convTags.filter((x) => x !== tag))} className="hover:text-accent-rose">
                                      <X className="h-2.5 w-2.5" strokeWidth={1.5} />
                                    </button>
                                  )}
                                </span>
                              ))}
                              {isEditingTags && (
                                <input autoFocus value={tagInput} onChange={(e) => setTagInput(e.target.value)}
                                  onKeyDown={(e) => {
                                    e.stopPropagation();
                                    if (isImeComposing(e)) return;
                                    if (e.key === "Enter") { e.preventDefault(); handleAddConvTag(conv); }
                                    else if (e.key === "Escape") { e.preventDefault(); setEditingTagsId(null); setTagInput(""); }
                                  }}
                                  placeholder={t("sidebarTags.addPlaceholder")}
                                  className="h-5 w-24 rounded-[4px] border border-accent-cool/50 bg-surface px-1.5 text-[10px] text-ink-primary focus:outline-none" />
                              )}
                            </div>
                          )}
                        </div>

                        {!isEditing && (isConfirming ? (
                          <div className="flex items-center gap-0.5 shrink-0 animate-icon-morph" onClick={(e) => e.stopPropagation()}>
                            <button type="button" onClick={() => { setConfirmDeleteId(null); rememberTitle(conv.id, conv.title); onDeleteConversation(conv.id); }}
                              title={t("sidebar.confirmDelete")} aria-label={t("sidebar.confirmDeleteAria")}
                              className="p-1 rounded-[4px] bg-[var(--accent-rose-soft)] text-accent-rose hover:opacity-90 transition-colors">
                              <Check className="h-3.5 w-3.5" strokeWidth={1.5} />
                            </button>
                            <button type="button" onClick={() => setConfirmDeleteId(null)} title={t("sidebar.cancelDelete")} aria-label={t("sidebar.cancelDelete")}
                              className="p-1 rounded-[4px] text-ink-muted hover:text-ink-primary hover:bg-subtle transition-colors">
                              <X className="h-3 w-3" strokeWidth={1.5} />
                            </button>
                          </div>
                        ) : (
                          <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 [@media(hover:none)]:opacity-100 transition-opacity shrink-0" onClick={(e) => e.stopPropagation()}>
                            <button type="button" onMouseDown={(e) => e.stopPropagation()} onClick={() => { setEditingTagsId(isEditingTags ? null : conv.id); setTagInput(""); }}
                              title={t("sidebarTags.manageAria")} aria-label={t("sidebarTags.manageAria")}
                              className="p-1 rounded-[4px] hover:bg-subtle text-ink-muted hover:text-ink-primary transition-colors">
                              <Tag className="h-3 w-3" strokeWidth={1.5} />
                            </button>
                            <button type="button" onClick={() => startRename(conv.id, conv.title)}
                              title={t("sidebar.renameThread")} aria-label={t("sidebar.renameAria")}
                              className="p-1 rounded-[4px] hover:bg-subtle text-ink-muted hover:text-ink-primary transition-colors">
                              <Pencil className="h-3 w-3" strokeWidth={1.5} />
                            </button>
                            <button type="button" onClick={() => onExportConversation(conv.id)}
                              title={t("common.exportMarkdown")} aria-label={t("sidebar.exportAria")}
                              className="p-1 rounded-[4px] hover:bg-subtle text-ink-muted hover:text-ink-primary transition-colors">
                              <Download className="h-3 w-3" strokeWidth={1.5} />
                            </button>
                            <button type="button" onClick={() => setConfirmDeleteId(conv.id)}
                              title={t("sidebar.deleteConversation")} aria-label={t("sidebar.deleteConversation")}
                              className="p-1 rounded-[4px] hover:bg-[var(--accent-rose-soft)] text-ink-muted hover:text-accent-rose transition-colors">
                              <Trash2 className="h-3 w-3" strokeWidth={1.5} />
                            </button>
                          </div>
                        ))}
                      </div>
                    );
                  })}
                </section>
              );
            })
          )}
        </div>
      </div>

      {pendingDelete && (
        <div role="status" aria-live="polite" className="mx-2 mb-2 px-2.5 py-2 rounded-[6px] bg-surface border border-accent-warm/40 flex items-center justify-between gap-2 text-[11.5px] shadow-sm animate-surface-enter">
          <span className="text-ink-primary truncate min-w-0">{t("sidebar.deletedUndo", { title: pendingDelete.title })}</span>
          <div className="flex items-center gap-1 shrink-0">
            <button type="button" onClick={() => void undoDelete()}
              className="inline-flex items-center gap-1 h-6 px-2 rounded-[5px] bg-[var(--accent-warm-soft)] text-accent-warm font-medium hover:opacity-90 transition-opacity">
              <RotateCcw className="h-3 w-3" strokeWidth={1.5} /><span>{t("common.undo")}</span>
            </button>
            <button type="button" onClick={() => void commitPendingDelete()} aria-label={t("common.close")}
              className="p-1 rounded text-ink-muted hover:text-ink-primary hover:bg-subtle transition-colors">
              <X className="h-3 w-3" strokeWidth={1.5} />
            </button>
          </div>
        </div>
      )}
      {footer}
    </div>
  );

  if (isOverlay) {
    return (
      <div ref={bindContainerRef} aria-hidden={!open} {...(!open ? { inert: "" } : {})}
        className={cn(
          "fixed inset-0 z-[55] flex transition-opacity duration-base ease-apple-out",
          side === "right" ? "justify-end" : "justify-start",
          open ? "opacity-100 pointer-events-auto" : "opacity-0 pointer-events-none",
        )}>
        <div className="absolute inset-0 bg-[var(--bg-backdrop)] backdrop-blur-[2px]" onMouseDown={onCloseOverlay} />
        <aside className={cn(
          "relative z-10 h-full shadow-popover transition-transform duration-panel ease-spring",
          open ? "translate-x-0" : side === "right" ? "translate-x-full" : "-translate-x-full",
        )}>
          {innerContent}
        </aside>
      </div>
    );
  }

  return (
    <aside ref={bindContainerRef} aria-hidden={!open} {...(!open ? { inert: "" } : {})}
      className={cn("shrink-0 h-full overflow-hidden transition-[width,opacity] duration-panel ease-spring", open ? "w-sidebar opacity-100" : "w-0 opacity-0 pointer-events-none")}>
      <div className={cn("w-sidebar h-full transition-transform duration-panel ease-spring", open ? "translate-x-0" : side === "right" ? "translate-x-3" : "-translate-x-3")}>
        {innerContent}
      </div>
    </aside>
  );
}
