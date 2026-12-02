import type { Catalog } from "./types";

export const feedbackCatalog = {
  "feedback.drawerTitle": {
    en: "Feedback & Issue Reports",
    zhCN: "问题反馈与记录",
    zhTW: "問題回報與追蹤",
  },
  "feedback.title": {
    en: "Feedback & Issue Reports",
    zhCN: "反馈与报错收件箱",
    zhTW: "回饋與報錯收件匣",
  },
  "feedback.subtitle": {
    en: "Submit structured bug reports with redacted diagnostics and track triage status",
    zhCN: "提交附带脱敏诊断信息的报错反馈，并跟踪分诊与解决进度",
    zhTW: "提交附帶去敏診斷資訊的報錯回饋，並追蹤分診與解決進度",
  },
  "feedback.reportButton": {
    en: "Report Issue",
    zhCN: "一键报错",
    zhTW: "一鍵回報",
  },
  "feedback.tabCompose": {
    en: "Report Issue",
    zhCN: "提交反馈",
    zhTW: "提交回饋",
  },
  "feedback.tabInbox": {
    en: "Inbox ({count})",
    zhCN: "收件箱（{count}）",
    zhTW: "收件匣（{count}）",
  },
  "feedback.titleLabel": {
    en: "Title",
    zhCN: "标题",
    zhTW: "標題",
  },
  "feedback.titlePlaceholder": {
    en: "Short summary of what went wrong…",
    zhCN: "一句话概括遇到的问题…",
    zhTW: "一句話概括遇到的問題…",
  },
  "feedback.descriptionLabel": {
    en: "Details & reproduction steps",
    zhCN: "详细说明与复现步骤",
    zhTW: "詳細說明與重現步驟",
  },
  "feedback.descriptionPlaceholder": {
    en: "Describe what you expected, what happened, and how to reproduce it…",
    zhCN: "描述预期行为、实际现象以及复现方式…",
    zhTW: "描述預期行為、實際現象以及重現方式…",
  },
  "feedback.errorContextTitle": {
    en: "Attached error context",
    zhCN: "已关联报错上下文",
    zhTW: "已關聯報錯上下文",
  },
  "feedback.clearErrorContext": {
    en: "Clear",
    zhCN: "清除",
    zhTW: "清除",
  },
  "feedback.sourceLocation": {
    en: "Location",
    zhCN: "源码位置",
    zhTW: "原始碼位置",
  },
  "feedback.modulePath": {
    en: "Module",
    zhCN: "所属模块",
    zhTW: "所屬模組",
  },
  "feedback.runIdLabel": {
    en: "Run ID",
    zhCN: "运行 ID",
    zhTW: "執行 ID",
  },
  "feedback.tagsLabel": {
    en: "Tags",
    zhCN: "标签",
    zhTW: "標籤",
  },
  "feedback.tagPlaceholder": {
    en: "Add a tag and press Enter…",
    zhCN: "输入标签后按回车添加…",
    zhTW: "輸入標籤後按 Enter 新增…",
  },
  "feedback.addTag": {
    en: "Add",
    zhCN: "添加",
    zhTW: "新增",
  },
  "feedback.diagPreviewTitle": {
    en: "Redacted diagnostic package preview",
    zhCN: "脱敏诊断包预览",
    zhTW: "去敏診斷包預覽",
  },
  "feedback.diagPrivacyNotice": {
    en: "Contains only error code, source file:line, module, run trace summary, and app version. Zero message bodies or secrets.",
    zhCN: "仅包含错误码、源码文件与行号、模块名、运行轨迹摘要及版本号，绝不包含消息正文与密钥。",
    zhTW: "僅包含錯誤碼、原始碼檔案與行號、模組名、執行軌跡摘要及版本號，絕不包含訊息正文與金鑰。",
  },
  "feedback.showPreview": {
    en: "Show preview",
    zhCN: "展开预览",
    zhTW: "展開預覽",
  },
  "feedback.hidePreview": {
    en: "Hide preview",
    zhCN: "收起预览",
    zhTW: "收起預覽",
  },
  "feedback.submitButton": {
    en: "Submit feedback",
    zhCN: "提交反馈",
    zhTW: "提交回饋",
  },
  "feedback.submitting": {
    en: "Submitting…",
    zhCN: "正在提交…",
    zhTW: "正在提交…",
  },
  "feedback.submittedBanner": {
    en: "Report saved (#{id}).",
    zhCN: "反馈已保存（#{id}）。",
    zhTW: "回饋已儲存（#{id}）。",
  },
  "feedback.submittedToast": {
    en: "Feedback saved with sanitized diagnostics.",
    zhCN: "已附脱敏诊断信息保存反馈。",
    zhTW: "已附去敏診斷資訊儲存回報。",
  },
  "feedback.validationTitleRequired": {
    en: "Please enter a short title for this report.",
    zhCN: "请填写反馈标题。",
    zhTW: "請填寫回饋標題。",
  },
  "feedback.validationDescRequired": {
    en: "Please describe the issue before submitting.",
    zhCN: "请填写问题描述后再提交。",
    zhTW: "請填寫問題描述後再提交。",
  },
  "feedback.filterAll": {
    en: "All",
    zhCN: "全部",
    zhTW: "全部",
  },
  "feedback.statusOpen": {
    en: "Open",
    zhCN: "待处理",
    zhTW: "待處理",
  },
  "feedback.statusTriaged": {
    en: "Triaged",
    zhCN: "已定位",
    zhTW: "已定位",
  },
  "feedback.statusResolved": {
    en: "Resolved",
    zhCN: "已解决",
    zhTW: "已解決",
  },
  "feedback.status.open": {
    en: "Open",
    zhCN: "待处理",
    zhTW: "待處理",
  },
  "feedback.status.triaged": {
    en: "Triaged",
    zhCN: "已分诊",
    zhTW: "已分診",
  },
  "feedback.status.resolved": {
    en: "Resolved",
    zhCN: "已解决",
    zhTW: "已解決",
  },
  "feedback.filterTagPlaceholder": {
    en: "Filter by tag…",
    zhCN: "按标签筛选…",
    zhTW: "按標籤篩選…",
  },
  "feedback.emptyInbox": {
    en: "No feedback reports recorded yet.",
    zhCN: "暂无反馈记录。",
    zhTW: "尚無回饋記錄。",
  },
  "feedback.refresh": {
    en: "Refresh",
    zhCN: "刷新",
    zhTW: "重新整理",
  },
  "feedback.copyDiagnostics": {
    en: "Copy JSON",
    zhCN: "复制 JSON",
    zhTW: "複製 JSON",
  },
  "feedback.copied": {
    en: "Copied",
    zhCN: "已复制",
    zhTW: "已複製",
  },
  "feedback.inspectDiagnostics": {
    en: "Diagnostics JSON",
    zhCN: "诊断 JSON",
    zhTW: "診斷 JSON",
  },
} satisfies Catalog;
