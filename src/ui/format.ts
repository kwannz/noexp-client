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

export function formatGatewayHost(baseUrl: string | null | undefined): string {
  const raw = baseUrl?.trim();
  if (!raw) return "";
  try {
    return new URL(raw).host || raw;
  } catch {
    return raw;
  }
}

