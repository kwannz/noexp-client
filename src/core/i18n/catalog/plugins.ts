import type { Catalog } from "./types";

export const pluginsCatalog = {
  "plugins.drawerTitle": {
    en: "MCP Plugins",
    zhCN: "MCP 插件",
    zhTW: "MCP 外掛",
  },
  "plugins.drawerSubtitle": {
    en: "Local out-of-process tools over stdio",
    zhCN: "基于标准输入输出的本地进程外工具",
    zhTW: "透過標準輸入輸出的本機行程外工具",
  },
  "plugins.trustWarningTitle": {
    en: "Enabling a plugin means trusting its author",
    zhCN: "启用一个插件等于信任它的作者",
    zhTW: "啟用一個外掛等於信任它的作者",
  },
  "plugins.trustWarningBody": {
    en: "A plugin is a local program running with your system permissions (no OS sandbox). It can read your files or call ego lite directly outside noexp's guardrails. Out-of-process isolation only prevents a plugin crash from bringing down noexp.",
    zhCN: "插件是以你的系统权限运行的本地程序（不提供系统级沙箱）。它能直接读取你的文件或调用 ego lite，这些行为不经过 noexp 护栏；进程外运行只保证它崩溃时不带走 noexp。",
    zhTW: "外掛是以你的系統權限執行的本機程式（不提供系統級沙盒）。它能直接讀取你的檔案或呼叫 ego lite，這些行為不經過 noexp 護欄；行程外執行只保證它崩潰時不帶走 noexp。",
  },
  "plugins.registerToggle": {
    en: "Add plugin",
    zhCN: "添加插件",
    zhTW: "新增外掛",
  },
  "plugins.cancelRegister": {
    en: "Cancel",
    zhCN: "取消",
    zhTW: "取消",
  },
  "plugins.importJsonLabel": {
    en: "Paste manifest.json (optional)",
    zhCN: "粘贴 manifest.json（可选）",
    zhTW: "貼上 manifest.json（選填）",
  },
  "plugins.importJsonButton": {
    en: "Fill from JSON",
    zhCN: "从 JSON 填充",
    zhTW: "從 JSON 填入",
  },
  "plugins.fieldId": {
    en: "Plugin ID",
    zhCN: "插件 ID",
    zhTW: "外掛 ID",
  },
  "plugins.fieldName": {
    en: "Display name",
    zhCN: "显示名称",
    zhTW: "顯示名稱",
  },
  "plugins.fieldVersion": {
    en: "Version",
    zhCN: "版本",
    zhTW: "版本",
  },
  "plugins.fieldDescription": {
    en: "Purpose",
    zhCN: "用途说明",
    zhTW: "用途說明",
  },
  "plugins.fieldCommand": {
    en: "Launch command",
    zhCN: "启动命令",
    zhTW: "啟動指令",
  },
  "plugins.fieldArgs": {
    en: "Arguments (one per line)",
    zhCN: "启动参数（每行一个）",
    zhTW: "啟動參數（每行一個）",
  },
  "plugins.fieldEntryPath": {
    en: "Entry file path (SHA-256 verified)",
    zhCN: "入口文件路径（SHA-256 校验）",
    zhTW: "入口檔案路徑（SHA-256 校驗）",
  },
  "plugins.fieldEnvAllowlist": {
    en: "Declared environment variables (comma or newline separated)",
    zhCN: "声明的环境变量名单（逗号或换行分隔）",
    zhTW: "宣告的環境變數名單（逗號或換行分隔）",
  },
  "plugins.registerSubmit": {
    en: "Register manifest (Step 0)",
    zhCN: "登记清单（待确认）",
    zhTW: "登記清單（待確認）",
  },
  "plugins.registering": {
    en: "Registering…",
    zhCN: "登记中…",
    zhTW: "登記中…",
  },
  "plugins.emptyTitle": {
    en: "No MCP plugins registered",
    zhCN: "尚未登记 MCP 插件",
    zhTW: "尚未登記 MCP 外掛",
  },
  "plugins.emptyBody": {
    en: "Register a local MCP stdio plugin manifest (for example examples/mcp-demo-plugin/manifest.json) to start the two-step approval flow.",
    zhCN: "登记一个本地 MCP stdio 插件清单（例如 examples/mcp-demo-plugin/manifest.json），即可进入两步确认启用流程。",
    zhTW: "登記一個本機 MCP stdio 外掛清單（例如 examples/mcp-demo-plugin/manifest.json），即可進入兩步確認啟用流程。",
  },
  "plugins.step1Badge": {
    en: "Step 1 of 2 · Review manifest",
    zhCN: "第 1/2 步 · 核对清单",
    zhTW: "第 1/2 步 · 核對清單",
  },
  "plugins.step2Badge": {
    en: "Step 2 of 2 · Review tools",
    zhCN: "第 2/2 步 · 核对工具",
    zhTW: "第 2/2 步 · 核對工具",
  },
  "plugins.statusEnabled": {
    en: "Enabled",
    zhCN: "已启用",
    zhTW: "已啟用",
  },
  "plugins.statusDisabled": {
    en: "Disabled",
    zhCN: "已停用",
    zhTW: "已停用",
  },
  "plugins.statusTampered": {
    en: "Tampered · Disabled",
    zhCN: "文件已变更 · 已停用",
    zhTW: "檔案已變更 · 已停用",
  },
  "plugins.tamperedBanner": {
    en: "Manifest or entry file changed on disk. This plugin was automatically disabled and all per-tool auto-confirmations were cleared. Review the manifest again before re-enabling.",
    zhCN: "检测到清单或入口文件发生变化。该插件已自动停用，且所有工具的“以后不再询问”已清空。请重新核对清单后再启用。",
    zhTW: "偵測到清單或入口檔案發生變化。該外掛已自動停用，且所有工具的「以後不再詢問」已清空。請重新核對清單後再啟用。",
  },
  "plugins.commandLabel": {
    en: "Command",
    zhCN: "启动命令",
    zhTW: "啟動指令",
  },
  "plugins.entryPathLabel": {
    en: "Entry file",
    zhCN: "入口文件",
    zhTW: "入口檔案",
  },
  "plugins.envAllowlistLabel": {
    en: "Allowed env vars",
    zhCN: "允许的环境变量",
    zhTW: "允許的環境變數",
  },
  "plugins.envDefaultOnly": {
    en: "PATH & HOME only",
    zhCN: "仅 PATH 与主目录",
    zhTW: "僅 PATH 與主目錄",
  },
  "plugins.hashesLabel": {
    en: "Integrity hashes",
    zhCN: "完整性哈希",
    zhTW: "完整性雜湊",
  },
  "plugins.step1ApproveButton": {
    en: "Confirm & start to inspect tools",
    zhCN: "确认清单并启动查看工具",
    zhTW: "確認清單並啟動檢視工具",
  },
  "plugins.step2EnableButton": {
    en: "Confirm tools & enable plugin",
    zhCN: "确认工具并正式启用",
    zhTW: "確認工具並正式啟用",
  },
  "plugins.disableButton": {
    en: "Disable",
    zhCN: "停用",
    zhTW: "停用",
  },
  "plugins.deleteButton": {
    en: "Delete",
    zhCN: "删除",
    zhTW: "刪除",
  },
  "plugins.discoveredToolsTitle": {
    en: "Tools ({count})",
    zhCN: "提供的工具（{count}）",
    zhTW: "提供的工具（{count}）",
  },
  "plugins.noToolsDiscovered": {
    en: "No tools discovered yet.",
    zhCN: "尚未发现工具。",
    zhTW: "尚未發現工具。",
  },
  "plugins.autoApproveLabel": {
    en: "Skip confirmation next time",
    zhCN: "以后不再询问",
    zhTW: "以後不再詢問",
  },
  "plugins.autoApproveHint": {
    en: "Plugin tools ask before every call by default. Turning this on applies only to this tool and resets automatically if the manifest or entry file changes.",
    zhCN: "插件工具默认每次调用都询问确认。开启后仅对当前工具生效，且清单一变自动失效。",
    zhTW: "外掛工具預設每次呼叫都詢問確認。開啟後僅對目前工具生效，且清單元變自動失效。",
  },
  "plugins.noexpGuardrailHint": {
    en: "noexp's safety guardrails still inspect model arguments sent to plugin tools.",
    zhCN: "noexp 这一侧的安全护栏仍会照常检查模型传给插件的参数。",
    zhTW: "noexp 這一側的安全護欄仍會照常檢查模型傳給外掛的參數。",
  },
  "plugins.refreshButton": {
    en: "Refresh",
    zhCN: "刷新",
    zhTW: "重新整理",
  },
  "plugins.errorPrefix": {
    en: "Plugin error",
    zhCN: "插件操作失败",
    zhTW: "外掛操作失敗",
  },
  "plugins.validationMissingFields": {
    en: "Plugin ID, display name, launch command, and entry file path are required.",
    zhCN: "请填写插件 ID、显示名称、启动命令和入口文件路径。",
    zhTW: "請填寫外掛 ID、顯示名稱、啟動指令與入口檔案路徑。",
  },
  "plugins.validationInvalidId": {
    en: "Plugin ID must use lowercase letters, digits, hyphens, or underscores without spaces or dots.",
    zhCN: "插件 ID 只能包含小写字母、数字、短横线或下划线，不能含空格或点号。",
    zhTW: "外掛 ID 僅可使用小寫字母、數字、連字號或底線，不可含空白或點號。",
  },
  "plugins.validationInvalidJson": {
    en: "Invalid plugin manifest JSON.",
    zhCN: "无效的插件清单 JSON。",
    zhTW: "無效的外掛清單 JSON。",
  },
} satisfies Catalog;
