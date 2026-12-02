import type { Catalog } from "./types";

export const permCatalog = {
  "perm.mode.plan": {
    en: "Plan",
    zhCN: "规划",
    zhTW: "規劃",
  },
  "perm.mode.collaborate": {
    en: "Collaborate",
    zhCN: "协作",
    zhTW: "協作",
  },
  "perm.mode.yolo": {
    en: "YOLO",
    zhCN: "YOLO",
    zhTW: "YOLO",
  },
  "perm.desc.plan": {
    en: "Read-only planning. Blocks all file writes and mutating commands.",
    zhCN: "只读规划，禁止写入文件与变更命令。",
    zhTW: "唯讀規劃，禁止寫入檔案與變更命令。",
  },
  "perm.desc.collaborate": {
    en: "Ask before workspace file edits or non-readonly commands; allows conversation-scoped file-edit grants.",
    zhCN: "修改文件与非只读命令前请求确认，可授权本对话内改文件不再问。",
    zhTW: "修改檔案與非唯讀命令前請求確認，可授權本對話內改檔不再詢問。",
  },
  "perm.desc.yolo": {
    en: "Auto-run sandboxed edits & commands inside a dedicated Git worktree; outside-workspace writes are denied and fixed safety rules still ask.",
    zhCN: "独立工作树沙箱内自动改文件与执行命令；禁止工作区外写入，固定安全底线仍需确认。",
    zhTW: "獨立工作樹沙箱內自動改檔與執行命令；禁止工作區外寫入，固定安全底線仍需確認。",
  },
  "perm.cycleTooltip": {
    en: "Permission mode: {mode} (Shift+Tab to cycle)",
    zhCN: "当前权限模式：{mode}（按 Shift+Tab 循环切换）",
    zhTW: "目前權限模式：{mode}（按 Shift+Tab 循環切換）",
  },
  "perm.selectorTitle": {
    en: "Permission Mode",
    zhCN: "权限模式",
    zhTW: "權限模式",
  },
  "perm.shiftTabHint": {
    en: "Shift+Tab",
    zhCN: "Shift+Tab",
    zhTW: "Shift+Tab",
  },
} satisfies Catalog;
