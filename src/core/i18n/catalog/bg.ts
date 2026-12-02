import type { Catalog } from "./types";

export const bgCatalog = {
  "bg.pillIdle": {
    en: "Activity",
    zhCN: "后台活动",
    zhTW: "背景活動",
  },
  "bg.pillRunning": {
    en: "{count} active",
    zhCN: "{count} 项运行中",
    zhTW: "{count} 項執行中",
  },
  "bg.pillTooltip": {
    en: "View live background tasks & workflow progress",
    zhCN: "查看实时后台任务与分阶段工作流进度",
    zhTW: "檢視即時背景任務與分階段工作流進度",
  },
  "bg.drawerTitle": {
    en: "Background Tasks & Workflow",
    zhCN: "后台任务与工作流中心",
    zhTW: "背景任務與工作流中心",
  },
  "bg.drawerSubtitle": {
    en: "Live activity across runs, terminal, schedules, and structured Plan-First workflows",
    zhCN: "实时查看对话运行、终端、定时任务与 Plan-First 分阶段工作流",
    zhTW: "即時檢視對話執行、終端、排程任務與 Plan-First 分階段工作流",
  },
  "bg.sectionTasks": {
    en: "Background Tasks",
    zhCN: "实时后台任务",
    zhTW: "即時背景任務",
  },
  "bg.runningGroup": {
    en: "Running ({count})",
    zhCN: "运行中（{count}）",
    zhTW: "執行中（{count}）",
  },
  "bg.recentGroup": {
    en: "Recent ({count})",
    zhCN: "近期记录（{count}）",
    zhTW: "近期紀錄（{count}）",
  },
  "bg.emptyTasks": {
    en: "No active or recent background tasks.",
    zhCN: "当前没有运行中或近期的后台任务。",
    zhTW: "目前沒有執行中或近期的背景任務。",
  },
  "bg.stopTask": {
    en: "Stop",
    zhCN: "停止",
    zhTW: "停止",
  },
  "bg.backgroundCommand": {
    en: "Background command",
    zhCN: "后台命令",
    zhTW: "背景指令",
  },
  "bg.openDiagnostics": {
    en: "Trace",
    zhCN: "轨迹",
    zhTW: "軌跡",
  },
  "bg.refresh": {
    en: "Refresh",
    zhCN: "刷新",
    zhTW: "重新整理",
  },
  "bg.kind.agent_run": {
    en: "Agent Run",
    zhCN: "主运行",
    zhTW: "主執行",
  },
  "bg.kind.sub_agent": {
    en: "Sub-Agent",
    zhCN: "子代理",
    zhTW: "子代理",
  },
  "bg.kind.schedule": {
    en: "Schedule",
    zhCN: "定时任务",
    zhTW: "排程任務",
  },
  "bg.kind.terminal": {
    en: "Terminal",
    zhCN: "本地终端",
    zhTW: "本機終端",
  },
  "bg.kind.ssh": {
    en: "SSH",
    zhCN: "SSH 远端",
    zhTW: "SSH 遠端",
  },
  "bg.kind.plugin": {
    en: "Plugin",
    zhCN: "插件",
    zhTW: "外掛",
  },
  "bg.kind.workflow": {
    en: "Workflow",
    zhCN: "工作流",
    zhTW: "工作流",
  },
  "bg.status.queued": {
    en: "Queued",
    zhCN: "排队中",
    zhTW: "排隊中",
  },
  "bg.status.running": {
    en: "Running",
    zhCN: "运行中",
    zhTW: "執行中",
  },
  "bg.status.awaiting_approval": {
    en: "Awaiting Approval",
    zhCN: "待批准",
    zhTW: "待核准",
  },
  "bg.status.completed": {
    en: "Completed",
    zhCN: "已完成",
    zhTW: "已完成",
  },
  "bg.status.cancelled": {
    en: "Cancelled",
    zhCN: "已取消",
    zhTW: "已取消",
  },
  "bg.status.failed": {
    en: "Failed",
    zhCN: "失败",
    zhTW: "失敗",
  },
  "bg.status.may_still_be_running": {
    en: "May still be running",
    zhCN: "可能仍在运行",
    zhTW: "可能仍在執行",
  },
} satisfies Catalog;
