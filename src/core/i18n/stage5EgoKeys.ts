import { useCallback } from "react";
import { useI18n, type Locale, type TranslationParams } from "@/core/i18n";

const stage5EgoEn = {
  stopAction: "Stop",
  stoppingAction: "Stopping…",
  stopActionTitle: "Stop the running browser action immediately",
  profileLabel: "Browser profile",
  profileDefault: "{name} (default)",
  profileDefaultFallback: "Default profile",
  profileIsolationHint:
    "Tip: select a separate non-logged-in profile for automated browsing to avoid sharing existing site sessions.",
  sitePermissionsTitle: "Allowed sites ({count})",
  sitePermissionsEmpty: "No sites authorized for this conversation yet.",
  revokeSite: "Revoke",
  handOffTitle: "Waiting for your action in ego lite",
  handOffDescription:
    "Complete login, verification, or the pending confirmation card in ego lite, then reply in chat to continue.",
  installTitle: "ego lite is not installed or not running",
  installDescription:
    "noexp uses your local ego lite browser to visit websites safely. Install ego lite and ensure the ego-browser binary is available in PATH or ~/.local/bin.",
  installCommandHint: "Verify in terminal: ego-browser --version",
  installRetry: "Re-check ego lite",
  installChecking: "Checking…",
  cancelFailed: "Could not stop the running browser action.",
  actionError: "Browser action error",
} as const;

export type Stage5EgoKey = keyof typeof stage5EgoEn;
export type Stage5EgoDictionary = Record<Stage5EgoKey, string>;

const stage5EgoZhCN: Stage5EgoDictionary = {
  stopAction: "停止",
  stoppingAction: "正在停止…",
  stopActionTitle: "立即停止正在运行的浏览器操作",
  profileLabel: "浏览器 Profile",
  profileDefault: "{name}（默认）",
  profileDefaultFallback: "默认 Profile",
  profileIsolationHint:
    "提示：建议使用未登录重要账号的独立 Profile 进行自动浏览，避免共享已有站点登录态。",
  sitePermissionsTitle: "已允许访问的站点（{count}）",
  sitePermissionsEmpty: "当前对话尚未授权任何站点。",
  revokeSite: "撤销",
  handOffTitle: "等待你在 ego lite 中完成操作",
  handOffDescription:
    "请在 ego lite 窗口中完成登录或验证（或处理待确认卡片），完成后在对话中回复以继续。",
  installTitle: "未检测到 ego lite 或未启动",
  installDescription:
    "noexp 通过本地 ego lite 浏览器安全访问网页。请先安装 ego lite，并确保 ego-browser 位于 PATH 或 ~/.local/bin。",
  installCommandHint: "终端验证命令：ego-browser --version",
  installRetry: "重新检测 ego lite",
  installChecking: "检测中…",
  cancelFailed: "未能停止正在运行的浏览器操作。",
  actionError: "浏览器操作出错",
};

const stage5EgoZhTW: Stage5EgoDictionary = {
  stopAction: "停止",
  stoppingAction: "正在停止…",
  stopActionTitle: "立即停止正在執行的瀏覽器操作",
  profileLabel: "瀏覽器 Profile",
  profileDefault: "{name}（預設）",
  profileDefaultFallback: "預設 Profile",
  profileIsolationHint:
    "提示：建議使用未登入重要帳號的獨立 Profile 進行自動瀏覽，避免共享既有網站登入狀態。",
  sitePermissionsTitle: "已允許存取的網站（{count}）",
  sitePermissionsEmpty: "目前對話尚未授權任何網站。",
  revokeSite: "撤銷",
  handOffTitle: "等待你在 ego lite 中完成操作",
  handOffDescription:
    "請在 ego lite 視窗中完成登入或驗證（或處理待確認卡片），完成後在對話中回覆以繼續。",
  installTitle: "未偵測到 ego lite 或未啟動",
  installDescription:
    "noexp 透過本機 ego lite 瀏覽器安全存取網頁。請先安裝 ego lite，並確保 ego-browser 位於 PATH 或 ~/.local/bin。",
  installCommandHint: "終端機驗證指令：ego-browser --version",
  installRetry: "重新偵測 ego lite",
  installChecking: "偵測中…",
  cancelFailed: "未能停止正在執行的瀏覽器操作。",
  actionError: "瀏覽器操作出錯",
};

export const STAGE5_EGO_I18N: Record<Locale, Stage5EgoDictionary> = {
  en: stage5EgoEn,
  "zh-CN": stage5EgoZhCN,
  "zh-TW": stage5EgoZhTW,
};

export function translateStage5Ego(
  locale: Locale,
  key: Stage5EgoKey,
  params?: TranslationParams,
): string {
  const dict = STAGE5_EGO_I18N[locale] ?? STAGE5_EGO_I18N.en;
  const template = dict[key] ?? STAGE5_EGO_I18N.en[key] ?? key;
  if (!params) return template;
  return template.replace(/\{(\w+)\}/g, (match, token: string) => {
    const value = params[token];
    return value === undefined || value === null ? match : String(value);
  });
}

export function useStage5EgoI18n() {
  const { locale } = useI18n();
  return useCallback(
    (key: Stage5EgoKey, params?: TranslationParams) =>
      translateStage5Ego(locale, key, params),
    [locale],
  );
}
