import { useEffect, useRef, useState } from "react";
import {
  Check,
  Code2,
  Download,
  Globe,
  Languages,
  Layers,
  MessageSquare,
  Pencil,
  Plus,
  RotateCcw,
  Search,
  ShieldCheck,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import type { Conversation, ScenarioPreset } from "@/core/bindings";
import {
  formatRelativeTimeLocalized,
  translatePreset,
  useI18n,
} from "@/core/i18n";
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
  searchQuery: string;
  onSearchChange: (q: string) => void;
  onSelectConversation: (id: string) => void;
  onNewChat: (presetId?: string | null) => void;
  onRenameConversation: (id: string, title: string) => void;
  onExportConversation: (id: string) => void;
  onDeleteConversation: (id: string) => void;
  presets: ScenarioPreset[];
  activePresetId: string | null;
  onSelectPreset: (preset: ScenarioPreset) => void;
  onClearPreset: () => void;
}

function renderPresetIcon(icon: string) {
  switch (icon) {
    case "code":
      return <Code2 className="h-3.5 w-3.5 text-accent-emerald" />;
    case "shield":
      return <ShieldCheck className="h-3.5 w-3.5 text-accent-emerald" />;
    case "languages":
      return <Languages className="h-3.5 w-3.5 text-accent-cool" />;
    case "layers":
      return <Layers className="h-3.5 w-3.5 text-accent-warm" />;
    case "globe":
      return <Globe className="h-3.5 w-3.5 text-accent-cool" />;
    default:
      return <Sparkles className="h-3.5 w-3.5 text-accent-warm" />;
  }
}

