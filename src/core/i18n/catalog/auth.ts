import type { Catalog } from "./types";

export const authCatalog = {
  "auth.sessionRenewHint": {
    en: "Refresh the page to start a new session automatically.",
    zhCN: "刷新页面即可自动建立新的会话。",
    zhTW: "重新整理頁面即可自動建立新的工作階段。",
  },
  "auth.sessionExpiredNote": {
    en: "Session expired or missing cookie ({code}).",
    zhCN: "当前会话已过期或缺少有效 Cookie（{code}）。",
    zhTW: "目前工作階段已過期或缺少有效 Cookie（{code}）。",
  },
} satisfies Catalog;
