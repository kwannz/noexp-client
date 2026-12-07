/**
 * 职责：应用共享基础 UI 组件集（`Button`、`Badge`、`InlineNotice`、`Switch`、`Meter`、`SegmentedControl`、`Tooltip`、`Dialog`、`Drawer` 及焦点陷阱/归还钩子）。
 * 边界与依赖：归属 `src/ui/` 底层视觉原语层，仅依赖 `@/core/i18n`、`./motion`、`./utils` 与 `react-dom` 的 portal。
 * 核心不变量/约束：弹层按 LIFO 栈只让最上层处理 Escape/Tab；关闭时焦点归还，开场元素失效则落回外层弹层；零 `as` 断言与零 `transition-all`。
 */
import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { AlertTriangle, Check, ChevronDown, X } from "lucide-react";
import { useI18n } from "@/core/i18n";
import { exitingAttrs, PRESS_TRANSITION, usePresence } from "@/ui/motion";
import { isImeComposing } from "@/ui/ime";
import { cn } from "@/ui/utils";

const modalStack: Array<{ token: symbol; containerRef: React.RefObject<HTMLDivElement | null> }> = [];

export interface ButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: "default" | "ghost" | "outline" | "accent" | "danger";
  size?: "xs" | "sm" | "md" | "icon";
}

const BUTTON_VARIANTS: Record<NonNullable<ButtonProps["variant"]>, string> = {
  default: "bg-elevated text-ink-primary border border-hairline hover:border-strong",
  ghost: "bg-transparent text-ink-secondary hover:bg-subtle hover:text-ink-primary",
  outline: "bg-transparent text-ink-primary border border-hairline hover:bg-subtle hover:border-strong",
  accent: "bg-primary text-primary-ink hover:opacity-90 font-semibold",
  danger: "bg-[var(--accent-rose-soft)] text-accent-rose border border-accent-rose/35 hover:border-accent-rose/60",
};

const BUTTON_SIZES: Record<NonNullable<ButtonProps["size"]>, string> = {
  xs: "h-6 px-2 text-[11px]",
  sm: "h-7 px-2.5 text-xs",
  md: "h-8 px-3 text-[13px]",
  icon: "h-7 w-7 p-0",
};

export const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(
  ({ className, variant = "default", size = "md", ...props }, ref) => (
    <button ref={ref} {...props} className={cn(
      PRESS_TRANSITION,
      "inline-flex items-center justify-center gap-1.5 rounded-[6px] font-medium duration-fast ease-spring active:scale-[0.97] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-primary disabled:pointer-events-none disabled:opacity-45 select-none",
      BUTTON_VARIANTS[variant],
      BUTTON_SIZES[size],
      className,
    )} />
  ),
);
Button.displayName = "Button";

export interface BadgeProps extends React.HTMLAttributes<HTMLSpanElement> {
  variant?: "neutral" | "warm" | "cool" | "emerald" | "danger";
}

const BADGE_VARIANTS: Record<NonNullable<BadgeProps["variant"]>, string> = {
  neutral: "bg-subtle text-ink-secondary border-hairline",
  warm: "bg-[var(--accent-warm-soft)] text-accent-warm border-accent-warm/30",
  cool: "bg-[var(--accent-cool-soft)] text-accent-cool border-accent-cool/30",
  emerald: "bg-[var(--accent-emerald-soft)] text-accent-emerald border-accent-emerald/30",
  danger: "bg-[var(--accent-rose-soft)] text-accent-rose border-accent-rose/35",
};

export function Badge({ className, variant = "neutral", ...props }: BadgeProps) {
  return (
    <span {...props} className={cn(
      "inline-flex items-center gap-1 rounded-[5px] px-1.5 py-0.5 text-[10.5px] font-medium leading-none tracking-tight border whitespace-nowrap",
      BADGE_VARIANTS[variant],
      className,
    )} />
  );
}

