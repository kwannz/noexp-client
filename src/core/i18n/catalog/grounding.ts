import type { Catalog } from "./types";

export const groundingCatalog = {
  "grounding.evidenceTitle": {
    en: "Turn Evidence Ledger",
    zhCN: "本轮真实证据台账",
    zhTW: "本輪真實證據台帳",
  },
  "grounding.readFilesLabel": {
    en: "Read Files ({count})",
    zhCN: "已读文件（{count}）",
    zhTW: "已讀檔案（{count}）",
  },
  "grounding.verifiedCmdsLabel": {
    en: "Verified Commands ({count})",
    zhCN: "已核验命令回执（{count}）",
    zhTW: "已核驗命令回執（{count}）",
  },
  "grounding.noReadFiles": {
    en: "No workspace files read in this turn yet.",
    zhCN: "本轮尚未读取工作区文件。",
    zhTW: "本輪尚未讀取工作區檔案。",
  },
  "grounding.noVerifiedCmds": {
    en: "No passing command receipts recorded yet.",
    zhCN: "本轮尚未记录通过的命令回执。",
    zhTW: "本輪尚未記錄通過的命令回執。",
  },
  "grounding.warningsTitle": {
    en: "Unverified Completion Claims ({count})",
    zhCN: "未核验宣称告警（{count}）",
    zhTW: "未核驗宣稱告警（{count}）",
  },
  "grounding.chatWarningBadge": {
    en: "Grounding Check: {count} unverified claim(s)",
    zhCN: "证据核验提醒：检测到 {count} 条未核验宣称",
    zhTW: "證據核驗提醒：偵測到 {count} 條未核驗宣稱",
  },
} satisfies Catalog;
