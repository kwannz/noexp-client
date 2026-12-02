import type { Catalog } from "./types";

export const versionsCatalog = {
  "versions.refresh": {
    en: "Refresh",
    zhCN: "刷新",
    zhTW: "重新整理",
  },
  "versions.empty": {
    en: "No version milestones recorded yet.",
    zhCN: "暂无版本里程碑记录。",
    zhTW: "尚無版本里程碑記錄。",
  },
  "versions.draftTitle": {
    en: "Draft Next Release Milestone",
    zhCN: "生成下一版本变更草稿",
    zhTW: "產生下一版本變更草稿",
  },
  "versions.tagLabel": {
    en: "Git Tag (vX.Y.Z)",
    zhCN: "Git 标签（vX.Y.Z）",
    zhTW: "Git 標籤（vX.Y.Z）",
  },
  "versions.summaryLabel": {
    en: "Release Summary",
    zhCN: "版本摘要",
    zhTW: "版本摘要",
  },
  "versions.changesLabel": {
    en: "Key Changes (one per line)",
    zhCN: "核心变更（每行一条）",
    zhTW: "核心變更（每行一條）",
  },
  "versions.invalidTag": {
    en: "Tag must follow semantic version format (e.g. v0.1.0).",
    zhCN: "标签必须符合语义化版本格式（例如 v0.1.0）。",
    zhTW: "標籤必須符合語意化版本格式（例如 v0.1.0）。",
  },
  "versions.copyMarkdown": {
    en: "Copy CHANGELOG Entry",
    zhCN: "复制 CHANGELOG 片段",
    zhTW: "複製 CHANGELOG 片段",
  },
  "versions.copied": {
    en: "Copied",
    zhCN: "已复制",
    zhTW: "已複製",
  },
  "versions.changesCount": {
    en: "{count} highlights",
    zhCN: "{count} 项更新",
    zhTW: "{count} 項更新",
  },
} satisfies Catalog;
