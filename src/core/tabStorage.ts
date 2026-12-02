import { logWarn } from "@/core/log";

/**
 * CREAO-11: what this browser tab remembers across a reload of the same tab. Session storage is
 * per tab and gone when the tab closes, so another window or a restart never picks it up. Values
 * are JSON; a value that cannot be read or written is logged and reported to the caller.
 */
export function readTabValue<T>(key: string): T | null {
  try {
    const raw = sessionStorage.getItem(key);
    return raw === null ? null : JSON.parse(raw) as T;
  } catch (err) {
    logWarn("workspace", "tab_value_unreadable", { key, err });
    return null;
  }
}

/** Stores `value` (or removes it for `null`); false when the tab could not keep it. */
export function writeTabValue(key: string, value: unknown): boolean {
  try {
    if (value === null) sessionStorage.removeItem(key);
    else sessionStorage.setItem(key, JSON.stringify(value));
    return true;
  } catch (err) {
    logWarn("workspace", "tab_value_unwritable", { key, err });
    return false;
  }
}
