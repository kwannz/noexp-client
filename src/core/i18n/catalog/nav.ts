import type { Catalog } from "./types";

export const navCatalog = {
  "nav.hideSidebar": {
    en: "Hide sidebar (⌘B)",
    zhCN: "收起侧边栏 (⌘B)",
    zhTW: "隱藏側邊欄 (⌘B)",
  },
  "nav.showSidebar": {
    en: "Show sidebar (⌘B)",
    zhCN: "展开侧边栏 (⌘B)",
    zhTW: "顯示側邊欄 (⌘B)",
  },
  "nav.toggleSidebarAria": {
    en: "Toggle sidebar",
    zhCN: "切换侧边栏",
    zhTW: "切換側邊欄",
  },
  "nav.selectModel": {
    en: "Select Model",
    zhCN: "选择模型",
    zhTW: "選擇模型",
  },
  "nav.toggleSshAria": {
    en: "Toggle SSH drawer",
    zhCN: "切换 SSH 抽屉",
    zhTW: "切換 SSH 面板",
  },
  "nav.contextTooltip": {
    en: "Context: {used} / {total} ({pct}%)",
    zhCN: "上下文：{used} / {total} ({pct}%)",
    zhTW: "上下文：{used} / {total} ({pct}%)",
  },
  "nav.contextTooltipNoSystem": {
    en: "Context: {used} / {total} ({pct}%), excluding the system protocol until the next message is sent",
    zhCN: "上下文：{used} / {total} ({pct}%)，发送下一条消息前不含系统协议",
    zhTW: "上下文：{used} / {total} ({pct}%)，傳送下一則訊息前不含系統協定",
  },
  "nav.contextEmptyTooltip": {
    en: "Context Usage",
    zhCN: "上下文占用",
    zhTW: "上下文佔用",
  },
  "nav.toggleBudgetAria": {
    en: "Toggle context budget",
    zhCN: "切换上下文预算",
    zhTW: "切換上下文預算",
  },
  "nav.closeWorkspace": {
    en: "Close workspace",
    zhCN: "关闭分屏工作区",
    zhTW: "關閉分割工作區",
  },
  "nav.openWorkspace": {
    en: "Open workspace",
    zhCN: "打开分屏工作区",
    zhTW: "開啟分割工作區",
  },
  "nav.toggleWorkspaceAria": {
    en: "Toggle right workspace",
    zhCN: "切换右侧工作区",
    zhTW: "切換右側工作區",
  },
  "nav.gatewayNotConfigured": {
    en: "Gateway not configured — click to add API Key",
    zhCN: "尚未配置网关 — 点击添加 API Key",
    zhTW: "尚未設定閘道 — 點擊新增 API 金鑰",
  },
  "nav.gatewayConnected": {
    en: "Gateway connected ({host})",
    zhCN: "已连接网关 ({host})",
    zhTW: "已連線閘道 ({host})",
  },
  "nav.connectApi": {
    en: "Connect Gateway",
    zhCN: "配置 API",
    zhTW: "設定 API",
  },
  "nav.switchToLight": {
    en: "Switch to Light theme",
    zhCN: "切换为浅色主题",
    zhTW: "切換至淺色主題",
  },
  "nav.switchToDark": {
    en: "Switch to Dark theme",
    zhCN: "切换为深色主题",
    zhTW: "切換至深色主題",
  },
  "nav.toggleThemeAria": {
    en: "Toggle light or dark theme",
    zhCN: "切换浅色或深色主题",
    zhTW: "切換淺色或深色主題",
  },
  "nav.settingsTooltip": {
    en: "Settings (⌘,)",
    zhCN: "设置 (⌘,)",
    zhTW: "設定 (⌘,)",
  },
  "nav.toggleSettingsAria": {
    en: "Toggle settings",
    zhCN: "切换设置",
    zhTW: "切換設定",
  },
  "nav.diagnosticsTooltip": {
    en: "Diagnostics (Trace · Monitor · Feedback)",
    zhCN: "诊断（轨迹 · 监控 · 反馈）",
    zhTW: "診斷（軌跡 · 監控 · 回饋）",
  },
  "nav.toggleDiagnosticsAria": {
    en: "Open diagnostics drawer",
    zhCN: "打开诊断面板",
    zhTW: "開啟診斷面板",
  },
  "nav.estimatedModel": {
    en: "Estimated specs",
    zhCN: "估算规格",
    zhTW: "估算規格",
  },
  "nav.memoryTooltip": {
    en: "Memory Palaces",
    zhCN: "记忆宫殿",
    zhTW: "記憶宮殿",
  },
  "nav.toggleMemoryAria": {
    en: "Toggle memory palaces drawer",
    zhCN: "打开或关闭记忆宫殿抽屉",
    zhTW: "開啟或關閉記憶宮殿抽屜",
  },
  "nav.pluginsTooltip": {
    en: "MCP Plugins",
    zhCN: "MCP 插件",
    zhTW: "MCP 外掛",
  },
  "nav.togglePluginsAria": {
    en: "Toggle MCP plugins drawer",
    zhCN: "打开或关闭 MCP 插件抽屉",
    zhTW: "開啟或關閉 MCP 外掛抽屜",
  },
  "nav.monitorTooltip": {
    en: "Activity & Error Monitor",
    zhCN: "运行监控与错误热区",
    zhTW: "執行監控與錯誤熱區",
  },
  "nav.toggleMonitorAria": {
    en: "Toggle activity & error monitor",
    zhCN: "切换运行监控面板",
    zhTW: "切換執行監控面板",
  },
  "nav.feedbackTooltip": {
    en: "Feedback & Issue Reports",
    zhCN: "问题反馈与报错收件箱",
    zhTW: "問題回饋與報錯收件匣",
  },
  "nav.toggleFeedbackAria": {
    en: "Toggle feedback & issue reports",
    zhCN: "切换问题反馈面板",
    zhTW: "切換問題回饋面板",
  },
  "nav.skillsTooltip": {
    en: "Skills Library",
    zhCN: "技能库",
    zhTW: "技能庫",
  },
  "nav.toggleSkillsAria": {
    en: "Toggle skills library",
    zhCN: "切换技能库面板",
    zhTW: "切換技能庫面板",
  },
  "nav.schedulesTooltip": {
    en: "Scheduled Tasks",
    zhCN: "定时任务循环",
    zhTW: "排程任務循環",
  },
  "nav.toggleSchedulesAria": {
    en: "Toggle scheduled tasks",
    zhCN: "切换定时任务面板",
    zhTW: "切換排程任務面板",
  },
  "nav.tasksTooltip": {
    en: "Tasks (Todos · Workflows · Schedules)",
    zhCN: "任务（待办 · 工作流 · 定时）",
    zhTW: "任務（待辦 · 工作流 · 排程）",
  },
  "nav.toggleTasksAria": {
    en: "Toggle Todos and Work Tasks",
    zhCN: "打开或关闭待办与层级任务",
    zhTW: "開啟或關閉待辦與層級任務",
  },
  "nav.toolsMenu": {
    en: "Tools",
    zhCN: "工具",
    zhTW: "工具",
  },
  "nav.systemMenu": {
    en: "System",
    zhCN: "系统",
    zhTW: "系統",
  },
  "nav.diffTab": {
    en: "Diff",
    zhCN: "变更",
    zhTW: "變更",
  },
  "nav.terminalShort": {
    en: "Terminal",
    zhCN: "终端",
    zhTW: "終端",
  },
  "nav.workflowsItem": {
    en: "Workflows",
    zhCN: "工作流与后台任务",
    zhTW: "工作流與背景任務",
  },
  "nav.languageLabel": {
    en: "Language",
    zhCN: "界面语言",
    zhTW: "介面語言",
  },
  "nav.rulesItem": {
    en: "Safety Rules",
    zhCN: "安全规则",
    zhTW: "安全規則",
  },
  "nav.rolesItem": {
    en: "Agent Roles",
    zhCN: "智能体角色",
    zhTW: "智慧體角色",
  },
  "nav.grayBadge": {
    en: "Gray",
    zhCN: "灰度版",
    zhTW: "灰度版",
  },
  "nav.grayAria": {
    en: "Gray build: test gateway {host}",
    zhCN: "灰度版：连接测试网关 {host}",
    zhTW: "灰度版：連線測試閘道 {host}",
  },
} satisfies Catalog;
