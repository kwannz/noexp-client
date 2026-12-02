import React, { useCallback, useEffect, useRef, useState } from "react";
import { AlertTriangle, Check, X } from "lucide-react";
import { useI18n } from "@/core/i18n";
import { cn } from "@/ui/utils";

// --- Button ---
export interface ButtonProps
  extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: "default" | "ghost" | "outline" | "accent" | "danger";
  size?: "xs" | "sm" | "md" | "icon";
}

export const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(
  ({ className, variant = "default", size = "md", ...props }, ref) => {
    return (
      <button
        ref={ref}
        className={cn(
          "inline-flex items-center justify-center gap-1.5 rounded-[6px] font-medium transition-[background-color,border-color,color,opacity,transform] duration-fast ease-spring active:scale-[0.97] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-accent-warm disabled:pointer-events-none disabled:opacity-45 select-none",
          {
            "bg-elevated text-ink-primary border border-hairline hover:border-strong":
              variant === "default",
            "bg-transparent text-ink-secondary hover:bg-subtle hover:text-ink-primary":
              variant === "ghost",
            "bg-transparent text-ink-primary border border-hairline hover:bg-subtle hover:border-strong":
              variant === "outline",
            "bg-accent-warm text-accent-warm-ink hover:opacity-90 font-semibold":
              variant === "accent",
            "bg-[var(--accent-rose-soft)] text-accent-rose border border-accent-rose/35 hover:border-accent-rose/60":
              variant === "danger",
          },
          {
            "h-6 px-2 text-[11px]": size === "xs",
            "h-7 px-2.5 text-xs": size === "sm",
            "h-8 px-3 text-[13px]": size === "md",
            "h-7 w-7 p-0": size === "icon",
          },
          className,
        )}
        {...props}
      />
    );
  },
);
Button.displayName = "Button";

// --- Badge ---
export interface BadgeProps extends React.HTMLAttributes<HTMLSpanElement> {
  variant?: "neutral" | "warm" | "cool" | "emerald" | "danger";
}

export function Badge({
  className,
  variant = "neutral",
  ...props
}: BadgeProps) {
  return (
    <span
      className={cn(
        "inline-flex items-center gap-1 rounded-[5px] px-1.5 py-0.5 text-[10.5px] font-medium leading-none tracking-tight border whitespace-nowrap",
        {
          "bg-subtle text-ink-secondary border-hairline": variant === "neutral",
          "bg-[var(--accent-warm-soft)] text-accent-warm border-accent-warm/30":
            variant === "warm",
          "bg-[var(--accent-cool-soft)] text-accent-cool border-accent-cool/30":
            variant === "cool",
          "bg-[var(--accent-emerald-soft)] text-accent-emerald border-accent-emerald/30":
            variant === "emerald",
          "bg-[var(--accent-rose-soft)] text-accent-rose border-accent-rose/35":
            variant === "danger",
        },
        className,
      )}
      {...props}
    />
  );
}

// --- InlineNotice ---
// One success/error banner for drawers and tabs. The ARIA role follows the
// tone: success is a polite `status`, error is an assertive `alert`.
export interface InlineNoticeProps {
  tone: "success" | "error";
  children: React.ReactNode;
}

export function InlineNotice({ tone, children }: InlineNoticeProps) {
  const success = tone === "success";
  const Icon = success ? Check : AlertTriangle;
  return (
    <div
      role={success ? "status" : "alert"}
      className={cn(
        "flex gap-2 rounded-xl border px-3 py-2 text-xs",
        success
          ? "items-center border-accent-emerald/35 bg-[var(--accent-emerald-soft)] text-accent-emerald"
          : "items-start border-accent-rose/35 bg-[var(--accent-rose-soft)] text-accent-rose",
      )}
    >
      <Icon className={cn("h-3.5 w-3.5 shrink-0", !success && "mt-0.5")} />
      <span>{children}</span>
    </div>
  );
}

// --- Switch ---
export interface SwitchProps {
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
  disabled?: boolean;
  label?: string;
}

