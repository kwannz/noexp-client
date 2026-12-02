import type { Catalog } from "./types";

export const queueCatalog = {
  "queue.headerTitle": {
    en: "Queued Messages ({count})",
    zhCN: "排队消息（{count}）",
    zhTW: "排隊訊息（{count}）",
  },
  "queue.pausedBannerTitle": {
    en: "Queue paused — previous run did not complete",
    zhCN: "队列已暂停 — 上一次运行未完成",
    zhTW: "佇列已暫停 — 上一次執行未完成",
  },
  "queue.resumeButton": {
    en: "Resume",
    zhCN: "继续发送",
    zhTW: "繼續傳送",
  },
  "queue.clearButton": {
    en: "Clear",
    zhCN: "清空队列",
    zhTW: "清空佇列",
  },
  "queue.clearAll": {
    en: "Clear all",
    zhCN: "全部清空",
    zhTW: "全部清空",
  },
  "queue.injectNow": {
    en: "Interrupt now",
    zhCN: "立即插话",
    zhTW: "立即插話",
  },
  "queue.injectNowTooltip": {
    en: "Deliver immediately before the next model turn",
    zhCN: "在下一轮模型调用前立即注入当前运行",
    zhTW: "在下一輪模型呼叫前立即注入目前執行",
  },
  "queue.enqueueTooltip": {
    en: "Add message to queue (runs after current reply)",
    zhCN: "加入队列（当前回复结束后自动发送）",
    zhTW: "加入佇列（目前回覆結束後自動傳送）",
  },
  "queue.enqueueAria": {
    en: "Queue message",
    zhCN: "加入队列",
    zhTW: "加入佇列",
  },
  "queue.editTooltip": {
    en: "Edit queued message",
    zhCN: "编辑排队消息",
    zhTW: "編輯排隊訊息",
  },
  "queue.deleteTooltip": {
    en: "Remove from queue",
    zhCN: "移除排队消息",
    zhTW: "移除排隊訊息",
  },
  "queue.saveEditAria": {
    en: "Save edit",
    zhCN: "保存编辑",
    zhTW: "儲存編輯",
  },
  "queue.cancelEditAria": {
    en: "Cancel edit",
    zhCN: "取消编辑",
    zhTW: "取消編輯",
  },
  "queue.awaitingConfirmation": {
    en: "Awaiting gateway confirmation",
    zhCN: "等待网关确认",
    zhTW: "等待閘道確認",
  },
  "queue.deliveryUnconfirmed": {
    en: "Delivery was unconfirmed. Review the draft before resuming.",
    zhCN: "网关尚未确认接收，请检查草稿后继续。",
    zhTW: "閘道尚未確認接收，請檢查草稿後繼續。",
  },
  "queue.dispatchedBadge": {
    en: "Running",
    zhCN: "已发出",
    zhTW: "已發出",
  },
} satisfies Catalog;
