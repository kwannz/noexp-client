import type { Catalog } from "./types";

export const toastCatalog = {
  "toast.dismissAria": {
    en: "Dismiss notification",
    zhCN: "关闭通知",
    zhTW: "關閉通知",
  },
  "toast.syncedModelsOne": {
    en: "Synced {count} model",
    zhCN: "已同步 {count} 个模型",
    zhTW: "已同步 {count} 個模型",
  },
  "toast.syncedModelsOther": {
    en: "Synced {count} models",
    zhCN: "已同步 {count} 个模型",
    zhTW: "已同步 {count} 個模型",
  },
  "toast.syncedModelsSwitchedOne": {
    en: "Synced {count} model · Switched to {model}",
    zhCN: "已同步 {count} 个模型 · 已切换至 {model}",
    zhTW: "已同步 {count} 個模型 · 已切換至 {model}",
  },
  "toast.syncedModelsSwitchedOther": {
    en: "Synced {count} models · Switched to {model}",
    zhCN: "已同步 {count} 个模型 · 已切换至 {model}",
    zhTW: "已同步 {count} 個模型 · 已切換至 {model}",
  },
  "toast.modelSelected": {
    en: "Model: {model}",
    zhCN: "当前模型：{model}",
    zhTW: "目前模型：{model}",
  },
  "toast.requestFailed": {
    en: "Request failed",
    zhCN: "请求失败",
    zhTW: "請求失敗",
  },
  "toast.retryingAttempt": {
    en: "Retrying (attempt {attempt}): {error}",
    zhCN: "正在重试（第 {attempt} 次）：{error}",
    zhTW: "正在重試（第 {attempt} 次）：{error}",
  },
  "toast.presetActive": {
    en: "Skill active: {preset}",
    zhCN: "已启用技能：{preset}",
    zhTW: "已啟用技能：{preset}",
  },
  "toast.presetCleared": {
    en: "Skill cleared",
    zhCN: "已清除技能",
    zhTW: "已清除技能",
  },
  "toast.historyCompacted": {
    en: "Earlier history compacted into a summary",
    zhCN: "较早的对话已压缩为摘要",
    zhTW: "較早的對話已壓縮為摘要",
  },
  "toast.threadRenamed": {
    en: "Thread renamed",
    zhCN: "对话已重命名",
    zhTW: "對話已重新命名",
  },
  "toast.exportedMarkdown": {
    en: "Exported thread as Markdown",
    zhCN: "已导出为 Markdown 文件",
    zhTW: "已匯出為 Markdown 檔案",
  },
  "toast.forkedTo": {
    en: "Forked to \"{title}\"",
    zhCN: "已分叉至「{title}」",
    zhTW: "已分支至「{title}」",
  },
  "toast.promptPolished": {
    en: "Prompt polished via gateway",
    zhCN: "已通过网关优化提示词",
    zhTW: "已透過閘道潤飾提示詞",
  },
  "toast.promptStructured": {
    en: "Prompt structured",
    zhCN: "提示词已结构化整理",
    zhTW: "提示詞已結構化整理",
  },
  "toast.settingsSaved": {
    en: "Settings saved",
    zhCN: "设置已保存",
    zhTW: "設定已儲存",
  },
  "toast.sshHostSaved": {
    en: "Saved host \"{label}\"",
    zhCN: "已保存主机「{label}」",
    zhTW: "已儲存主機「{label}」",
  },
  "toast.sshStatus": {
    en: "SSH {label}: {status}",
    zhCN: "SSH {label}：{status}",
    zhTW: "SSH {label}：{status}",
  },
  "toast.sshDisconnected": {
    en: "Disconnected {label}",
    zhCN: "已断开 {label}",
    zhTW: "已中斷 {label} 連線",
  },
  "toast.approvalApproved": {
    en: "Confirmed — continuing",
    zhCN: "已确认 — 继续执行",
    zhTW: "已確認 — 繼續執行",
  },
  "toast.approvalRejected": {
    en: "Request declined",
    zhCN: "已取消该确认请求",
    zhTW: "已取消此確認請求",
  },
  "toast.connectGatewayToRun": {
    en: "Connect your Gateway URL & API Key to run live",
    zhCN: "请先配置网关地址与 API Key 再开始实时运行",
    zhTW: "請先設定閘道網址與 API 金鑰再開始即時執行",
  },
  "toast.openSettings": {
    en: "Open Settings",
    zhCN: "打开设置",
    zhTW: "打開設定",
  },
  "toast.reportIssue": {
    en: "Report Issue",
    zhCN: "一键反馈",
    zhTW: "一鍵回饋",
  },
  "toast.compactionDone": {
    en: "Earlier turns summarized. The context is now {tokens} tokens; restore the original turns under Context Usage.",
    zhCN: "已将较早的对话压缩为摘要，上下文现为 {tokens} 个 token；可在“上下文占用”中恢复原文。",
    zhTW: "已將較早的對話壓縮為摘要，上下文現為 {tokens} 個 token；可在「上下文佔用」中恢復原文。",
  },
  "toast.compactionAutoDone": {
    en: "The context was near its limit, so earlier turns were summarized, saving {saved} tokens. Restore them under Context Usage.",
    zhCN: "上下文接近上限，已自动压缩较早的对话，省下 {saved} 个 token；可在“上下文占用”中恢复原文。",
    zhTW: "上下文接近上限，已自動壓縮較早的對話，省下 {saved} 個 token；可在「上下文佔用」中恢復原文。",
  },
  "toast.compactionAutoDoneUnknown": {
    en: "The context was near its limit, so earlier turns were summarized. Restore them under Context Usage.",
    zhCN: "上下文接近上限，已自动压缩较早的对话；可在“上下文占用”中恢复原文。",
    zhTW: "上下文接近上限，已自動壓縮較早的對話；可在「上下文佔用」中恢復原文。",
  },
  "toast.compactionOverflowDone": {
    en: "A request passed the context window, so earlier turns were summarized, saving {saved} tokens. Restore them under Context Usage.",
    zhCN: "有请求超出了上下文窗口，已自动压缩较早的对话，省下 {saved} 个 token；可在“上下文占用”中恢复原文。",
    zhTW: "有請求超出了上下文視窗，已自動壓縮較早的對話，省下 {saved} 個 token；可在「上下文佔用」中恢復原文。",
  },
  "toast.compactionOverflowDoneUnknown": {
    en: "A request passed the context window, so earlier turns were summarized. Restore them under Context Usage.",
    zhCN: "有请求超出了上下文窗口，已自动压缩较早的对话；可在“上下文占用”中恢复原文。",
    zhTW: "有請求超出了上下文視窗，已自動壓縮較早的對話；可在「上下文佔用」中恢復原文。",
  },
  "toast.compactionCancelled": {
    en: "Compaction stopped. Nothing was changed.",
    zhCN: "已停止压缩，对话没有改动。",
    zhTW: "已停止壓縮，對話沒有變動。",
  },
  "toast.compactionNothing": {
    en: "Nothing to compact yet: compaction always keeps the latest message.",
    zhCN: "暂时没有可压缩的内容：压缩总会保留最新一条消息。",
    zhTW: "暫時沒有可壓縮的內容：壓縮總會保留最新一則訊息。",
  },
  "toast.compactionQueued": {
    en: "Queued. It will be sent when the compaction finishes.",
    zhCN: "已排队，压缩结束后发送。",
    zhTW: "已排隊，壓縮結束後傳送。",
  },
  "toast.compactionWaitBeforeSend": {
    en: "The conversation is being compacted, and group conversations cannot queue messages. Wait for it to finish, or stop it, before sending.",
    zhCN: "正在压缩对话，而群聊不能排队消息。请等压缩结束或先停止压缩，再发送。",
    zhTW: "正在壓縮對話，而群聊不能排隊訊息。請等壓縮結束或先停止壓縮，再傳送。",
  },
} satisfies Catalog;
