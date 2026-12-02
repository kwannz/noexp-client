import type { Catalog } from "./types";

export const monitorCatalog = {
  "monitor.drawerTitle": {
    en: "Monitor & Metrics",
    zhCN: "运行监控与指标",
    zhTW: "運行監控與指標",
  },
  "monitor.title": {
    en: "Activity & Error Monitor",
    zhCN: "运行监控与错误热区",
    zhTW: "執行監控與錯誤熱區",
  },
  "monitor.subtitle": {
    en: "Track run reliability, exact file:line error hotspots, and usage trends",
    zhCN: "查看运行成功率、精确到文件与行号的错误热区与使用趋势",
    zhTW: "檢視執行成功率、精確到檔案與行號的錯誤熱區與使用趨勢",
  },
  "monitor.window24h": {
    en: "24h",
    zhCN: "24 小时",
    zhTW: "24 小時",
  },
  "monitor.window7d": {
    en: "7d",
    zhCN: "7 天",
    zhTW: "7 天",
  },
  "monitor.window30d": {
    en: "30d",
    zhCN: "30 天",
    zhTW: "30 天",
  },
  "monitor.refresh": {
    en: "Refresh",
    zhCN: "刷新",
    zhTW: "重新整理",
  },
  "monitor.kpiTotalRuns": {
    en: "Total Runs",
    zhCN: "总运行次数",
    zhTW: "總執行次數",
  },
  "monitor.kpiSuccessRate": {
    en: "Success Rate",
    zhCN: "成功率",
    zhTW: "成功率",
  },
  "monitor.kpiFailedRuns": {
    en: "{count} failed",
    zhCN: "{count} 次失败",
    zhTW: "{count} 次失敗",
  },
  "monitor.kpiTotalTokens": {
    en: "Total Tokens",
    zhCN: "累计 Token",
    zhTW: "累計 Token",
  },
  "monitor.kpiAvgLatency": {
    en: "Avg Duration",
    zhCN: "平均耗时",
    zhTW: "平均耗時",
  },
  "monitor.kpiOpenFeedback": {
    en: "Open Reports",
    zhCN: "待处理反馈",
    zhTW: "待處理回饋",
  },
  "monitor.hotspotsTitle": {
    en: "Top Error Hotspots (file:line)",
    zhCN: "高频错误源码热区（file:line）",
    zhTW: "高頻錯誤原始碼熱區（file:line）",
  },
  "monitor.hotspotsEmpty": {
    en: "No error hotspots recorded in this window.",
    zhCN: "当前时间窗口内无错误热区记录。",
    zhTW: "目前時間區間內無錯誤熱區記錄。",
  },
  "monitor.hotspotCount": {
    en: "{count}×",
    zhCN: "{count} 次",
    zhTW: "{count} 次",
  },
  "monitor.inspectTrace": {
    en: "Trace",
    zhCN: "查轨迹",
    zhTW: "查軌跡",
  },
  "monitor.reportHotspot": {
    en: "Report",
    zhCN: "提反馈",
    zhTW: "提回饋",
  },
  "monitor.unknownLocation": {
    en: "Location unavailable",
    zhCN: "未记录源码位置",
    zhTW: "未記錄原始碼位置",
  },
  "monitor.trendsTitle": {
    en: "Usage & Error Trends",
    zhCN: "使用量与错误趋势",
    zhTW: "使用量與錯誤趨勢",
  },
  "monitor.trendsEmpty": {
    en: "No activity buckets recorded in this window.",
    zhCN: "当前时间窗口内暂无分桶统计。",
    zhTW: "目前時間區間內尚無分桶統計。",
  },
  "monitor.trendsRunsLabel": {
    en: "{runs} runs · {errors} errors",
    zhCN: "{runs} 次运行 · {errors} 次错误",
    zhTW: "{runs} 次執行 · {errors} 次錯誤",
  },
  "monitor.recentTraceTitle": {
    en: "Recent Run Trace",
    zhCN: "最近运行轨迹",
    zhTW: "最近執行軌跡",
  },
  "monitor.recentTraceEmpty": {
    en: "No recent trace events.",
    zhCN: "暂无最近运行轨迹。",
    zhTW: "尚無最近執行軌跡。",
  },
  "monitor.recentFeedbackTitle": {
    en: "Recent Feedback",
    zhCN: "最近反馈",
    zhTW: "最近回饋",
  },
  "monitor.recentFeedbackEmpty": {
    en: "No recent feedback reports.",
    zhCN: "暂无最近反馈记录。",
    zhTW: "尚無最近回饋記錄。",
  },
  "monitor.openFeedbackInbox": {
    en: "Open Feedback",
    zhCN: "打开反馈箱",
    zhTW: "開啟回饋匣",
  },
  "monitor.updatedAt": {
    en: "Updated {time}",
    zhCN: "更新于 {time}",
    zhTW: "更新於 {time}",
  },
  "monitor.codeMetricsTab": {
    en: "Code Metrics",
    zhCN: "代码度量",
    zhTW: "程式碼度量",
  },
  "monitor.versionsTab": {
    en: "Versions",
    zhCN: "版本里程碑",
    zhTW: "版本里程碑",
  },
} satisfies Catalog;
