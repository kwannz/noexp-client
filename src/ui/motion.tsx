// Shared motion vocabulary and presence. Every duration comes from the --dur-*
// tokens in src/index.css; components name the properties they animate (never
// the catch-all transition, which also animates layout properties such as width
// and padding and is rejected by `pnpm check`).
//
// Presence rules, the same for every surface:
// - Interruptible: reopening (or a new value arriving) during an exit cancels the
//   exit and transitions back from wherever the animation is.
// - Actions never wait: callbacks run on the click; an exiting surface is inert
//   and ignores pointer input, so what lies under it is usable at once.
// - Reduced motion (read live from the OS): no enter frames and no exit delay.
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { ReactNode } from "react";
import { logWarn } from "@/core/log";
import { subscribeMediaQuery } from "@/core/mediaQuery";
import { cn } from "@/ui/utils";

/** Press and hover feedback for buttons, chips and selectable rows: colors, opacity and the press scale. */
export const PRESS_TRANSITION =
  "transition-[background-color,border-color,color,opacity,transform]";

const REDUCED_MOTION_QUERY = "(prefers-reduced-motion: reduce)";

export function prefersReducedMotion(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia(REDUCED_MOTION_QUERY).matches
  );
}

function subscribeReducedMotion(onChange: () => void): () => void {
  return subscribeMediaQuery(REDUCED_MOTION_QUERY, onChange);
}

/** The OS reduced-motion setting, updated live while components stay mounted. */
function useReducedMotion(): boolean {
  return useSyncExternalStore(
    subscribeReducedMotion,
    prefersReducedMotion,
    prefersReducedMotion,
  );
}

type MotionToken = "fast" | "base" | "panel";

/**
 * Milliseconds of `--dur-<token>` as the stylesheet defines it. Without the token the
 * matching `duration-<token>` transition is 0s too, so there is nothing to wait for.
 */
function motionDurationMs(token: MotionToken): number {
  if (typeof document === "undefined") return 0;
  const raw = getComputedStyle(document.documentElement)
    .getPropertyValue(`--dur-${token}`)
    .trim();
  if (!raw) return 0;
  const match = /^(\d*\.?\d+)(ms|s)$/.exec(raw);
  if (!match) {
    logWarn("motion", `--dur-${token} is not a duration`, raw);
    return 0;
  }
  return Number(match[1]) * (match[2] === "s" ? 1000 : 1);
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

/**
 * Mount state for a surface with enter and exit transitions. `visible` turns on two
 * frames after mount so the enter transition runs; `exiting` is true while the exit
 * transition plays after `open` went false.
 */
export function usePresence(open: boolean, exit: MotionToken) {
  const reduced = useReducedMotion();
  const [mounted, setMounted] = useState(open);
  const [visible, setVisible] = useState(() => open && reduced);

  useEffect(
    () =>
      runAnimatedMountEffect({
        open,
        exitMs: motionDurationMs(exit),
        reducedMotion: reduced,
        setMounted,
        setVisible,
      }),
    [open, exit, reduced],
  );

  return { mounted: mounted || open, visible, exiting: mounted && !open };
}

/**
 * Keeps the last non-null `value` on screen while it exits. A new value during the
 * exit replaces it at once.
 */
export function usePresentValue<T>(value: T | null, exit: MotionToken) {
  const retained = useRef<T | null>(value);
  if (value !== null) retained.current = value;
  const { mounted, exiting } = usePresence(value !== null, exit);
  return { value: mounted ? retained.current : null, exiting };
}

interface LeavingItem<T> {
  key: string;
  item: T;
  index: number;
  until: number;
}

/**
 * The list as rendered: current items plus removed ones that are still exiting, each
 * at the position it left from. An item that comes back during its exit is live again.
 */
export function usePresenceList<T>(
  items: readonly T[],
  keyOf: (item: T) => string,
  exit: MotionToken,
): Array<{ key: string; item: T; exiting: boolean }> {
  const reduced = useReducedMotion();
  const [state, setState] = useState<{ prev: readonly T[]; leaving: LeavingItem<T>[] }>(
    () => ({ prev: items, leaving: [] }),
  );

  let leaving = state.leaving;
  if (state.prev !== items) {
    const live = new Set(items.map(keyOf));
    const until = Date.now() + (reduced ? 0 : motionDurationMs(exit));
    const removed = state.prev
      .map((item, index) => ({ key: keyOf(item), item, index, until }))
      .filter((entry) => !live.has(entry.key));
    const removedKeys = new Set(removed.map((entry) => entry.key));
    leaving = [
      ...state.leaving.filter((entry) => !live.has(entry.key) && !removedKeys.has(entry.key)),
      ...removed,
    ].filter((entry) => entry.until > Date.now());
    setState({ prev: items, leaving });
  }

  useEffect(() => {
    if (leaving.length === 0) return;
    if (reduced) {
      setState((current) => ({ ...current, leaving: [] }));
      return;
    }
    const next = Math.min(...leaving.map((entry) => entry.until));
    const timer = window.setTimeout(() => {
      const now = Date.now();
      setState((current) => ({
        ...current,
        leaving: current.leaving.filter((entry) => entry.until > now),
      }));
    }, Math.max(0, next - Date.now()));
    return () => window.clearTimeout(timer);
  }, [leaving, reduced]);

  const rendered = items.map((item) => ({ key: keyOf(item), item, exiting: false }));
  for (const entry of [...leaving].sort((a, b) => a.index - b.index)) {
    rendered.splice(Math.min(entry.index, rendered.length), 0, {
      key: entry.key,
      item: entry.item,
      exiting: true,
    });
  }
  return rendered;
}

/** Enter with the shared surface animation; exit by fading and lifting without taking input. */
export function presenceClass(exiting: boolean): string {
  return exiting
    ? "pointer-events-none opacity-0 -translate-y-1 transition-[opacity,transform] duration-base ease-apple-in"
    : "animate-surface-enter";
}

/** An exiting surface leaves the tab order and the accessibility tree. */
export function exitingAttrs(exiting: boolean): Record<string, string | boolean> {
  return exiting ? { inert: "", "aria-hidden": true } : {};
}

/** Wraps a slot that appears and disappears so its last content plays the exit motion. */
export function Presence({
  children,
  className,
  testId,
}: {
  children: ReactNode;
  className?: string;
  testId?: string;
}) {
  const shown =
    children === null || children === undefined || children === false ? null : children;
  const { value, exiting } = usePresentValue(shown, "base");
  if (value === null) return null;
  return (
    <div data-testid={testId} className={cn(presenceClass(exiting), className)} {...exitingAttrs(exiting)}>
      {value}
    </div>
  );
}
