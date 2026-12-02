// The one rule for which addresses the preview pane may frame as a local web server.
// The app shell CSP (crates/server/src/routes.rs, crates/desktop/tauri.conf.json) lets frames reach
// http(s)://127.0.0.1:* and http(s)://localhost:* only; everything else stays with ego lite, whose
// navigation guard refuses loopback and private destinations.

const LOOPBACK_AUTHORITY = /^(https?):\/\/(127\.0\.0\.1|localhost|\[::1\]):(\d{1,5})(?=[/?#]|$)/i;

/**
 * Returns the address the preview pane loads for a local web server, or null when `address` is not
 * an http(s) URL on 127.0.0.1, localhost or [::1] with an explicit port. CSP source expressions
 * cannot name an IPv6 literal, so [::1] is framed as localhost, which resolves to the same loopback.
 */
export function loopbackPreviewUrl(address: string): string | null {
  const authority = LOOPBACK_AUTHORITY.exec(address);
  if (!authority || address.includes("\\")) return null;
  const port = Number(authority[3]);
  if (!Number.isInteger(port) || port < 1 || port > 65535) return null;
  let parsed: URL;
  try {
    parsed = new URL(address);
  } catch {
    return null;
  }
  if (parsed.username || parsed.password) return null;
  const scheme = authority[1].toLowerCase();
  const host = authority[2].toLowerCase() === "[::1]" ? "localhost" : authority[2].toLowerCase();
  return `${scheme}://${host}:${port}${parsed.pathname}${parsed.search}${parsed.hash}`;
}
