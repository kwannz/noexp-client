import type { ApprovalRequest, PermissionMode } from "@/core/bindings";

export const PERMISSION_MODE_ORDER: readonly PermissionMode[] = [
  "plan",
  "supervised",
  "auto_edit",
  "auto",
];

export function cyclePermissionMode(current: PermissionMode): PermissionMode {
  const idx = PERMISSION_MODE_ORDER.indexOf(current);
  if (idx < 0) return "supervised";
  return PERMISSION_MODE_ORDER[(idx + 1) % PERMISSION_MODE_ORDER.length];
}

const BLOCKED_PREFIX_BINARIES = new Set([
  "rm",
  "sudo",
  "su",
  "chmod",
  "chown",
  "dd",
  "mkfs",
  "curl",
  "wget",
  "sh",
  "bash",
  "zsh",
  "pwsh",
  "powershell",
  "cmd",
  "cmd.exe",
]);

const BLOCKED_GIT_SUBCOMMANDS = new Set([
  "push",
  "reset",
  "clean",
  "checkout",
  "rebase",
]);

/**
 * Derives a safe Claude Code-style command prefix (e.g. `pnpm test:*`, `cargo test:*`)
 * for session-level AllowSessionPrefix approval.
 * Always returns `null` for `fixed` layer redlines, file-edit previews, non-command kinds,
 * shell chaining/redirection, shell interpreters, or destructive commands/git subcommands.
 */
export function deriveCommandPrefixCandidate(
  request: Pick<
    ApprovalRequest,
    "ruleLayer" | "kind" | "category" | "actionsPreview" | "matchedSnippet" | "summary"
  >,
): string | null {
  if (request.ruleLayer === "fixed") return null;
  if (
    request.kind === "trust_host" ||
    request.kind === "site_access" ||
    request.kind === "enable_capability"
  ) {
    return null;
  }
  if (request.category === "payment" || request.category === "computer_control") {
    return null;
  }

  const firstPreview = request.actionsPreview[0]?.trim() || "";
  if (/^(?:write|edit|create|delete)\s+file:/i.test(firstPreview)) {
    return null;
  }

  const explicitSessionItem = request.actionsPreview.find((item) =>
    /^session_prefix:/i.test(item.trim()),
  );
  const rawSource = explicitSessionItem
    ? explicitSessionItem.trim().replace(/^session_prefix:\s*/i, "")
    : firstPreview || request.matchedSnippet?.trim() || "";
  if (!rawSource) return null;

  const cleaned = rawSource
    .replace(/^(?:run\s+command|terminal|ssh|exec|cmd):\s*/i, "")
    .replace(/^\$\s+/, "")
    .replace(/:\*\s*$/, "")
    .trim();
  if (!cleaned) return null;

  // Reject any shell chaining, redirection, command substitution, or newlines
  if (/[;|&><$`\r\n]/.test(cleaned)) return null;

  const tokens = cleaned.split(/\s+/).filter(Boolean);
  if (tokens.length === 0) return null;
  const cmd = tokens[0];
  const cmdLower = cmd.toLowerCase();
  if (BLOCKED_PREFIX_BINARIES.has(cmdLower)) {
    return null;
  }

  const sub = tokens[1];
  if (
    cmdLower === "git" &&
    tokens.slice(1).some((tok) => BLOCKED_GIT_SUBCOMMANDS.has(tok.toLowerCase()))
  ) {
    return null;
  }

  if (sub && /^[a-zA-Z0-9._:-]+$/.test(sub) && !sub.startsWith("-")) {
    return `${cmd} ${sub}:*`;
  }
  return `${cmd}:*`;
}
