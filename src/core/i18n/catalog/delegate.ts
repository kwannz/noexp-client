import type { Catalog } from "./types";

export const delegateCatalog = {
  "delegate.role.root": {
    en: "Main Run",
    zhCN: "主运行",
    zhTW: "主執行",
  },
  "delegate.role.researcher": {
    en: "Researcher",
    zhCN: "调研",
    zhTW: "調研",
  },
  "delegate.role.operator": {
    en: "Operator",
    zhCN: "操作",
    zhTW: "操作",
  },
  "delegate.role.builder": {
    en: "Builder",
    zhCN: "构建",
    zhTW: "構建",
  },
  "delegate.role.verifier": {
    en: "Verifier",
    zhCN: "验收",
    zhTW: "驗收",
  },
  "delegate.role.general": {
    en: "General",
    zhCN: "通用",
    zhTW: "通用",
  },
  "delegate.role.assistant": {
    en: "Assistant",
    zhCN: "助手",
    zhTW: "助手",
  },
  "delegate.cardTitle": {
    en: "Delegated Step",
    zhCN: "委派步骤",
    zhTW: "委派步驟",
  },
  "delegate.status.completed": {
    en: "Completed",
    zhCN: "已完成",
    zhTW: "已完成",
  },
  "delegate.status.incomplete": {
    en: "Incomplete",
    zhCN: "未完成",
    zhTW: "未完成",
  },
  "delegate.status.incompleteNoEvidence": {
    en: "Incomplete: missing evidence",
    zhCN: "未完成：缺少证据",
    zhTW: "未完成：缺少證據",
  },
  "delegate.status.failed": {
    en: "Failed",
    zhCN: "失败",
    zhTW: "失敗",
  },
  "delegate.status.cancelled": {
    en: "Cancelled",
    zhCN: "已取消",
    zhTW: "已取消",
  },
  "delegate.verification.passed": {
    en: "Verified",
    zhCN: "验收通过",
    zhTW: "驗收通過",
  },
  "delegate.verification.reworkedPassed": {
    en: "Passed after rework",
    zhCN: "返工后通过",
    zhTW: "返工後通過",
  },
  "delegate.verification.failed": {
    en: "Verification failed",
    zhCN: "验收未通过",
    zhTW: "驗收未通過",
  },
  "delegate.verification.pending": {
    en: "Verifying",
    zhCN: "验收中",
    zhTW: "驗收中",
  },
  "delegate.reworkBadge": {
    en: "Rework ×{count}",
    zhCN: "返工 {count} 次",
    zhTW: "返工 {count} 次",
  },
  "delegate.noEvidenceWarning": {
    en: "Treated as incomplete because no verifiable evidence reference was attached.",
    zhCN: "因缺少可核验证据引用，已按未完成处理。",
    zhTW: "因缺少可核驗證據引用，已按未完成處理。",
  },
  "delegate.conclusionLabel": {
    en: "Conclusion",
    zhCN: "结论",
    zhTW: "結論",
  },
  "delegate.verifierFeedbackLabel": {
    en: "Verification note",
    zhCN: "验收意见",
    zhTW: "驗收意見",
  },
  "delegate.evidenceLabel": {
    en: "Evidence ({count})",
    zhCN: "证据引用（{count}）",
    zhTW: "證據引用（{count}）",
  },
  "delegate.viewEvidence": {
    en: "Inspect",
    zhCN: "查看证据",
    zhTW: "查看證據",
  },
  "delegate.hideEvidence": {
    en: "Hide",
    zhCN: "收起",
    zhTW: "收起",
  },
  "delegate.openPreview": {
    en: "Preview",
    zhCN: "预览产物",
    zhTW: "預覽產物",
  },
  "delegate.loadingEvidence": {
    en: "Loading stored output…",
    zhCN: "正在加载已保存输出…",
    zhTW: "正在載入已儲存輸出…",
  },
  "delegate.evidenceError": {
    en: "Unable to load evidence: {error}",
    zhCN: "无法加载证据：{error}",
    zhTW: "無法載入證據：{error}",
  },
  "delegate.evidenceChars": {
    en: "{chars} chars",
    zhCN: "{chars} 字符",
    zhTW: "{chars} 字元",
  },
  "delegate.evidenceSource": {
    en: "Source: {source}",
    zhCN: "来源：{source}",
    zhTW: "來源：{source}",
  },
  "delegate.locateMessage": {
    en: "Locate",
    zhCN: "定位",
    zhTW: "定位",
  },
  "delegate.liveDelegations": {
    en: "Delegated Sub-Runs ({count})",
    zhCN: "本次委派记录（{count}）",
    zhTW: "本次委派記錄（{count}）",
  },
  "delegate.copyRefId": {
    en: "Copy ID",
    zhCN: "复制引用 ID",
    zhTW: "複製引用 ID",
  },
  "delegate.toolRoleLabel": {
    en: "Delegated Output",
    zhCN: "委派输出",
    zhTW: "委派輸出",
  },
  "delegate.role.research_scientist": {
    en: "Research Scientist",
    zhCN: "科研专家",
    zhTW: "科研專家",
  },
  "delegate.role.software_engineer": {
    en: "Software Engineer",
    zhCN: "研发工程师",
    zhTW: "研發工程師",
  },
  "delegate.role.operations_specialist": {
    en: "Operations Specialist",
    zhCN: "运营专家",
    zhTW: "營運專家",
  },
} satisfies Catalog;
