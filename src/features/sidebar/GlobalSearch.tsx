/**
 * 职责：渲染侧边栏全局搜索对话框（新建对话、匹配工作区与历史会话的键盘可访问列表）。
 * 边界与依赖：归属 `features/sidebar`；仅依赖 `@/core/*`、`@/ui/*` 与 `./store`。
 * 核心不变量：正在延迟撤销删除的会话不出现在搜索结果中；上下键切换始终遵守输入法合成态保护。
 */
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { FolderOpen, MessageSquare, Plus, Search, X } from "lucide-react";
import type { Conversation } from "@/core/bindings";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { Dialog } from "@/ui/primitives";
import { isImeComposing } from "@/ui/ime";
import { cn } from "@/ui/utils";
import { useSidebarStore } from "@/features/sidebar/store";

type SearchRow =
  | { kind: "new" }
  | { kind: "workspace"; path: string; detail: string; conversationId: string }
  | { kind: "chat"; title: string; detail: string; conversationId: string };

const basename = (path: string) => {
  const trimmed = path.replace(/[\\/]+$/, "");
  return trimmed.split(/[\\/]/).pop() || trimmed || path;
};

function globalSearchRows(chats: Conversation[], query: string): SearchRow[] {
  const needle = query.trim().toLowerCase();
  const workspaces = new Map<string, SearchRow>();
  const rows: SearchRow[] = [];
  for (const chat of chats) {
    const path = chat.workspaceRoot?.trim() || chat.worktreePath?.trim() || "";
    rows.push({ kind: "chat", title: chat.title, detail: path, conversationId: chat.id });
    if (!needle || !path || workspaces.has(path)) continue;
    if (![chat.workspaceRoot, chat.worktreePath, chat.worktreeBranch].some((v) => v?.toLowerCase().includes(needle))) continue;
    workspaces.set(path, {
      kind: "workspace", path, conversationId: chat.id,
      detail: [path, chat.worktreeBranch].filter(Boolean).join(" · "),
    });
  }
  return [{ kind: "new" }, ...workspaces.values(), ...rows];
}

interface GlobalSearchProps {
  query: string;
  onQueryChange: (query: string) => void;
  conversations: Conversation[];
  loading: boolean;
  error: unknown;
  onRetry: () => void;
  onClose: () => void;
  onOpenConversation: (id: string) => void;
  onNewChat: () => void;
}

