import type {
  AskRequest,
  AskKind,
  RuleLayer,
} from "@/core/bindings";
import type { TranslationKey } from "@/core/i18n";

export interface AskCardViewModel {
  kind: AskKind;
  kindKey: TranslationKey;
  layerKey: TranslationKey | null;
  layerTone: "danger" | "warm" | "cool" | null;
  ruleId: string | null;
  whyAsked: string;
  matchedSnippet: string | null;
  isFingerprint: boolean;
  mergedItems: string[];
  allowApproveForRun: boolean;
  allowConversationFileEdits: boolean;
}

const KIND_KEYS: Record<AskKind, TranslationKey> = {
  guard_action: "ask.kind.guard_action",
  site_access: "ask.kind.site_access",
  enable_capability: "ask.kind.enable_capability",
  trust_host: "ask.kind.trust_host",
};

const LAYER_META: Record<
  RuleLayer,
  { key: TranslationKey; tone: "danger" | "warm" | "cool" }
> = {
  fixed: { key: "ask.layer.fixed", tone: "danger" },
  default: { key: "ask.layer.default", tone: "warm" },
  custom: { key: "ask.layer.custom", tone: "cool" },
};

export function isLocalTerminalApproval(req: AskRequest): boolean {
  if (req.kind !== "guard_action" || req.category !== "high_risk_ssh") {
    return false;
  }
  const rule = req.ruleId?.trim().toLowerCase() ?? "";
  if (
    rule.startsWith("perm.") ||
    rule === "fixed.sandbox_unavailable" ||
    rule.startsWith("workspace.")
  ) {
    return true;
  }
  if (rule.startsWith("ssh.")) return false;
  const summary = req.summary.trim().toLowerCase();
  return (
    (summary.startsWith("run terminal command:") ||
      summary.startsWith("run command:")) &&
    !summary.includes("ssh")
  );
}

/**
 * Strips internal protocol lines (such as `session_prefix:...`) from human-facing
 * action preview lists while preserving them on the raw AskRequest for prefix extraction.
 */
export function filterVisibleActionPreviews(
  actionsPreview: readonly string[],
): string[] {
  return actionsPreview.filter((line) => !/^session_prefix:/i.test(line.trim()));
}

export function formatAskWhyAsked(
  whyAsked: string,
  t: (key: TranslationKey, vars?: Record<string, string | number>) => string,
): string {
  const trimmed = whyAsked.trim();
  if (!trimmed) return "";
  const collaborateMatch = trimmed.match(
    /^(?:Collaborate|Supervised) mode requires confirmation before executing:\s*(.+)$/i,
  );
  if (collaborateMatch) {
    return t("ask.why.collaborateCommand", { cmd: collaborateMatch[1].trim() });
  }
  const sandboxMatch = trimmed.match(
    /^OS sandbox is unavailable \(([^)]+)\);/i,
  );
  if (sandboxMatch) {
    return t("ask.why.sandboxUnavailable", { reason: sandboxMatch[1].trim() });
  }
  return trimmed;
}

/**
 * Formats a unified 6.2 AskRequest into display metadata for the Ask card.
 * Fixed floor rules, SSH host key trust, and payment actions always require
 * explicit single-action approval (never allow `approve_for_run`).
 */
export function buildAskCardViewModel(req: AskRequest): AskCardViewModel {
  const layerMeta = req.ruleLayer ? LAYER_META[req.ruleLayer] ?? null : null;
  const isFingerprint = req.kind === "trust_host";
  const allowApproveForRun =
    req.ruleLayer !== "fixed" &&
    req.kind !== "trust_host" &&
    req.category !== "payment";
  const allowConversationFileEdits =
    req.ruleLayer !== "fixed" && req.ruleId?.trim() === "perm.collaborate_write";

  return {
    kind: req.kind,
    kindKey: KIND_KEYS[req.kind] ?? "ask.kind.guard_action",
    layerKey: layerMeta?.key ?? null,
    layerTone: layerMeta?.tone ?? null,
    ruleId: req.ruleId?.trim() || null,
    whyAsked: req.whyAsked?.trim() || "",
    matchedSnippet: req.matchedSnippet?.trim() || null,
    isFingerprint,
    mergedItems: Array.isArray(req.mergedItems)
      ? req.mergedItems.filter((item) => Boolean(item && item.trim()))
      : [],
    allowApproveForRun,
    allowConversationFileEdits,
  };
}
