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
import { useEffect, useState, useSyncExternalStore } from "react";
import { logWarn } from "@/core/log";
import { subscribeMediaQuery } from "@/core/mediaQuery";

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

/** An exiting surface leaves the tab order and the accessibility tree. */
export function exitingAttrs(exiting: boolean): Record<string, string | boolean> {
  return exiting ? { inert: "", "aria-hidden": true } : {};
}

