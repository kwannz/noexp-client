import type {
  ApprovalRequest,
  AskKind,
  RuleLayer,
} from "@/core/bindings";
import type { Stage4Key } from "@/core/i18n/stage4Keys";

export interface AskCardViewModel {
  kind: AskKind;
  kindKey: Stage4Key;
  layerKey: Stage4Key | null;
  layerTone: "danger" | "warm" | "cool" | null;
  ruleId: string | null;
  whyAsked: string;
  matchedSnippet: string | null;
  isFingerprint: boolean;
  mergedItems: string[];
  allowApproveForRun: boolean;
}

const KIND_KEYS: Record<AskKind, Stage4Key> = {
  guard_action: "ask.kind.guard_action",
  site_access: "ask.kind.site_access",
  enable_capability: "ask.kind.enable_capability",
  trust_host: "ask.kind.trust_host",
};

const LAYER_META: Record<
  RuleLayer,
  { key: Stage4Key; tone: "danger" | "warm" | "cool" }
> = {
  fixed: { key: "ask.layer.fixed", tone: "danger" },
  default: { key: "ask.layer.default", tone: "warm" },
  custom: { key: "ask.layer.custom", tone: "cool" },
};

/**
 * Formats a unified 6.2 ApprovalRequest into display metadata for the Ask card.
 * Fixed floor rules, SSH host key trust, and payment actions always require
 * explicit single-action approval (never allow `approve_for_run`).
 */
export function buildAskCardViewModel(req: ApprovalRequest): AskCardViewModel {
  const layerMeta = req.ruleLayer ? LAYER_META[req.ruleLayer] ?? null : null;
  const isFingerprint = req.kind === "trust_host";
  const allowApproveForRun =
    req.ruleLayer !== "fixed" &&
    req.kind !== "trust_host" &&
    req.category !== "payment";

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
  };
}
