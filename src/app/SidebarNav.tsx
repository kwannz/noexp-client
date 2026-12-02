/**
 * CREAO-UI-01 / ADR-019: the left sidebar's tool rows, its More menu and its bottom row, all
 * generated from the tool registry (UI-04). The rows are the former TopNav Tools menu, the More
 * menu the former System menu (with the language and layout controls), the bottom row the local
 * profile and the Settings entry. Nothing here is a tool of its own.
 */
import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { ChevronRight, Languages, Laptop, MoreHorizontal, PanelLeft, PanelRight, RotateCcw } from "lucide-react";
import { LOCALE_OPTIONS, useI18n } from "@/core/i18n";
import { useLayoutStore } from "@/core/layoutStore";
import { isTauriRuntime } from "@/core/transport";
import { sidebarRowClass } from "@/ui/sidebarRow";
import { cn } from "@/ui/utils";
import { SIDEBAR_FOOTER_TOOLS, toggleDrawerTool, toolsWithEntry } from "@/app/toolRegistry";

interface SidebarNavProps {
  /** Runs before a tool opens: the narrow sidebar hands keyboard focus to its TopNav toggle. */
  beforeOpen: () => void;
}

/** The registry's sidebar tools, one row each, under New chat; the open drawer's row is lit. */
export function SidebarToolRows({ beforeOpen }: SidebarNavProps) {
  const { t } = useI18n();
  const activeDrawer = useLayoutStore((s) => s.activeDrawer);
  return (
    <>
      {toolsWithEntry("sidebar").map((tool) => {
        const Icon = tool.icon;
        const active = activeDrawer === tool.id;
        return (
          <button
            key={tool.id}
            type="button"
            data-tool-entry={tool.id}
            data-testid={`sidebar-tool-${tool.id}`}
            aria-pressed={active}
            onClick={() => {
              beforeOpen();
              toggleDrawerTool(tool.id);
            }}
            className={sidebarRowClass(active)}
          >
            <Icon className="h-4 w-4 shrink-0" strokeWidth={1.6} aria-hidden="true" />
            <span className="min-w-0 flex-1 truncate">{t(tool.labelKey)}</span>
          </button>
        );
      })}
    </>
  );
}

interface SidebarMoreProps extends SidebarNavProps {
  /** The docked sidebar can change sides and reset the layout; the narrow drawer has neither. */
  onFlipSide?: () => void;
  onResetLayout?: () => void;
  side: "left" | "right";
}

/**
 * The More row and its menu, opened in place under the row so it is never clipped by the
 * scrolling sidebar: the registry's "sidebar-more" tools, the language choice and the layout
 * controls. Arrow keys move between items; Escape closes it and returns focus to the row.
 */
