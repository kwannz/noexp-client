import type { Catalog } from "./types";

export const sideCatalog = {
  "side.emptyHint": {
    en: "Ask a follow-up here. You can send a reply to the main chat.",
    zhCN: "在这里单独追问，再把需要的答复发给主聊天。",
    zhTW: "在這裡個別追問，再將需要的回覆傳給主聊天。",
  },
  "side.noSharedMessages": {
    en: "No messages were shared from the main chat.",
    zhCN: "这次侧聊没有来自主聊天的参考消息。",
    zhTW: "這次側聊沒有來自主聊天的參考訊息。",
  },
  "side.noReplyAtFork": {
    en: "No reply had arrived when this side chat opened.",
    zhCN: "打开此侧聊时尚未收到回复。",
    zhTW: "開啟此側聊時尚未收到回覆。",
  },
  "side.title": {
    en: "Side chat",
    zhCN: "侧聊",
    zhTW: "側聊",
  },
  "side.sendToParent": {
    en: "Send to main chat",
    zhCN: "发送给主聊天",
    zhTW: "傳送給主聊天",
  },
  "side.referenceEnd": {
    en: "Shared context ends here",
    zhCN: "参考上下文到此为止",
    zhTW: "參考上下文到此為止",
  },
  "side.close": {
    en: "Close side chat",
    zhCN: "关闭侧聊",
    zhTW: "關閉側聊",
  },
  "side.open": {
    en: "Open a side chat",
    zhCN: "打开侧聊",
    zhTW: "開啟側聊",
  },
  "side.history": {
    en: "Side chats for this conversation",
    zhCN: "这个对话的侧聊",
    zhTW: "這個對話的側聊",
  },
  "side.sent": {
    en: "Sent to the main chat",
    zhCN: "已发送给主聊天",
    zhTW: "已傳送給主聊天",
  },
  "side.queued": {
    en: "Added to the main chat queue",
    zhCN: "已加入主聊天队列",
    zhTW: "已加入主聊天佇列",
  },
  "side.new": {
    en: "Start a new side chat",
    zhCN: "新建侧聊",
    zhTW: "新增側聊",
  },
  "side.main": {
    en: "Main task",
    zhCN: "主任务",
    zhTW: "主任務",
  },
} satisfies Catalog;