export function Switch({
  checked,
  onCheckedChange,
  disabled,
  label,
}: SwitchProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onCheckedChange(!checked)}
      className={cn(
        "relative inline-flex h-[18px] w-[32px] shrink-0 cursor-pointer items-center rounded-full border transition-colors duration-base ease-spring active:scale-[0.96] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-accent-warm disabled:opacity-40",
        checked
          ? "bg-accent-warm border-accent-warm"
          : "bg-elevated border-strong",
      )}
    >
      <span
        className={cn(
          "pointer-events-none block h-3 w-3 rounded-full shadow-sm transition-transform duration-base ease-spring",
          checked
            ? "translate-x-[15px] bg-accent-warm-ink"
            : "translate-x-[2px] bg-ink-secondary",
        )}
      />
    </button>
  );
}

// --- Sliding SegmentedControl (GPU translateX pill indicator) ---
export interface SegmentedOption<T extends string> {
  value: T;
  label: string;
  icon?: React.ReactNode;
  dotColor?: string;
  dotPulse?: boolean;
}

export function SegmentedControl<T extends string>({
  options,
  value,
  active = true,
  iconOnly = false,
  onChange,
  size = "sm",
  className,
}: {
  options: SegmentedOption<T>[];
  value: T;
  active?: boolean;
  iconOnly?: boolean;
  onChange: (next: T) => void;
  size?: "xs" | "sm";
  className?: string;
}) {
  const activeIdx = Math.max(
    0,
    options.findIndex((o) => o.value === value),
  );
  const count = Math.max(1, options.length);

  return (
    <div
      className={cn(
        "relative inline-grid items-center rounded-[6px] bg-surface border border-hairline p-0.5 select-none",
        className,
      )}
      style={{ gridTemplateColumns: `repeat(${count}, minmax(0, 1fr))` }}
    >
      <span
        aria-hidden="true"
        className={cn(
          "pointer-events-none absolute top-0.5 bottom-0.5 left-0.5 rounded-[4px] bg-elevated border border-hairline shadow-sm transition-[transform,opacity] duration-base ease-spring",
          active ? "opacity-100" : "opacity-0",
        )}
        style={{
          width: `calc((100% - 4px) / ${count})`,
          transform: `translateX(${activeIdx * 100}%)`,
        }}
      />

      {options.map((opt) => {
        const isSelected = active && opt.value === value;
        return (
          <button
            key={opt.value}
            type="button"
            onClick={() => onChange(opt.value)}
            aria-pressed={isSelected}
            title={iconOnly && opt.icon ? opt.label : undefined}
            className={cn(
              "relative z-10 inline-flex min-w-0 overflow-hidden items-center justify-center gap-1.5 rounded-[4px] font-medium transition-colors duration-fast active:scale-[0.97] whitespace-nowrap",
              size === "xs" ? "h-6 px-2 text-[11px]" : "h-7 px-2.5 text-[12px]",
              isSelected
                ? "text-ink-primary"
                : "text-ink-secondary hover:text-ink-primary",
            )}
          >
            {opt.icon}
            <span className={iconOnly && opt.icon ? "sr-only" : undefined}>{opt.label}</span>
            {opt.dotColor && (
              <span
                className={cn(
                  "h-1.5 w-1.5 rounded-full shrink-0",
                  opt.dotColor,
                  opt.dotPulse && "animate-pulse",
                )}
              />
            )}
          </button>
        );
      })}
    </div>
  );
}