export function SidebarMoreMenu({ beforeOpen, onFlipSide, onResetLayout, side }: SidebarMoreProps) {
  const { t, locale, setLocale } = useI18n();
  const activeDrawer = useLayoutStore((s) => s.activeDrawer);
  const [open, setOpen] = useState(false);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const menuId = useId();
  const tools = toolsWithEntry("sidebar-more");
  const lit = tools.some((tool) => tool.id === activeDrawer);

  useEffect(() => {
    if (!open) return;
    requestAnimationFrame(() => menuRef.current?.querySelector<HTMLElement>('[role^="menuitem"]')?.focus());
  }, [open]);

  const close = () => {
    setOpen(false);
    triggerRef.current?.focus({ preventScroll: true });
  };
  const onMenuKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const items = [...(menuRef.current?.querySelectorAll<HTMLElement>('[role^="menuitem"]') ?? [])];
    const at = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const step = e.key === "ArrowDown" ? 1 : -1;
      items[(at + step + items.length) % items.length]?.focus();
    } else if (e.key === "Home" || e.key === "End") {
      e.preventDefault();
      items[e.key === "Home" ? 0 : items.length - 1]?.focus();
    }
  };
  const itemClass = (active = false) => sidebarRowClass(active, "h-7 text-xs");

  return (
    <>
      <button
        ref={triggerRef}
        type="button"
        data-testid="sidebar-more-trigger"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => setOpen((v) => !v)}
        className={sidebarRowClass(open || lit)}
      >
        <MoreHorizontal className="h-4 w-4 shrink-0" strokeWidth={1.6} aria-hidden="true" />
        <span className="min-w-0 flex-1 truncate">{t("nav.more")}</span>
        <ChevronRight
          className={cn("h-3.5 w-3.5 shrink-0 text-ink-muted transition-transform duration-fast", open && "rotate-90")}
          strokeWidth={1.6}
          aria-hidden="true"
        />
      </button>
      {open && (
        <div
          ref={menuRef}
          id={menuId}
          role="menu"
          aria-label={t("nav.more")}
          data-testid="sidebar-more-menu"
          onKeyDown={onMenuKey}
          className="ml-4 border-l border-hairline pl-2 py-0.5 space-y-0.5 animate-surface-enter"
        >
          {tools.map((tool) => {
            const Icon = tool.icon;
            return (
              <button
                key={tool.id}
                type="button"
                role="menuitem"
                data-tool-entry={tool.id}
                onClick={() => {
                  close();
                  beforeOpen();
                  toggleDrawerTool(tool.id);
                }}
                className={itemClass(activeDrawer === tool.id)}
              >
                <Icon className="h-3.5 w-3.5 shrink-0" strokeWidth={1.6} aria-hidden="true" />
                <span className="min-w-0 flex-1 truncate">{t(tool.labelKey)}</span>
              </button>
            );
          })}
          <div role="group" aria-label={t("nav.languageLabel")} className="pt-1">
            <div className="flex items-center gap-1.5 px-2 pb-1 font-display text-xs uppercase tracking-wider text-ink-muted">
              <Languages className="h-3 w-3" strokeWidth={1.6} aria-hidden="true" />
              <span>{t("nav.languageLabel")}</span>
            </div>
            <div className="grid grid-cols-3 gap-1 px-1">
              {LOCALE_OPTIONS.map((opt) => {
                const selected = opt.code === locale;
                return (
                  <button
                    key={opt.code}
                    type="button"
                    role="menuitemradio"
                    aria-checked={selected}
                    onClick={() => {
                      setLocale(opt.code);
                      close();
                    }}
                    className={cn(
                      "h-6 rounded-md border text-xs transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
                      selected
                        ? "bg-sidebar-active border-strong text-ink-sidebar-active font-medium"
                        : "border-hairline text-ink-sidebar hover:bg-sidebar-hover",
                    )}
                  >
                    {opt.shortLabel}
                  </button>
                );
              })}
            </div>
          </div>
          {(onFlipSide || onResetLayout) && <div className="my-1 border-t border-hairline" />}
          {onFlipSide && (
            <button type="button" role="menuitem" onClick={() => { close(); onFlipSide(); }} className={itemClass()}>
              {side === "right" ? <PanelLeft className="h-3.5 w-3.5 shrink-0" strokeWidth={1.6} aria-hidden="true" />
                : <PanelRight className="h-3.5 w-3.5 shrink-0" strokeWidth={1.6} aria-hidden="true" />}
              <span className="min-w-0 flex-1 truncate">{t("layout.flipSidebar")}</span>
            </button>
          )}
          {onResetLayout && (
            <button type="button" role="menuitem" onClick={() => { close(); onResetLayout(); }} className={itemClass()}>
              <RotateCcw className="h-3.5 w-3.5 shrink-0" strokeWidth={1.6} aria-hidden="true" />
              <span className="min-w-0 flex-1 truncate">{t("layout.resetLayout")}</span>
            </button>
          )}
        </div>
      )}
    </>
  );
}

/**
 * The bottom row. noexp has no account yet (ACCT phase 2), so it names where this noexp runs —
 * the desktop app or the browser and its host — never a made-up name or plan; then the
 * registry's "sidebar-footer" tools (Settings).
 */
export function SidebarFooter({ beforeOpen }: SidebarNavProps) {
  const { t } = useI18n();
  const activeDrawer = useLayoutStore((s) => s.activeDrawer);
  const where = isTauriRuntime()
    ? t("nav.runsInDesktop")
    : t("nav.runsInBrowser", { host: typeof window === "undefined" ? "" : window.location.host });
  return (
    <div className="shrink-0 flex items-center gap-2.5 px-3 py-2.5">
      <span className="grid h-7 w-7 shrink-0 place-items-center rounded-full bg-elevated text-ink-sidebar-active" aria-hidden="true">
        <Laptop className="h-3.5 w-3.5" strokeWidth={1.6} />
      </span>
      <span className="min-w-0 flex-1">
        <span className="block truncate text-sm text-ink-sidebar-active">{t("nav.localProfile")}</span>
        <span className="block truncate text-xs text-ink-muted" title={where}>{where}</span>
      </span>
      {SIDEBAR_FOOTER_TOOLS.map((tool) => (
        <tool.button
          key={tool.id}
          tool={tool}
          active={activeDrawer === tool.id}
          tooltipSide="top"
          onClick={() => {
            beforeOpen();
            toggleDrawerTool(tool.id);
          }}
        />
      ))}
    </div>
  );
}
