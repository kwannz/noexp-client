import type { Catalog } from "./types";

export const usageCatalog = {
  "usage.unknown": {
    en: "Unknown",
    zhCN: "未知",
    zhTW: "未知",
  },
  "usage.meterAria": {
    en: "Context usage and conversation token totals",
    zhCN: "查看上下文占用与对话累计用量",
    zhTW: "檢視上下文占用與對話累計用量",
  },
  "usage.popoverTitle": {
    en: "Token Usage",
    zhCN: "上下文与用量",
    zhTW: "上下文與用量",
  },
  "usage.gatewaySourceTag": {
    en: "Gateway",
    zhCN: "网关实测",
    zhTW: "閘道實測",
  },
  "usage.contextOccupied": {
    en: "Context Occupancy",
    zhCN: "当前上下文占用",
    zhTW: "目前上下文占用",
  },
  "usage.lastInput": {
    en: "Last Turn Input",
    zhCN: "本轮输入",
    zhTW: "本輪輸入",
  },
  "usage.lastOutput": {
    en: "Last Turn Output",
    zhCN: "本轮输出",
    zhTW: "本輪輸出",
  },
  "usage.conversationTotalsTitle": {
    en: "Conversation Cumulative",
    zhCN: "本次对话累计",
    zhTW: "本次對話累計",
  },
  "usage.totalInput": {
    en: "Total Input",
    zhCN: "累计输入",
    zhTW: "累計輸入",
  },
  "usage.totalOutput": {
    en: "Total Output",
    zhCN: "累计输出",
    zhTW: "累計輸出",
  },
  "usage.thresholdLegend": {
    en: "Compacts automatically past",
    zhCN: "超过此值自动压缩",
    zhTW: "超過此值自動壓縮",
  },
  "usage.compactionOff": {
    en: "Automatic compaction off",
    zhCN: "自动压缩已关闭",
    zhTW: "自動壓縮已關閉",
  },
} satisfies Catalog;
