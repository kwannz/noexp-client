import type { Catalog } from "./types";

export const browserCatalog = {
  "browser.spacesLoadFailed": {
    en: "Couldn't read the open browser sessions: {error}",
    zhCN: "无法读取已打开的浏览会话：{error}",
    zhTW: "無法讀取已開啟的瀏覽工作階段：{error}",
  },
  "browser.tabName": {
    en: "ego lite",
    zhCN: "ego lite",
    zhTW: "ego lite",
  },
  "browser.tabLabel": {
    en: "ego lite ({count})",
    zhCN: "ego lite ({count})",
    zhTW: "ego lite ({count})",
  },
  "browser.spaceNumber": {
    en: "Session #{index}",
    zhCN: "浏览会话 #{index}",
    zhTW: "瀏覽工作階段 #{index}",
  },
  "browser.confirmCloseSpaceTitle": {
    en: "Click again to close busy session",
    zhCN: "再次点击以关闭运行中的浏览会话",
    zhTW: "再次點擊以關閉運作中的瀏覽工作階段",
  },
  "browser.closeSpaceTitle": {
    en: "Close session",
    zhCN: "关闭浏览会话",
    zhTW: "關閉瀏覽工作階段",
  },
  "browser.closeConfirm": {
    en: "Close?",
    zhCN: "确认关闭?",
    zhTW: "確定關閉?",
  },
  "browser.newSpace": {
    en: "New Session",
    zhCN: "新建浏览会话",
    zhTW: "新增瀏覽工作階段",
  },
  "browser.optionsTitle": {
    en: "Browser options",
    zhCN: "浏览器选项",
    zhTW: "瀏覽器選項",
  },
  "browser.optionsAria": {
    en: "Toggle browser options",
    zhCN: "展开或收起浏览器选项",
    zhTW: "切換瀏覽器選項",
  },
  "browser.urlAria": {
    en: "Browser address",
    zhCN: "浏览器地址",
    zhTW: "瀏覽器網址",
  },
  "browser.selectorPlaceholder": {
    en: "Optional CSS selector to click…",
    zhCN: "可选：要点击的 CSS 选择器…",
    zhTW: "選填：要點擊的 CSS 選擇器…",
  },
  "browser.autoClearAria": {
    en: "Auto-clear snapshot after reading",
    zhCN: "读取后自动清理快照",
    zhTW: "讀取後自動清理快照",
  },
  "browser.autoClear": {
    en: "Auto-clear",
    zhCN: "自动清理",
    zhTW: "自動清理",
  },
  "browser.viewLive": {
    en: "Live",
    zhCN: "实时画面",
    zhTW: "即時畫面",
  },
  "browser.viewDom": {
    en: "DOM",
    zhCN: "DOM 快照",
    zhTW: "DOM 快照",
  },
  "browser.status.idle": {
    en: "idle",
    zhCN: "空闲",
    zhTW: "閒置",
  },
  "browser.status.busy": {
    en: "busy",
    zhCN: "运行中",
    zhTW: "執行中",
  },
  "browser.status.awaiting_approval": {
    en: "awaiting approval",
    zhCN: "待审批",
    zhTW: "待核准",
  },
  "browser.viewportAlt": {
    en: "ego lite live viewport",
    zhCN: "ego lite 实时视口",
    zhTW: "ego lite 即時檢視畫面",
  },
  "browser.emptySnapshot": {
    en: "Enter a URL above and click Run to capture a live page snapshot.",
    zhCN: "在上方输入网址并点击「运行」，即可抓取实时页面快照。",
    zhTW: "在上方輸入網址並點擊「執行」，即可擷取即時頁面快照。",
  },
  "browser.executionLog": {
    en: "Execution Log",
    zhCN: "执行日志",
    zhTW: "執行紀錄",
  },
  "browser.autoCleared": {
    en: "Auto-cleared",
    zhCN: "已自动清理",
    zhTW: "已自動清理",
  },
  "browser.protectedNotice": {
    en: "Protected actions require confirmation",
    zhCN: "受保护操作需人工审批",
    zhTW: "受保護操作須經人工核准",
  },
  "browser.preparingSpace": {
    en: "Preparing browser session…",
    zhCN: "正在准备浏览会话…",
    zhTW: "正在準備瀏覽工作階段…",
  },
  "browser.ego.stopAction": {
    en: "Stop",
    zhCN: "停止",
    zhTW: "停止",
  },
  "browser.ego.stoppingAction": {
    en: "Stopping…",
    zhCN: "正在停止…",
    zhTW: "正在停止…",
  },
  "browser.ego.stopActionTitle": {
    en: "Stop the running browser action immediately",
    zhCN: "立即停止正在运行的浏览器操作",
    zhTW: "立即停止正在執行的瀏覽器操作",
  },
  "browser.ego.profileLabel": {
    en: "Browser profile",
    zhCN: "浏览器 Profile",
    zhTW: "瀏覽器 Profile",
  },
  "browser.ego.profileDefault": {
    en: "{name} (default)",
    zhCN: "{name}（默认）",
    zhTW: "{name}（預設）",
  },
  "browser.ego.profileDefaultFallback": {
    en: "Default profile",
    zhCN: "默认 Profile",
    zhTW: "預設 Profile",
  },
  "browser.ego.profileIsolationHint": {
    en: "Tip: select a separate non-logged-in profile for automated browsing to avoid sharing existing site sessions.",
    zhCN: "提示：建议使用未登录重要账号的独立 Profile 进行自动浏览，避免共享已有站点登录态。",
    zhTW: "提示：建議使用未登入重要帳號的獨立 Profile 進行自動瀏覽，避免共享既有網站登入狀態。",
  },
  "browser.ego.sitePermissionsTitle": {
    en: "Allowed sites ({count})",
    zhCN: "已允许访问的站点（{count}）",
    zhTW: "已允許存取的網站（{count}）",
  },
  "browser.ego.sitePermissionsEmpty": {
    en: "No sites authorized for this conversation yet.",
    zhCN: "当前对话尚未授权任何站点。",
    zhTW: "目前對話尚未授權任何網站。",
  },
  "browser.ego.revokeSite": {
    en: "Revoke",
    zhCN: "撤销",
    zhTW: "撤銷",
  },
  "browser.ego.handOffTitle": {
    en: "Waiting for your action in ego lite",
    zhCN: "等待你在 ego lite 中完成操作",
    zhTW: "等待你在 ego lite 中完成操作",
  },
  "browser.ego.handOffDescription": {
    en: "Complete login, verification, or the pending confirmation card in ego lite, then reply in chat to continue.",
    zhCN: "请在 ego lite 窗口中完成登录或验证（或处理待确认卡片），完成后在对话中回复以继续。",
    zhTW: "請在 ego lite 視窗中完成登入或驗證（或處理待確認卡片），完成後在對話中回覆以繼續。",
  },
  "browser.ego.installTitle": {
    en: "ego lite is not installed or not running",
    zhCN: "未检测到 ego lite 或未启动",
    zhTW: "未偵測到 ego lite 或未啟動",
  },
  "browser.ego.updateNoticeTitle": {
    en: "ego lite update notice",
    zhCN: "ego lite 更新提示",
    zhTW: "ego lite 更新提示",
  },
  "browser.ego.updateNoticeDismiss": {
    en: "Dismiss notice",
    zhCN: "关闭提示",
    zhTW: "關閉提示",
  },
  "browser.ego.pickElement": {
    en: "Pick",
    zhCN: "选取元素",
    zhTW: "選取元素",
  },
  "browser.ego.pickingElement": {
    en: "Picking...",
    zhCN: "选取中...",
    zhTW: "選取中...",
  },
  "browser.ego.pickElementTitle": {
    en: "Pick an element from the page and attach it as an untrusted quote in Composer",
    zhCN: "在页面中选取元素并作为不可信引用附加到输入框",
    zhTW: "在頁面中選取元素並作為不可信引用附加至輸入框",
  },
  "browser.ego.pickElementCancelled": {
    en: "Element picking cancelled",
    zhCN: "已取消选取元素",
    zhTW: "已取消選取元素",
  },
  "browser.ego.pickElementAttached": {
    en: "Element quoted into Composer",
    zhCN: "已将元素引用附加到输入框",
    zhTW: "已將元素引用附加至輸入框",
  },
  "browser.ego.installDescription": {
    en: "noexp uses your local ego lite browser to visit websites safely. Install ego lite and ensure the ego-browser binary is available in PATH or ~/.local/bin.",
    zhCN: "noexp 通过本地 ego lite 浏览器安全访问网页。请先安装 ego lite，并确保 ego-browser 位于 PATH 或 ~/.local/bin。",
    zhTW: "noexp 透過本機 ego lite 瀏覽器安全存取網頁。請先安裝 ego lite，並確保 ego-browser 位於 PATH 或 ~/.local/bin。",
  },
  "browser.ego.installCommandHint": {
    en: "Verify in terminal: ego-browser nodejs -e 'console.log(\"ready\")'",
    zhCN: "终端验证命令：ego-browser nodejs -e 'console.log(\"ready\")'",
    zhTW: "終端機驗證指令：ego-browser nodejs -e 'console.log(\"ready\")'",
  },
  "browser.ego.installRetry": {
    en: "Re-check ego lite",
    zhCN: "重新检测 ego lite",
    zhTW: "重新偵測 ego lite",
  },
  "browser.ego.installChecking": {
    en: "Checking…",
    zhCN: "检测中…",
    zhTW: "偵測中…",
  },
  "browser.ego.cancelFailed": {
    en: "Could not stop the running browser action.",
    zhCN: "未能停止正在运行的浏览器操作。",
    zhTW: "未能停止正在執行的瀏覽器操作。",
  },
  "browser.ego.actionError": {
    en: "Browser action error",
    zhCN: "浏览器操作出错",
    zhTW: "瀏覽器操作出錯",
  },
} satisfies Catalog;
