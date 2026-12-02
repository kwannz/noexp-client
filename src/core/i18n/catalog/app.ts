import type { Catalog } from "./types";

export const appCatalog = {
  "app.title": {
    en: "noexp",
    zhCN: "noexp",
    zhTW: "noexp",
  },
  "app.tabMemoryFailed": {
    en: "This tab could not remember the open chat, Preview or attached files, so a reload may not bring them back.",
    zhCN: "当前标签页无法记住打开的对话、预览或附件，刷新后可能无法恢复。",
    zhTW: "目前分頁無法記住開啟的對話、預覽或附件，重新整理後可能無法還原。",
  },
} satisfies Catalog;