// --- Tooltip (controlled hover/focus; unmounted when closed so it can NEVER stick across HMR/clicks/theme toggles) ---
export function Tooltip({
  label,
  children,
  side = "bottom",
  align = "center",
}: {
  label: string;
  children: React.ReactNode;
  side?: "top" | "bottom";
  align?: "center" | "start" | "end";
}) {
  const [open, setOpen] = useState(false);
  const timerRef = useRef<number | null>(null);
  const suppressUntilLeaveRef = useRef(false);

  const clearTimer = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const hide = useCallback(() => {
    clearTimer();
    setOpen(false);
  }, [clearTimer]);

  const scheduleShow = useCallback(() => {
    if (suppressUntilLeaveRef.current) return;
    clearTimer();
    timerRef.current = window.setTimeout(() => {
      if (!suppressUntilLeaveRef.current) {
        setOpen(true);
      }
      timerRef.current = null;
    }, 240);
  }, [clearTimer]);

  useEffect(() => {
    if (!open) return;
    const onGlobalDismiss = () => hide();
    window.addEventListener("blur", onGlobalDismiss);
    window.addEventListener("scroll", onGlobalDismiss, true);
    window.addEventListener("keydown", onGlobalDismiss);
    return () => {
      window.removeEventListener("blur", onGlobalDismiss);
      window.removeEventListener("scroll", onGlobalDismiss, true);
      window.removeEventListener("keydown", onGlobalDismiss);
    };
  }, [open, hide]);

  useEffect(() => () => clearTimer(), [clearTimer]);

  return (
    <span
      className="relative inline-flex"
      onPointerEnter={(e) => {
        if (e.pointerType !== "touch") {
          suppressUntilLeaveRef.current = false;
          scheduleShow();
        }
      }}
      onPointerLeave={() => {
        suppressUntilLeaveRef.current = false;
        hide();
      }}
      onPointerDown={() => {
        suppressUntilLeaveRef.current = true;
        hide();
      }}
      onClick={() => {
        suppressUntilLeaveRef.current = true;
        hide();
      }}
      onFocus={(e) => {
        // Show only for keyboard navigation (:focus-visible), never after mouse click
        const target = e.target as HTMLElement | null;
        if (target && typeof target.matches === "function" && target.matches(":focus-visible")) {
          scheduleShow();
        }
      }}
      onBlur={hide}
    >
      {children}
      {open && (
        <span
          role="tooltip"
          className={cn(
            "pointer-events-none absolute z-[65]",
            side === "top" ? "bottom-full mb-1.5" : "top-full mt-1.5",
            align === "center" && "left-1/2 -translate-x-1/2",
            align === "start" && "left-0",
            align === "end" && "right-0",
          )}
        >
          <span className="block whitespace-nowrap rounded-lg bg-surface px-2.5 py-1 text-[11px] font-medium text-ink-primary border border-strong shadow-popover animate-surface-enter">
            {label}
          </span>
        </span>
      )}
    </span>
  );
}