export interface InlineNoticeProps {
  tone: "success" | "error";
  children: React.ReactNode;
  action?: React.ReactNode;
}

export function InlineNotice({ tone, children, action }: InlineNoticeProps) {
  const success = tone === "success";
  const Icon = success ? Check : AlertTriangle;
  return (
    <div role={success ? "status" : "alert"} className={cn(
      "flex gap-2 rounded-xl border px-3 py-2 text-xs",
      success ? "items-center border-accent-emerald/35 bg-[var(--accent-emerald-soft)] text-accent-emerald"
        : "items-start border-accent-rose/35 bg-[var(--accent-rose-soft)] text-accent-rose",
    )}>
      <Icon className={cn("h-3.5 w-3.5 shrink-0", !success && "mt-0.5")} />
      <span>{children}</span>
      {action && <span className="ml-auto shrink-0">{action}</span>}
    </div>
  );
}

export interface SelectProps extends React.SelectHTMLAttributes<HTMLSelectElement> {
  wrapperClassName?: string;
}

export const Select = React.forwardRef<HTMLSelectElement, SelectProps>(
  ({ className, wrapperClassName, children, disabled, ...props }, ref) => (
    <span className={cn("relative inline-flex items-center", wrapperClassName)}>
      <select
        ref={ref}
        disabled={disabled}
        {...props}
        className={cn(
          "h-8 w-full appearance-none rounded-lg border border-hairline bg-surface pl-2.5 pr-8 text-xs text-ink-primary focus:border-strong focus:outline-none disabled:cursor-not-allowed disabled:opacity-50 [&>option]:bg-surface [&>option]:text-ink-primary",
          className,
        )}
      >
        {children}
      </select>
      <ChevronDown
        aria-hidden="true"
        className={cn(
          "pointer-events-none absolute right-2.5 h-3.5 w-3.5 text-ink-muted",
          disabled && "opacity-50",
        )}
      />
    </span>
  ),
);
Select.displayName = "Select";

export interface SwitchProps {
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
  disabled?: boolean;
  label?: string;
}

export function Switch({ checked, onCheckedChange, disabled, label }: SwitchProps) {
  return (
    <button type="button" role="switch" aria-checked={checked} aria-label={label} disabled={disabled}
      onClick={() => onCheckedChange(!checked)}
      className={cn(
        "relative inline-flex h-[18px] w-[32px] shrink-0 cursor-pointer items-center rounded-full border transition-colors duration-base ease-spring active:scale-[0.96] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-primary disabled:opacity-40",
        checked ? "bg-primary border-primary" : "bg-elevated border-strong",
      )}>
      <span className={cn(
        "pointer-events-none block h-3 w-3 rounded-full shadow-sm transition-transform duration-base ease-spring",
        checked ? "translate-x-[15px] bg-primary-ink" : "translate-x-[2px] bg-ink-secondary",
      )} />
    </button>
  );
}

export interface MeterSegment {
  pct: number;
  className: string;
}

export function Meter({ segments, className = "h-1.5" }: { segments: MeterSegment[]; className?: string }) {
  let offset = 0;
  return (
    <div className={cn("relative w-full overflow-hidden rounded-full bg-subtle", className)}>
      {segments.map((segment, index) => {
        const pct = Math.min(Math.max(segment.pct, 0), 100 - offset);
        const start = offset;
        offset += pct;
        return (
          <div key={index} data-meter-pct={pct}
            className={cn("absolute inset-0 origin-left transition-transform duration-base ease-apple-out", segment.className)}
            style={{ transform: `translateX(${start}%) scaleX(${pct / 100})` }} />
        );
      })}
    </div>
  );
}

export interface SegmentedOption<T extends string> {
  value: T;
  label: string;
  icon?: React.ReactNode;
  dotColor?: string;
  dotPulse?: boolean;
}

