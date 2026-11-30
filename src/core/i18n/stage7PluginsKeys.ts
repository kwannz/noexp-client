import { useCallback } from "react";
import { useI18n, type Locale, type TranslationParams } from "@/core/i18n";

const stage7PluginsEn = {
  drawerTitle: "MCP Plugins",
  drawerSubtitle: "Local out-of-process tools over stdio",
  trustWarningTitle: "Enabling a plugin means trusting its author",
  trustWarningBody:
    "A plugin is a local program running with your system permissions (no OS sandbox). It can read your files or call ego lite directly outside noexp's guardrails. Out-of-process isolation only prevents a plugin crash from bringing down noexp.",
  registerToggle: "Add plugin",
  cancelRegister: "Cancel",
  importJsonLabel: "Paste manifest.json (optional)",
  importJsonButton: "Fill from JSON",
  fieldId: "Plugin ID",
  fieldName: "Display name",
  fieldVersion: "Version",
  fieldDescription: "Purpose",
  fieldCommand: "Launch command",
  fieldArgs: "Arguments (one per line)",
  fieldEntryPath: "Entry file path (SHA-256 verified)",
  fieldEnvAllowlist: "Declared environment variables (comma or newline separated)",
  registerSubmit: "Register manifest (Step 0)",
  registering: "Registering…",
  emptyTitle: "No MCP plugins registered",
  emptyBody:
    "Register a local MCP stdio plugin manifest (for example examples/mcp-demo-plugin/manifest.json) to start the two-step approval flow.",
  step1Badge: "Step 1 of 2 · Review manifest",
  step2Badge: "Step 2 of 2 · Review tools",
  statusEnabled: "Enabled",
  statusDisabled: "Disabled",
  statusTampered: "Tampered · Disabled",
  tamperedBanner:
    "Manifest or entry file changed on disk. This plugin was automatically disabled and all per-tool auto-confirmations were cleared. Review the manifest again before re-enabling.",
  commandLabel: "Command",
  entryPathLabel: "Entry file",
  envAllowlistLabel: "Allowed env vars",
  envDefaultOnly: "PATH & HOME only",
  hashesLabel: "Integrity hashes",
  step1ApproveButton: "Confirm & start to inspect tools",
  step2EnableButton: "Confirm tools & enable plugin",
  disableButton: "Disable",
  deleteButton: "Delete",
  discoveredToolsTitle: "Tools ({count})",
  noToolsDiscovered: "No tools discovered yet.",
  autoApproveLabel: "Skip confirmation next time",
  autoApproveHint:
    "Plugin tools ask before every call by default. Turning this on applies only to this tool and resets automatically if the manifest or entry file changes.",
  noexpGuardrailHint:
    "noexp's safety guardrails still inspect model arguments sent to plugin tools.",
  refreshButton: "Refresh",
  errorPrefix: "Plugin error",
  validationMissingFields: "Plugin ID, display name, launch command, and entry file path are required.",
  validationInvalidId:
    "Plugin ID must use lowercase letters, digits, hyphens, or underscores without spaces or dots.",
  validationInvalidJson: "Invalid plugin manifest JSON.",
} as const;

export type Stage7PluginsKey = keyof typeof stage7PluginsEn;
export type Stage7PluginsDictionary = Record<Stage7PluginsKey, string>;

const stage7PluginsZhCN: Stage7PluginsDictionary = {
  drawerTitle: "MCP 插件",
  drawerSubtitle: "基于标准输入输出的本地进程外工具",
  trustWarningTitle: "启用一个插件等于信任它的作者",
  trustWarningBody:
    "插件是以你的系统权限运行的本地程序（不提供系统级沙箱）。它能直接读取你的文件或调用 ego lite，这些行为不经过 noexp 护栏；进程外运行只保证它崩溃时不带走 noexp。",
  registerToggle: "添加插件",
  cancelRegister: "取消",
  importJsonLabel: "粘贴 manifest.json（可选）",
  importJsonButton: "从 JSON 填充",
  fieldId: "插件 ID",
  fieldName: "显示名称",
  fieldVersion: "版本",
  fieldDescription: "用途说明",
  fieldCommand: "启动命令",
  fieldArgs: "启动参数（每行一个）",
  fieldEntryPath: "入口文件路径（SHA-256 校验）",
  fieldEnvAllowlist: "声明的环境变量名单（逗号或换行分隔）",
  registerSubmit: "登记清单（待确认）",
  registering: "登记中…",
  emptyTitle: "尚未登记 MCP 插件",
  emptyBody:
    "登记一个本地 MCP stdio 插件清单（例如 examples/mcp-demo-plugin/manifest.json），即可进入两步确认启用流程。",
  step1Badge: "第 1/2 步 · 核对清单",
  step2Badge: "第 2/2 步 · 核对工具",
  statusEnabled: "已启用",
  statusDisabled: "已停用",
  statusTampered: "文件已变更 · 已停用",
  tamperedBanner:
    "检测到清单或入口文件发生变化。该插件已自动停用，且所有工具的“以后不再询问”已清空。请重新核对清单后再启用。",
  commandLabel: "启动命令",
  entryPathLabel: "入口文件",
  envAllowlistLabel: "允许的环境变量",
  envDefaultOnly: "仅 PATH 与主目录",
  hashesLabel: "完整性哈希",
  step1ApproveButton: "确认清单并启动查看工具",
  step2EnableButton: "确认工具并正式启用",
  disableButton: "停用",
  deleteButton: "删除",
  discoveredToolsTitle: "提供的工具（{count}）",
  noToolsDiscovered: "尚未发现工具。",
  autoApproveLabel: "以后不再询问",
  autoApproveHint:
    "插件工具默认每次调用都询问确认。开启后仅对当前工具生效，且清单一变自动失效。",
  noexpGuardrailHint:
    "noexp 这一侧的安全护栏仍会照常检查模型传给插件的参数。",
  refreshButton: "刷新",
  errorPrefix: "插件操作失败",
  validationMissingFields: "请填写插件 ID、显示名称、启动命令和入口文件路径。",
  validationInvalidId:
    "插件 ID 只能包含小写字母、数字、短横线或下划线，不能含空格或点号。",
  validationInvalidJson: "无效的插件清单 JSON。",
};

