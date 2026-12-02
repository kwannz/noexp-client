import type {
  SshConfigAlias,
  SshExecResult,
  SshHostState,
} from "@/core/bindings";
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

/**
 * Detects whether an SSH command result represents a user/run cancellation
 * so the UI can display the honest R-13 "remote command may still be running" notice.
 */
export function isSshResultCancelled(
  result: Pick<SshExecResult, "exitCode" | "stderr"> | null | undefined,
): boolean {
  if (!result) return false;
  if (result.exitCode === 130 || result.exitCode === -1) {
    return true;
  }
  if (
    result.exitCode !== 0 &&
    /\b(?:cancel(?:led|ed)?|stopped waiting|aborted)\b|已停止等待|已取消/i.test(
      result.stderr ?? "",
    )
  ) {
    return true;
  }
  return false;
}