export function SegmentedControl<T extends string>({
  options, value, active = true, iconOnly = false, onChange, size = "sm", className,
}: {
  options: SegmentedOption<T>[];
  value: T;
  active?: boolean;
  iconOnly?: boolean;
  onChange: (next: T) => void;
  size?: "xs" | "sm";
  className?: string;
}) {
  const activeIdx = Math.max(0, options.findIndex((o) => o.value === value));
  const count = Math.max(1, options.length);
  return (
    <div className={cn("relative inline-grid items-center rounded-[6px] bg-surface border border-hairline p-0.5 select-none", className)}
      style={{ gridTemplateColumns: `repeat(${count}, minmax(0, 1fr))` }}>
      <span aria-hidden="true"
        className={cn(
          "pointer-events-none absolute top-0.5 bottom-0.5 left-0.5 rounded-[4px] bg-elevated border border-hairline shadow-sm transition-[transform,opacity] duration-base ease-spring",
          active ? "opacity-100" : "opacity-0",
        )}
        style={{ width: `calc((100% - 4px) / ${count})`, transform: `translateX(${activeIdx * 100}%)` }} />
      {options.map((opt) => {
        const isSelected = active && opt.value === value;
        return (
          <button key={opt.value} type="button" onClick={() => onChange(opt.value)} aria-pressed={isSelected}
            title={iconOnly && opt.icon ? opt.label : undefined}
            className={cn(
              "relative z-10 inline-flex min-w-0 overflow-hidden items-center justify-center gap-1.5 rounded-[4px] font-medium transition-colors duration-fast active:scale-[0.97] whitespace-nowrap",
              size === "xs" ? "h-6 px-2 text-[11px]" : "h-7 px-2.5 text-[12px]",
              isSelected ? "text-ink-primary" : "text-ink-secondary hover:text-ink-primary",
            )}>
            {opt.icon}
            <span className={iconOnly && opt.icon ? "sr-only" : undefined}>{opt.label}</span>
            {opt.dotColor && <span className={cn("h-1.5 w-1.5 rounded-full shrink-0", opt.dotColor, opt.dotPulse && "animate-pulse")} />}
          </button>
        );
      })}
    </div>
  );
}

export function Tooltip({
  label, children, side = "bottom", align = "center",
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
      if (!suppressUntilLeaveRef.current) setOpen(true);
      timerRef.current = null;
    }, 240);
  }, [clearTimer]);

  useEffect(() => {
    if (!open) return;
    window.addEventListener("blur", hide);
    window.addEventListener("scroll", hide, true);
    window.addEventListener("keydown", hide);
    return () => {
      window.removeEventListener("blur", hide);
      window.removeEventListener("scroll", hide, true);
      window.removeEventListener("keydown", hide);
    };
  }, [open, hide]);
  useEffect(() => () => clearTimer(), [clearTimer]);

  return (
    <span className="relative inline-flex"
      onPointerEnter={(e) => { if (e.pointerType !== "touch") { suppressUntilLeaveRef.current = false; scheduleShow(); } }}
      onPointerLeave={() => { suppressUntilLeaveRef.current = false; hide(); }}
      onPointerDown={() => { suppressUntilLeaveRef.current = true; hide(); }}
      onClick={() => { suppressUntilLeaveRef.current = true; hide(); }}
      onFocus={(e) => { if (e.target instanceof HTMLElement && typeof e.target.matches === "function" && e.target.matches(":focus-visible")) scheduleShow(); }}
      onBlur={hide}>
      {children}
      {open && (
        <span role="tooltip" className={cn(
          "pointer-events-none absolute z-[65]",
          side === "top" ? "bottom-full mb-1.5" : "top-full mt-1.5",
          align === "center" && "left-1/2 -translate-x-1/2",
          align === "start" && "left-0",
          align === "end" && "right-0",
        )}>
          <span className="block whitespace-nowrap rounded-lg bg-surface px-2.5 py-1 text-[11px] font-medium text-ink-primary border border-strong shadow-popover animate-surface-enter">
            {label}
          </span>
        </span>
      )}
    </span>
  );
}

