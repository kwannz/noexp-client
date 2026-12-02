import type { Catalog } from "./types";

export const rolesCatalog = {
  "roles.title": {
    en: "Agent Roles",
    zhCN: "角色管理",
    zhTW: "角色管理",
  },
  "roles.subtitle": {
    en: "Built-in roles are read-only; copy one to create custom templates and tool limits",
    zhCN: "内置角色只读；可复制修改提示词、工具清单与执行限额",
    zhTW: "內建角色唯讀；可複製修改提示詞、工具清單與執行限額",
  },
  "roles.builtinSection": {
    en: "Built-in Roles (Read-only)",
    zhCN: "内置角色（只读）",
    zhTW: "內建角色（唯讀）",
  },
  "roles.customSection": {
    en: "Custom Roles",
    zhCN: "自定义角色",
    zhTW: "自訂角色",
  },
  "roles.copyToCustomize": {
    en: "Copy & Customize",
    zhCN: "复制并自定义",
    zhTW: "複製並自訂",
  },
  "roles.newCustomRole": {
    en: "New Custom Role",
    zhCN: "新建自定义角色",
    zhTW: "新增自訂角色",
  },
  "roles.nameLabel": {
    en: "Role Name",
    zhCN: "角色名称",
    zhTW: "角色名稱",
  },
  "roles.descLabel": {
    en: "Description",
    zhCN: "用途说明",
    zhTW: "用途說明",
  },
  "roles.promptLabel": {
    en: "Role Instructions (applied after system safety protocol)",
    zhCN: "角色指令（排在系统安全协议之后，无法覆盖安全底线）",
    zhTW: "角色指令（排在系統安全協議之後，無法覆蓋安全底線）",
  },
  "roles.toolsLabel": {
    en: "Allowed Tools",
    zhCN: "允许使用的工具",
    zhTW: "允許使用的工具",
  },
  "roles.extraToolsPlaceholder": {
    en: "Extra tool names (comma-separated, e.g. plugin.demo.echo)",
    zhCN: "额外工具名（逗号分隔，如 plugin.demo.echo）",
    zhTW: "額外工具名（逗號分隔，如 plugin.demo.echo）",
  },
  "roles.maxStepsLabel": {
    en: "Max Tool Steps",
    zhCN: "最大工具步数",
    zhTW: "最大工具步數",
  },
  "roles.maxDurationLabel": {
    en: "Max Duration (sec)",
    zhCN: "最大时长（秒）",
    zhTW: "最大時長（秒）",
  },
  "roles.saveRole": {
    en: "Save Role",
    zhCN: "保存角色",
    zhTW: "儲存角色",
  },
  "roles.noCustomRoles": {
    en: "No custom roles yet. Copy a built-in role or create a new one.",
    zhCN: "暂无自定义角色。可复制内置角色或直接新建。",
    zhTW: "尚無自訂角色。可複製內建角色或直接新建。",
  },
  "roles.saved": {
    en: "Custom role saved",
    zhCN: "已保存自定义角色",
    zhTW: "已儲存自訂角色",
  },
  "roles.deleted": {
    en: "Custom role deleted",
    zhCN: "已删除自定义角色",
    zhTW: "已刪除自訂角色",
  },
} satisfies Catalog;
