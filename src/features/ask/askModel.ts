/**
 * 职责：将后端 `AskRequest` 映射为前端确认卡片视图模型、原因本地化文案与可见预览列表。
 * 边界与依赖：归属 `features/ask` 纯函数模型层；仅依赖 `@/core/bindings` 与 `@/core/i18n` 类型。
 * 核心不变量：固定底线规则（`fixed`）、SSH 主机指纹信任与支付动作永不开放整轮批量放行。
 */
import type { AskKind, AskRequest, RuleLayer } from "@/core/bindings";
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

const LAYER_META: Record<RuleLayer, { key: TranslationKey; tone: "danger" | "warm" | "cool" }> = {
  fixed: { key: "ask.layer.fixed", tone: "danger" },
  default: { key: "ask.layer.default", tone: "warm" },
  custom: { key: "ask.layer.custom", tone: "cool" },
};

export function isLocalTerminalApproval(req: AskRequest): boolean {
  if (req.kind !== "guard_action" || req.category !== "high_risk_ssh") return false;
  const rule = req.ruleId?.trim().toLowerCase() ?? "";
  if (rule.startsWith("perm.") || rule === "fixed.sandbox_unavailable" || rule === "fixed.terminal_detach" || rule.startsWith("workspace.")) return true;
  if (rule.startsWith("ssh.")) return false;
  const summary = req.summary.trim().toLowerCase();
  return (summary.startsWith("run terminal command:") || summary.startsWith("run command:")) && !summary.includes("ssh");
}

export function filterVisibleActionPreviews(actionsPreview: readonly string[]): string[] {
  return actionsPreview.filter((line) => !/^session_prefix:/i.test(line.trim()));
}

export function formatAskWhyAsked(
  whyAsked: string,
  t: (key: TranslationKey, vars?: Record<string, string | number>) => string,
): string {
  const trimmed = whyAsked.trim();
  if (!trimmed) return "";
  const collaborateMatch = trimmed.match(/^(?:Collaborate|Supervised) mode requires confirmation before executing:\s*(.+)$/i);
  if (collaborateMatch) return t("ask.why.collaborateCommand", { cmd: collaborateMatch[1].trim() });
  const sandboxMatch = trimmed.match(/^OS sandbox is unavailable \(([^)]+)\);/i);
  if (sandboxMatch) return t("ask.why.sandboxUnavailable", { reason: sandboxMatch[1].trim() });
  return trimmed;
}

export function buildAskCardViewModel(req: AskRequest): AskCardViewModel {
  const layerMeta = req.ruleLayer ? LAYER_META[req.ruleLayer] ?? null : null;
  return {
    kind: req.kind,
    kindKey: KIND_KEYS[req.kind] ?? "ask.kind.guard_action",
    layerKey: layerMeta?.key ?? null,
    layerTone: layerMeta?.tone ?? null,
    ruleId: req.ruleId?.trim() || null,
    whyAsked: req.whyAsked?.trim() || "",
    matchedSnippet: req.matchedSnippet?.trim() || null,
    isFingerprint: req.kind === "trust_host",
    mergedItems: Array.isArray(req.mergedItems) ? req.mergedItems.filter((item) => Boolean(item?.trim())) : [],
    allowApproveForRun: req.ruleLayer !== "fixed" && req.kind !== "trust_host" && req.category !== "payment",
    allowConversationFileEdits: req.ruleLayer !== "fixed" && req.ruleId?.trim() === "perm.collaborate_write",
  };
}
