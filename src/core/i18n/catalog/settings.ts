import type { Catalog } from "./types";

export const settingsCatalog = {
  "settings.title": {
    en: "Settings",
    zhCN: "设置",
    zhTW: "設定",
  },
  "settings.subtitle": {
    en: "Appearance, language, live AI gateway credentials, and workspace rules",
    zhCN: "外观主题、界面语言、实时 AI 网关凭据与全局规则",
    zhTW: "外觀主題、介面語言、即時 AI 閘道憑證與工作區規則",
  },
  "settings.appearance": {
    en: "Appearance",
    zhCN: "外观主题",
    zhTW: "外觀主題",
  },
  "settings.appearanceDesc": {
    en: "Warm Alabaster Light or Obsidian Dark",
    zhCN: "暖石膏浅色或黑曜石深色",
    zhTW: "暖雪花石淺色或黑曜石深色",
  },
  "settings.theme.system": {
    en: "System",
    zhCN: "跟随系统",
    zhTW: "跟隨系統",
  },
  "settings.theme.light": {
    en: "Light",
    zhCN: "浅色",
    zhTW: "淺色",
  },
  "settings.theme.dark": {
    en: "Dark",
    zhCN: "深色",
    zhTW: "深色",
  },
  "settings.transportTauri": {
    en: "Tauri Native",
    zhCN: "Tauri 原生",
    zhTW: "Tauri 原生",
  },
  "settings.transportWeb": {
    en: "Local HTTP Shell",
    zhCN: "Web 实时代理",
    zhTW: "Web 即時代理",
  },
  "settings.test": {
    en: "Test",
    zhCN: "测试连接",
    zhTW: "測試連線",
  },
  "settings.testSuccessBeforeLatency": {
    en: "Connected cleanly in ",
    zhCN: "连接成功，延迟 ",
    zhTW: "連線成功，延遲 ",
  },
  "settings.testSuccessBetween": {
    en: " · discovered ",
    zhCN: " · 已发现 ",
    zhTW: " · 已偵測到 ",
  },
  "settings.testSuccessAfterOne": {
    en: " live model.",
    zhCN: " 个实时模型。",
    zhTW: " 個即時模型。",
  },
  "settings.testSuccessAfterOther": {
    en: " live models.",
    zhCN: " 个实时模型。",
    zhTW: " 個即時模型。",
  },
  "settings.gatewayUrl": {
    en: "Gateway URL",
    zhCN: "网关地址 (Gateway URL)",
    zhTW: "閘道網址 (Gateway URL)",
  },
  "settings.apiKey": {
    en: "API Key",
    zhCN: "API 密钥 (API Key)",
    zhTW: "API 金鑰 (API Key)",
  },
  "settings.apiKeyPlaceholder": {
    en: "Enter your NOEXP API key",
    zhCN: "输入 NOEXP API 密钥",
    zhTW: "輸入 NOEXP API 金鑰",
  },
  "settings.defaultModel": {
    en: "Default Model",
    zhCN: "默认模型",
    zhTW: "預設模型",
  },
  "settings.syncing": {
    en: "Syncing…",
    zhCN: "同步中…",
    zhTW: "同步中…",
  },
  "settings.syncModels": {
    en: "Sync Models",
    zhCN: "同步模型",
    zhTW: "同步模型",
  },
  "settings.customInstructions": {
    en: "Custom Instructions",
    zhCN: "全局自定义指令",
    zhTW: "全域自訂指令",
  },
  "settings.customInstructionsDesc": {
    en: "Applied automatically across every conversation above your active skill.",
    zhCN: "自动应用于所有对话，优先级高于当前场景预设。",
    zhTW: "自動套用於所有對話，優先順序高於目前情境預設。",
  },
  "settings.customInstructionsPlaceholder": {
    en: "e.g. Keep answers concise, strongly typed, and explain trade-offs clearly…",
    zhCN: "例如：回答保持简洁、类型严谨，并清晰说明方案权衡…",
    zhTW: "例如：回覆保持精簡、型別嚴謹，並清楚說明設計權衡…",
  },
  "settings.advanced": {
    en: "Advanced",
    zhCN: "高级选项",
    zhTW: "進階選項",
  },
  "settings.autoRetriesSummary": {
    en: "Auto-retries: {count}",
    zhCN: "自动重试：{count} 次",
    zhTW: "自動重試：{count} 次",
  },
  "settings.autoRetriesTitle": {
    en: "Automatic Retries",
    zhCN: "自动重试次数",
    zhTW: "自動重試次數",
  },
  "settings.autoRetriesDesc": {
    en: "Retry transient gateway interruptions up to N times",
    zhCN: "遇到网关临时中断时最多自动重试 N 次",
    zhTW: "遇到閘道暫時中斷時最多自動重試 N 次",
  },
  "settings.saveChanges": {
    en: "Save Changes",
    zhCN: "保存更改",
    zhTW: "儲存變更",
  },
  "settings.unsavedTitle": {
    en: "Discard unsaved changes?",
    zhCN: "放弃未保存的修改？",
    zhTW: "捨棄未儲存的變更？",
  },
  "settings.unsavedDesc": {
    en: "Your gateway or rule edits have not been saved yet.",
    zhCN: "你的网关或全局规则修改尚未保存。",
    zhTW: "你的閘道或全域規則變更尚未儲存。",
  },
  "settings.discard": {
    en: "Discard",
    zhCN: "放弃修改",
    zhTW: "捨棄變更",
  },
  "settings.keepEditing": {
    en: "Keep Editing",
    zhCN: "继续编辑",
    zhTW: "繼續編輯",
  },
  "settings.gatewaySendGuide": {
    en: "Connect your gateway first — your message is still here. It will send automatically after you save.",
    zhCN: "先连上网关，你的消息还在。保存后将自动发送。",
    zhTW: "先連上閘道，你的訊息還在。儲存後將自動發送。",
  },
  "settings.keyConfigured": {
    en: "Saved securely ({hint})",
    zhCN: "已安全保存（{hint}）",
    zhTW: "已安全儲存（{hint}）",
  },
  "settings.keyConfiguredNoHint": {
    en: "Saved securely",
    zhCN: "已安全保存",
    zhTW: "已安全儲存",
  },
  "settings.keyReplacePlaceholder": {
    en: "Enter new key to replace saved key…",
    zhCN: "输入新密钥以替换已保存的密钥…",
    zhTW: "輸入新金鑰以取代已儲存的金鑰…",
  },
  "settings.keychainDegraded": {
    en: "This profile stores credentials in a restricted local file.",
    zhCN: "此配置使用受限本地文件保存密钥。",
    zhTW: "此設定使用受限本機檔案儲存金鑰。",
  },
  "settings.estimatedBadge": {
    en: "Estimated",
    zhCN: "估算",
    zhTW: "估算",
  },
  "settings.priceUnitNote": {
    en: "Multiplier = relative billing weight; prices are USD per 1K tokens.",
    zhCN: "倍率表示相对计费权重；价格单位为美元 / 千 token。",
    zhTW: "倍率代表相對計費權重；價格單位為美元 / 千 token。",
  },
  "settings.toggleKeyVisibilityAria": {
    en: "Toggle API key visibility",
    zhCN: "切换密钥可见性",
    zhTW: "切換金鑰顯示",
  },
  "settings.copyKeyAria": {
    en: "Copy API key",
    zhCN: "复制 API 密钥",
    zhTW: "複製 API 金鑰",
  },
  "settings.closeDrawerAria": {
    en: "Close drawer",
    zhCN: "关闭抽屉",
    zhTW: "關閉抽屜",
  },
  "settings.openRules": {
    en: "Safety Rules",
    zhCN: "安全规则",
    zhTW: "安全規則",
  },
  "settings.openRoles": {
    en: "Agent Roles",
    zhCN: "角色管理",
    zhTW: "角色管理",
  },
  "settings.governanceTitle": {
    en: "Governance & Customization",
    zhCN: "安全治理与角色自定义",
    zhTW: "安全治理與角色自訂",
  },
  "settings.openPlugins": {
    en: "MCP Plugins",
    zhCN: "MCP 插件",
    zhTW: "MCP 外掛",
  },
  "settings.followActiveModel": {
    en: "Follow active / main model",
    zhCN: "跟随当前 / 主模型",
    zhTW: "跟隨目前 / 主模型",
  },
  "settings.followAuxOrMainModel": {
    en: "Follow auxiliary / main model",
    zhCN: "跟随辅助 / 主模型",
    zhTW: "跟隨輔助 / 主模型",
  },
  "settings.defaultEffortLabel": {
    en: "Default Reasoning Effort",
    zhCN: "默认推理强度",
    zhTW: "預設推理強度",
  },
  "settings.defaultEffortDesc": {
    en: "Applied to newly created conversations when supported by the selected model.",
    zhCN: "新建对话时默认继承的推理深度（仅对支持该能力的模型生效）。",
    zhTW: "新建對話時預設繼承的推理深度（僅對支援此能力的模型生效）。",
  },
  "settings.commitStyleLabel": {
    en: "Commit Message Style",
    zhCN: "提交说明风格",
    zhTW: "提交說明風格",
  },
  "settings.commitStyleDesc": {
    en: "Formatting preference when generating Git commit drafts.",
    zhCN: "生成 Git 提交草稿时遵循的格式风格。",
    zhTW: "產生 Git 提交草稿時遵循的格式風格。",
  },
  "settings.commitStyle.repo_conventions": {
    en: "Repo Style",
    zhCN: "跟随仓库习惯",
    zhTW: "跟隨倉庫習慣",
  },
  "settings.commitStyle.conventional_commits": {
    en: "Conventional",
    zhCN: "约定式提交",
    zhTW: "約定式提交",
  },
  "settings.commitStyle.custom": {
    en: "Custom",
    zhCN: "自定义",
    zhTW: "自訂",
  },
  "settings.gatewayTransport": {
    en: "Responses transport",
    zhCN: "Responses 传输方式",
    zhTW: "Responses 傳輸方式",
  },
  "settings.transportWebsocket": {
    en: "WebSocket preferred",
    zhCN: "优先 WebSocket",
    zhTW: "優先 WebSocket",
  },
  "settings.gatewayMigrated": {
    en: "This version uses NOEXP and gpt-6.1-terra. Scheduled jobs that selected another model now use gpt-6.1-terra. Replace a key from another gateway in Settings. Memory search now uses keywords and keeps your existing entries.",
    zhCN: "此版本使用 NOEXP 和 gpt-6.1-terra。原来指定其他模型的定时任务已切换到 gpt-6.1-terra。原密钥属于其他网关时，请在设置中更换。记忆已改用关键词检索，原有条目保留。",
    zhTW: "此版本使用 NOEXP 與 gpt-6.1-terra。原先指定其他模型的排程任務已切換至 gpt-6.1-terra。原金鑰屬於其他閘道時，請在設定中更換。記憶已改用關鍵字檢索，原有項目保留。",
  },
  "settings.themePreset": {
    en: "Color Theme",
    zhCN: "主题配色预设",
    zhTW: "主題配色預設",
  },
  "settings.themePresetDesc": {
    en: "Choose a calibrated Light & Dark palette preset",
    zhCN: "在 3 套深浅主题配色中自由切换",
    zhTW: "在 3 套深淺主題配色中自由切換",
  },
  "settings.preset.warm": {
    en: "Warm Paper / Carbon",
    zhCN: "暖羊皮纸 / 暖炭",
    zhTW: "暖羊皮紙 / 暖炭",
  },
  "settings.preset.warmDesc": {
    en: "Parchment light & warm charcoal terracotta",
    zhCN: "暖纸浅色与暖炭陶土铜（默认）",
    zhTW: "暖紙淺色與暖炭陶土銅（預設）",
  },
  "settings.preset.codex": {
    en: "Crisp / Midnight Slate",
    zhCN: "极简黑白蓝 / 石板",
    zhTW: "極簡黑白藍 / 石板",
  },
  "settings.preset.codexDesc": {
    en: "High-contrast monochrome & cobalt focus",
    zhCN: "高对比工业冷调与钴蓝焦点",
    zhTW: "高對比工業冷調與鈷藍焦點",
  },
  "settings.preset.orchid": {
    en: "Mist Orchid / Velvet",
    zhCN: "粉雾 / 午夜玫瑰",
    zhTW: "粉霧 / 午夜玫瑰",
  },
  "settings.preset.orchidDesc": {
    en: "Soft porcelain & midnight rose-orchid",
    zhCN: "柔和瓷白与沉浸午夜烟紫玫瑰",
    zhTW: "柔和瓷白與沉浸午夜煙紫玫瑰",
  },
} satisfies Catalog;
