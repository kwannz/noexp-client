import type { Catalog } from "./types";

export const artifactCatalog = {
  "artifact.lineOne": {
    en: "{count} line",
    zhCN: "{count} 行",
    zhTW: "{count} 行",
  },
  "artifact.lineOther": {
    en: "{count} lines",
    zhCN: "{count} 行",
    zhTW: "{count} 行",
  },
  "artifact.interactive": {
    en: "Interactive Artifact",
    zhCN: "可交互作品",
    zhTW: "互動式作品",
  },
  "artifact.openStudio": {
    en: "Open Preview",
    zhCN: "打开预览",
    zhTW: "開啟預覽",
  },
  "artifact.downloadFile": {
    en: "Download file",
    zhCN: "下载文件",
    zhTW: "下載檔案",
  },
  "artifact.downloadAria": {
    en: "Download artifact code",
    zhCN: "下载作品代码",
    zhTW: "下載作品程式碼",
  },
} satisfies Catalog;
