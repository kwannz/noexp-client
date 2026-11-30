import { useCallback } from "react";
import { useI18n, type Locale } from "@/core/i18n";

export const BUILTIN_DELEGATE_ROLES = [
  "researcher",
  "operator",
  "builder",
  "verifier",
  "general",
] as const;

export type BuiltInDelegateRole = (typeof BUILTIN_DELEGATE_ROLES)[number];
export type DelegateRoleBadgeVariant =
  | "neutral"
  | "warm"
  | "cool"
  | "emerald"
  | "danger";

export const STAGE6_I18N = {
  en: {
    "delegate.role.root": "Main Run",
    "delegate.role.researcher": "Researcher",
    "delegate.role.operator": "Operator",
    "delegate.role.builder": "Builder",
    "delegate.role.verifier": "Verifier",
    "delegate.role.general": "General",
    "delegate.role.assistant": "Assistant",

    "diag.rootRun": "Root",
    "diag.delegatedCount": "{count} sub-runs",
    "diag.reworkRound": "Rework #{round}",
    "diag.attemptBadge": "Attempt #{attempt}",
    "diag.durationMs": "{ms} ms",
    "diag.durationSec": "{sec}s",
    "diag.filterAllRoles": "All roles",
    "diag.filterErrorsOnly": "Errors only",
    "diag.filterReworkOnly": "Rework only",
    "diag.searchPlaceholder": "Filter by run ID, role, event, or error…",
    "diag.expandAll": "Expand all",
    "diag.collapseAll": "Collapse all",
    "diag.eventsSummary": "{count} events",
    "diag.noMatchingRuns": "No runs match the current filters.",
    "diag.errorCount": "{count} errors",
    "diag.depthLabel": "L{depth}",
    "diag.status.completed": "Completed",
    "diag.status.failed": "Failed",
    "diag.status.cancelled": "Cancelled",
    "diag.status.running": "Running",
    "diag.toggleBranch": "Toggle run details",

    "delegate.cardTitle": "Delegated Step",
    "delegate.status.completed": "Completed",
    "delegate.status.incomplete": "Incomplete",
    "delegate.status.incompleteNoEvidence": "Incomplete: missing evidence",
    "delegate.status.failed": "Failed",
    "delegate.status.cancelled": "Cancelled",
    "delegate.verification.passed": "Verified",
    "delegate.verification.reworkedPassed": "Passed after rework",
    "delegate.verification.failed": "Verification failed",
    "delegate.verification.pending": "Verifying",
    "delegate.reworkBadge": "Rework ×{count}",
    "delegate.noEvidenceWarning":
      "Treated as incomplete because no verifiable evidence reference was attached.",
    "delegate.conclusionLabel": "Conclusion",
    "delegate.verifierFeedbackLabel": "Verification note",
    "delegate.evidenceLabel": "Evidence ({count})",
    "delegate.viewEvidence": "Inspect",
    "delegate.hideEvidence": "Hide",
    "delegate.openPreview": "Preview",
    "delegate.loadingEvidence": "Loading stored output…",
    "delegate.evidenceError": "Unable to load evidence: {error}",
    "delegate.evidenceChars": "{chars} chars",
    "delegate.evidenceSource": "Source: {source}",
    "delegate.locateMessage": "Locate",
    "delegate.liveDelegations": "Delegated Sub-Runs ({count})",
    "delegate.copyRefId": "Copy ID",
    "delegate.toolRoleLabel": "Delegated Output",
  },
  "zh-CN": {
    "delegate.role.root": "主运行",
    "delegate.role.researcher": "调研",
    "delegate.role.operator": "操作",
    "delegate.role.builder": "构建",
    "delegate.role.verifier": "验收",
    "delegate.role.general": "通用",
    "delegate.role.assistant": "助手",

    "diag.rootRun": "根运行",
    "diag.delegatedCount": "{count} 个子运行",
    "diag.reworkRound": "返工第 {round} 轮",
    "diag.attemptBadge": "第 {attempt} 次尝试",
    "diag.durationMs": "{ms} ms",
    "diag.durationSec": "{sec}s",
    "diag.filterAllRoles": "全部角色",
    "diag.filterErrorsOnly": "仅看错误",
    "diag.filterReworkOnly": "仅看返工",
    "diag.searchPlaceholder": "按运行 ID、角色、事件或错误码筛选…",
    "diag.expandAll": "全部展开",
    "diag.collapseAll": "全部折叠",
    "diag.eventsSummary": "{count} 条事件",
    "diag.noMatchingRuns": "没有符合当前筛选条件的运行记录。",
    "diag.errorCount": "{count} 个错误",
    "diag.depthLabel": "L{depth}",
    "diag.status.completed": "已完成",
    "diag.status.failed": "失败",
    "diag.status.cancelled": "已取消",
    "diag.status.running": "运行中",
    "diag.toggleBranch": "展开或收起运行详情",

    "delegate.cardTitle": "委派步骤",
    "delegate.status.completed": "已完成",
    "delegate.status.incomplete": "未完成",
    "delegate.status.incompleteNoEvidence": "未完成：缺少证据",
    "delegate.status.failed": "失败",
    "delegate.status.cancelled": "已取消",
    "delegate.verification.passed": "验收通过",
    "delegate.verification.reworkedPassed": "返工后通过",
    "delegate.verification.failed": "验收未通过",
    "delegate.verification.pending": "验收中",
    "delegate.reworkBadge": "返工 {count} 次",
    "delegate.noEvidenceWarning": "因缺少可核验证据引用，已按未完成处理。",
    "delegate.conclusionLabel": "结论",
    "delegate.verifierFeedbackLabel": "验收意见",
    "delegate.evidenceLabel": "证据引用（{count}）",
    "delegate.viewEvidence": "查看证据",
    "delegate.hideEvidence": "收起",
    "delegate.openPreview": "预览产物",
    "delegate.loadingEvidence": "正在加载已保存输出…",
    "delegate.evidenceError": "无法加载证据：{error}",
    "delegate.evidenceChars": "{chars} 字符",
    "delegate.evidenceSource": "来源：{source}",
    "delegate.locateMessage": "定位",
    "delegate.liveDelegations": "本次委派记录（{count}）",
    "delegate.copyRefId": "复制引用 ID",
    "delegate.toolRoleLabel": "委派输出",
  },
  "zh-TW": {
    "delegate.role.root": "主執行",
    "delegate.role.researcher": "調研",
    "delegate.role.operator": "操作",
    "delegate.role.builder": "構建",
    "delegate.role.verifier": "驗收",
    "delegate.role.general": "通用",
    "delegate.role.assistant": "助手",

    "diag.rootRun": "根執行",
    "diag.delegatedCount": "{count} 個子執行",
    "diag.reworkRound": "返工第 {round} 輪",
    "diag.attemptBadge": "第 {attempt} 次嘗試",
    "diag.durationMs": "{ms} ms",
    "diag.durationSec": "{sec}s",
    "diag.filterAllRoles": "全部角色",
    "diag.filterErrorsOnly": "僅看錯誤",
    "diag.filterReworkOnly": "僅看返工",
    "diag.searchPlaceholder": "按執行 ID、角色、事件或錯誤碼篩選…",
    "diag.expandAll": "全部展開",
    "diag.collapseAll": "全部折疊",
    "diag.eventsSummary": "{count} 條事件",
    "diag.noMatchingRuns": "沒有符合目前篩選條件的執行記錄。",
    "diag.errorCount": "{count} 個錯誤",
    "diag.depthLabel": "L{depth}",
    "diag.status.completed": "已完成",
    "diag.status.failed": "失敗",
    "diag.status.cancelled": "已取消",
    "diag.status.running": "執行中",
    "diag.toggleBranch": "展開或收起執行詳情",

    "delegate.cardTitle": "委派步驟",
    "delegate.status.completed": "已完成",
    "delegate.status.incomplete": "未完成",
    "delegate.status.incompleteNoEvidence": "未完成：缺少證據",
    "delegate.status.failed": "失敗",
    "delegate.status.cancelled": "已取消",
    "delegate.verification.passed": "驗收通過",
    "delegate.verification.reworkedPassed": "返工後通過",
    "delegate.verification.failed": "驗收未通過",
    "delegate.verification.pending": "驗收中",
    "delegate.reworkBadge": "返工 {count} 次",
    "delegate.noEvidenceWarning": "因缺少可核驗證據引用，已按未完成處理。",
    "delegate.conclusionLabel": "結論",
    "delegate.verifierFeedbackLabel": "驗收意見",
    "delegate.evidenceLabel": "證據引用（{count}）",
    "delegate.viewEvidence": "查看證據",
    "delegate.hideEvidence": "收起",
    "delegate.openPreview": "預覽產物",
    "delegate.loadingEvidence": "正在載入已儲存輸出…",
    "delegate.evidenceError": "無法載入證據：{error}",
    "delegate.evidenceChars": "{chars} 字元",
    "delegate.evidenceSource": "來源：{source}",
    "delegate.locateMessage": "定位",
    "delegate.liveDelegations": "本次委派記錄（{count}）",
    "delegate.copyRefId": "複製引用 ID",
    "delegate.toolRoleLabel": "委派輸出",
  },
} as const;

