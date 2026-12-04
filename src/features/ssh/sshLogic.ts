/**
 * 职责：OpenSSH 主机状态展示映射、`~/.ssh/config` 别名格式化与目标地址解析纯逻辑。
 * 边界与依赖：仅依赖 `@/core/bindings` 与 `@/core/i18n`，零副作用。
 * 核心不变量/约束：Windows `direct_available` 如实呈现为可用而非伪造持久连接断开按钮；端口严格校验在 1..65535 整数域。
 */
import type { SshConfigAlias, SshHostState } from "@/core/bindings";
import type { TranslationKey } from "@/core/i18n";

export interface SshStatePresentation {
  tone: "emerald" | "cool" | "warm" | "danger" | "neutral";
  labelKey: TranslationKey;
  showConnectButton: boolean;
  showDisconnectButton: boolean;
  isDirectAvailable: boolean;
}

const SSH_STATE_META: Record<SshHostState, SshStatePresentation> = {
  connected: { tone: "emerald", labelKey: "ssh.status.connected", showConnectButton: false, showDisconnectButton: true, isDirectAvailable: false },
  connecting: { tone: "cool", labelKey: "ssh.status.connecting", showConnectButton: false, showDisconnectButton: false, isDirectAvailable: false },
  reconnecting: { tone: "warm", labelKey: "ssh.status.reconnecting", showConnectButton: false, showDisconnectButton: true, isDirectAvailable: false },
  failed: { tone: "danger", labelKey: "ssh.status.failed", showConnectButton: true, showDisconnectButton: false, isDirectAvailable: false },
  stopped: { tone: "neutral", labelKey: "ssh.status.stopped", showConnectButton: true, showDisconnectButton: false, isDirectAvailable: false },
  direct_available: { tone: "cool", labelKey: "ssh.status.directAvailable", showConnectButton: false, showDisconnectButton: false, isDirectAvailable: true },
  disconnected: { tone: "neutral", labelKey: "ssh.status.disconnected", showConnectButton: true, showDisconnectButton: false, isDirectAvailable: false },
};

const TONE_DOT_CLASS: Record<SshStatePresentation["tone"], string> = {
  emerald: "bg-accent-emerald",
  warm: "bg-accent-warm",
  danger: "bg-accent-rose",
  cool: "bg-accent-cool",
  neutral: "bg-ink-muted",
};

export function formatSshAliasOption(entry: SshConfigAlias): string {
  const host = entry.hostName?.trim();
  if (!host) return entry.alias;
  const user = entry.user?.trim();
  const port = typeof entry.port === "number" && entry.port > 0 && entry.port !== 22 ? `:${entry.port}` : "";
  return `${entry.alias} (${user ? `${user}@` : ""}${host}${port})`;
}

export function getSshStatePresentation(state: SshHostState): SshStatePresentation {
  return SSH_STATE_META[state] ?? SSH_STATE_META.disconnected;
}

export function sshStateDotClass(state: SshHostState): string {
  return TONE_DOT_CLASS[getSshStatePresentation(state).tone];
}

export type SshDestination =
  | { ok: true; alias: string }
  | { ok: false; reason: "empty" | "spaces" | "port" };

export function parseSshDestination(input: string): SshDestination {
  const text = input.trim().replace(/^ssh:\/\//i, "");
  if (!text) return { ok: false, reason: "empty" };
  if (/\s/.test(text)) return { ok: false, reason: "spaces" };
  const withPort = /^(?:([^@/:\[\]]+)@)?(\[[0-9a-fA-F:.]+\]|[^@/:\[\]]+):(\d+)$/.exec(text);
  if (withPort) {
    const port = Number(withPort[3]);
    if (!Number.isInteger(port) || port < 1 || port > 65535) return { ok: false, reason: "port" };
    return { ok: true, alias: `ssh://${withPort[1] ? `${withPort[1]}@` : ""}${withPort[2]}:${port}` };
  }
  if (text.includes(":") && !/^\[[0-9a-fA-F:.]+\]$/.test(text)) return { ok: false, reason: "port" };
  return { ok: true, alias: text };
}