export function useDismissPopover(
  open: boolean,
  onClose: () => void,
  wrapRef: React.RefObject<HTMLElement | null>,
  dismissSignal = false,
) {
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  useEffect(() => {
    if (dismissSignal && open) closeRef.current();
  }, [dismissSignal, open]);
  useEffect(() => {
    if (!open) return;
    const onMouseDown = (e: MouseEvent) => {
      if (e.target instanceof Node && !wrapRef.current?.contains(e.target)) closeRef.current();
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !isImeComposing(e)) { e.preventDefault(); e.stopPropagation(); closeRef.current(); }
    };
    document.addEventListener("mousedown", onMouseDown);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("mousedown", onMouseDown);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open, wrapRef]);
}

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
      ? document.activeElement : null;
    const openerSelector = opener?.dataset.testid ? `[data-testid="${CSS.escape(opener.dataset.testid)}"]`
      : opener?.id ? `#${CSS.escape(opener.id)}` : null;
    return () => {
      const container = containerRef.current;
      const active = document.activeElement;
      if (active && active !== document.body && !container?.contains(active)) return;
      const shown = (el: HTMLElement | null | undefined): el is HTMLElement =>
        Boolean(el?.isConnected && !container?.contains(el) && el.getClientRects().length > 0 && !el.closest("[inert]"));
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

const FOCUSABLE_SELECTOR =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

function useFocusTrap(open: boolean, containerRef: React.RefObject<HTMLDivElement | null>, onClose: (() => void) | undefined) {
  const tokenRef = useRef<symbol | null>(null);
  if (tokenRef.current === null) tokenRef.current = Symbol("modal");
  const token = tokenRef.current;
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  useReturnFocus(open, containerRef, () => {
    for (let index = modalStack.length - 1; index >= 0; index -= 1) {
      const entry = modalStack[index];
      if (entry.token !== token) return entry.containerRef.current ?? null;
    }
    return null;
  });

  useLayoutEffect(() => {
    if (!open || typeof document === "undefined") return;
    modalStack.push({ token, containerRef });
    return () => {
      const index = modalStack.findIndex((entry) => entry.token === token);
      if (index >= 0) modalStack.splice(index, 1);
    };
  }, [open, token, containerRef]);

  useEffect(() => {
    if (!open || typeof document === "undefined") return;
    let raf = 0;
    let frames = 0;
    const isTop = () => modalStack[modalStack.length - 1]?.token === token;
    const focusInside = () => {
      if (!isTop()) return;
      const container = containerRef.current;
      if (!container) {
        if (frames++ < 10) raf = requestAnimationFrame(focusInside);
        return;
      }
      if (!container.contains(document.activeElement)) {
        (container.querySelector<HTMLElement>(FOCUSABLE_SELECTOR) ?? container).focus({ preventScroll: true });
      }
    };
    raf = requestAnimationFrame(focusInside);

    const onKeyDown = (e: KeyboardEvent) => {
      if (!isTop()) return;
      const container = containerRef.current;
      if (!container) return;
      if (isImeComposing(e)) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onCloseRef.current?.();
        return;
      }
      if (e.key !== "Tab") return;
      const nodes = Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR))
        .filter((el) => el.offsetParent !== null || el === document.activeElement);
      if (nodes.length === 0) {
        e.preventDefault();
        container.focus({ preventScroll: true });
        return;
      }
      const first = nodes[0];
      const last = nodes[nodes.length - 1];
      const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      if (e.shiftKey && (!active || active === first || !container.contains(active))) {
        e.preventDefault();
        last.focus({ preventScroll: true });
      } else if (!e.shiftKey && (!active || active === last || !container.contains(active))) {
        e.preventDefault();
        first.focus({ preventScroll: true });
      }
    };

    document.addEventListener("keydown", onKeyDown, true);
    return () => {
      cancelAnimationFrame(raf);
      document.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open, containerRef, token]);
}

