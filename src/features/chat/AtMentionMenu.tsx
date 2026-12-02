import React, { useEffect, useRef } from "react";
import { Bot, Globe, Plug, Slash, Sparkles, Users } from "lucide-react";
import type { Skill } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { Badge } from "@/ui/primitives";
import { cn } from "@/ui/utils";

export interface MentionItem {
  id: string;
  group: "commands" | "members" | "roles" | "skills" | "tools";
  kind: "command" | "member" | "role" | "preset" | "space" | "tool" | "mcp";
  label: string;
  subtitle: string;
  badge: string;
  roleToken?: string;
  preset?: Skill;
  spaceId?: string;
  tool?: "browser";
  /** CREAO-06: an MCP tool's model-facing name, written into the draft when chosen. */
  insertText?: string;
  /** CREAO-03: a local command opens its surface instead of changing the draft. */
  run?: () => void;
}

interface AtMentionMenuProps {
  /** The listbox id, referenced by the draft area's `aria-controls`. */
  id: string;
  /** The heading: mentions after `@`, skills and commands after a line-start `/`. */
  title: string;
  /** Shown when nothing matches; without it an empty menu is not rendered. */
  emptyLabel?: string;
  items: MentionItem[];
  activeIndex: number;
  onHoverIndex: (idx: number) => void;
  onSelect: (item: MentionItem) => void;
  /** CREAO-06: a line under the list (loading, failure, nothing enabled) with an optional retry. */
  status?: { text: string; onRetry?: () => void } | null;
}

export function AtMentionMenu({
  id,
  title,
  emptyLabel,
  items,
  activeIndex,
  onHoverIndex,
  onSelect,
  status,
}: AtMentionMenuProps) {
  const { t } = useI18n();
  const listRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    listRef.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  }, [activeIndex]);
  if (items.length === 0 && !emptyLabel && !status) return null;

  return (
    <div className="absolute bottom-full left-0 mb-2 z-40 w-[340px] max-w-full rounded-xl bg-surface border border-strong shadow-popover animate-surface-enter">
    <div
      ref={listRef}
      id={id}
      role="listbox"
      aria-label={title}
      data-testid="composer-mention-menu"
      className="max-h-[320px] overflow-y-auto p-1.5 space-y-0.5"
    >
      <div className="px-2 py-1 flex items-center justify-between text-[10px] uppercase tracking-wider text-ink-muted">
        <span>{title}</span>
        <span aria-hidden="true" className="font-mono">↑↓ · ↵</span>
      </div>
      {items.length === 0 && <p className="px-2 py-2 text-xs text-ink-muted">{emptyLabel}</p>}
      {items.map((item, idx) => {
        const showHeader = idx === 0 || items[idx - 1].group !== item.group;
        return (
          <React.Fragment key={item.id}>
            {showHeader && (
              <div
                role="presentation"
                data-testid={`mention-group-${item.group}`}
                className="px-2 pt-1.5 pb-0.5 text-[10px] font-semibold uppercase tracking-wider text-ink-muted"
              >
                {t(`composer.mentionGroup.${item.group}`)}
              </div>
            )}
            <button
              type="button"
              role="option"
              id={`${id}-${idx}`}
              aria-selected={idx === activeIndex}
              data-testid={`mention-item-${item.id}`}
              onMouseEnter={() => onHoverIndex(idx)}
              onMouseDown={(e) => {
                e.preventDefault();
                onSelect(item);
              }}
              className={cn(
                "w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg text-left transition-colors",
                idx === activeIndex ? "bg-elevated" : "hover:bg-subtle",
              )}
            >
              <div className="flex items-center gap-2 min-w-0">
                {item.kind === "command" ? (
                  <Slash className="h-3.5 w-3.5 text-accent-warm shrink-0" />
                ) : item.kind === "member" ? (
                  <Users className="h-3.5 w-3.5 text-accent-warm shrink-0" />
                ) : item.kind === "role" ? (
                  <Bot className="h-3.5 w-3.5 text-accent-cool shrink-0" />
                ) : item.kind === "mcp" ? (
                  <Plug className="h-3.5 w-3.5 text-accent-cool shrink-0" />
                ) : item.kind === "preset" ? (
                  <Sparkles className="h-3.5 w-3.5 text-accent-warm shrink-0" />
                ) : (
                  <Globe className="h-3.5 w-3.5 text-accent-emerald shrink-0" />
                )}
                <div className="min-w-0">
                  <div data-label className="text-[12px] font-medium text-ink-primary truncate">
                    {item.label}
                  </div>
                  <div className="text-[10.5px] text-ink-muted truncate">
                    {item.subtitle}
                  </div>
                </div>
              </div>
              <Badge variant="neutral" className="text-[9.5px] shrink-0">
                {item.badge}
              </Badge>
            </button>
          </React.Fragment>
        );
      })}
    </div>
    {status && (
      <div
        role="status"
        data-testid="composer-mention-status"
        className="flex items-center justify-between gap-2 border-t border-hairline px-3 py-1.5 text-[11px] text-ink-muted"
      >
        <span className="min-w-0 break-words">{status.text}</span>
        {status.onRetry && (
          <button
            type="button"
            onMouseDown={(e) => e.preventDefault()}
            onClick={status.onRetry}
            className="shrink-0 rounded-md px-1.5 py-0.5 text-accent-warm hover:bg-subtle"
          >
            {t("common.retry")}
          </button>
        )}
      </div>
    )}
    </div>
  );
}
