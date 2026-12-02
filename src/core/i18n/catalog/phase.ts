import type { Catalog } from "./types";

export const phaseCatalog = {
  "phase.preparingContext": {
    en: "Preparing context",
    zhCN: "正在准备上下文",
    zhTW: "正在準備上下文",
  },
  "phase.generatingResponse": {
    en: "Generating response",
    zhCN: "正在生成回复",
    zhTW: "正在產生回覆",
  },
  "phase.thinking": {
    en: "Thinking",
    zhCN: "正在思考",
    zhTW: "正在思考",
  },
  "phase.waitingResponse": {
    en: "Waiting for response",
    zhCN: "正在等待回复",
    zhTW: "正在等待回覆",
  },
  "phase.runningTool": {
    en: "Running tool",
    zhCN: "正在执行工具",
    zhTW: "正在執行工具",
  },
  "phase.retryingConnection": {
    en: "Retrying connection",
    zhCN: "正在重试连接",
    zhTW: "正在重試連線",
  },
  "phase.waitingConfirmation": {
    en: "Waiting for confirmation",
    zhCN: "需要你确认",
    zhTW: "需要你確認",
  },
  "phase.completed": {
    en: "Completed",
    zhCN: "已完成",
    zhTW: "已完成",
  },
  "phase.stopped": {
    en: "Stopped",
    zhCN: "已停止",
    zhTW: "已停止",
  },
  "phase.failed": {
    en: "Request failed",
    zhCN: "请求失败",
    zhTW: "請求失敗",
  },
  "phase.interrupted": {
    en: "Interrupted",
    zhCN: "已中断",
    zhTW: "已中斷",
  },
} satisfies Catalog;
