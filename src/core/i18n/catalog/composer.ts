import type { Catalog } from "./types";

export const composerCatalog = {
  "composer.phase.idle": {
    en: "Ready",
    zhCN: "就绪",
    zhTW: "就緒",
  },
  "composer.phase.compiling_prompt": {
    en: "Preparing context",
    zhCN: "准备上下文",
    zhTW: "準備上下文",
  },
  "composer.phase.streaming": {
    en: "Responding",
    zhCN: "生成回复中",
    zhTW: "回應中",
  },
  "composer.phase.executing_tool": {
    en: "Running tool",
    zhCN: "执行工具中",
    zhTW: "執行工具中",
  },
  "composer.phase.awaiting_approval": {
    en: "Needs your approval",
    zhCN: "等待你的审批",
    zhTW: "需要你的核准",
  },
  "composer.phase.self_healing": {
    en: "Retrying",
    zhCN: "自动重试中",
    zhTW: "自動重試中",
  },
  "composer.phase.completed": {
    en: "Completed",
    zhCN: "已完成",
    zhTW: "已完成",
  },
  "composer.phase.cancelled": {
    en: "Stopped",
    zhCN: "已停止",
    zhTW: "已停止",
  },
  "composer.phase.failed": {
    en: "Failed",
    zhCN: "执行失败",
    zhTW: "執行失敗",
  },
  "composer.phase.interrupted": {
    en: "Interrupted",
    zhCN: "已中断",
    zhTW: "已中斷",
  },
  "composer.mentionHeader": {
    en: "Attach Skill, Session or Tool",
    zhCN: "挂载技能、空间或工具",
    zhTW: "掛載技能、空間或工具",
  },
  "composer.mentionKind.preset": {
    en: "Skill",
    zhCN: "技能",
    zhTW: "技能",
  },
  "composer.mentionKind.space": {
    en: "Session",
    zhCN: "空间",
    zhTW: "空間",
  },
  "composer.mentionKind.mcp": {
    en: "MCP tool",
    zhCN: "MCP 工具",
    zhTW: "MCP 工具",
  },
  "composer.mcpLoading": {
    en: "Loading MCP tools…",
    zhCN: "正在读取 MCP 工具…",
    zhTW: "正在讀取 MCP 工具…",
  },
  "composer.mcpEmpty": {
    en: "No MCP tools are enabled. Enable them in MCP Plugins.",
    zhCN: "没有已启用的 MCP 工具。可在 MCP 插件中启用。",
    zhTW: "沒有已啟用的 MCP 工具。可在 MCP 外掛中啟用。",
  },
  "composer.mcpError": {
    en: "Could not load MCP tools: {error}",
    zhCN: "无法读取 MCP 工具：{error}",
    zhTW: "無法讀取 MCP 工具：{error}",
  },
  "composer.mentionKind.tool": {
    en: "Tool",
    zhCN: "工具",
    zhTW: "工具",
  },
  "composer.thinking": {
    en: "Thinking",
    zhCN: "深度思考",
    zhTW: "深度思考",
  },
  "composer.thinkingEnabled": {
    en: "Reasoning trace enabled",
    zhCN: "已开启推理过程",
    zhTW: "已啟用推理過程",
  },
  "composer.thinkingEnable": {
    en: "Enable reasoning trace",
    zhCN: "开启推理过程",
    zhTW: "啟用推理過程",
  },
  "composer.browserEnabled": {
    en: "Browser tool enabled",
    zhCN: "已开启浏览器工具",
    zhTW: "已啟用瀏覽器工具",
  },
  "composer.browserEnable": {
    en: "Enable browser tool",
    zhCN: "开启浏览器工具",
    zhTW: "啟用瀏覽器工具",
  },
  "composer.dropFiles": {
    en: "Drop images or text files to attach",
    zhCN: "拖放图片或文本文件即可添加附件",
    zhTW: "拖放圖片或文字檔案以附加",
  },
  "composer.removeAttachmentAria": {
    en: "Remove attachment",
    zhCN: "移除附件",
    zhTW: "移除附件",
  },
  "composer.placeholder": {
    en: "Ask noexp to build, analyze, or preview… (Type @ for skills, drop files or paste images)",
    zhCN: "向 noexp 提问、编写代码或实时预览…（输入 @ 挂载技能，支持拖放文件或粘贴图片）",
    zhTW: "請 noexp 建置、分析或即時預覽…（輸入 @ 掛載技能，可拖放檔案或貼上圖片）",
  },
  "composer.attachTooltip": {
    en: "Attach images or text files",
    zhCN: "添加图片或文本文件",
    zhTW: "附加圖片或文字檔案",
  },
  "composer.attachAria": {
    en: "Attach files",
    zhCN: "添加附件",
    zhTW: "附加檔案",
  },
  "composer.mentionTooltip": {
    en: "Mention skill or session (@)",
    zhCN: "提及技能或空间 (@)",
    zhTW: "提及技能或空間 (@)",
  },
  "composer.mentionAria": {
    en: "Insert @ mention",
    zhCN: "插入 @ 提及",
    zhTW: "插入 @ 提及",
  },
  "composer.toggleThinkingTooltip": {
    en: "Toggle reasoning trace",
    zhCN: "开关推理过程展示",
    zhTW: "切換推理過程顯示",
  },
  "composer.toggleBrowserTooltip": {
    en: "Enable ego lite browser tool",
    zhCN: "启用 ego lite 浏览器工具",
    zhTW: "啟用 ego lite 瀏覽器工具",
  },
  "composer.removePresetAria": {
    en: "Remove skill",
    zhCN: "移除预设",
    zhTW: "移除預設",
  },
  "composer.enhanceTooltip": {
    en: "Polish prompt via gateway",
    zhCN: "通过网关优化提示词",
    zhTW: "透過閘道潤飾提示詞",
  },
  "composer.enhance": {
    en: "Enhance",
    zhCN: "优化",
    zhTW: "潤飾",
  },
  "composer.stopResponseAria": {
    en: "Stop response",
    zhCN: "停止生成",
    zhTW: "停止回應",
  },
  "composer.sendMessageAria": {
    en: "Send message",
    zhCN: "发送消息",
    zhTW: "傳送訊息",
  },
  "composer.readFileError": {
    en: "Failed to read file",
    zhCN: "读取文件失败",
    zhTW: "讀取檔案失敗",
  },
  "composer.mentionGroup.roles": {
    en: "Roles",
    zhCN: "角色",
    zhTW: "角色",
  },
  "composer.mentionGroup.skills": {
    en: "Skills",
    zhCN: "技能",
    zhTW: "技能",
  },
  "composer.mentionGroup.tools": {
    en: "Tools",
    zhCN: "工具",
    zhTW: "工具",
  },
  "composer.mentionGroup.members": {
    en: "Group members",
    zhCN: "群成员",
    zhTW: "群組成員",
  },
  "composer.mentionGroup.commands": {
    en: "Commands",
    zhCN: "命令",
    zhTW: "指令",
  },
  "composer.slashHeader": {
    en: "Skills and commands",
    zhCN: "技能与命令",
    zhTW: "技能與指令",
  },
  "composer.slashEmpty": {
    en: "No matching skills or commands. Press Esc to keep typing text.",
    zhCN: "没有匹配的技能或命令。按 Esc 继续输入文字。",
    zhTW: "沒有符合的技能或指令。按 Esc 繼續輸入文字。",
  },
  "composer.commandSlides": {
    en: "Turn the latest reply into slides",
    zhCN: "将最新回复做成幻灯片",
    zhTW: "將最新回覆製成投影片",
  },
  "composer.commandNarrate": {
    en: "Narrate the latest reply",
    zhCN: "为最新回复配音",
    zhTW: "為最新回覆配音",
  },
  "composer.commandVideo": {
    en: "Open the video studio",
    zhCN: "打开视频工作室",
    zhTW: "開啟影片工作室",
  },
  "composer.commandTranscribe": {
    en: "Transcribe an audio file offline",
    zhCN: "离线转写音频文件",
    zhTW: "離線轉寫音訊檔案",
  },
  "composer.commandWorkflow": {
    en: "Open Workflows",
    zhCN: "打开工作流",
    zhTW: "開啟工作流",
  },
  "composer.commandWorkflowRun": {
    en: "Run this chat's approved plan",
    zhCN: "执行这个对话已批准的计划",
    zhTW: "執行這個對話已核准的計畫",
  },
  "composer.commandCompact": {
    en: "Summarize older turns now; text after it says what to focus on",
    zhCN: "立即把较早的对话压缩为摘要；后面的文字说明摘要侧重什么",
    zhTW: "立即把較早的對話壓縮為摘要；後面的文字說明摘要側重什麼",
  },
  "composer.commandUnavailable": {
    en: "{command} is not available here. Nothing was sent.",
    zhCN: "{command} 在这里不可用，未发送任何内容。",
    zhTW: "{command} 在這裡無法使用，未傳送任何內容。",
  },
  "composer.files.local": {
    en: "Files from this device",
    zhCN: "本机文件",
    zhTW: "本機檔案",
  },
  "composer.files.workspace": {
    en: "Files from the workspace",
    zhCN: "工作区文件",
    zhTW: "工作區檔案",
  },
  "composer.files.unbound": {
    en: "This chat has no workspace yet. Choose a folder for it first.",
    zhCN: "这个对话还没有工作区，请先为它选择一个文件夹。",
    zhTW: "這個對話還沒有工作區，請先為它選擇一個資料夾。",
  },
  "composer.files.up": {
    en: "Up one folder",
    zhCN: "上一级文件夹",
    zhTW: "上一層資料夾",
  },
  "composer.files.empty": {
    en: "This folder is empty.",
    zhCN: "这个文件夹是空的。",
    zhTW: "這個資料夾是空的。",
  },
  "composer.files.tooLarge": {
    en: "Over 32 KiB",
    zhCN: "超过 32 KiB",
    zhTW: "超過 32 KiB",
  },
  "composer.files.path": {
    en: "Path in the workspace, e.g. src/main.rs",
    zhCN: "工作区内的路径，例如 src/main.rs",
    zhTW: "工作區內的路徑，例如 src/main.rs",
  },
  "composer.files.addPath": {
    en: "Add this path",
    zhCN: "添加这个路径",
    zhTW: "加入這個路徑",
  },
  "composer.files.remove": {
    en: "Remove {name}",
    zhCN: "移除 {name}",
    zhTW: "移除 {name}",
  },
  "composer.files.limit": {
    en: "Text files of up to 32 KiB each, at most {count} attachments per message. The model reads their contents.",
    zhCN: "每个文本文件最多 32 KiB，每条消息最多 {count} 个附件。模型会读取文件内容。",
    zhTW: "每個文字檔案最多 32 KiB，每則訊息最多 {count} 個附件。模型會讀取檔案內容。",
  },
  "composer.files.attach": {
    en: "Attach {count}",
    zhCN: "添加 {count} 个",
    zhTW: "附加 {count} 個",
  },
  "composer.files.notText": {
    en: "{name} was not attached: only images and UTF-8 text files of up to 32 KiB can be attached.",
    zhCN: "{name} 未添加：只能添加图片和不超过 32 KiB 的 UTF-8 文本文件。",
    zhTW: "{name} 未附加：只能附加圖片和不超過 32 KiB 的 UTF-8 文字檔案。",
  },
  "composer.files.readFailed": {
    en: "Could not read {name}: {reason}",
    zhCN: "无法读取 {name}：{reason}",
    zhTW: "無法讀取 {name}：{reason}",
  },
  // CREAO-13: `/image` adds a request for SVG artwork to the draft; Preview exports the reply's SVG as a PNG.
  "composer.commandImage": {
    en: "Ask for an SVG image",
    zhCN: "请求一张 SVG 图片",
    zhTW: "請求一張 SVG 圖片",
  },
  "composer.imageDraftPrompt": {
    en: "Draw an SVG illustration from my description. Reply with one fenced svg code block whose root element uses the SVG namespace and has a viewBox. Use only self-contained shapes, paths and text, with no scripts or external images. If I have not described the subject yet, ask me for it first.",
    zhCN: "根据我的描述画一幅 SVG 插图。用一个 svg 代码块回复，根元素使用 SVG 命名空间并带有 viewBox。只用自包含的形状、路径和文字，不要脚本，也不要外部图片。如果我还没描述画什么，先问我。",
    zhTW: "根據我的描述畫一幅 SVG 插圖。用一個 svg 程式碼區塊回覆，根元素使用 SVG 命名空間並帶有 viewBox。只用自包含的形狀、路徑和文字，不要腳本，也不要外部圖片。如果我還沒描述要畫什麼，先問我。",
  },
} satisfies Catalog;