export function GlobalSearch({
  query, onQueryChange, conversations, loading, error, onRetry, onClose, onOpenConversation, onNewChat,
}: GlobalSearchProps) {
  const { t } = useI18n();
  const pendingDeleteId = useSidebarStore((s) => s.pendingDelete?.id);
  const [index, setIndex] = useState(0);
  const listId = useId();
  const list = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const failed = error != null;

  const rows = useMemo(
    () => globalSearchRows(loading || failed ? [] : conversations.filter((c) => c.id !== pendingDeleteId), query),
    [conversations, loading, failed, pendingDeleteId, query],
  );
  const active = Math.min(index, rows.length - 1);

  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  }, [active, rows]);

  const choose = (row: SearchRow) => {
    onClose();
    if (row.kind === "new") onNewChat();
    else onOpenConversation(row.conversationId);
  };
  const optionId = (pos: number) => `${listId}-${pos}`;
  const groups: Array<{ label: string | null; kind: SearchRow["kind"] }> = [
    { label: null, kind: "new" },
    { label: t("sidebar.searchWorkspaces"), kind: "workspace" },
    { label: t("sidebar.threads"), kind: "chat" },
  ];
  const errorView = failed ? describeAppError(error, t) : null;

  return (
    <Dialog open onClose={onClose} ariaLabel={t("sidebar.searchDialogTitle")}>
      <div className="flex items-center gap-2 border-b border-hairline px-3 py-2.5">
        <Search aria-hidden="true" className="h-4 w-4 shrink-0 text-ink-muted" strokeWidth={1.6} />
        <input ref={input} role="combobox" aria-label={t("sidebar.searchDialogTitle")} aria-expanded="true"
          aria-autocomplete="list" aria-controls={listId} aria-activedescendant={optionId(active)}
          placeholder={t("sidebar.searchPlaceholder")} value={query} autoComplete="off" spellCheck={false}
          onChange={(e) => { onQueryChange(e.target.value); setIndex(0); }}
          onKeyDown={(e) => {
            if (isImeComposing(e)) return;
            if (e.key === "ArrowDown" || e.key === "ArrowUp") {
              e.preventDefault();
              setIndex((active + (e.key === "ArrowDown" ? 1 : -1) + rows.length) % rows.length);
            } else if (e.key === "Enter") {
              e.preventDefault();
              choose(rows[active]);
            }
          }}
          className="min-w-0 flex-1 bg-transparent text-sm text-ink-primary placeholder:text-ink-muted outline-none" />
        <button type="button" onClick={onClose} aria-label={t("sidebar.searchClose")}
          className="rounded-md p-1.5 text-ink-muted hover:bg-subtle hover:text-ink-primary transition-colors">
          <X aria-hidden="true" className="h-4 w-4" strokeWidth={1.6} />
        </button>
      </div>
      <div ref={list} id={listId} role="listbox" aria-label={t("sidebar.searchDialogTitle")} aria-busy={loading} className="max-h-[55dvh] overflow-y-auto p-1.5">
        {groups.map(({ label, kind }) => {
          const first = rows.findIndex((r) => r.kind === kind);
          if (first === -1) return null;
          return (
            <div key={kind} role="group" aria-label={label ?? t("sidebar.newChat")}>
              {label && <div aria-hidden="true" className="px-2.5 pt-2.5 pb-1 text-xs text-ink-muted">{label}</div>}
              {rows.filter((r) => r.kind === kind).map((row, offset) => {
                const pos = first + offset;
                const Icon = row.kind === "new" ? Plus : row.kind === "workspace" ? FolderOpen : MessageSquare;
                const title = row.kind === "new" ? t("sidebar.newChat") : row.kind === "workspace" ? basename(row.path) : row.title;
                const detail = row.kind === "new" ? "" : row.detail;
                return (
                  <div key={row.kind === "new" ? "new" : `${row.kind}:${row.kind === "workspace" ? row.path : row.conversationId}`}
                    id={optionId(pos)} role="option" aria-selected={pos === active}
                    onMouseDown={(e) => e.preventDefault()} onMouseMove={() => { if (pos !== active) setIndex(pos); }} onClick={() => choose(row)}
                    className={cn("flex cursor-pointer items-center gap-2.5 rounded-md px-2.5 py-2", pos === active ? "bg-subtle" : "hover:bg-subtle")}>
                    <Icon aria-hidden="true" className="h-4 w-4 shrink-0 text-ink-muted" strokeWidth={1.6} />
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-sm text-ink-primary" title={title}>{title}</div>
                      {detail && <div className="truncate text-xs text-ink-muted" title={detail}>{detail}</div>}
                    </div>
                  </div>
                );
              })}
            </div>
          );
        })}
      </div>
      {errorView ? (
        <div role="alert" className="flex items-center gap-3 border-t border-hairline px-4 py-3 text-sm text-ink-secondary">
          <span className="min-w-0 flex-1">{errorView.summary}</span>
          <button type="button" onClick={() => { onRetry(); input.current?.focus(); }} className="rounded-md px-2 py-1 text-ink-primary underline hover:bg-subtle">{t("common.retry")}</button>
        </div>
      ) : loading ? (
        <div role="status" className="border-t border-hairline px-4 py-3 text-sm text-ink-muted">{t("sidebar.searching")}</div>
      ) : rows.length === 1 ? (
        <div role="status" className="border-t border-hairline px-4 py-3 text-sm text-ink-muted">{t(query.trim() ? "sidebar.searchEmpty" : "sidebar.noThreadsYet")}</div>
      ) : null}
    </Dialog>
  );
}
