import type { Catalog } from "./types";

export const chatCatalog = {
  "chat.newChatTitle": {
    en: "New Chat",
    zhCN: "新对话",
    zhTW: "新對話",
  },
  "chat.presetSessionTitle": {
    en: "{preset} Session",
    zhCN: "{preset} 会话",
    zhTW: "{preset} 工作階段",
  },
  "chat.exportMeta": {
    en: "Model: {model} · Exported {timestamp}",
    zhCN: "模型：{model} · 导出时间 {timestamp}",
    zhTW: "模型：{model} · 匯出時間 {timestamp}",
  },
  "chat.skillBadge": {
    en: "Skill: {title}",
    zhCN: "技能：{title}",
    zhTW: "技能：{title}",
  },
  "chat.gatewayBadge": {
    en: "Gateway · {label}",
    zhCN: "网关 · {label}",
    zhTW: "閘道 · {label}",
  },
  "chat.connected": {
    en: "Connected",
    zhCN: "已连接",
    zhTW: "已連線",
  },
  "chat.connectGatewayCta": {
    en: "Connect Gateway to stream live",
    zhCN: "连接网关以开启实时对话",
    zhTW: "連線閘道以啟動即時串流",
  },
  "chat.heroTitle": {
    en: "What are we creating today?",
    zhCN: "今天想一起创造什么？",
    zhTW: "今天想一起打造什麼？",
  },
  "chat.heroDescBeforeStudio": {
    en: "Use NOEXP's GPT-6 models. Preview WebGL and React apps in ",
    zhCN: "通过 NOEXP 使用 GPT-6 模型，可直接在",
    zhTW: "透過 NOEXP 使用 GPT-6 模型，可直接在",
  },
  "chat.heroDescBetween": {
    en: ", or type ",
    zhCN: "中渲染 3D WebGL 与 React 应用，或输入 ",
    zhTW: "中即時渲染 3D WebGL 與 React 應用，或輸入 ",
  },
  "chat.heroDescAfterAt": {
    en: " to attach skills and browser sessions.",
    zhCN: " 挂载技能与浏览器空间。",
    zhTW: " 掛載技能與瀏覽器空間。",
  },
  "chat.configureGatewayTitle": {
    en: "Connect to NOEXP",
    zhCN: "连接 NOEXP",
    zhTW: "連線至 NOEXP",
  },
  "chat.configureGatewaySubtitle": {
    en: "Add your NOEXP API key to start a live conversation.",
    zhCN: "填写 NOEXP API 密钥即可开始对话。",
    zhTW: "輸入 NOEXP API 金鑰即可開始對話。",
  },
  "chat.mutedFromContext": {
    en: "Excluded from context",
    zhCN: "已从上下文排除",
    zhTW: "已從上下文排除",
  },
  "chat.previousBranchAria": {
    en: "Previous branch",
    zhCN: "上一个分支",
    zhTW: "上一個分支",
  },
  "chat.nextBranchAria": {
    en: "Next branch",
    zhCN: "下一个分支",
    zhTW: "下一個分支",
  },
  "chat.retryingAuto": {
    en: "Retrying automatically…",
    zhCN: "正在自动重试…",
    zhTW: "正在自動重試…",
  },
  "chat.connectingGateway": {
    en: "Connecting to gateway…",
    zhCN: "正在连接网关…",
    zhTW: "正在連線至閘道…",
  },
  "chat.emptyHint": {
    en: "Write your first message to start this task.",
    zhCN: "在下方写下第一条消息，开始这项任务。",
    zhTW: "在下方寫下第一則訊息，開始這項任務。",
  },
  "chat.noResponse": {
    en: "No response received. Select Retry to try again.",
    zhCN: "未收到响应。可点击「重试」重新生成。",
    zhTW: "未收到回應。可點選「重試」重新產生。",
  },
  "chat.copyMessage": {
    en: "Copy message",
    zhCN: "复制消息",
    zhTW: "複製訊息",
  },
  "chat.retry": {
    en: "Retry",
    zhCN: "重试",
    zhTW: "重試",
  },
  "chat.retryWithModel": {
    en: "Retry with {model}",
    zhCN: "使用 {model} 重试",
    zhTW: "使用 {model} 重試",
  },
  "chat.forkTooltip": {
    en: "Open a side chat from this message",
    zhCN: "从这条消息打开侧聊",
    zhTW: "從這則訊息開啟側聊",
  },
  "chat.fork": {
    en: "Side chat",
    zhCN: "侧聊",
    zhTW: "側聊",
  },
  "chat.restoreContext": {
    en: "Restore to context",
    zhCN: "恢复到上下文",
    zhTW: "還原至上下文",
  },
  "chat.excludeContext": {
    en: "Exclude from future prompts",
    zhCN: "从后续上下文中排除",
    zhTW: "從後續提示中排除",
  },
  "chat.unmute": {
    en: "Include",
    zhCN: "取消排除",
    zhTW: "取消排除",
  },
  "chat.mute": {
    en: "Exclude",
    zhCN: "排除",
    zhTW: "排除",
  },
  "chat.jumpToLatest": {
    en: "Jump to latest",
    zhCN: "回到底部",
    zhTW: "跳至最新訊息",
  },
  "chat.tokenUsage": {
    en: "{prompt} + {completion} tok",
    zhCN: "{prompt} + {completion} tok",
    zhTW: "{prompt} + {completion} tok",
  },
  "chat.placeholder": {
    en: "Ask noexp to build, analyze, or preview… (Type / for skills and commands, @ to mention, drop files or paste images)",
    zhCN: "让 noexp 帮你构建、分析或实时预览…（输入 / 选择技能或命令，输入 @ 提及，拖入文件或粘贴图片）",
    zhTW: "讓 noexp 幫你建構、分析或即時預覽…（輸入 / 選擇技能或指令，輸入 @ 提及，拖入檔案或貼上圖片）",
  },
  "chat.gatewayRequiredSend": {
    en: "Connect a gateway URL and API key in Settings before sending.",
    zhCN: "发送前请先在设置中配置网关地址与密钥。",
    zhTW: "傳送前請先在設定中設定閘道位址與金鑰。",
  },
  "chat.gatewayRequiredRetry": {
    en: "Connect a gateway URL and API key in Settings before retrying.",
    zhCN: "重试前请先在设置中配置网关地址与密钥。",
    zhTW: "重試前請先在設定中設定閘道位址與金鑰。",
  },
  "chat.unsentDraftNotice": {
    en: "Unsent draft in composer.",
    zhCN: "输入框中还有未发送的草稿。",
    zhTW: "輸入框中還有未傳送的草稿。",
  },
  "chat.sendStarterConfirm": {
    en: "Send \"{title}\" while keeping your draft?",
    zhCN: "是否发送“{title}”并保留当前草稿？",
    zhTW: "是否傳送「{title}」並保留目前草稿？",
  },
  "chat.loadStarterConfirm": {
    en: "Load \"{title}\"? Your current draft will be saved for 1-click restore.",
    zhCN: "载入“{title}”？系统会自动暂存当前草稿，支持一键恢复。",
    zhTW: "載入「{title}」？系統會自動暫存目前草稿，支援一鍵還原。",
  },
  "chat.sendStarterKeepDraft": {
    en: "Send & keep draft",
    zhCN: "发送并保留草稿",
    zhTW: "傳送並保留草稿",
  },
  "chat.useStarter": {
    en: "Use starter",
    zhCN: "使用此示例",
    zhTW: "使用此範例",
  },
  "chat.previousDraftSaved": {
    en: "Previous draft saved before loading starter prompt.",
    zhCN: "载入快捷提示前已为你暂存原草稿。",
    zhTW: "載入快捷提示前已為你暫存原草稿。",
  },
  "chat.restoreDraft": {
    en: "Restore draft",
    zhCN: "恢复草稿",
    zhTW: "還原草稿",
  },
  "chat.promptEnhancedGateway": {
    en: "Prompt enhanced via gateway",
    zhCN: "已通过网关优化提示词",
    zhTW: "已透過閘道最佳化提示詞",
  },
  "chat.promptStructured": {
    en: "Prompt structured",
    zhCN: "已整理提示词结构",
    zhTW: "已整理提示詞結構",
  },
  "chat.undoEnhance": {
    en: "Undo enhance",
    zhCN: "撤销优化",
    zhTW: "復原最佳化",
  },
  "chat.enhanceCompareOriginal": {
    en: "Original",
    zhCN: "优化前",
    zhTW: "最佳化前",
  },
  "chat.enhanceCompareImproved": {
    en: "Enhanced",
    zhCN: "优化后",
    zhTW: "最佳化後",
  },
  "chat.enhanceKeep": {
    en: "Keep",
    zhCN: "保留",
    zhTW: "保留",
  },
  "chat.enhanceShowDiff": {
    en: "Compare",
    zhCN: "对比",
    zhTW: "對比",
  },
  "chat.enhanceHideDiff": {
    en: "Hide diff",
    zhCN: "收起对比",
    zhTW: "收合對比",
  },
  "chat.excludedFromContext": {
    en: "Excluded from context",
    zhCN: "不发给模型",
    zhTW: "不發給模型",
  },
  "chat.excludeFromContext": {
    en: "Exclude",
    zhCN: "不发给模型",
    zhTW: "不發給模型",
  },
  "chat.includeInContext": {
    en: "Include",
    zhCN: "重新纳入",
    zhTW: "重新納入",
  },
  "chat.runInterruptedBadge": {
    en: "Interrupted",
    zhCN: "已中断",
    zhTW: "已中斷",
  },
  "chat.runInterruptedNotice": {
    en: "This run was interrupted before finishing. Received output was preserved.",
    zhCN: "此次运行在完成前被中断，已保留已收到的内容。",
    zhTW: "此次執行在完成前被中斷，已保留已收到的內容。",
  },
  "chat.runInterruptedToolUnknown": {
    en: "The last tool call ({tool}) had an unknown outcome and may have already run; continuing will check the current state first.",
    zhCN: "最后一个工具调用（{tool}）的结果未知，可能已经执行；继续时会先检查现状。",
    zhTW: "最後一個工具呼叫（{tool}）的結果未知，可能已經執行；繼續時會先檢查現狀。",
  },
  "chat.continueInterruptedRun": {
    en: "Continue",
    zhCN: "继续",
    zhTW: "繼續",
  },
  "chat.reportedTotal": {
    en: "{count} total",
    zhCN: "合计 {count}",
    zhTW: "合計 {count}",
  },
  "chat.cachedTokens": {
    en: "{count} cached",
    zhCN: "缓存命中 {count}",
    zhTW: "快取命中 {count}",
  },
  "chat.reasoningTokens": {
    en: "{count} reasoning",
    zhCN: "推理 {count}",
    zhTW: "推理 {count}",
  },
  "chat.draftReplacedElsewhere": {
    en: "This draft was also edited in another window. The text shown here was kept.",
    zhCN: "这份草稿也在另一个窗口中被修改过，已保留当前窗口中的文字。",
    zhTW: "這份草稿也在另一個視窗中被修改過，已保留目前視窗中的文字。",
  },
  "chat.draftNotSavedAtClose": {
    en: "The last changes to this draft were not saved before the page closed.",
    zhCN: "页面关闭前，这份草稿的最后改动未能保存。",
    zhTW: "頁面關閉前，這份草稿的最後變更未能儲存。",
  },
  "chat.attachmentsLostAtReload": {
    en: "Files attached before the reload are no longer attached: {count}. Attach them again before sending.",
    zhCN: "刷新前附加的文件已不在草稿中：{count} 个。发送前请重新附加。",
    zhTW: "重新整理前附加的檔案已不在草稿中：{count} 個。傳送前請重新附加。",
  },
} satisfies Catalog;
