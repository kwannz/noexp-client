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
} satisfies Catalog;