const stage7PluginsZhTW: Stage7PluginsDictionary = {
  drawerTitle: "MCP 外掛",
  drawerSubtitle: "透過標準輸入輸出的本機行程外工具",
  trustWarningTitle: "啟用一個外掛等於信任它的作者",
  trustWarningBody:
    "外掛是以你的系統權限執行的本機程式（不提供系統級沙盒）。它能直接讀取你的檔案或呼叫 ego lite，這些行為不經過 noexp 護欄；行程外執行只保證它崩潰時不帶走 noexp。",
  registerToggle: "新增外掛",
  cancelRegister: "取消",
  importJsonLabel: "貼上 manifest.json（選填）",
  importJsonButton: "從 JSON 填入",
  fieldId: "外掛 ID",
  fieldName: "顯示名稱",
  fieldVersion: "版本",
  fieldDescription: "用途說明",
  fieldCommand: "啟動指令",
  fieldArgs: "啟動參數（每行一個）",
  fieldEntryPath: "入口檔案路徑（SHA-256 校驗）",
  fieldEnvAllowlist: "宣告的環境變數名單（逗號或換行分隔）",
  registerSubmit: "登記清單（待確認）",
  registering: "登記中…",
  emptyTitle: "尚未登記 MCP 外掛",
  emptyBody:
    "登記一個本機 MCP stdio 外掛清單（例如 examples/mcp-demo-plugin/manifest.json），即可進入兩步確認啟用流程。",
  step1Badge: "第 1/2 步 · 核對清單",
  step2Badge: "第 2/2 步 · 核對工具",
  statusEnabled: "已啟用",
  statusDisabled: "已停用",
  statusTampered: "檔案已變更 · 已停用",
  tamperedBanner:
    "偵測到清單或入口檔案發生變化。該外掛已自動停用，且所有工具的「以後不再詢問」已清空。請重新核對清單後再啟用。",
  commandLabel: "啟動指令",
  entryPathLabel: "入口檔案",
  envAllowlistLabel: "允許的環境變數",
  envDefaultOnly: "僅 PATH 與主目錄",
  hashesLabel: "完整性雜湊",
  step1ApproveButton: "確認清單並啟動檢視工具",
  step2EnableButton: "確認工具並正式啟用",
  disableButton: "停用",
  deleteButton: "刪除",
  discoveredToolsTitle: "提供的工具（{count}）",
  noToolsDiscovered: "尚未發現工具。",
  autoApproveLabel: "以後不再詢問",
  autoApproveHint:
    "外掛工具預設每次呼叫都詢問確認。開啟後僅對目前工具生效，且清單元變自動失效。",
  noexpGuardrailHint:
    "noexp 這一側的安全護欄仍會照常檢查模型傳給外掛的參數。",
  refreshButton: "重新整理",
  errorPrefix: "外掛操作失敗",
  validationMissingFields: "請填寫外掛 ID、顯示名稱、啟動指令與入口檔案路徑。",
  validationInvalidId:
    "外掛 ID 僅可使用小寫字母、數字、連字號或底線，不可含空白或點號。",
  validationInvalidJson: "無效的外掛清單 JSON。",
};

export const STAGE7_PLUGINS_I18N: Record<Locale, Stage7PluginsDictionary> = {
  en: stage7PluginsEn,
  "zh-CN": stage7PluginsZhCN,
  "zh-TW": stage7PluginsZhTW,
};

export function translateStage7Plugins(
  locale: Locale,
  key: Stage7PluginsKey,
  params?: TranslationParams,
): string {
  const dict = STAGE7_PLUGINS_I18N[locale] ?? STAGE7_PLUGINS_I18N.en;
  const template = dict[key] ?? STAGE7_PLUGINS_I18N.en[key] ?? key;
  if (!params) return template;
  return template.replace(/\{(\w+)\}/g, (match, token: string) => {
    const value = params[token];
    return value === undefined || value === null ? match : String(value);
  });
}

export function useStage7PluginsI18n() {
  const { locale } = useI18n();
  return useCallback(
    (key: Stage7PluginsKey, params?: TranslationParams) =>
      translateStage7Plugins(locale, key, params),
    [locale],
  );
}
