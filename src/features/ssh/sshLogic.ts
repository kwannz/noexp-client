import type { SshConfigAlias, SshHostState } from "@/core/bindings";
import type { TranslationKey } from "@/core/i18n";

export interface SshStatePresentation {
  tone: "emerald" | "cool" | "warm" | "danger" | "neutral";
  labelKey: TranslationKey;
  showConnectButton: boolean;
  showDisconnectButton: boolean;
  isDirectAvailable: boolean;
}

/**
 * Formats an entry parsed from ~/.ssh/config into a clear dropdown label.
 */
export function formatSshAliasOption(entry: SshConfigAlias): string {
  const host = entry.hostName?.trim();
  const user = entry.user?.trim();
  const port =
    typeof entry.port === "number" && entry.port > 0 && entry.port !== 22
      ? `:${entry.port}`
      : "";
  if (!host) {
    return entry.alias;
  }
  const target = user ? `${user}@${host}${port}` : `${host}${port}`;
  return `${entry.alias} (${target})`;
}

/**
 * Maps live OpenSSH host state honestly for UI badges and connect/disconnect
 * actions, displaying Windows `direct_available` as "Available" without a
 * fake persistent-connection Disconnect toggle (6.8).
 */
export function getSshStatePresentation(
  state: SshHostState,
): SshStatePresentation {
  if (state === "connected") {
    return {
      tone: "emerald",
      labelKey: "ssh.status.connected",
      showConnectButton: false,
      showDisconnectButton: true,
      isDirectAvailable: false,
    };
  }
  if (state === "connecting") {
    return {
      tone: "cool",
      labelKey: "ssh.status.connecting",
      showConnectButton: false,
      showDisconnectButton: false,
      isDirectAvailable: false,
    };
  }
  if (state === "reconnecting") {
    return {
      tone: "warm",
      labelKey: "ssh.status.reconnecting",
      showConnectButton: false,
      showDisconnectButton: true,
      isDirectAvailable: false,
    };
  }
  if (state === "failed") {
    return {
      tone: "danger",
      labelKey: "ssh.status.failed",
      showConnectButton: true,
      showDisconnectButton: false,
      isDirectAvailable: false,
    };
  }
  if (state === "stopped") {
    return {
      tone: "neutral",
      labelKey: "ssh.status.stopped",
      showConnectButton: true,
      showDisconnectButton: false,
      isDirectAvailable: false,
    };
  }
  if (state === "direct_available") {
    return {
      tone: "cool",
      labelKey: "ssh.status.directAvailable",
      showConnectButton: false,
      showDisconnectButton: false,
      isDirectAvailable: true,
    };
  }
  return {
    tone: "neutral",
    labelKey: "ssh.status.disconnected",
    showConnectButton: true,
    showDisconnectButton: false,
    isDirectAvailable: false,
  };
}

/** Dot colour for a host state, shared by the environment switcher trigger and host rows. */
export function sshStateDotClass(state: SshHostState): string {
  const tone = getSshStatePresentation(state).tone;
  if (tone === "emerald") return "bg-accent-emerald";
  if (tone === "warm") return "bg-accent-warm";
  if (tone === "danger") return "bg-accent-rose";
  if (tone === "cool") return "bg-accent-cool";
  return "bg-ink-muted";
}

export type SshDestination =
  | { ok: true; alias: string }
  | { ok: false; reason: "empty" | "spaces" | "port" };

/**
 * Turns what the user typed in "Connect remote server" into the destination OpenSSH receives.
 * An `~/.ssh/config` alias or `user@host` is used as typed; a port (`user@host:2222`,
 * `[::1]:2222`) becomes an `ssh://` destination, which OpenSSH resolves itself (also for
 * `ssh -G`, the host key target). Nothing else is stored: keys and jump hosts stay in
 * `~/.ssh/config`, passwords are never asked for.
 */
export function parseSshDestination(input: string): SshDestination {
  const text = input.trim().replace(/^ssh:\/\//i, "");
  if (!text) return { ok: false, reason: "empty" };
  if (/\s/.test(text)) return { ok: false, reason: "spaces" };
  const withPort = /^(?:([^@/:\[\]]+)@)?(\[[0-9a-fA-F:.]+\]|[^@/:\[\]]+):(\d+)$/.exec(text);
  if (withPort) {
    const port = Number(withPort[3]);
    if (!Number.isInteger(port) || port < 1 || port > 65535) return { ok: false, reason: "port" };
    const user = withPort[1] ? `${withPort[1]}@` : "";
    return { ok: true, alias: `ssh://${user}${withPort[2]}:${port}` };
  }
  if (text.includes(":") && !/^\[[0-9a-fA-F:.]+\]$/.test(text)) return { ok: false, reason: "port" };
  return { ok: true, alias: text };
}
