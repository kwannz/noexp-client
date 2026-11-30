export interface KeyboardEventLike {
  isComposing?: boolean;
  keyCode?: number;
  which?: number;
  key?: string;
  nativeEvent?: {
    isComposing?: boolean;
    keyCode?: number;
    which?: number;
    key?: string;
  } | null;
}

/**
 * Returns true when a keydown event is part of an active IME composition session.
 * Covers standard `isComposing`, W3C `key === "Process"`, and the macOS WKWebView /
 * Safari composition-confirm quirk where `keyCode === 229` even after `isComposing`
 * flips to false.
 */
export function isImeComposing(event: KeyboardEventLike): boolean {
  const native = event.nativeEvent;
  if (native?.isComposing || event.isComposing) return true;
  if (native?.keyCode === 229 || event.keyCode === 229) return true;
  if (native?.which === 229 || event.which === 229) return true;
  if (native?.key === "Process" || event.key === "Process") return true;
  return false;
}
