const WINDOWS_RESERVED_RE = /^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])$/i;
const MAX_FILENAME_BASE_LENGTH = 80;

/**
 * Sanitizes a user-facing title into a safe cross-platform filename base
 * while preserving Unicode letters & numbers (including CJK scripts).
 */
export function sanitizeFilename(
  rawName: string,
  fallback = "noexp-export",
): string {
  const normalized = (rawName ?? "").normalize("NFC");
  const cleaned = normalized
    // Strip ASCII control characters
    .replace(/[\u0000-\u001f\u007f]+/g, "")
    // Replace path separators, wildcard/OS-reserved chars, and whitespace
    .replace(/[/\\?%*:|"<>]+/g, "-")
    .replace(/\s+/g, "-")
    // Prevent parent-dir traversal segments
    .replace(/\.{2,}/g, "-")
    // Collapse repeated hyphens and strip leading/trailing separators or dots
    .replace(/-+/g, "-")
    .replace(/^[-.]+|[-.]+$/g, "")
    .slice(0, MAX_FILENAME_BASE_LENGTH)
    .replace(/^[-.]+|[-.]+$/g, "");

  // Require at least one Unicode letter or number so punctuation-only titles fall back cleanly
  if (
    !cleaned ||
    !/[\p{L}\p{N}]/u.test(cleaned) ||
    WINDOWS_RESERVED_RE.test(cleaned)
  ) {
    return fallback;
  }
  return cleaned;
}

export function buildExportFilename(
  rawTitle: string,
  extension: string,
  options?: { fallback?: string; uniqueSuffix?: string },
): string {
  const fallback = options?.fallback ?? "noexp-export";
  const ext = extension.replace(/^\.+/, "") || "txt";
  const sanitized = sanitizeFilename(rawTitle, "");
  if (sanitized) {
    return `${sanitized}.${ext}`;
  }
  const safeSuffix = options?.uniqueSuffix
    ? sanitizeFilename(options.uniqueSuffix, "")
    : "";
  const base = safeSuffix ? `${fallback}-${safeSuffix}` : fallback;
  return `${base}.${ext}`;
}

export function triggerTextDownload(
  content: string,
  filename: string,
  mimeType = "text/plain;charset=utf-8",
): void {
  triggerBlobDownload(new Blob([content], { type: mimeType }), filename);
}

export function triggerBlobDownload(blob: Blob, filename: string): void {
  if (typeof document === "undefined" || typeof URL === "undefined") {
    return;
  }
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  anchor.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}
