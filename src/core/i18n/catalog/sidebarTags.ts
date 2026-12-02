import type { Catalog } from "./types";

export const sidebarTagsCatalog = {
  "sidebarTags.allTags": {
    en: "All",
    zhCN: "全部",
    zhTW: "全部",
  },
  "sidebarTags.manageAria": {
    en: "Edit conversation tags",
    zhCN: "编辑对话标签",
    zhTW: "編輯對話標籤",
  },
  "sidebarTags.addPlaceholder": {
    en: "Tag + Enter…",
    zhCN: "添加标签回车…",
    zhTW: "新增標籤 Enter…",
  },
  "sidebarTags.noTaggedThreads": {
    en: "No conversations with tag #{tag}.",
    zhCN: "暂无包含 #{tag} 标签的对话。",
    zhTW: "尚無包含 #{tag} 標籤的對話。",
  },
} satisfies Catalog;
