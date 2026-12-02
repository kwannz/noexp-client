import { logWarn } from "@/core/log";

export async function copyToClipboard(text: string): Promise<boolean> {
  if (
    typeof navigator !== "undefined" &&
    navigator.clipboard &&
    typeof window !== "undefined" &&
    window.isSecureContext
  ) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch (err) {
      logWarn("clipboard", "navigator_clipboard_failed_using_fallback", err);
    }
  }
  if (typeof document === "undefined" || !document.body) {
    return false;
  }
  const prevActive =
    document.activeElement instanceof HTMLElement
      ? document.activeElement
      : null;
  const ta = document.createElement("textarea");
  ta.value = text;
  ta.setAttribute("readonly", "");
  ta.style.position = "fixed";
  ta.style.top = "0";
  ta.style.left = "-9999px";
  ta.style.opacity = "0";
  ta.style.pointerEvents = "none";
  document.body.appendChild(ta);
  try {
    ta.focus({ preventScroll: true });
    ta.select();
    ta.setSelectionRange(0, text.length);
    return document.execCommand("copy");
  } catch (err) {
    logWarn("clipboard", "exec_command_copy_failed", err);
    return false;
  } finally {
    if (ta.parentNode) {
      ta.parentNode.removeChild(ta);
    }
    try {
      prevActive?.focus({ preventScroll: true });
    } catch (err) {
      logWarn("clipboard", "focus_restore_failed", err);
    }
  }
}