export function Sidebar({
  open,
  isOverlay,
  onCloseOverlay,
  conversations,
  activeConversationId,
  searchQuery,
  onSearchChange,
  onSelectConversation,
  onNewChat,
  onRenameConversation,
  onExportConversation,
  onDeleteConversation,
  presets,
  activePresetId,
  onSelectPreset,
  onClearPreset,
}: SidebarProps) {
  const { t } = useI18n();
  const pendingDelete = useSidebarStore((s) => s.pendingDelete);
  const rememberTitle = useSidebarStore((s) => s.rememberTitle);
  const undoDelete = useSidebarStore((s) => s.undoDelete);
  const commitPendingDelete = useSidebarStore((s) => s.commitPendingDelete);
  const visibleConversations = pendingDelete
    ? conversations.filter((c) => c.id !== pendingDelete.id)
    : conversations;
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editTitle, setEditTitle] = useState("");
  const renameGuardRef = useRef(createRenameGuard());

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
    <div className="w-[264px] max-sm:w-full h-full flex flex-col bg-surface border-r border-hairline select-none">
      {/* Top Action: Brand + New Chat + Global Shortcut */}
      <div className="p-3 space-y-2.5 border-b border-hairline">
        <div className="flex items-center justify-between px-1">
          <div className="flex items-center gap-2">
            <span className="h-5 w-5 rounded-md bg-accent-warm text-accent-warm-ink flex items-center justify-center font-bold text-[11px] tracking-tight">
              P
            </span>
            <span className="text-[13px] font-semibold tracking-tight text-ink-primary">
              {t("sidebar.brand")}
            </span>
          </div>
          {isOverlay && (
            <button
              type="button"
              onClick={onCloseOverlay}
              aria-label={t("sidebar.closeAria")}
              className="h-7 w-7 flex items-center justify-center rounded-lg text-ink-secondary hover:text-ink-primary hover:bg-subtle transition-colors"
            >
              <X className="h-4 w-4" />
            </button>
          )}
        </div>

        <button
          type="button"
          onClick={() => {
            onNewChat(null);
            if (isOverlay) onCloseOverlay();
          }}
          className="w-full flex items-center justify-between h-9 px-3 rounded-xl bg-elevated hover:border-strong border border-hairline text-[13px] font-medium text-ink-primary transition-all duration-[150ms] ease-spring active:scale-[0.98] group"
        >
          <span className="flex items-center gap-2">
            <Plus className="h-3.5 w-3.5 text-accent-warm group-hover:scale-110 transition-transform" />
            {t("sidebar.newChat")}
          </span>
          <span className="font-mono text-[10px] text-ink-muted bg-surface border border-hairline px-1.5 py-0.5 rounded">
            {formatShortcut("⌘⇧O", "Ctrl+Shift+O")}
          </span>
        </button>

        {/* Local History Search */}
        <div className="relative">
          <Search className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-ink-muted" />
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
            className="w-full h-8 pl-8 pr-7 rounded-lg bg-canvas border border-hairline text-[12.5px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-strong transition-colors"
          />
          {searchQuery && (
            <button
              type="button"
              onClick={() => onSearchChange("")}
              aria-label={t("sidebar.clearSearchAria")}
              className="absolute right-2 top-1/2 -translate-y-1/2 p-0.5 rounded text-ink-muted hover:text-ink-primary transition-colors"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          )}
        </div>
      </div>

      {/* Conversation History List */}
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
            {searchQuery.trim()
              ? t("sidebar.noMatchingThreads")
              : t("sidebar.noThreadsYet")}
          </div>
        ) : (
          visibleConversations.map((conv) => {
            const isActive = conv.id === activeConversationId;
            const isConfirming = confirmDeleteId === conv.id;
            const isEditing = editingId === conv.id;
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
                  "group relative flex items-center justify-between gap-1.5 px-2.5 py-2 rounded-xl cursor-pointer transition-all duration-[140ms] ease-spring active:scale-[0.99] border",
                  isActive
                    ? "bg-elevated border-hairline text-ink-primary"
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
                      className="w-full h-6 px-1.5 rounded bg-canvas border border-accent-warm/60 text-[12.5px] text-ink-primary focus:outline-none"
                    />
                  ) : (
                    <div className="flex items-center gap-1.5">
                      <MessageSquare
                        className={cn(
                          "h-3.5 w-3.5 shrink-0",
                          isActive ? "text-accent-warm" : "text-ink-muted",
                        )}
                      />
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
                  <div className="flex items-center gap-1.5 mt-0.5 pl-5 text-[10.5px] text-ink-muted">
                    <span className="font-mono truncate max-w-[104px]">
                      {conv.activeModel}
                    </span>
                    <span>·</span>
                    <span className="tabular-nums shrink-0">
                      {formatRelativeTimeLocalized(conv.updatedAt, t)}
                    </span>
                  </div>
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
                        className="p-1 rounded bg-[var(--accent-rose-soft)] text-accent-rose hover:opacity-90 transition-colors"
                        aria-label={t("sidebar.confirmDeleteAria")}
                      >
                        <Check className="h-3.5 w-3.5" />
                      </button>
                      <button
                        type="button"
                        onClick={() => setConfirmDeleteId(null)}
                        title={t("sidebar.cancelDelete")}
                        className="p-1 rounded text-ink-muted hover:text-ink-primary hover:bg-subtle transition-colors"
                        aria-label={t("sidebar.cancelDelete")}
                      >
                        <X className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  ) : (
                    <div
                      className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 [@media(hover:none)]:opacity-100 transition-opacity shrink-0"
                      onClick={(e) => e.stopPropagation()}
                    >
                      <button
                        type="button"
                        onClick={() => startRename(conv.id, conv.title)}
                        title={t("sidebar.renameThread")}
                        className="p-1 rounded hover:bg-subtle text-ink-muted hover:text-ink-primary transition-colors"
                        aria-label={t("sidebar.renameAria")}
                      >
                        <Pencil className="h-3 w-3" />
                      </button>
                      <button
                        type="button"
                        onClick={() => onExportConversation(conv.id)}
                        title={t("sidebar.exportMarkdown")}
                        className="p-1 rounded hover:bg-subtle text-ink-muted hover:text-ink-primary transition-colors"
                        aria-label={t("sidebar.exportAria")}
                      >
                        <Download className="h-3 w-3" />
                      </button>
                      <button
                        type="button"
                        onClick={() => setConfirmDeleteId(conv.id)}
                        title={t("sidebar.deleteConversation")}
                        className="p-1 rounded hover:bg-[var(--accent-rose-soft)] text-ink-muted hover:text-accent-rose transition-colors"
                        aria-label={t("sidebar.deleteConversation")}
                      >
                        <Trash2 className="h-3 w-3" />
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
          className="mx-2 mb-2 px-2.5 py-2 rounded-xl bg-elevated border border-accent-warm/40 flex items-center justify-between gap-2 text-[11.5px] shadow-sm animate-surface-enter"
        >
          <span className="text-ink-primary truncate min-w-0">
            {t("sidebar.deletedUndo", { title: pendingDelete.title })}
          </span>
          <div className="flex items-center gap-1 shrink-0">
            <button
              type="button"
              onClick={() => void undoDelete()}
              className="inline-flex items-center gap-1 h-6 px-2 rounded-md bg-[var(--accent-warm-soft)] text-accent-warm font-medium hover:opacity-90 transition-opacity"
            >
              <RotateCcw className="h-3 w-3" />
              <span>{t("sidebar.undo")}</span>
            </button>
            <button
              type="button"
              onClick={() => void commitPendingDelete()}
              aria-label={t("common.close")}
              className="p-1 rounded text-ink-muted hover:text-ink-primary hover:bg-subtle transition-colors"
            >
              <X className="h-3 w-3" />
            </button>
          </div>
        </div>
      )}

      {/* Bottom 2x2 Skills / Scenario Presets */}
      <div className="p-3 border-t border-hairline bg-surface">
        <div className="flex items-center justify-between mb-2 px-0.5">
          <span className="text-[10.5px] font-medium uppercase tracking-wider text-ink-muted">
            {t("sidebar.skillsPresets")}
          </span>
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
                  "flex flex-col items-start text-left p-2 rounded-xl border transition-all duration-[150ms] ease-spring active:scale-[0.97]",
                  mounted
                    ? "bg-elevated border-accent-warm/50 shadow-sm"
                    : "bg-elevated/45 border-hairline hover:bg-elevated hover:border-strong",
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
                <span className="text-[10px] text-ink-muted leading-snug mt-0.5 line-clamp-2">
                  {localized.subtitle}
                </span>
              </button>
            );
          })}
        </div>
      </div>
    </div>
  );

  if (isOverlay) {
    return (
      <div
        className={cn(
          "fixed inset-x-0 top-[52px] bottom-0 z-40 flex transition-opacity duration-[200ms] ease-apple-out",
          open
            ? "opacity-100 pointer-events-auto"
            : "opacity-0 pointer-events-none",
        )}
        aria-hidden={!open}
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
      aria-hidden={!open}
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