export function Dialog({
  open, onClose, children, className, overlayClassName, ariaLabel,
}: {
  open: boolean;
  onClose: (() => void) | undefined;
  children: React.ReactNode;
  className?: string;
  overlayClassName?: string;
  ariaLabel?: string;
}) {
  const { mounted, visible, exiting } = usePresence(open, "panel");
  const dialogRef = useRef<HTMLDivElement>(null);
  useFocusTrap(open, dialogRef, onClose);
  if (!mounted) return null;

  const node = (
    <div onMouseDown={(e) => {
      if (e.target !== e.currentTarget) return;
      e.stopPropagation();
      onClose?.();
    }}
      className={cn(
        "fixed inset-0 z-[60] flex items-start justify-center bg-[var(--bg-backdrop)] backdrop-blur-[3px] pt-[11vh] px-4 transition-opacity duration-base ease-apple-out",
        visible ? "opacity-100" : "opacity-0 pointer-events-none",
        overlayClassName,
      )}>
      <div ref={dialogRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={ariaLabel} {...exitingAttrs(exiting)}
        className={cn(
          "w-full max-w-[560px] overflow-hidden rounded-xl bg-surface border border-hairline shadow-popover transition-[transform,opacity] duration-panel ease-spring focus:outline-none",
          visible ? "opacity-100 translate-y-0 scale-100" : "opacity-0 translate-y-1.5 scale-[0.97]",
          className,
        )}>
        {children}
      </div>
    </div>
  );
  return typeof document !== "undefined" && document.body ? createPortal(node, document.body) : node;
}

export function DrawerBackdrop({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { mounted, visible } = usePresence(open, "base");
  if (!mounted) return null;
  return (
    <div data-testid="drawer-backdrop" aria-hidden="true" onMouseDown={onClose}
      className={cn(
        "fixed top-12 inset-x-0 bottom-0 z-[39] bg-[var(--bg-backdrop)] backdrop-blur-[2px] transition-opacity duration-base ease-apple-out",
        visible ? "opacity-100" : "opacity-0 pointer-events-none",
      )} />
  );
}

export function Drawer({
  open, onClose, title, subtitle, children, widthClass = "w-full sm:w-[440px]",
}: {
  open: boolean;
  onClose: () => void;
  title: string;
  subtitle?: string;
  children: React.ReactNode;
  widthClass?: string;
}) {
  const { t } = useI18n();
  const { mounted, visible, exiting } = usePresence(open, "panel");
  const drawerRef = useRef<HTMLDivElement>(null);
  useFocusTrap(open, drawerRef, onClose);
  if (!mounted) return null;

  return (
    <div className={cn(
      "fixed top-12 inset-x-0 bottom-0 z-40 flex justify-end pointer-events-none transition-opacity duration-base ease-apple-out",
      visible ? "opacity-100" : "opacity-0",
    )}>
      <div ref={drawerRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={title} {...exitingAttrs(exiting)}
        className={cn(
          "flex h-full max-w-[100vw] flex-col bg-surface border-l border-hairline shadow-popover transition-transform duration-panel ease-spring focus:outline-none",
          exiting ? "pointer-events-none" : "pointer-events-auto",
          visible ? "translate-x-0" : "translate-x-full",
          widthClass,
        )}>
        <div className="flex items-center justify-between px-5 py-4 border-b border-hairline">
          <div className="min-w-0 pr-2">
            <h2 className="text-[14px] font-semibold text-ink-primary tracking-tight truncate">{title}</h2>
            {subtitle && <p className="text-[12px] text-ink-muted mt-0.5 truncate">{subtitle}</p>}
          </div>
          <Button variant="ghost" size="icon" onClick={onClose} aria-label={t("common.close")}>
            <X className="h-4 w-4" />
          </Button>
        </div>
        <div className="flex-1 overflow-y-auto px-5 py-4">{children}</div>
      </div>
    </div>
  );
}
