import React from "react";
import { Bot, Globe, Sparkles, Users } from "lucide-react";
import type { Skill } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { Badge } from "@/ui/primitives";
import { cn } from "@/ui/utils";

export interface MentionItem {
  id: string;
  group: "members" | "roles" | "skills" | "tools";
  kind: "member" | "role" | "preset" | "space" | "tool";
  label: string;
  subtitle: string;
  badge: string;
  roleToken?: string;
  preset?: Skill;
  spaceId?: string;
  tool?: "browser";
}

interface AtMentionMenuProps {
  items: MentionItem[];
  activeIndex: number;
  onHoverIndex: (idx: number) => void;
  onSelect: (item: MentionItem) => void;
}

export function AtMentionMenu({
  items,
  activeIndex,
  onHoverIndex,
  onSelect,
}: AtMentionMenuProps) {
  const { t } = useI18n();
  if (items.length === 0) return null;

  return (
    <div
      data-testid="composer-mention-menu"
      className="absolute bottom-full left-0 mb-2 z-40 w-[340px] max-w-full max-h-[320px] overflow-y-auto rounded-xl bg-surface border border-strong shadow-popover p-1.5 space-y-0.5 animate-surface-enter"
    >
      <div className="px-2 py-1 flex items-center justify-between text-[10px] uppercase tracking-wider text-ink-muted">
        <span>{t("composer.mentionHeader")}</span>
        <span className="font-mono">↑↓ · ↵</span>
      </div>
      {items.map((item, idx) => {
        const showHeader = idx === 0 || items[idx - 1].group !== item.group;
        return (
          <React.Fragment key={item.id}>
            {showHeader && (
              <div
                data-testid={`mention-group-${item.group}`}
                className="px-2 pt-1.5 pb-0.5 text-[10px] font-semibold uppercase tracking-wider text-ink-muted"
              >
                {t(`composer.mentionGroup.${item.group}`)}
              </div>
            )}
            <button
              type="button"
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
                {item.kind === "member" ? (
                  <Users className="h-3.5 w-3.5 text-accent-warm shrink-0" />
                ) : item.kind === "role" ? (
                  <Bot className="h-3.5 w-3.5 text-accent-cool shrink-0" />
                ) : item.kind === "preset" ? (
                  <Sparkles className="h-3.5 w-3.5 text-accent-warm shrink-0" />
                ) : (
                  <Globe className="h-3.5 w-3.5 text-accent-emerald shrink-0" />
                )}
                <div className="min-w-0">
                  <div className="text-[12px] font-medium text-ink-primary truncate">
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
  );
}
