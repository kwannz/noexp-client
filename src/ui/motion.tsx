/**
 * 职责：共享动效原语与进退场挂载管理（`usePresence`、`usePresentValue`、`usePresenceList` 与 `prefers-reduced-motion` 实时订阅）。
 * 边界与依赖：归属 `src/ui/`，读取 `src/index.css` 的 `--dur-*` 令牌并依赖 `@/core/mediaQuery` 与 `@/core/log`。
 * 核心不变量/约束：动效可随时中断重入；退场元素立即 `inert` 不阻断底层交互；系统开启减少动画时零延迟。
 */
import { useEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { logWarn } from "@/core/log";
import { subscribeMediaQuery } from "@/core/mediaQuery";
import { cn } from "@/ui/utils";

export const PRESS_TRANSITION = "transition-[background-color,border-color,color,opacity,transform]";
const REDUCED_MOTION_QUERY = "(prefers-reduced-motion: reduce)";

export function prefersReducedMotion(): boolean {
  return typeof window !== "undefined" && typeof window.matchMedia === "function" && window.matchMedia(REDUCED_MOTION_QUERY).matches;
}

const subscribeReducedMotion = (onChange: () => void): (() => void) => subscribeMediaQuery(REDUCED_MOTION_QUERY, onChange);
const useReducedMotion = (): boolean => useSyncExternalStore(subscribeReducedMotion, prefersReducedMotion, prefersReducedMotion);

type MotionToken = "fast" | "base" | "panel";

function motionDurationMs(token: MotionToken): number {
  if (typeof document === "undefined") return 0;
  const raw = getComputedStyle(document.documentElement).getPropertyValue(`--dur-${token}`).trim();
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
  open, exitMs, reducedMotion, setMounted, setVisible,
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
    const raf1 = scheduleFrame(() => { raf2 = scheduleFrame(() => setVisible(true)); });
    return () => { cancelFrame(raf1); cancelFrame(raf2); };
  }
  setVisible(false);
  if (reducedMotion || exitMs <= 0) {
    setMounted(false);
    return () => {};
  }
  const timer = scheduleTimeout(() => setMounted(false), exitMs);
  return () => cancelTimeout(timer);
}

export function usePresence(open: boolean, exit: MotionToken) {
  const reduced = useReducedMotion();
  const [mounted, setMounted] = useState(open);
  const [visible, setVisible] = useState(() => open && reduced);
  useEffect(
    () => runAnimatedMountEffect({ open, exitMs: motionDurationMs(exit), reducedMotion: reduced, setMounted, setVisible }),
    [open, exit, reduced],
  );
  const effectiveMounted = open || (mounted && !reduced);
  return {
    mounted: effectiveMounted,
    visible: open && (visible || reduced),
    exiting: effectiveMounted && !open,
  };
}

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

export function usePresenceList<T>(
  items: readonly T[],
  keyOf: (item: T) => string,
  exit: MotionToken,
): Array<{ key: string; item: T; exiting: boolean }> {
  const reduced = useReducedMotion();
  const [state, setState] = useState<{ prev: readonly T[]; leaving: LeavingItem<T>[] }>(() => ({ prev: items, leaving: [] }));

  let leaving = state.leaving;
  if (state.prev !== items) {
    const live = new Set(items.map(keyOf));
    const until = Date.now() + (reduced ? 0 : motionDurationMs(exit));
    const removed = state.prev.map((item, index) => ({ key: keyOf(item), item, index, until })).filter((e) => !live.has(e.key));
    const removedKeys = new Set(removed.map((e) => e.key));
    leaving = [
      ...state.leaving.filter((e) => !live.has(e.key) && !removedKeys.has(e.key)),
      ...removed,
    ].filter((e) => e.until > Date.now());
    setState({ prev: items, leaving });
  }

  useEffect(() => {
    if (leaving.length === 0) return;
    if (reduced) {
      setState((cur) => ({ ...cur, leaving: [] }));
      return;
    }
    const next = Math.min(...leaving.map((e) => e.until));
    const timer = window.setTimeout(() => {
      const now = Date.now();
      setState((cur) => ({ ...cur, leaving: cur.leaving.filter((e) => e.until > now) }));
    }, Math.max(0, next - Date.now()));
    return () => window.clearTimeout(timer);
  }, [leaving, reduced]);

  const rendered = items.map((item) => ({ key: keyOf(item), item, exiting: false }));
  if (!reduced) {
    for (const entry of [...leaving].sort((a, b) => a.index - b.index)) {
      rendered.splice(Math.min(entry.index, rendered.length), 0, { key: entry.key, item: entry.item, exiting: true });
    }
  }
  return rendered;
}

export function presenceClass(exiting: boolean): string {
  return exiting ? "pointer-events-none opacity-0 -translate-y-1 transition-[opacity,transform] duration-base ease-apple-in" : "animate-surface-enter";
}

export function exitingAttrs(exiting: boolean): Record<string, string | boolean> {
  return exiting ? { inert: "", "aria-hidden": true } : {};
}

export function Presence({ children, className, testId }: { children: ReactNode; className?: string; testId?: string }) {
  const shown = children === null || children === undefined || children === false ? null : children;
  const { value, exiting } = usePresentValue(shown, "base");
  if (value === null) return null;
  return (
    <div data-testid={testId} className={cn(presenceClass(exiting), className)} {...exitingAttrs(exiting)}>
      {value}
    </div>
  );
}
