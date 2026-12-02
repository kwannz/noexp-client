import type { Catalog } from "./types";

export const traceCatalog = {
  "trace.compiling": {
    en: "Compiling context",
    zhCN: "正在组装上下文",
    zhTW: "正在整理上下文",
  },
  "trace.runningBrowser": {
    en: "Running browser tool",
    zhCN: "正在运行浏览器工具",
    zhTW: "正在執行瀏覽器工具",
  },
  "trace.retryingGateway": {
    en: "Retrying gateway automatically",
    zhCN: "正在自动重试网关",
    zhTW: "正在自動重試閘道",
  },
  "trace.pausedApproval": {
    en: "Paused for approval",
    zhCN: "已暂停，等待审批",
    zhTW: "已暫停，等待核准",
  },
  "trace.streaming": {
    en: "Streaming live response",
    zhCN: "正在流式输出",
    zhTW: "正在串流回覆",
  },
  "trace.reasoning": {
    en: "Reasoning",
    zhCN: "深度思考中",
    zhTW: "深度推理中",
  },
} satisfies Catalog;
