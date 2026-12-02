import type { Catalog } from "./types";

export const updateCatalog = {
  "update.title": {
    en: "Desktop updates",
    zhCN: "桌面客户端更新",
    zhTW: "桌面用戶端更新",
  },
  "update.available": {
    en: "Version {version} is available",
    zhCN: "可更新至 {version}",
    zhTW: "可更新至 {version}",
  },
  "update.restartRisk": {
    en: "Installation will restart noexp. Save your drafts and finish any running tasks first.",
    zhCN: "安装后 noexp 将重启。请先保存草稿并结束正在运行的任务。",
    zhTW: "安裝後 noexp 將重新啟動。請先儲存草稿並結束執行中的任務。",
  },
  "update.install": {
    en: "Install and restart",
    zhCN: "安装并重启",
    zhTW: "安裝並重新啟動",
  },
  "update.installing": {
    en: "Installing the update…",
    zhCN: "正在安装更新…",
    zhTW: "正在安裝更新…",
  },
  "update.restarting": {
    en: "Restarting noexp…",
    zhCN: "正在重启 noexp…",
    zhTW: "正在重新啟動 noexp…",
  },
  "update.review": {
    en: "Review update",
    zhCN: "查看更新",
    zhTW: "檢視更新",
  },
  "update.later": {
    en: "Later",
    zhCN: "稍后",
    zhTW: "稍後",
  },
  "update.managed": {
    en: "This installation receives updates through its package manager.",
    zhCN: "此安装包由系统包管理器更新。",
    zhTW: "此安裝套件由系統套件管理員更新。",
  },
  "update.noKey": {
    en: "This build has no update verification key. Install a build configured for signed updates to enable automatic checks.",
    zhCN: "此构建未配置更新签名公钥。安装带签名公钥的版本后即可自动检查。",
    zhTW: "此版本未設定更新簽章公鑰。安裝含簽章公鑰的版本後即可自動檢查。",
  },
  "update.schedule": {
    en: "Checks at startup and every six hours while noexp is open.",
    zhCN: "启动时检查更新，打开期间每六小时再检查一次。",
    zhTW: "啟動時檢查更新，開啟期間每六小時再檢查一次。",
  },
  "update.unsaved": {
    en: "Unsaved",
    zhCN: "未保存",
    zhTW: "未儲存",
  },
  "update.source": {
    en: "Update source (HTTPS)",
    zhCN: "更新源（HTTPS）",
    zhTW: "更新來源（HTTPS）",
  },
  "update.repairSource": {
    en: "The saved update source could not be read. Save a new HTTPS URL or clear the saved source.",
    zhCN: "无法读取已保存的更新源。请保存新的 HTTPS 地址，或清除已保存的设置。",
    zhTW: "無法讀取已儲存的更新來源。請儲存新的 HTTPS 網址，或清除已儲存的設定。",
  },
  "update.invalidSource": {
    en: "Enter an HTTPS URL without sign-in details or a fragment.",
    zhCN: "请输入 HTTPS 地址，并移除用户名、密码和 # 片段。",
    zhTW: "請輸入 HTTPS 網址，並移除使用者名稱、密碼及 # 片段。",
  },
  "update.sourceDefault": {
    en: "Leave blank to use the built-in update source.",
    zhCN: "留空可使用内置更新源。",
    zhTW: "留白即可使用內建更新來源。",
  },
  "update.missingSource": {
    en: "Enter your release publisher’s update URL to enable checks.",
    zhCN: "请输入发布者提供的更新地址以启用检查。",
    zhTW: "請輸入發行者提供的更新網址以啟用檢查。",
  },
  "update.check": {
    en: "Check for updates",
    zhCN: "检查更新",
    zhTW: "檢查更新",
  },
  "update.loading": {
    en: "Reading update settings…",
    zhCN: "正在读取更新配置…",
    zhTW: "正在讀取更新設定…",
  },
  "update.checking": {
    en: "Checking…",
    zhCN: "正在检查…",
    zhTW: "正在檢查…",
  },
  "update.current": {
    en: "You’re up to date.",
    zhCN: "已是最新版本。",
    zhTW: "已是最新版本。",
  },
} satisfies Catalog;
