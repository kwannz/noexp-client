import type { Catalog } from "./types";

export const permSettingsCatalog = {
  "permSettings.title": {
    en: "Permissions & Command Sandbox",
    zhCN: "权限模式与命令沙箱",
    zhTW: "權限模式與命令沙箱",
  },
  "permSettings.subtitle": {
    en: "Configure default permission mode, verification discipline, and command prefix rules",
    zhCN: "配置全局默认权限模式、防幻觉核验开关与命令前缀白/黑名单",
    zhTW: "設定全域預設權限模式、防幻覺核驗開關與命令前綴白/黑名單",
  },
  "permSettings.defaultModeLabel": {
    en: "Default Permission Mode",
    zhCN: "默认权限模式",
    zhTW: "預設權限模式",
  },
  "permSettings.strictGroundingTitle": {
    en: "Strict Evidence Grounding",
    zhCN: "严格证据核验（防幻觉）",
    zhTW: "嚴格證據核驗（防幻覺）",
  },
  "permSettings.strictGroundingDesc": {
    en: "Require reading existing files before edits and verify claimed test/build completions against real command receipts.",
    zhCN: "强制修改已存在文件前先读取，并核对回复宣称的测试/构建结论是否具备真实命令回执。",
    zhTW: "強制修改已存在檔案前先讀取，並核對回覆宣稱的測試/建置結論是否具備真實命令回執。",
  },
  "permSettings.allowPrefixesLabel": {
    en: "Allowed Command Prefixes",
    zhCN: "允许的命令前缀（白名单）",
    zhTW: "允許的命令前綴（白名單）",
  },
  "permSettings.denyPrefixesLabel": {
    en: "Denied Command Prefixes",
    zhCN: "禁止的命令前缀（黑名单）",
    zhTW: "禁止的命令前綴（黑名單）",
  },
  "permSettings.prefixPlaceholder": {
    en: "e.g. pnpm test:* or cargo check:*",
    zhCN: "例如 pnpm test:* 或 cargo check:*",
    zhTW: "例如 pnpm test:* 或 cargo check:*",
  },
  "permSettings.addPrefix": {
    en: "Add",
    zhCN: "添加",
    zhTW: "新增",
  },
  "permSettings.precedenceNote": {
    en: "Deny prefixes always override allow prefixes. Built-in fixed safety redlines (rm -rf, credential leaks, .env, .git/hooks) can never be auto-approved.",
    zhCN: "黑名单前缀永远优先于白名单；内置固定安全底线（如 rm -rf、凭据外泄、.env、.git/hooks）永不自动放行。",
    zhTW: "黑名單前綴永遠優先於白名單；內建固定安全底線（如 rm -rf、憑證外洩、.env、.git/hooks）永不自動放行。",
  },
} satisfies Catalog;
