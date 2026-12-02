// One change listener per media query for the whole app. Theme (prefers-color-scheme)
// and motion (prefers-reduced-motion) subscribe here, so an OS setting change reaches
// every open component at once, including a drawer or dialog that is already open.

interface QueryEntry {
  listeners: Set<() => void>;
  detach: () => void;
}

const entries = new Map<string, QueryEntry>();

type LegacyMediaQueryList = MediaQueryList & {
  addListener?: (cb: () => void) => void;
  removeListener?: (cb: () => void) => void;
};

/**
 * Calls `onChange` whenever `query` starts or stops matching. Returns the unsubscribe
 * function. Where the platform has no `matchMedia` there is nothing that can change.
 */
export function subscribeMediaQuery(query: string, onChange: () => void): () => void {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return () => {};
  }
  let entry = entries.get(query);
  if (!entry) {
    const list = window.matchMedia(query) as LegacyMediaQueryList;
    const listeners = new Set<() => void>();
    const notify = () => {
      for (const listener of [...listeners]) listener();
    };
    let detach: () => void;
    if (typeof list.addEventListener === "function") {
      list.addEventListener("change", notify);
      detach = () => list.removeEventListener("change", notify);
    } else {
      // Older WebKit WebViews only offer addListener/removeListener.
      list.addListener?.(notify);
      detach = () => list.removeListener?.(notify);
    }
    entry = { listeners, detach };
    entries.set(query, entry);
  }
  const current = entry;
  current.listeners.add(onChange);
  return () => {
    current.listeners.delete(onChange);
    if (current.listeners.size === 0) {
      current.detach();
      entries.delete(query);
    }
  };
}