export type Stage6Key = keyof (typeof STAGE6_I18N)["en"];

export function isBuiltInDelegateRole(
  role: string | null | undefined,
): role is BuiltInDelegateRole {
  if (!role) return false;
  return (BUILTIN_DELEGATE_ROLES as readonly string[]).includes(role);
}

/**
 * Normalize role strings such as "builder", "builder:rework1", "role:verifier",
 * or Chinese labels into canonical role identifiers while preserving unknown custom roles.
 */
export function normalizeDelegateRole(
  rawRole: string | null | undefined,
  isRoot = false,
): string {
  if (!rawRole || !rawRole.trim()) {
    return isRoot ? "root" : "general";
  }
  const cleaned = rawRole
    .trim()
    .toLowerCase()
    .replace(/^role:/, "")
    .replace(/^delegate:/, "")
    .split(/[:#@/]/)[0]
    .trim();

  if (cleaned === "research" || cleaned === "researcher" || cleaned === "调研" || cleaned === "調研") {
    return "researcher";
  }
  if (cleaned === "operate" || cleaned === "operator" || cleaned === "操作") {
    return "operator";
  }
  if (cleaned === "build" || cleaned === "builder" || cleaned === "构建" || cleaned === "構建") {
    return "builder";
  }
  if (cleaned === "verify" || cleaned === "verifier" || cleaned === "验收" || cleaned === "驗收") {
    return "verifier";
  }
  if (cleaned === "general" || cleaned === "通用") {
    return "general";
  }
  if (cleaned === "assistant" && isRoot) {
    return "root";
  }
  return cleaned || (isRoot ? "root" : "general");
}

export function getDelegateRoleKey(role: string | null | undefined): Stage6Key | null {
  switch (role) {
    case "root":
      return "delegate.role.root";
    case "researcher":
      return "delegate.role.researcher";
    case "operator":
      return "delegate.role.operator";
    case "builder":
      return "delegate.role.builder";
    case "verifier":
      return "delegate.role.verifier";
    case "general":
      return "delegate.role.general";
    case "assistant":
      return "delegate.role.assistant";
    default:
      return null;
  }
}

export function getDelegateRoleBadgeVariant(
  role: string | null | undefined,
): DelegateRoleBadgeVariant {
  switch (role) {
    case "researcher":
      return "cool";
    case "operator":
      return "warm";
    case "builder":
      return "emerald";
    case "verifier":
      return "warm";
    case "general":
    case "root":
    case "assistant":
    default:
      return "neutral";
  }
}

export function translateStage6(
  locale: Locale,
  key: Stage6Key,
  vars?: Record<string, string | number>,
): string {
  const dict = STAGE6_I18N[locale] ?? STAGE6_I18N.en;
  let template: string = dict[key] ?? STAGE6_I18N.en[key] ?? key;
  if (vars) {
    for (const [k, v] of Object.entries(vars)) {
      template = template.replaceAll(`{${k}}`, String(v));
    }
  }
  return template;
}

export function useStage6I18n() {
  const { locale } = useI18n();
  const ts = useCallback(
    (key: Stage6Key, vars?: Record<string, string | number>) =>
      translateStage6(locale, key, vars),
    [locale],
  );
  const roleLabel = useCallback(
    (rawRole: string | null | undefined, isRoot = false): string => {
      const normalized = normalizeDelegateRole(rawRole, isRoot);
      const key = getDelegateRoleKey(normalized);
      return key ? translateStage6(locale, key) : normalized;
    },
    [locale],
  );
  return { locale, ts, roleLabel };
}
