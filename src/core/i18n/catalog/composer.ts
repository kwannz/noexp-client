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
    en: "Drop images or code files to attach",
    zhCN: "拖放图片或代码文件即可添加附件",
    zhTW: "拖放圖片或程式碼檔案以附加",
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
    en: "Attach images or code files",
    zhCN: "添加图片或代码文件",
    zhTW: "附加圖片或程式碼檔案",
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
  "composer.commandWorkflow": {
    en: "Open Workflows",
    zhCN: "打开工作流",
    zhTW: "開啟工作流",
  },
  "composer.commandUnavailable": {
    en: "{command} is not available here. Nothing was sent.",
    zhCN: "{command} 在这里不可用，未发送任何内容。",
    zhTW: "{command} 在這裡無法使用，未傳送任何內容。",
  },
} satisfies Catalog;