// --- Reduced-Motion Detection & Animated Mount Hook ---
export function prefersReducedMotion(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

export interface AnimatedMountTransitionParams {
  open: boolean;
  exitMs: number;
  reducedMotion: boolean;
  setMounted: (mounted: boolean) => void;
  setVisible: (visible: boolean) => void;
  scheduleFrame?: (cb: () => void) => number;
  cancelFrame?: (id: number) => void;
  scheduleTimeout?: (cb: () => void, ms: number) => number;
  cancelTimeout?: (id: number) => void;
}

export function runAnimatedMountEffect({
  open,
  exitMs,
  reducedMotion,
  setMounted,
  setVisible,
  scheduleFrame = (cb) => requestAnimationFrame(cb),
  cancelFrame = (id) => cancelAnimationFrame(id),
  scheduleTimeout = (cb, ms) => window.setTimeout(cb, ms),
  cancelTimeout = (id) => window.clearTimeout(id),
}: AnimatedMountTransitionParams): () => void {
  if (open) {
    setMounted(true);
    if (reducedMotion) {
      setVisible(true);
      return () => {};
    }
    let raf2 = 0;
    const raf1 = scheduleFrame(() => {
      raf2 = scheduleFrame(() => setVisible(true));
    });
    return () => {
      cancelFrame(raf1);
      cancelFrame(raf2);
    };
  }

  setVisible(false);
  if (reducedMotion || exitMs <= 0) {
    setMounted(false);
    return () => {};
  }
  const timer = scheduleTimeout(() => setMounted(false), exitMs);
  return () => cancelTimeout(timer);
}

function useAnimatedMount(open: boolean, exitMs: number) {
  const [mounted, setMounted] = useState(open);
  const [visible, setVisible] = useState(() => open && prefersReducedMotion());

  useEffect(() => {
    return runAnimatedMountEffect({
      open,
      exitMs,
      reducedMotion: prefersReducedMotion(),
      setMounted,
      setVisible,
    });
  }, [open, exitMs]);

  return { mounted, visible };
}

// --- Focus return (UX-01): a closed surface hands keyboard focus back to whatever opened it ---
/**
 * While `open`, remembers the element that had focus when the surface opened. When it closes
 * with focus inside it (or already lost to the page body), focus returns to that opener if it is
 * still shown (or to its re-rendered replacement with the same test id or id), otherwise to
 * `fallback()`. Focus the user moved elsewhere on purpose is left alone.
 */
export function useReturnFocus(
  open: boolean,
  containerRef: React.RefObject<HTMLElement | null>,
  fallback?: () => HTMLElement | null,
) {
  const fallbackRef = useRef(fallback);
  fallbackRef.current = fallback;
  useEffect(() => {
    if (!open || typeof document === "undefined") return;
    const opener = document.activeElement instanceof HTMLElement && !containerRef.current?.contains(document.activeElement)
      ? document.activeElement
      : null;
    // A re-render can replace the opener with an equivalent node; find it again by its stable name.
    const openerSelector = opener?.dataset.testid ? `[data-testid="${CSS.escape(opener.dataset.testid)}"]`
      : opener?.id ? `#${CSS.escape(opener.id)}` : null;
    return () => {
      const container = containerRef.current;
      const active = document.activeElement;
      if (active && active !== document.body && !container?.contains(active)) return;
      const shown = (el: HTMLElement | null | undefined): el is HTMLElement =>
        Boolean(el?.isConnected && !container?.contains(el) && el.getClientRects().length > 0 && !el.closest("[inert]"));
      // Closing can hide the surface in the same frame; focus once the new layout is committed.
      requestAnimationFrame(() => {
        const now = document.activeElement;
        if (now && now !== document.body && !containerRef.current?.contains(now)) return;
        const replacement = openerSelector ? document.querySelector<HTMLElement>(openerSelector) : null;
        const target = shown(opener) ? opener : shown(replacement) ? replacement : fallbackRef.current?.();
        if (shown(target)) target.focus({ preventScroll: true });
      });
    };
  }, [open, containerRef]);
}

// --- Focus Trap & Restore Hook (U-12: accessible Dialog & Drawer focus management) ---
const FOCUSABLE_SELECTOR =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

function useFocusTrap(
  open: boolean,
  containerRef: React.RefObject<HTMLDivElement | null>,
  onClose: (() => void) | undefined,
) {
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  useReturnFocus(open, containerRef);

  useEffect(() => {
    if (!open || typeof document === "undefined") return;
    // An animated surface mounts its container a frame or two after `open`; wait for it.
    let raf = 0;
    let frames = 0;
    const focusInside = () => {
      const container = containerRef.current;
      if (!container) {
        if (frames++ < 10) raf = requestAnimationFrame(focusInside);
        return;
      }
      if (container.contains(document.activeElement)) return;
      const first = container.querySelector<HTMLElement>(FOCUSABLE_SELECTOR);
      (first ?? container).focus({ preventScroll: true });
    };
    raf = requestAnimationFrame(focusInside);

    const onKeyDown = (e: KeyboardEvent) => {
      const container = containerRef.current;
      if (!container) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onCloseRef.current?.();
        return;
      }
      if (e.key !== "Tab") return;
      const nodes = Array.from(
        container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR),
      ).filter((el) => el.offsetParent !== null || el === document.activeElement);
      if (nodes.length === 0) {
        e.preventDefault();
        container.focus({ preventScroll: true });
        return;
      }
      const first = nodes[0];
      const last = nodes[nodes.length - 1];
      const active = document.activeElement as HTMLElement | null;
      if (e.shiftKey) {
        if (!active || active === first || !container.contains(active)) {
          e.preventDefault();
          last.focus({ preventScroll: true });
        }
      } else if (!active || active === last || !container.contains(active)) {
        e.preventDefault();
        first.focus({ preventScroll: true });
      }
    };

    document.addEventListener("keydown", onKeyDown, true);
    return () => {
      cancelAnimationFrame(raf);
      document.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open, containerRef]);
}

