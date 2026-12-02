import type { Catalog } from "./types";

export const budgetCatalog = {
  "budget.title": {
    en: "Context Usage",
    zhCN: "上下文占用",
    zhTW: "上下文佔用",
  },
  "budget.subtitle": {
    en: "See what is sent to the model and exclude noisy turns",
    zhCN: "查看发送给模型的上下文构成，并排除冗余对话轮次",
    zhTW: "檢視傳送給模型的上下文構成，並排除冗餘對話輪次",
  },
  "budget.activeContext": {
    en: "Active Context",
    zhCN: "当前上下文占用",
    zhTW: "目前上下文用量",
  },
  "budget.layer.system": {
    en: "System Protocol",
    zhCN: "系统协议",
    zhTW: "系統協定",
  },
  "budget.layer.systemUnmeasured": {
    en: "Measured on next send",
    zhCN: "下次发送时测量",
    zhTW: "下次傳送時測量",
  },
  "budget.totalExcludesSystem": {
    en: "Excludes the system protocol until the next message is sent",
    zhCN: "发送下一条消息前，总数不含系统协议",
    zhTW: "傳送下一則訊息前，總數不含系統協定",
  },
  "budget.layer.rules": {
    en: "Custom Instructions",
    zhCN: "全局自定义指令",
    zhTW: "全域自訂指令",
  },
  "budget.layer.preset": {
    en: "Active Skill",
    zhCN: "当前场景预设",
    zhTW: "目前情境預設",
  },
  "budget.layer.rag": {
    en: "Retrieved Context",
    zhCN: "检索增强上下文",
    zhTW: "檢索增強上下文",
  },
  "budget.layer.summary": {
    en: "Compacted Summaries",
    zhCN: "压缩摘要",
    zhTW: "壓縮摘要",
  },
  "budget.layer.history": {
    en: "Conversation History",
    zhCN: "对话历史",
    zhTW: "對話歷史",
  },
  "budget.savedByMuting": {
    en: "Saved by Excluding",
    zhCN: "排除轮次已节省",
    zhTW: "排除輪次已節省",
  },
  "budget.savedOutputs": {
    en: "Stored Outputs",
    zhCN: "已转存输出",
    zhTW: "已轉存輸出",
  },
  "budget.savedCountOne": {
    en: "{count} saved",
    zhCN: "{count} 份已转存",
    zhTW: "{count} 筆已轉存",
  },
  "budget.savedCountOther": {
    en: "{count} saved",
    zhCN: "{count} 份已转存",
    zhTW: "{count} 筆已轉存",
  },
  "budget.compactHint": {
    en: "Summarize older turns to free context space",
    zhCN: "将较早的对话总结为摘要以释放上下文空间",
    zhTW: "將較早的對話總結為摘要以釋放上下文空間",
  },
  "budget.compactInstructions": {
    en: "What the summary should focus on (optional)",
    zhCN: "摘要要侧重什么（可选）",
    zhTW: "摘要要側重什麼（可選）",
  },
  "budget.compactHistory": {
    en: "Compact History",
    zhCN: "压缩历史",
    zhTW: "壓縮歷史",
  },
  "budget.activeTurns": {
    en: "Active Turns ({count})",
    zhCN: "当前轮次 ({count})",
    zhTW: "目前輪次 ({count})",
  },
  "budget.uncheckHint": {
    en: "Uncheck to exclude from context",
    zhCN: "取消勾选即可排除出上下文",
    zhTW: "取消勾選即可排除於上下文之外",
  },
  "budget.noMessages": {
    en: "No messages in this conversation yet.",
    zhCN: "当前对话暂无消息。",
    zhTW: "此對話尚無訊息。",
  },
  "budget.roleUser": {
    en: "User",
    zhCN: "用户",
    zhTW: "使用者",
  },
  "budget.roleAssistant": {
    en: "Assistant",
    zhCN: "助手",
    zhTW: "助理",
  },
  "budget.muted": {
    en: "Excluded",
    zhCN: "已排除",
    zhTW: "已排除",
  },
  "budget.included": {
    en: "Included",
    zhCN: "已包含",
    zhTW: "已包含",
  },
  "budget.unavailable": {
    en: "Budget unavailable",
    zhCN: "暂未获取上下文占用",
    zhTW: "暫未取得上下文佔用",
  },
  "budget.unavailableHint": {
    en: "Send a message or load a conversation to measure actual context usage.",
    zhCN: "加载对话或发送消息后将显示真实的上下文占用数据。",
    zhTW: "載入對話或傳送訊息後將顯示真實的上下文佔用資料。",
  },
  "budget.windowUnknown": {
    en: "Window size unavailable",
    zhCN: "窗口大小未知",
    zhTW: "視窗大小未知",
  },
  "budget.windowEstimated": {
    en: "Estimated window",
    zhCN: "估算窗口",
    zhTW: "估算視窗",
  },
  "budget.totalReported": {
    en: "{reported} reported by the gateway for the last reply + {trailing} estimated since",
    zhCN: "上次回复网关实报 {reported}，之后的内容估算 {trailing}",
    zhTW: "上次回覆閘道實報 {reported}，之後的內容估算 {trailing}",
  },
  "budget.totalEstimated": {
    en: "Estimated: the gateway has not reported usage since the context last changed",
    zhCN: "估算值：上下文最近一次变动后，网关还没有返回用量",
    zhTW: "估算值：上下文最近一次變動後，閘道還沒有回傳用量",
  },
  "budget.cacheLastRequest": {
    en: "Last request: {cached} of {input} input tokens read from the gateway cache",
    zhCN: "上次请求：输入 {input} 中缓存命中 {cached}",
    zhTW: "上次請求：輸入 {input} 中快取命中 {cached}",
  },
  "budget.cacheNotReported": {
    en: "Last request: the gateway did not report cached tokens",
    zhCN: "上次请求：网关没有返回缓存命中数",
    zhTW: "上次請求：閘道沒有回傳快取命中數",
  },
  "budget.cacheKeyRejected": {
    en: "The gateway does not support a prompt cache key; requests are sent without it",
    zhCN: "网关不支持缓存键，请求不再携带它",
    zhTW: "閘道不支援快取鍵，請求不再攜帶它",
  },
  "budget.compactionTitle": {
    en: "Automatic Compaction",
    zhCN: "自动压缩明细",
    zhTW: "自動壓縮明細",
  },
  "budget.compactionSavedTotal": {
    en: "Saved by compaction",
    zhCN: "自动压缩已节省",
    zhTW: "自動壓縮已節省",
  },
  "budget.compactionLevel.summary": {
    en: "Model Summary",
    zhCN: "模型分段摘要",
    zhTW: "模型分段摘要",
  },
  "budget.compactionSegments": {
    en: "Compacted Segments ({count})",
    zhCN: "已压缩段落（{count}）",
    zhTW: "已壓縮段落（{count}）",
  },
  "budget.compactionEmpty": {
    en: "No compacted segments yet. Older turns remain intact and can be restored anytime after compaction.",
    zhCN: "暂无已压缩段落。触发压缩后原文永久保留，可随时按段重新纳入上下文。",
    zhTW: "暫無已壓縮段落。觸發壓縮後原文永久保留，可隨時按段重新納入上下文。",
  },
  "budget.compactionMessages": {
    en: "{count} messages",
    zhCN: "{count} 条消息",
    zhTW: "{count} 則訊息",
  },
  "budget.compactionRestore": {
    en: "Restore to context",
    zhCN: "重新纳入",
    zhTW: "重新納入",
  },
  "budget.compactionRestoring": {
    en: "Restoring…",
    zhCN: "恢复中…",
    zhTW: "還原中…",
  },
  "budget.compactionRestored": {
    en: "Restored",
    zhCN: "已重新纳入",
    zhTW: "已重新納入",
  },
  "budget.compactionSuperseded": {
    en: "Folded into a newer summary",
    zhCN: "已并入较新的摘要",
    zhTW: "已併入較新的摘要",
  },
  "budget.compactionSupersededHint": {
    en: "The newer summary covers these messages. Restore the newer one to use this summary again.",
    zhCN: "较新的摘要已经涵盖这些消息。重新纳入那段较新的，这段摘要就会重新生效。",
    zhTW: "較新的摘要已經涵蓋這些訊息。重新納入那段較新的，這段摘要就會重新生效。",
  },
  "budget.compactionRunning.manual": {
    en: "Compacting the conversation…",
    zhCN: "正在压缩对话…",
    zhTW: "正在壓縮對話…",
  },
  "budget.compactionRunning.threshold": {
    en: "The context is near its limit; compacting earlier turns…",
    zhCN: "上下文接近上限，正在压缩较早的对话…",
    zhTW: "上下文接近上限，正在壓縮較早的對話…",
  },
  "budget.compactionRunning.overflow": {
    en: "The request was larger than the context window; compacting before sending it again…",
    zhCN: "请求超出了上下文窗口，正在压缩后重新发送…",
    zhTW: "請求超出了上下文視窗，正在壓縮後重新傳送…",
  },
  "budget.compactionRunning.overflowAfterRun": {
    en: "The last request passed the context window; compacting earlier turns…",
    zhCN: "上一次请求超出了上下文窗口，正在压缩较早的对话…",
    zhTW: "上一次請求超出了上下文視窗，正在壓縮較早的對話…",
  },
  "budget.compactionStop": {
    en: "Stop compacting",
    zhCN: "停止压缩",
    zhTW: "停止壓縮",
  },
  "budget.compactionRestoredToast": {
    en: "Compacted segment restored to context",
    zhCN: "已将该压缩段落重新纳入上下文",
    zhTW: "已將該壓縮段落重新納入上下文",
  },
  "budget.manualExclusionsHint": {
    en: "Manual exclusions below are separate from automatic compaction.",
    zhCN: "下方为手动设置“不发给模型”的消息，与上方自动压缩相互独立。",
    zhTW: "下方為手動設定「不發給模型」的訊息，與上方自動壓縮相互獨立。",
  },
} satisfies Catalog;
