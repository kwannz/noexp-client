import type { Catalog } from "./types";

export const wfCatalog = {
  "wf.sectionTitle": {
    en: "Plan-First Workflow",
    zhCN: "Plan-First 分阶段工作流",
    zhTW: "Plan-First 分階段工作流",
  },
  "wf.noConversation": {
    en: "Select a conversation to inspect or configure its structured workflow.",
    zhCN: "请先选择一个对话以查看或配置结构化工作流。",
    zhTW: "請先選擇一個對話以檢視或設定結構化工作流。",
  },
  "wf.emptyWorkflow": {
    en: "No structured plan saved for this conversation yet.",
    zhCN: "当前对话尚未保存结构化执行计划。",
    zhTW: "目前對話尚未儲存結構化執行計畫。",
  },
  "wf.stage.plan": {
    en: "Plan",
    zhCN: "规划",
    zhTW: "規劃",
  },
  "wf.stage.awaiting_approval": {
    en: "Review",
    zhCN: "待审",
    zhTW: "待審",
  },
  "wf.stage.execute": {
    en: "Execute",
    zhCN: "执行",
    zhTW: "執行",
  },
  "wf.stage.verify": {
    en: "Verify",
    zhCN: "验证",
    zhTW: "驗證",
  },
  "wf.stage.completed": {
    en: "Done",
    zhCN: "完成",
    zhTW: "完成",
  },
  "wf.stage.cancelled": {
    en: "Cancelled",
    zhCN: "已取消",
    zhTW: "已取消",
  },
  "wf.summaryLabel": {
    en: "Plan Summary",
    zhCN: "计划摘要",
    zhTW: "計畫摘要",
  },
  "wf.summaryPlaceholder": {
    en: "Describe the objective and boundaries of this plan…",
    zhCN: "简要描述本次改动目标与边界…",
    zhTW: "簡要描述本次改動目標與邊界…",
  },
  "wf.stepsLabel": {
    en: "Plan Steps ({done}/{total})",
    zhCN: "执行步骤（{done}/{total}）",
    zhTW: "執行步驟（{done}/{total}）",
  },
  "wf.stepTitlePlaceholder": {
    en: "Add a concrete step…",
    zhCN: "新增一个具体步骤…",
    zhTW: "新增一個具體步驟…",
  },
  "wf.stepVerifyPlaceholder": {
    en: "Optional verify command (e.g. cargo test -p core)",
    zhCN: "可选验证命令（如 cargo test -p core）",
    zhTW: "可選驗證命令（如 cargo test -p core）",
  },
  "wf.addStep": {
    en: "Add Step",
    zhCN: "添加步骤",
    zhTW: "新增步驟",
  },
  "wf.savePlan": {
    en: "Save Plan",
    zhCN: "保存计划",
    zhTW: "儲存計畫",
  },
  "wf.planSaved": {
    en: "Plan saved.",
    zhCN: "计划已保存。",
    zhTW: "計畫已儲存。",
  },
  "wf.submitForReview": {
    en: "Submit for Approval",
    zhCN: "提交审核",
    zhTW: "送出審核",
  },
  "wf.approveButton": {
    en: "Approve & Checkpoint",
    zhCN: "批准并自动建检查点",
    zhTW: "核准並自動建檢查點",
  },
  "wf.approveHint": {
    en: "Approving automatically saves a Git checkpoint before entering Execute.",
    zhCN: "批准后若已绑定 Git 仓会自动创建检查点，并进入执行阶段。",
    zhTW: "核准後若已綁定 Git 倉將自動建立檢查點，並進入執行階段。",
  },
  "wf.advanceVerify": {
    en: "Run Verification",
    zhCN: "进入验证阶段",
    zhTW: "進入驗證階段",
  },
  "wf.markCompleted": {
    en: "Complete Workflow",
    zhCN: "标记完成",
    zhTW: "標記完成",
  },
  "wf.cancelWorkflow": {
    en: "Cancel",
    zhCN: "取消工作流",
    zhTW: "取消工作流",
  },
  "wf.planApprovedNotice": {
    en: "Plan approved. Checkpoint created and workflow entered Execute.",
    zhCN: "计划已批准，已自动创建检查点并进入执行阶段。",
    zhTW: "計畫已核准，已自動建立檢查點並進入執行階段。",
  },
  "wf.cardTitle": {
    en: "Structured Plan Awaiting Approval",
    zhCN: "结构化执行计划待确认",
    zhTW: "結構化執行計畫待確認",
  },
  "wf.cardStageBadge": {
    en: "Stage: {stage}",
    zhCN: "阶段：{stage}",
    zhTW: "階段：{stage}",
  },
  "wf.verifyCmdBadge": {
    en: "Verify: {cmd}",
    zhCN: "验证命令：{cmd}",
    zhTW: "驗證命令：{cmd}",
  },
  "wf.verificationTitle": {
    en: "Verification Checks",
    zhCN: "验收检查清单",
    zhTW: "驗收檢查清單",
  },
  "wf.openQuestionsTitle": {
    en: "Open Questions",
    zhCN: "待确认事项",
    zhTW: "待確認事項",
  },
  "wf.stepEvidenceBadge": {
    en: "Evidence: {evidence}",
    zhCN: "核验证据：{evidence}",
    zhTW: "核驗證據：{evidence}",
  },
  "wf.stepRiskBadge": {
    en: "Risk: {risk}",
    zhCN: "风险：{risk}",
    zhTW: "風險：{risk}",
  },
} satisfies Catalog;
