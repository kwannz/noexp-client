import { PRESS_TRANSITION } from "@/ui/motion";
import { cn } from "@/ui/utils";

/**
 * One row of the left sidebar (CREAO-UI-01): 32px high, a 16px line icon and a 14px label in the
 * sidebar ink, the hover and active fills from the theme's sidebar tokens. The New chat row, the
 * tool rows generated from the tool registry and the More row all use it, so they line up.
 */
export function sidebarRowClass(active = false, className?: string) {
  return cn(
    "group flex w-full min-w-0 items-center gap-2.5 h-8 px-2 rounded-md text-sm text-left duration-fast ease-spring",
    "active:scale-[0.99] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
    PRESS_TRANSITION,
    active
      ? "bg-sidebar-active text-ink-sidebar-active font-medium"
      : "text-ink-sidebar hover:bg-sidebar-hover hover:text-ink-sidebar-active",
    className,
  );
}
