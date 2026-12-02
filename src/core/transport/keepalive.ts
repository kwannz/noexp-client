import type { Command } from "@/core/bindings";

/**
 * Browsers refuse a keepalive request once the bodies of all keepalive requests a page has
 * in flight would exceed 64 KiB (Fetch standard, "inflight keepalive bytes").
 */
export const KEEPALIVE_BODY_LIMIT_BYTES = 64 * 1024;

/** The request body the HTTP shell sends for `command`. */
export function commandBody(command: Command): string {
  return JSON.stringify(command);
}

/** The size in bytes of the request body the HTTP shell sends for `command`. */
export function commandBodyBytes(command: Command): number {
  return new TextEncoder().encode(commandBody(command)).length;
}