// --- Dialog / Modal (z-[60], above TopNav) ---
// Without `onClose` the dialog cannot be dismissed: Escape and backdrop clicks
// do nothing. Pass `undefined` while busy to block closing for that time.
export function Dialog({
  open,
  onClose,
  children,
  className,
  overlayClassName,
  ariaLabel,
}: {
  open: boolean;
  onClose: (() => void) | undefined;
  children: React.ReactNode;
  className?: string;
  overlayClassName?: string;
  ariaLabel?: string;
}) {
  const { mounted, visible } = useAnimatedMount(open, 200);
  const dialogRef = useRef<HTMLDivElement>(null);
  useFocusTrap(open, dialogRef, onClose);

  if (!mounted) return null;

  return (
    <div
      className={cn(
        "fixed inset-0 z-[60] flex items-start justify-center bg-[var(--bg-backdrop)] backdrop-blur-[3px] pt-[11vh] px-4 transition-opacity duration-base ease-apple-out",
        visible ? "opacity-100" : "opacity-0 pointer-events-none",
        overlayClassName,
      )}
      onMouseDown={(e) => {
        if (onClose && e.target === e.currentTarget) onClose();
      }}
    >
      <div
        ref={dialogRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-label={ariaLabel}
        className={cn(
          "w-full max-w-[560px] overflow-hidden rounded-xl bg-surface border border-hairline shadow-popover transition-[transform,opacity] duration-panel ease-spring focus:outline-none",
          visible
            ? "opacity-100 translate-y-0 scale-100"
            : "opacity-0 translate-y-1.5 scale-[0.97]",
          className,
        )}
      >
        {children}
      </div>
    </div>
  );
}

// --- Single Shared Drawer Backdrop (M12 #6: prevents double-backdrop darkening on drawer switches) ---
export function DrawerBackdrop({
  open,
  onClose,
}: {
  open: boolean;
  onClose: () => void;
}) {
  const { mounted, visible } = useAnimatedMount(open, 200);
  if (!mounted) return null;

  return (
    <div
      data-testid="drawer-backdrop"
      aria-hidden="true"
      onMouseDown={onClose}
      className={cn(
        "fixed top-[52px] inset-x-0 bottom-0 z-[39] bg-[var(--bg-backdrop)] backdrop-blur-[2px] transition-opacity duration-base ease-apple-out",
        visible ? "opacity-100" : "opacity-0 pointer-events-none",
      )}
    />
  );
}

// --- Slide-over Drawer / Sheet (anchored below TopNav at top-[52px] z-40; backdrop owned by single DrawerBackdrop) ---
export function Drawer({
  open,
  onClose,
  title,
  subtitle,
  children,
  widthClass = "w-full sm:w-[440px]",
}: {
  open: boolean;
  onClose: () => void;
  title: string;
  subtitle?: string;
  children: React.ReactNode;
  widthClass?: string;
}) {
  const { t } = useI18n();
  const { mounted, visible } = useAnimatedMount(open, 240);
  const drawerRef = useRef<HTMLDivElement>(null);
  useFocusTrap(open, drawerRef, onClose);

  if (!mounted) return null;

  return (
    <div
      className={cn(
        "fixed top-[52px] inset-x-0 bottom-0 z-40 flex justify-end pointer-events-none transition-opacity duration-base ease-apple-out",
        visible ? "opacity-100" : "opacity-0",
      )}
    >
      <div
        ref={drawerRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        className={cn(
          "pointer-events-auto flex h-full max-w-[100vw] flex-col bg-surface border-l border-hairline shadow-popover transition-transform duration-panel ease-spring focus:outline-none",
          visible ? "translate-x-0" : "translate-x-full",
          widthClass,
        )}
      >
        <div className="flex items-center justify-between px-5 py-4 border-b border-hairline">
          <div className="min-w-0 pr-2">
            <h2 className="text-[14px] font-semibold text-ink-primary tracking-tight truncate">
              {title}
            </h2>
            {subtitle && (
              <p className="text-[12px] text-ink-muted mt-0.5 truncate">
                {subtitle}
              </p>
            )}
          </div>
          <Button
            variant="ghost"
            size="icon"
            onClick={onClose}
            aria-label={t("common.close")}
          >
            <X className="h-4 w-4" />
          </Button>
        </div>
        <div className="flex-1 overflow-y-auto px-5 py-4">{children}</div>
      </div>
    </div>
  );
}
