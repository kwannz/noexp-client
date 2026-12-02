import type { Catalog } from "./types";

export const diagCatalog = {
  "diag.title": {
    en: "Diagnostics",
    zhCN: "诊断面板",
    zhTW: "診斷面板",
  },
  "diag.subtitle": {
    en: "Inspect recent run steps, timings, and errors",
    zhCN: "按运行记录查看步骤、耗时与错误码",
    zhTW: "依執行紀錄檢視步驟、耗時與錯誤碼",
  },
  "diag.subtitleRun": {
    en: "Run {runId}",
    zhCN: "运行 {runId}",
    zhTW: "執行 {runId}",
  },
  "diag.refresh": {
    en: "Refresh",
    zhCN: "刷新",
    zhTW: "重新整理",
  },
  "diag.copyTrace": {
    en: "Copy Trace",
    zhCN: "复制轨迹",
    zhTW: "複製軌跡",
  },
  "diag.eventCount": {
    en: "{count} events",
    zhCN: "共 {count} 条事件",
    zhTW: "共 {count} 筆事件",
  },
  "diag.empty": {
    en: "No trace events recorded yet.",
    zhCN: "暂无运行轨迹记录。",
    zhTW: "尚無執行軌跡紀錄。",
  },
  "diag.whatHappened": {
    en: "What happened?",
    zhCN: "查看发生了什么",
    zhTW: "查看發生了什麼",
  },
  "diag.copyDiagnostics": {
    en: "Copy diagnostics",
    zhCN: "复制诊断信息",
    zhTW: "複製診斷資訊",
  },
  "diag.diagnosticsCopied": {
    en: "Diagnostics copied",
    zhCN: "已复制诊断信息",
    zhTW: "已複製診斷資訊",
  },
  "diag.childRun": {
    en: "Child run",
    zhCN: "子运行",
    zhTW: "子執行",
  },
  "diag.clearFilter": {
    en: "Show all",
    zhCN: "查看全部",
    zhTW: "檢視全部",
  },
  "diag.rootRun": {
    en: "Root",
    zhCN: "根运行",
    zhTW: "根執行",
  },
  "diag.delegatedCount": {
    en: "{count} sub-runs",
    zhCN: "{count} 个子运行",
    zhTW: "{count} 個子執行",
  },
  "diag.reworkRound": {
    en: "Rework #{round}",
    zhCN: "返工第 {round} 轮",
    zhTW: "返工第 {round} 輪",
  },
  "diag.attemptBadge": {
    en: "Attempt #{attempt}",
    zhCN: "第 {attempt} 次尝试",
    zhTW: "第 {attempt} 次嘗試",
  },
  "diag.durationMs": {
    en: "{ms} ms",
    zhCN: "{ms} ms",
    zhTW: "{ms} ms",
  },
  "diag.durationSec": {
    en: "{sec}s",
    zhCN: "{sec}s",
    zhTW: "{sec}s",
  },
  "diag.filterAllRoles": {
    en: "All roles",
    zhCN: "全部角色",
    zhTW: "全部角色",
  },
  "diag.filterErrorsOnly": {
    en: "Errors only",
    zhCN: "仅看错误",
    zhTW: "僅看錯誤",
  },
  "diag.filterReworkOnly": {
    en: "Rework only",
    zhCN: "仅看返工",
    zhTW: "僅看返工",
  },
  "diag.searchPlaceholder": {
    en: "Filter by run ID, role, event, or error…",
    zhCN: "按运行 ID、角色、事件或错误码筛选…",
    zhTW: "按執行 ID、角色、事件或錯誤碼篩選…",
  },
  "diag.expandAll": {
    en: "Expand all",
    zhCN: "全部展开",
    zhTW: "全部展開",
  },
  "diag.collapseAll": {
    en: "Collapse all",
    zhCN: "全部折叠",
    zhTW: "全部折疊",
  },
  "diag.eventsSummary": {
    en: "{count} events",
    zhCN: "{count} 条事件",
    zhTW: "{count} 條事件",
  },
  "diag.noMatchingRuns": {
    en: "No runs match the current filters.",
    zhCN: "没有符合当前筛选条件的运行记录。",
    zhTW: "沒有符合目前篩選條件的執行記錄。",
  },
  "diag.errorCount": {
    en: "{count} errors",
    zhCN: "{count} 个错误",
    zhTW: "{count} 個錯誤",
  },
  "diag.depthLabel": {
    en: "L{depth}",
    zhCN: "L{depth}",
    zhTW: "L{depth}",
  },
  "diag.status.completed": {
    en: "Completed",
    zhCN: "已完成",
    zhTW: "已完成",
  },
  "diag.status.failed": {
    en: "Failed",
    zhCN: "失败",
    zhTW: "失敗",
  },
  "diag.status.cancelled": {
    en: "Cancelled",
    zhCN: "已取消",
    zhTW: "已取消",
  },
  "diag.status.running": {
    en: "Running",
    zhCN: "运行中",
    zhTW: "執行中",
  },
  "diag.toggleBranch": {
    en: "Toggle run details",
    zhCN: "展开或收起运行详情",
    zhTW: "展開或收起執行詳情",
  },
  "diag.hubSubtitle": {
    en: "Run trace, self-check, monitor, and issue reports",
    zhCN: "运行轨迹、系统自检、运行监控与问题反馈",
    zhTW: "執行軌跡、系統自檢、執行監控與問題回饋",
  },
  "diag.tab.trace": {
    en: "Trace",
    zhCN: "运行轨迹",
    zhTW: "執行軌跡",
  },
  "diag.tab.monitor": {
    en: "Monitor",
    zhCN: "监控",
    zhTW: "監控",
  },
  "diag.tab.feedback": {
    en: "Feedback",
    zhCN: "反馈",
    zhTW: "回饋",
  },
} satisfies Catalog;
