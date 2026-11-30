import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";

export function cn(...inputs: ClassValue[]): string {
  return twMerge(clsx(inputs));
}

export function formatUsd(amount: number, digits = 4): string {
  const safeDigits = Number.isFinite(digits)
    ? Math.max(0, Math.min(20, Math.trunc(digits)))
    : 4;
  if (!Number.isFinite(amount)) return `$${(0).toFixed(safeDigits)}`;
  const normalized = Object.is(amount, -0) ? 0 : amount;
  if (normalized < 0) {
    const formatted = Math.abs(normalized).toFixed(safeDigits);
    return Number(formatted) === 0 ? `$${formatted}` : `-$${formatted}`;
  }
  return `$${normalized.toFixed(safeDigits)}`;
}

export function formatTokens(count: number): string {
  if (!Number.isFinite(count) || count <= 0) return "0";
  const safe = Math.round(count);
  if (safe >= 1_000_000) return `${(safe / 1_000_000).toFixed(2)}M`;
  if (safe >= 10_000) return `${(safe / 1_000).toFixed(1)}k`;
  return safe.toLocaleString("en-US");
}

export function formatContextWindow(tokens: number): string {
  if (!Number.isFinite(tokens) || tokens <= 0) return "0";
  if (tokens >= 1_000_000) {
    return `${(tokens / 1_000_000).toFixed(tokens % 1_000_000 === 0 ? 0 : 1)}M`;
  }
  if (tokens < 1_000) return String(Math.round(tokens));
  return `${Math.round(tokens / 1000)}k`;
}

export function formatMultiplier(mult: number): string {
  if (!Number.isFinite(mult) || mult < 0) return "1.0x";
  return `${mult.toFixed(1)}x`;
}

export function formatRelativeTime(iso: string): string {
  const ts = new Date(iso).getTime();
  if (!Number.isFinite(ts)) return "just now";
  const diffMs = Date.now() - ts;
  const mins = Math.floor(diffMs / 60_000);
  if (mins < 1) return "just now";
  if (mins < 60) return `${mins}m ago`;
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return `${hrs}h ago`;
  const days = Math.floor(hrs / 24);
  return `${days}d ago`;
}

export function maskApiKey(key: string): string {
  if (!key) return "Not configured";
  if (key.length <= 12) return "••••••••";
  return `${key.slice(0, 7)}••••••${key.slice(-4)}`;
}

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
    } catch {
      // WKWebView / sandbox fallback to textarea + execCommand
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
  } catch {
    return false;
  } finally {
    if (ta.parentNode) {
      ta.parentNode.removeChild(ta);
    }
    try {
      prevActive?.focus({ preventScroll: true });
    } catch {
      // ignore focus restore failure
    }
  }
}

export function estimateTokens(text: string): number {
  if (!text || typeof text !== "string") return 0;
  let cjk = 0;
  let other = 0;
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    if (
      (code >= 0x4e00 && code <= 0x9fff) ||
      (code >= 0x3400 && code <= 0x4dbf) ||
      (code >= 0x3040 && code <= 0x30ff) ||
      (code >= 0xac00 && code <= 0xd7af)
    ) {
      cjk++;
    } else {
      other++;
    }
  }
  return Math.max(1, Math.ceil(cjk * 1.45 + other / 4));
}

export function extractErrorMessage(err: unknown): string {
  if (typeof err === "string") return err.trim() || "Unknown error";
  if (err && typeof err === "object") {
    const rec = err as Record<string, unknown>;
    if (typeof rec.message === "string" && rec.message.trim()) {
      return rec.message.trim();
    }
    if (typeof rec.error === "string" && rec.error.trim()) {
      return rec.error.trim();
    }
    if (rec.error && typeof rec.error === "object") {
      const nested = rec.error as Record<string, unknown>;
      if (typeof nested.message === "string" && nested.message.trim()) {
        return nested.message.trim();
      }
    }
    if (typeof rec.detail === "string" && rec.detail.trim()) {
      return rec.detail.trim();
    }
    // Serde tagged enum errors e.g. { Gateway: "..." }
    const keys = Object.keys(rec);
    if (keys.length === 1 && typeof rec[keys[0]] === "string") {
      return `${keys[0]}: ${rec[keys[0]] as string}`;
    }
    try {
      const json = JSON.stringify(err);
      if (json && json !== "{}") return json;
    } catch {
      return "Unexpected IPC error";
    }
  }
  return "Unknown error";
}
