import {
  createContext,
  createElement,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import type {
  BrowserSpaceState,
  ScenarioPreset,
  SshProfile,
} from "@/types/ipc";

export type Locale = "en" | "zh-CN" | "zh-TW";

export const LOCALE_STORAGE_KEY = "prism-locale";

export interface LocaleOption {
  code: Locale;
  shortLabel: string;
  nativeLabel: string;
}

export const LOCALE_OPTIONS: readonly LocaleOption[] = [
  { code: "en", shortLabel: "EN", nativeLabel: "English" },
  { code: "zh-CN", shortLabel: "简", nativeLabel: "简体中文" },
  { code: "zh-TW", shortLabel: "繁", nativeLabel: "繁體中文" },
] as const;

export type TranslationParams = Record<string, string | number>;

const en = {
  // App / Common
  "app.title": "Prism AI Workspace",
  "common.close": "Close",
  "common.cancel": "Cancel",
  "common.clear": "Clear",
  "common.copy": "Copy",
  "common.copied": "Copied",
  "common.edit": "Edit",
  "common.save": "Save",
  "common.saving": "Saving…",
  "common.loading": "Loading…",
  "common.hide": "Hide",
  "common.reveal": "Reveal",
  "common.code": "Code",
  "common.run": "Run",
  "common.connect": "Connect",
  "common.disconnect": "Disconnect",
  "common.collapse": "Collapse",
  "common.user": "User",
  "common.you": "You",
  "common.assistant": "Assistant",
  "common.custom": "Custom",
  "common.live": "Live",
  "common.none": "NONE",
  "common.empty": "(empty)",

  // Relative time
  "time.justNow": "just now",
  "time.minutesAgo": "{count}m ago",
  "time.hoursAgo": "{count}h ago",
  "time.daysAgo": "{count}d ago",

  // Language switcher
  "lang.label": "Language",
  "lang.description": "Choose interface display language",
  "lang.switchAria": "Switch language",
  "lang.currentTooltip": "Language: {language}",

  // TopNav
  "nav.hideSidebar": "Hide sidebar (⌘B)",
  "nav.showSidebar": "Show sidebar (⌘B)",
  "nav.toggleSidebarAria": "Toggle sidebar",
  "nav.selectModel": "Select Model",
  "nav.sshActiveTooltip": "SSH: {label} ({status})",
  "nav.sshIdleTooltip": "Remote SSH Terminal",
  "nav.toggleSshAria": "Toggle SSH drawer",
  "nav.contextTooltip": "Context: {used} / {total} ({pct}%)",
  "nav.contextEmptyTooltip": "Context & Token Budget",
  "nav.toggleBudgetAria": "Toggle context budget",
  "nav.closeWorkspace": "Close workspace",
  "nav.openWorkspace": "Open workspace",
  "nav.toggleWorkspaceAria": "Toggle right workspace",
  "nav.gatewayNotConfigured": "Gateway not configured — click to add API Key",
  "nav.lowBalance": "Low balance (< $1.00) — check Settings",
  "nav.gatewayConnected": "Gateway connected ({host})",
  "nav.connectApi": "Connect API",
  "nav.switchToLight": "Switch to Light theme",
  "nav.switchToDark": "Switch to Dark theme",
  "nav.toggleThemeAria": "Toggle light or dark theme",
  "nav.settingsTooltip": "Settings (⌘,)",
  "nav.toggleSettingsAria": "Toggle settings",

  // Sidebar
  "sidebar.brand": "Prism Studio",
  "sidebar.closeAria": "Close sidebar",
  "sidebar.newChat": "New Chat",
  "sidebar.searchPlaceholder": "Search threads…",
  "sidebar.clearSearchAria": "Clear search",
  "sidebar.threads": "Threads",
  "sidebar.noMatchingThreads": "No matching threads",
  "sidebar.noThreadsYet": "No threads yet",
  "sidebar.confirmDelete": "Confirm delete",
  "sidebar.confirmDeleteAria": "Confirm delete conversation",
  "sidebar.cancelDelete": "Cancel delete",
  "sidebar.renameThread": "Rename thread",
  "sidebar.renameAria": "Rename conversation",
  "sidebar.exportMarkdown": "Export Markdown",
  "sidebar.exportAria": "Export conversation",
  "sidebar.deleteConversation": "Delete conversation",
  "sidebar.skillsPresets": "Skills & Presets",

  // Built-in Scenario Presets
  "preset.interactive-studio.title": "3D & Web Studio",
  "preset.interactive-studio.subtitle": "Interactive HTML, WebGL & React apps",
  "preset.code-review.title": "Code Review",
  "preset.code-review.subtitle": "Security, invariants & minimal diffs",
  "preset.academic-translation.title": "Academic Translation",
  "preset.academic-translation.subtitle": "Faithful bilingual scholarly prose & terminology",
  "preset.architecture-design.title": "Architecture Design",
  "preset.architecture-design.subtitle": "Trade-offs, boundaries & diagrams",
  "preset.browser-research.title": "Browser Research",
  "preset.browser-research.subtitle": "ego lite multi-Space web extraction",

  // Chat & Export
  "chat.newChatTitle": "New Chat",
  "chat.presetSessionTitle": "{preset} Session",
  "chat.exportMeta": "Model: {model} · Exported {timestamp}",
  "chat.skillBadge": "Skill: {title}",
  "chat.gatewayBadge": "Gateway · {label}",
  "chat.connected": "Connected",
  "chat.connectGatewayCta": "Connect Gateway to stream live",
  "chat.heroTitle": "What are we creating today?",
  "chat.heroDescBeforeStudio": "Stream live from any OpenAI or Anthropic gateway, render 3D WebGL & React apps directly in ",
  "chat.heroDescBetween": ", or type ",
  "chat.heroDescAfterAt": " to attach skills and browser Spaces.",
  "chat.configureGatewayTitle": "Configure your AI Gateway",
  "chat.configureGatewaySubtitle": "Add Gateway URL & API Key (or local Ollama) for live runs",
  "chat.mutedFromContext": "Muted from context",
  "chat.previousBranchAria": "Previous branch",
  "chat.nextBranchAria": "Next branch",
  "chat.retryingAuto": "Retrying automatically…",
  "chat.connectingGateway": "Connecting to gateway…",
  "chat.noResponse": "No response received — click Retry to switch models or try again.",
  "chat.copyMessage": "Copy message",
  "chat.retryTooltip": "Switch model & retry in-place",
  "chat.retry": "Retry",
  "chat.switchModelRetry": "Switch Model & Retry",
  "chat.filterModelPlaceholder": "Filter or type exact API ID…",
  "chat.sameModel": "(same)",
  "chat.retryWithModel": "Retry with {model}",
  "chat.forkTooltip": "Fork into a new conversation",
  "chat.fork": "Fork",
  "chat.restoreContext": "Restore to context",
  "chat.excludeContext": "Exclude from future prompts",
  "chat.unmute": "Unmute",
  "chat.mute": "Mute",
  "chat.jumpToLatest": "Jump to latest",
  "chat.tokenUsage": "{prompt} + {completion} tok",

  // Code Block / Artifact Card
  "artifact.lineOne": "{count} line",
  "artifact.lineOther": "{count} lines",
  "artifact.interactive": "Interactive Artifact",
  "artifact.openStudio": "Open Live Studio",
  "artifact.downloadFile": "Download file",
  "artifact.downloadAria": "Download artifact code",

  // Live Agent Trace & Reasoning Card
  "trace.compiling": "Compiling context",
  "trace.runningBrowser": "Running browser tool",
  "trace.retryingGateway": "Retrying gateway automatically",
  "trace.pausedApproval": "Paused for approval",
  "trace.streaming": "Streaming live response",
  "trace.reasoning": "Reasoning",
  "reasoning.thinking": "Thinking · {seconds}",
  "reasoning.thoughtFor": "Thought for {seconds}",
  "reasoning.label": "Reasoning",

  // Starter Cards
  "starter.shenron.badge": "3D WebGL",
  "starter.shenron.title": "Interactive 3D Shenron",
  "starter.shenron.prompt": "Build a self-contained single-file HTML Three.js / WebGL interactive 3D Dragon Ball Shenron scene with glowing emerald scales, undulating serpentine body, 7 orbiting Dragon Balls, atmospheric lightning, and mouse orbit camera controls.",
  "starter.dashboard.badge": "Live UI",
  "starter.dashboard.title": "Telemetry Dashboard",
  "starter.dashboard.prompt": "Design a sleek interactive HTML/CSS/JS workspace metrics dashboard with live animated charts, theme support, and interactive filter controls.",
  "starter.react.badge": "React TSX",
  "starter.react.title": "Offline React Component",
  "starter.react.prompt": "Build a concise React TSX task board widget with drag-free status toggles, live counters, and clean styling.",
  "starter.svg.badge": "Architecture",
  "starter.svg.title": "System Diagram (SVG)",
  "starter.svg.prompt": "Generate a crisp dark/light adaptable SVG architecture diagram for a multi-agent workspace with streaming SSE and isolated sandbox execution.",

  // Composer
  "composer.phase.idle": "Ready",
  "composer.phase.compiling_prompt": "Preparing context",
  "composer.phase.streaming": "Responding",
  "composer.phase.executing_tool": "Running tool",
  "composer.phase.awaiting_approval": "Needs your approval",
  "composer.phase.self_healing": "Retrying",
  "composer.phase.completed": "Completed",
  "composer.phase.cancelled": "Stopped",
  "composer.phase.failed": "Failed",
  "composer.mentionHeader": "Attach Skill, Space or Tool",
  "composer.mentionKind.preset": "Skill",
  "composer.mentionKind.space": "Space",
  "composer.mentionKind.tool": "Tool",
  "composer.thinking": "Thinking",
  "composer.thinkingEnabled": "Reasoning trace enabled",
  "composer.thinkingEnable": "Enable reasoning trace",
  "composer.browserEnabled": "Browser tool enabled",
  "composer.browserEnable": "Enable browser tool",
  "composer.dropFiles": "Drop images or code files to attach",
  "composer.removeAttachmentAria": "Remove attachment",
  "composer.placeholder": "Ask Prism to build, analyze, or render live… (Type @ for skills, drop files or paste images)",
  "composer.attachTooltip": "Attach images or code files",
  "composer.attachAria": "Attach files",
  "composer.mentionTooltip": "Mention skill or Space (@)",
  "composer.mentionAria": "Insert @ mention",
  "composer.toggleThinkingTooltip": "Toggle reasoning trace",
  "composer.toggleBrowserTooltip": "Enable ego lite browser tool",
  "composer.removePresetAria": "Remove preset",
  "composer.stopVoice": "Stop voice dictation",
  "composer.startVoice": "Voice dictation",
  "composer.enhanceTooltip": "Polish prompt via gateway",
  "composer.enhance": "Enhance",
  "composer.stopResponseAria": "Stop response",
  "composer.sendMessageAria": "Send message",
  "composer.readFileError": "Failed to read file",

  // Split Workspace, ego lite Browser, Live Studio, HITL
  "split.resizeAria": "Resize split workspace",
  "split.resizeTitle": "Drag to resize · Double-click to reset",
  "split.restoreWidth": "Restore split width",
  "split.expandStudio": "Expand Live Studio",
  "split.restoreWidthAria": "Restore width",
  "split.maximizeAria": "Maximize workspace",
  "split.closeAria": "Close right workspace",
  "studio.title": "Live Studio",
  "studio.selectVersionAria": "Select artifact version",
  "studio.noArtifact": "No artifact selected",
  "studio.stage": "Stage",
  "studio.viewportFull": "Full canvas",
  "studio.viewportTablet": "Tablet (768px)",
  "studio.viewportMobile": "Mobile (390px)",
  "studio.reloadStage": "Reload stage",
  "studio.reloadAria": "Reload preview",
  "studio.openNewTab": "Open in new tab",
  "studio.downloadHtml": "Download HTML",
  "studio.copyHtml": "Copy standalone HTML",
  "studio.emptyTitle": "Interactive Live Studio",
  "studio.emptyDescription": "Any HTML, Three.js/WebGL 3D scene, SVG, or React component generated in chat renders live right here — persisting across theme switches and browser Spaces.",
  "studio.console": "Console ({summary})",
  "studio.errorOne": "{count} error",
  "studio.errorOther": "{count} errors",
  "studio.warnOne": "{count} warning",
  "studio.warnOther": "{count} warnings",
  "studio.fixWithAi": "Fix with AI",
  "studio.fixErrorPrompt": "The Live Studio artifact threw this runtime error:\n```\n{error}\n```\nPlease fix it and return the updated complete artifact.",

  "browser.tabLabel": "ego lite ({count})",
  "browser.spaceNumber": "Space #{index}",
  "browser.confirmCloseSpaceTitle": "Click again to close busy Space",
  "browser.closeSpaceTitle": "Close Space",
  "browser.closeConfirm": "Close?",
  "browser.newSpace": "New Space",
  "browser.optionsTitle": "Browser options",
  "browser.optionsAria": "Toggle browser options",
  "browser.selectorPlaceholder": "Optional CSS selector to click…",
  "browser.autoClearAria": "Auto-clear snapshot after reading",
  "browser.autoClear": "Auto-clear",
  "browser.viewLive": "Live",
  "browser.viewDom": "DOM",
  "browser.status.idle": "idle",
  "browser.status.busy": "busy",
  "browser.status.awaiting_approval": "awaiting approval",
  "browser.viewportAlt": "ego lite live viewport",
  "browser.emptySnapshot": "Enter a URL above and click Run to capture a live page snapshot.",
  "browser.executionLog": "Execution Log",
  "browser.autoCleared": "Auto-cleared",
  "browser.protectedNotice": "Protected actions require approval",
  "browser.testHitl": "Test HITL",
  "browser.preparingSpace": "Preparing browser Space…",

  "hitl.remoteApprovalTitle": "Remote command approval",
  "hitl.actionApprovalTitle": "Action approval required",
  "hitl.morePending": "+{count} more pending",
  "hitl.explicitConfirmation": "Explicit confirmation required",
  "hitl.rejectHalt": "Reject & Halt",
  "hitl.approveCommand": "Approve Command",
  "hitl.approveAction": "Approve Action",
  "hitl.risk.payment": "PAYMENT / CHECKOUT",
  "hitl.risk.send_communication": "OUTBOUND SEND",
  "hitl.risk.delete_data": "DESTRUCTIVE DELETE",
  "hitl.risk.captcha_or_2fa": "CAPTCHA / 2FA",
  "hitl.risk.external_submit": "EXTERNAL SUBMIT",
  "hitl.risk.high_risk_ssh": "HIGH-RISK SSH",

  // Settings Drawer
  "settings.title": "Settings",
  "settings.subtitle": "Appearance, language, live AI gateway credentials, and workspace rules",
  "settings.appearance": "Appearance",
  "settings.appearanceDesc": "Warm Alabaster Light or Obsidian Dark",
  "settings.theme.system": "System",
  "settings.theme.light": "Light",
  "settings.theme.dark": "Dark",
  "settings.gatewayBalance": "Gateway Balance",
  "settings.transportTauri": "Tauri Native",
  "settings.transportWeb": "Live Web Proxy",
  "settings.test": "Test",
  "settings.testSuccessBeforeLatency": "Connected cleanly in ",
  "settings.testSuccessBetween": " · discovered ",
  "settings.testSuccessAfterOne": " live model.",
  "settings.testSuccessAfterOther": " live models.",
  "settings.gatewayUrl": "Gateway URL",
  "settings.ollamaLocal": "Ollama Local",
  "settings.apiKey": "API Key",
  "settings.apiKeyPlaceholder": "sk-… (optional for localhost Ollama)",
  "settings.defaultModel": "Default Model",
  "settings.syncing": "Syncing…",
  "settings.syncModels": "Sync Models",
  "settings.customModelOption": "{model} (custom)",
  "settings.customInstructions": "Custom Instructions",
  "settings.customInstructionsDesc": "Applied automatically across every conversation above your active preset.",
  "settings.customInstructionsPlaceholder": "e.g. Keep answers concise, strongly typed, and explain trade-offs clearly…",
  "settings.advanced": "Advanced",
  "settings.autoRetriesSummary": "Auto-retries: {count}",
  "settings.autoRetriesTitle": "Automatic Retries",
  "settings.autoRetriesDesc": "Retry transient gateway interruptions up to N times",
  "settings.saveChanges": "Save Changes",

  // Model Command Palette
  "models.searchPlaceholder": "Search by name or exact API model ID (e.g. gpt-6.2-astra)…",
  "models.customIdTitle": "Register a persistent custom API model ID",
  "models.customId": "Custom ID",
  "models.syncTitle": "Refresh available models from your gateway",
  "models.sync": "Sync",
  "models.syncing": "Syncing",
  "models.registerTitle": "Register Custom API Model ID",
  "models.closeFormAria": "Close custom model form",
  "models.exactIdPlaceholder": "Exact API ID (e.g. gpt-6.2-astra)",
  "models.displayNamePlaceholder": "Display name (optional)",
  "models.saveUseModel": "Save & Use Model",
  "models.filter.All": "All",
  "models.filter.Pinned": "Pinned",
  "models.filter.Reasoning": "Reasoning",
  "models.filter.Vision": "Vision",
  "models.filter.Fast": "Fast",
  "models.filter.Tools": "Tools",
  "models.filter.Custom": "Custom",
  "models.tag.Reasoning": "Reasoning",
  "models.tag.Vision": "Vision",
  "models.tag.Fast": "Fast",
  "models.tag.Tools": "Tools",
  "models.tag.Code": "Code",
  "models.tag.Custom": "Custom",
  "models.tag.Gateway": "Gateway",
  "models.noMatch": "No models match this filter.",
  "models.unpin": "Unpin model",
  "models.pinFavorite": "Pin favorite model",
  "models.pinAria": "Pin model",
  "models.ctxWindow": "{size} ctx",
  "models.copyIdTitle": "Copy exact API model ID",
  "models.copyIdAria": "Copy model ID {id}",
  "models.removeCustomTitle": "Remove custom model",
  "models.removeCustomAria": "Remove custom model {id}",
  "models.quickCustomPrefix": "Save & use API model ID:",
  "models.quickCustomDesc": "Persists in your catalog and routes directly to your gateway",
  "models.countOne": "{count} model",
  "models.countOther": "{count} models",
  "models.catalog": "Catalog",
  "models.keyboardHint": "↑↓ move · ↵ select",

  // Token Budget Drawer
  "budget.title": "Context & Token Budget",
  "budget.subtitle": "See what is sent to the model and exclude noisy turns",
  "budget.activeContext": "Active Context",
  "budget.layer.system": "System Protocol",
  "budget.layer.rules": "Custom Instructions",
  "budget.layer.preset": "Active Preset",
  "budget.layer.rag": "Retrieved Context",
  "budget.layer.summary": "Rolling Summary",
  "budget.layer.history": "Conversation History",
  "budget.savedByMuting": "Saved by Muting",
  "budget.savedOutputs": "Saved Outputs",
  "budget.savedCountOne": "{count} saved",
  "budget.savedCountOther": "{count} saved",
  "budget.compactHint": "Summarize older turns to free context space",
  "budget.compactHistory": "Compact History",
  "budget.rollingSummary": "Rolling Summary",
  "budget.activeTurns": "Active Turns ({count})",
  "budget.uncheckHint": "Uncheck to exclude from context",
  "budget.noMessages": "No messages in this conversation yet.",
  "budget.roleUser": "User",
  "budget.roleAssistant": "Assistant",
  "budget.muted": "Muted",
  "budget.included": "Included",

  // SSH Drawer
  "ssh.title": "Remote Terminal (SSH)",
  "ssh.subtitle": "Protected remote terminal with automatic safety checks",
  "ssh.addHost": "Add Host",
  "ssh.editHost": "Edit SSH Host",
  "ssh.newHost": "New SSH Host",
  "ssh.label": "Label",
  "ssh.port": "Port",
  "ssh.host": "Host",
  "ssh.username": "Username",
  "ssh.identityFile": "Identity File (optional)",
  "ssh.startReadOnly": "Start in Read-Only Mode",
  "ssh.startReadOnlyAria": "Start in read-only mode",
  "ssh.saveHost": "Save Host",
  "ssh.status.connected": "connected",
  "ssh.status.readonly": "readonly",
  "ssh.status.disconnected": "disconnected",
  "ssh.status.error": "error",
  "ssh.confirmDeleteHost": "Confirm delete host",
  "ssh.cancelDeleteHost": "Cancel delete host",
  "ssh.deleteHost": "Delete host",
  "ssh.toggleReadOnlyAria": "Toggle SSH read-only mode",
  "ssh.readOnly": "Read-Only",
  "ssh.readWrite": "Read-Write (asks on risky commands)",
  "ssh.runCommand": "Run Command",
  "ssh.approvalProtected": "Approval protected",
  "ssh.quick.uptime": "uptime & disk",
  "ssh.quick.memory": "top memory",
  "ssh.quick.logs": "recent logs",
  "ssh.exitCode": "exit {code}",
  "ssh.noOutput": "(no output)",
  "ssh.savedOutput": "Saved output",
  "ssh.viewFullOutput": "View full output",
  "ssh.fullOutputChars": "Full output ({chars} chars)",
  "ssh.emptyTitle": "No SSH hosts configured",
  "ssh.emptyDesc": "Connect a server for read-only diagnostics or approval-protected commands.",
  "ssh.addSshHost": "Add SSH Host",

  // Toasts
  "toast.dismissAria": "Dismiss notification",
  "toast.syncedModelsOne": "Synced {count} model",
  "toast.syncedModelsOther": "Synced {count} models",
  "toast.syncedModelsSwitchedOne": "Synced {count} model · Switched to {model}",
  "toast.syncedModelsSwitchedOther": "Synced {count} models · Switched to {model}",
  "toast.modelSelected": "Model: {model}",
  "toast.customModelSaved": "Saved custom model: {id}",
  "toast.customModelRemoved": "Removed custom model: {id}",
  "toast.requestFailed": "Request failed",
  "toast.retryingAttempt": "Retrying (attempt {attempt}): {error}",
  "toast.presetActive": "Preset active: {preset}",
  "toast.presetCleared": "Preset cleared",
  "toast.historyCompacted": "History compacted into rolling summary",
  "toast.threadRenamed": "Thread renamed",
  "toast.exportedMarkdown": "Exported thread as Markdown",
  "toast.forkedTo": "Forked to \"{title}\"",
  "toast.promptPolished": "Prompt polished via gateway",
  "toast.promptStructured": "Prompt structured",
  "toast.settingsSaved": "Settings saved",
  "toast.sshHostSaved": "Saved host \"{label}\"",
  "toast.sshStatus": "SSH {label}: {status}",
  "toast.sshDisconnected": "Disconnected {label}",
  "toast.approvalApproved": "Approved — continuing",
  "toast.approvalRejected": "Action rejected",
  "toast.connectGatewayToRun": "Connect your Gateway URL & API Key to run live",
} as const;

export type TranslationKey = keyof typeof en;
type Dictionary = Record<TranslationKey, string>;

const zhCN: Dictionary = {
  // App / Common
  "app.title": "Prism AI 工作台",
  "common.close": "关闭",
  "common.cancel": "取消",
  "common.clear": "清除",
  "common.copy": "复制",
  "common.copied": "已复制",
  "common.edit": "编辑",
  "common.save": "保存",
  "common.saving": "保存中…",
  "common.loading": "加载中…",
  "common.hide": "隐藏",
  "common.reveal": "显示",
  "common.code": "代码",
  "common.run": "运行",
  "common.connect": "连接",
  "common.disconnect": "断开",
  "common.collapse": "收起",
  "common.user": "用户",
  "common.you": "你",
  "common.assistant": "助手",
  "common.custom": "自定义",
  "common.live": "实时",
  "common.none": "无",
  "common.empty": "（空）",

  // Relative time
  "time.justNow": "刚刚",
  "time.minutesAgo": "{count} 分钟前",
  "time.hoursAgo": "{count} 小时前",
  "time.daysAgo": "{count} 天前",

  // Language switcher
  "lang.label": "界面语言",
  "lang.description": "选择工作台显示语言",
  "lang.switchAria": "切换语言",
  "lang.currentTooltip": "语言：{language}",

  // TopNav
  "nav.hideSidebar": "收起侧边栏 (⌘B)",
  "nav.showSidebar": "展开侧边栏 (⌘B)",
  "nav.toggleSidebarAria": "切换侧边栏",
  "nav.selectModel": "选择模型",
  "nav.sshActiveTooltip": "SSH：{label}（{status}）",
  "nav.sshIdleTooltip": "远程 SSH 终端",
  "nav.toggleSshAria": "切换 SSH 抽屉",
  "nav.contextTooltip": "上下文：{used} / {total} ({pct}%)",
  "nav.contextEmptyTooltip": "上下文与 Token 预算",
  "nav.toggleBudgetAria": "切换上下文预算",
  "nav.closeWorkspace": "关闭分屏工作区",
  "nav.openWorkspace": "打开分屏工作区",
  "nav.toggleWorkspaceAria": "切换右侧工作区",
  "nav.gatewayNotConfigured": "尚未配置网关 — 点击添加 API Key",
  "nav.lowBalance": "余额偏低 (< $1.00) — 请在设置中检查",
  "nav.gatewayConnected": "已连接网关 ({host})",
  "nav.connectApi": "配置 API",
  "nav.switchToLight": "切换为浅色主题",
  "nav.switchToDark": "切换为深色主题",
  "nav.toggleThemeAria": "切换浅色或深色主题",
  "nav.settingsTooltip": "设置 (⌘,)",
  "nav.toggleSettingsAria": "切换设置",

  // Sidebar
  "sidebar.brand": "Prism Studio",
  "sidebar.closeAria": "关闭侧边栏",
  "sidebar.newChat": "新建对话",
  "sidebar.searchPlaceholder": "搜索对话…",
  "sidebar.clearSearchAria": "清除搜索",
  "sidebar.threads": "对话列表",
  "sidebar.noMatchingThreads": "未找到匹配的对话",
  "sidebar.noThreadsYet": "暂无对话记录",
  "sidebar.confirmDelete": "确认删除",
  "sidebar.confirmDeleteAria": "确认删除对话",
  "sidebar.cancelDelete": "取消删除",
  "sidebar.renameThread": "重命名对话",
  "sidebar.renameAria": "重命名对话",
  "sidebar.exportMarkdown": "导出 Markdown",
  "sidebar.exportAria": "导出对话",
  "sidebar.deleteConversation": "删除对话",
  "sidebar.skillsPresets": "技能与预设",

  // Built-in Scenario Presets
  "preset.interactive-studio.title": "3D 与 Web 工作室",
  "preset.interactive-studio.subtitle": "交互式 HTML、WebGL 与 React 应用",
  "preset.code-review.title": "代码审查",
  "preset.code-review.subtitle": "安全性、不变量检查与最小化改动",
  "preset.academic-translation.title": "学术翻译",
  "preset.academic-translation.subtitle": "精准中英双语学术表达与术语校对",
  "preset.architecture-design.title": "架构设计",
  "preset.architecture-design.subtitle": "权衡分析、系统边界与架构图",
  "preset.browser-research.title": "浏览器调研",
  "preset.browser-research.subtitle": "ego lite 多空间网页抓取与核验",

  // Chat & Export
  "chat.newChatTitle": "新对话",
  "chat.presetSessionTitle": "{preset} 会话",
  "chat.exportMeta": "模型：{model} · 导出时间 {timestamp}",
  "chat.skillBadge": "技能：{title}",
  "chat.gatewayBadge": "网关 · {label}",
  "chat.connected": "已连接",
  "chat.connectGatewayCta": "连接网关以开启实时对话",
  "chat.heroTitle": "今天想一起创造什么？",
  "chat.heroDescBeforeStudio": "实时接入任意 OpenAI 或 Anthropic 兼容网关，直接在",
  "chat.heroDescBetween": "中渲染 3D WebGL 与 React 应用，或输入 ",
  "chat.heroDescAfterAt": " 挂载技能与浏览器空间。",
  "chat.configureGatewayTitle": "配置你的 AI 网关",
  "chat.configureGatewaySubtitle": "填写网关地址与 API Key（或本地 Ollama）即可开始实时运行",
  "chat.mutedFromContext": "已从上下文排除",
  "chat.previousBranchAria": "上一个分支",
  "chat.nextBranchAria": "下一个分支",
  "chat.retryingAuto": "正在自动重试…",
  "chat.connectingGateway": "正在连接网关…",
  "chat.noResponse": "未收到响应 — 点击「重试」切换模型或重新生成。",
  "chat.copyMessage": "复制消息",
  "chat.retryTooltip": "切换模型并原地重试",
  "chat.retry": "重试",
  "chat.switchModelRetry": "切换模型并重试",
  "chat.filterModelPlaceholder": "筛选或输入精确模型 ID…",
  "chat.sameModel": "（当前）",
  "chat.retryWithModel": "使用 {model} 重试",
  "chat.forkTooltip": "从此消息分叉出新对话",
  "chat.fork": "分叉",
  "chat.restoreContext": "恢复到上下文",
  "chat.excludeContext": "从后续上下文中排除",
  "chat.unmute": "取消排除",
  "chat.mute": "排除",
  "chat.jumpToLatest": "回到底部",
  "chat.tokenUsage": "{prompt} + {completion} tok",

  // Code Block / Artifact Card
  "artifact.lineOne": "{count} 行",
  "artifact.lineOther": "{count} 行",
  "artifact.interactive": "可交互作品",
  "artifact.openStudio": "在实时工作室打开",
  "artifact.downloadFile": "下载文件",
  "artifact.downloadAria": "下载作品代码",

  // Live Agent Trace & Reasoning Card
  "trace.compiling": "正在组装上下文",
  "trace.runningBrowser": "正在运行浏览器工具",
  "trace.retryingGateway": "正在自动重试网关",
  "trace.pausedApproval": "已暂停，等待审批",
  "trace.streaming": "正在流式输出",
  "trace.reasoning": "深度思考中",
  "reasoning.thinking": "思考中 · {seconds}",
  "reasoning.thoughtFor": "已深度思考 {seconds}",
  "reasoning.label": "思考过程",

  // Starter Cards
  "starter.shenron.badge": "3D WebGL",
  "starter.shenron.title": "交互式 3D 神龙场景",
  "starter.shenron.prompt": "构建一个单文件自包含的 HTML Three.js / WebGL 交互式 3D 龙珠神龙场景，包含发光翡翠龙鳞、蜿蜒游动的身躯、7 颗环绕旋转的龙珠、雷电氛围光效以及鼠标轨道视角控制。",
  "starter.dashboard.badge": "实时界面",
  "starter.dashboard.title": "实时遥测仪表盘",
  "starter.dashboard.prompt": "设计一个精致的交互式 HTML/CSS/JS 工作台指标仪表盘，支持流畅动态图表、浅色/深色主题自适应以及交互式筛选控件。",
  "starter.react.badge": "React TSX",
  "starter.react.title": "离线 React 组件",
  "starter.react.prompt": "编写一个简洁的 React TSX 任务看板组件，支持免拖拽状态切换、实时计数统计和清爽的界面样式。",
  "starter.svg.badge": "系统架构",
  "starter.svg.title": "系统架构图 (SVG)",
  "starter.svg.prompt": "生成一张清晰且适配深浅主题的 SVG 多智能体工作台系统架构图，展示 SSE 流式通信与隔离沙箱执行流程。",

  // Composer
  "composer.phase.idle": "就绪",
  "composer.phase.compiling_prompt": "准备上下文",
  "composer.phase.streaming": "生成回复中",
  "composer.phase.executing_tool": "执行工具中",
  "composer.phase.awaiting_approval": "等待你的审批",
  "composer.phase.self_healing": "自动重试中",
  "composer.phase.completed": "已完成",
  "composer.phase.cancelled": "已停止",
  "composer.phase.failed": "执行失败",
  "composer.mentionHeader": "挂载技能、空间或工具",
  "composer.mentionKind.preset": "技能",
  "composer.mentionKind.space": "空间",
  "composer.mentionKind.tool": "工具",
  "composer.thinking": "深度思考",
  "composer.thinkingEnabled": "已开启推理过程",
  "composer.thinkingEnable": "开启推理过程",
  "composer.browserEnabled": "已开启浏览器工具",
  "composer.browserEnable": "开启浏览器工具",
  "composer.dropFiles": "拖放图片或代码文件即可添加附件",
  "composer.removeAttachmentAria": "移除附件",
  "composer.placeholder": "向 Prism 提问、编写代码或实时渲染…（输入 @ 挂载技能，支持拖放文件或粘贴图片）",
  "composer.attachTooltip": "添加图片或代码文件",
  "composer.attachAria": "添加附件",
  "composer.mentionTooltip": "提及技能或空间 (@)",
  "composer.mentionAria": "插入 @ 提及",
  "composer.toggleThinkingTooltip": "开关推理过程展示",
  "composer.toggleBrowserTooltip": "启用 ego lite 浏览器工具",
  "composer.removePresetAria": "移除预设",
  "composer.stopVoice": "停止语音输入",
  "composer.startVoice": "语音输入",
  "composer.enhanceTooltip": "通过网关优化提示词",
  "composer.enhance": "优化",
  "composer.stopResponseAria": "停止生成",
  "composer.sendMessageAria": "发送消息",
  "composer.readFileError": "读取文件失败",

  // Split Workspace, ego lite Browser, Live Studio, HITL
  "split.resizeAria": "调整分屏工作区宽度",
  "split.resizeTitle": "拖动调整宽度 · 双击重置",
  "split.restoreWidth": "恢复默认分屏宽度",
  "split.expandStudio": "展开实时工作室",
  "split.restoreWidthAria": "恢复宽度",
  "split.maximizeAria": "放大工作区",
  "split.closeAria": "关闭右侧工作区",
  "studio.title": "实时工作室",
  "studio.selectVersionAria": "选择作品版本",
  "studio.noArtifact": "尚未选择作品",
  "studio.stage": "舞台",
  "studio.viewportFull": "自适应画布",
  "studio.viewportTablet": "平板视口 (768px)",
  "studio.viewportMobile": "手机视口 (390px)",
  "studio.reloadStage": "重新加载舞台",
  "studio.reloadAria": "重新加载预览",
  "studio.openNewTab": "在新标签页打开",
  "studio.downloadHtml": "下载 HTML",
  "studio.copyHtml": "复制独立 HTML",
  "studio.emptyTitle": "交互式实时工作室",
  "studio.emptyDescription": "对话中生成的 HTML、Three.js/WebGL 3D 场景、SVG 或 React 组件都会在这里实时渲染，并在切换主题和浏览器空间时保持运行状态。",
  "studio.console": "控制台 ({summary})",
  "studio.errorOne": "{count} 个错误",
  "studio.errorOther": "{count} 个错误",
  "studio.warnOne": "{count} 条警告",
  "studio.warnOther": "{count} 条警告",
  "studio.fixWithAi": "用 AI 修复",
  "studio.fixErrorPrompt": "实时工作室中的作品抛出了以下运行时错误：\n```\n{error}\n```\n请修复该错误并返回更新后的完整可运行代码。",

  "browser.tabLabel": "ego lite ({count})",
  "browser.spaceNumber": "空间 #{index}",
  "browser.confirmCloseSpaceTitle": "再次点击以关闭运行中的空间",
  "browser.closeSpaceTitle": "关闭空间",
  "browser.closeConfirm": "确认关闭?",
  "browser.newSpace": "新建空间",
  "browser.optionsTitle": "浏览器选项",
  "browser.optionsAria": "展开或收起浏览器选项",
  "browser.selectorPlaceholder": "可选：要点击的 CSS 选择器…",
  "browser.autoClearAria": "读取后自动清理快照",
  "browser.autoClear": "自动清理",
  "browser.viewLive": "实时画面",
  "browser.viewDom": "DOM 快照",
  "browser.status.idle": "空闲",
  "browser.status.busy": "运行中",
  "browser.status.awaiting_approval": "待审批",
  "browser.viewportAlt": "ego lite 实时视口",
  "browser.emptySnapshot": "在上方输入网址并点击「运行」，即可抓取实时页面快照。",
  "browser.executionLog": "执行日志",
  "browser.autoCleared": "已自动清理",
  "browser.protectedNotice": "受保护操作需人工审批",
  "browser.testHitl": "测试审批",
  "browser.preparingSpace": "正在准备浏览器空间…",

  "hitl.remoteApprovalTitle": "远程命令审批",
  "hitl.actionApprovalTitle": "需要操作审批",
  "hitl.morePending": "另有 {count} 项待审批",
  "hitl.explicitConfirmation": "需要明确确认后方可继续",
  "hitl.rejectHalt": "拒绝并中止",
  "hitl.approveCommand": "批准执行",
  "hitl.approveAction": "批准操作",
  "hitl.risk.payment": "支付 / 结账",
  "hitl.risk.send_communication": "对外发送",
  "hitl.risk.delete_data": "破坏性删除",
  "hitl.risk.captcha_or_2fa": "验证码 / 双重认证",
  "hitl.risk.external_submit": "外部提交",
  "hitl.risk.high_risk_ssh": "高危 SSH",

  // Settings Drawer
  "settings.title": "设置",
  "settings.subtitle": "外观主题、界面语言、实时 AI 网关凭据与全局规则",
  "settings.appearance": "外观主题",
  "settings.appearanceDesc": "暖石膏浅色或黑曜石深色",
  "settings.theme.system": "跟随系统",
  "settings.theme.light": "浅色",
  "settings.theme.dark": "深色",
  "settings.gatewayBalance": "网关余额",
  "settings.transportTauri": "Tauri 原生",
  "settings.transportWeb": "Web 实时代理",
  "settings.test": "测试连接",
  "settings.testSuccessBeforeLatency": "连接成功，延迟 ",
  "settings.testSuccessBetween": " · 已发现 ",
  "settings.testSuccessAfterOne": " 个实时模型。",
  "settings.testSuccessAfterOther": " 个实时模型。",
  "settings.gatewayUrl": "网关地址 (Gateway URL)",
  "settings.ollamaLocal": "本地 Ollama",
  "settings.apiKey": "API 密钥 (API Key)",
  "settings.apiKeyPlaceholder": "sk-…（本地 Ollama 可留空）",
  "settings.defaultModel": "默认模型",
  "settings.syncing": "同步中…",
  "settings.syncModels": "同步模型",
  "settings.customModelOption": "{model}（自定义）",
  "settings.customInstructions": "全局自定义指令",
  "settings.customInstructionsDesc": "自动应用于所有对话，优先级高于当前场景预设。",
  "settings.customInstructionsPlaceholder": "例如：回答保持简洁、类型严谨，并清晰说明方案权衡…",
  "settings.advanced": "高级选项",
  "settings.autoRetriesSummary": "自动重试：{count} 次",
  "settings.autoRetriesTitle": "自动重试次数",
  "settings.autoRetriesDesc": "遇到网关临时中断时最多自动重试 N 次",
  "settings.saveChanges": "保存更改",

  // Model Command Palette
  "models.searchPlaceholder": "按名称或精确 API 模型 ID 搜索（如 gpt-6.2-astra）…",
  "models.customIdTitle": "注册持久化的自定义 API 模型 ID",
  "models.customId": "自定义 ID",
  "models.syncTitle": "从网关刷新可用模型列表",
  "models.sync": "同步",
  "models.syncing": "同步中",
  "models.registerTitle": "注册自定义 API 模型 ID",
  "models.closeFormAria": "关闭自定义模型表单",
  "models.exactIdPlaceholder": "精确 API ID（如 gpt-6.2-astra）",
  "models.displayNamePlaceholder": "显示名称（可选）",
  "models.saveUseModel": "保存并使用模型",
  "models.filter.All": "全部",
  "models.filter.Pinned": "已置顶",
  "models.filter.Reasoning": "推理",
  "models.filter.Vision": "视觉",
  "models.filter.Fast": "快速",
  "models.filter.Tools": "工具",
  "models.filter.Custom": "自定义",
  "models.tag.Reasoning": "推理",
  "models.tag.Vision": "视觉",
  "models.tag.Fast": "快速",
  "models.tag.Tools": "工具",
  "models.tag.Code": "代码",
  "models.tag.Custom": "自定义",
  "models.tag.Gateway": "网关",
  "models.noMatch": "没有符合筛选条件的模型。",
  "models.unpin": "取消置顶",
  "models.pinFavorite": "置顶常用模型",
  "models.pinAria": "置顶模型",
  "models.ctxWindow": "{size} 上下文",
  "models.copyIdTitle": "复制精确 API 模型 ID",
  "models.copyIdAria": "复制模型 ID {id}",
  "models.removeCustomTitle": "移除自定义模型",
  "models.removeCustomAria": "移除自定义模型 {id}",
  "models.quickCustomPrefix": "保存并使用 API 模型 ID：",
  "models.quickCustomDesc": "持久化保存到你的模型目录，并直接路由至网关",
  "models.countOne": "{count} 个模型",
  "models.countOther": "{count} 个模型",
  "models.catalog": "内置目录",
  "models.keyboardHint": "↑↓ 移动 · ↵ 选择",

  // Token Budget Drawer
  "budget.title": "上下文与 Token 预算",
  "budget.subtitle": "查看发送给模型的上下文构成，并排除冗余对话轮次",
  "budget.activeContext": "当前上下文占用",
  "budget.layer.system": "系统协议",
  "budget.layer.rules": "全局自定义指令",
  "budget.layer.preset": "当前场景预设",
  "budget.layer.rag": "检索增强上下文",
  "budget.layer.summary": "滚动摘要",
  "budget.layer.history": "对话历史",
  "budget.savedByMuting": "排除轮次已节省",
  "budget.savedOutputs": "已转存输出",
  "budget.savedCountOne": "{count} 份已转存",
  "budget.savedCountOther": "{count} 份已转存",
  "budget.compactHint": "将较早对话压缩为滚动摘要以释放上下文空间",
  "budget.compactHistory": "压缩历史",
  "budget.rollingSummary": "滚动摘要",
  "budget.activeTurns": "当前轮次 ({count})",
  "budget.uncheckHint": "取消勾选即可排除出上下文",
  "budget.noMessages": "当前对话暂无消息。",
  "budget.roleUser": "用户",
  "budget.roleAssistant": "助手",
  "budget.muted": "已排除",
  "budget.included": "已包含",

  // SSH Drawer
  "ssh.title": "远程终端 (SSH)",
  "ssh.subtitle": "受安全护栏与审批机制保护的远程终端",
  "ssh.addHost": "添加主机",
  "ssh.editHost": "编辑 SSH 主机",
  "ssh.newHost": "新建 SSH 主机",
  "ssh.label": "名称标签",
  "ssh.port": "端口",
  "ssh.host": "主机地址",
  "ssh.username": "用户名",
  "ssh.identityFile": "密钥文件路径（可选）",
  "ssh.startReadOnly": "默认以只读模式启动",
  "ssh.startReadOnlyAria": "默认以只读模式启动",
  "ssh.saveHost": "保存主机",
  "ssh.status.connected": "已连接",
  "ssh.status.readonly": "只读",
  "ssh.status.disconnected": "未连接",
  "ssh.status.error": "异常",
  "ssh.confirmDeleteHost": "确认删除主机",
  "ssh.cancelDeleteHost": "取消删除主机",
  "ssh.deleteHost": "删除主机",
  "ssh.toggleReadOnlyAria": "切换 SSH 只读模式",
  "ssh.readOnly": "只读模式",
  "ssh.readWrite": "读写模式（高危命令将请求审批）",
  "ssh.runCommand": "执行命令",
  "ssh.approvalProtected": "受审批保护",
  "ssh.quick.uptime": "负载与磁盘",
  "ssh.quick.memory": "内存排行",
  "ssh.quick.logs": "近期日志",
  "ssh.exitCode": "退出码 {code}",
  "ssh.noOutput": "（无输出）",
  "ssh.savedOutput": "已转存完整输出",
  "ssh.viewFullOutput": "查看完整输出",
  "ssh.fullOutputChars": "完整输出（共 {chars} 字符）",
  "ssh.emptyTitle": "尚未配置 SSH 主机",
  "ssh.emptyDesc": "添加远程服务器以进行只读诊断或受审批保护的运维操作。",
  "ssh.addSshHost": "添加 SSH 主机",

  // Toasts
  "toast.dismissAria": "关闭通知",
  "toast.syncedModelsOne": "已同步 {count} 个模型",
  "toast.syncedModelsOther": "已同步 {count} 个模型",
  "toast.syncedModelsSwitchedOne": "已同步 {count} 个模型 · 已切换至 {model}",
  "toast.syncedModelsSwitchedOther": "已同步 {count} 个模型 · 已切换至 {model}",
  "toast.modelSelected": "当前模型：{model}",
  "toast.customModelSaved": "已保存自定义模型：{id}",
  "toast.customModelRemoved": "已移除自定义模型：{id}",
  "toast.requestFailed": "请求失败",
  "toast.retryingAttempt": "正在重试（第 {attempt} 次）：{error}",
  "toast.presetActive": "已启用预设：{preset}",
  "toast.presetCleared": "已清除预设",
  "toast.historyCompacted": "历史对话已压缩为滚动摘要",
  "toast.threadRenamed": "对话已重命名",
  "toast.exportedMarkdown": "已导出为 Markdown 文件",
  "toast.forkedTo": "已分叉至「{title}」",
  "toast.promptPolished": "已通过网关优化提示词",
  "toast.promptStructured": "提示词已结构化整理",
  "toast.settingsSaved": "设置已保存",
  "toast.sshHostSaved": "已保存主机「{label}」",
  "toast.sshStatus": "SSH {label}：{status}",
  "toast.sshDisconnected": "已断开 {label}",
  "toast.approvalApproved": "已批准 — 继续执行",
  "toast.approvalRejected": "已拒绝该操作",
  "toast.connectGatewayToRun": "请先配置网关地址与 API Key 再开始实时运行",
};

const zhTW: Dictionary = {
  // App / Common
  "app.title": "Prism AI 工作區",
  "common.close": "關閉",
  "common.cancel": "取消",
  "common.clear": "清除",
  "common.copy": "複製",
  "common.copied": "已複製",
  "common.edit": "編輯",
  "common.save": "儲存",
  "common.saving": "儲存中…",
  "common.loading": "載入中…",
  "common.hide": "隱藏",
  "common.reveal": "顯示",
  "common.code": "程式碼",
  "common.run": "執行",
  "common.connect": "連線",
  "common.disconnect": "中斷連線",
  "common.collapse": "摺疊",
  "common.user": "使用者",
  "common.you": "你",
  "common.assistant": "助理",
  "common.custom": "自訂",
  "common.live": "即時",
  "common.none": "無",
  "common.empty": "（空）",

  // Relative time
  "time.justNow": "剛剛",
  "time.minutesAgo": "{count} 分鐘前",
  "time.hoursAgo": "{count} 小時前",
  "time.daysAgo": "{count} 天前",

  // Language switcher
  "lang.label": "介面語言",
  "lang.description": "選擇工作區顯示語言",
  "lang.switchAria": "切換語言",
  "lang.currentTooltip": "語言：{language}",

  // TopNav
  "nav.hideSidebar": "隱藏側邊欄 (⌘B)",
  "nav.showSidebar": "顯示側邊欄 (⌘B)",
  "nav.toggleSidebarAria": "切換側邊欄",
  "nav.selectModel": "選擇模型",
  "nav.sshActiveTooltip": "SSH：{label}（{status}）",
  "nav.sshIdleTooltip": "遠端 SSH 終端機",
  "nav.toggleSshAria": "切換 SSH 面板",
  "nav.contextTooltip": "上下文：{used} / {total} ({pct}%)",
  "nav.contextEmptyTooltip": "上下文與 Token 預算",
  "nav.toggleBudgetAria": "切換上下文預算",
  "nav.closeWorkspace": "關閉分割工作區",
  "nav.openWorkspace": "開啟分割工作區",
  "nav.toggleWorkspaceAria": "切換右側工作區",
  "nav.gatewayNotConfigured": "尚未設定閘道 — 點擊新增 API 金鑰",
  "nav.lowBalance": "餘額偏低 (< $1.00) — 請至設定檢查",
  "nav.gatewayConnected": "已連線閘道 ({host})",
  "nav.connectApi": "設定 API",
  "nav.switchToLight": "切換至淺色主題",
  "nav.switchToDark": "切換至深色主題",
  "nav.toggleThemeAria": "切換淺色或深色主題",
  "nav.settingsTooltip": "設定 (⌘,)",
  "nav.toggleSettingsAria": "切換設定",

  // Sidebar
  "sidebar.brand": "Prism Studio",
  "sidebar.closeAria": "關閉側邊欄",
  "sidebar.newChat": "新增對話",
  "sidebar.searchPlaceholder": "搜尋對話…",
  "sidebar.clearSearchAria": "清除搜尋",
  "sidebar.threads": "對話清單",
  "sidebar.noMatchingThreads": "找不到符合條件的對話",
  "sidebar.noThreadsYet": "尚無對話紀錄",
  "sidebar.confirmDelete": "確認刪除",
  "sidebar.confirmDeleteAria": "確認刪除對話",
  "sidebar.cancelDelete": "取消刪除",
  "sidebar.renameThread": "重新命名對話",
  "sidebar.renameAria": "重新命名對話",
  "sidebar.exportMarkdown": "匯出 Markdown",
  "sidebar.exportAria": "匯出對話",
  "sidebar.deleteConversation": "刪除對話",
  "sidebar.skillsPresets": "技能與預設",

  // Built-in Scenario Presets
  "preset.interactive-studio.title": "3D 與 Web 工作室",
  "preset.interactive-studio.subtitle": "互動式 HTML、WebGL 與 React 應用",
  "preset.code-review.title": "程式碼審查",
  "preset.code-review.subtitle": "安全性、不變量檢查與最小化變更",
  "preset.academic-translation.title": "學術翻譯",
  "preset.academic-translation.subtitle": "精準中英雙語學術文體與專業術語",
  "preset.architecture-design.title": "架構設計",
  "preset.architecture-design.subtitle": "權衡取捨、系統邊界與架構圖",
  "preset.browser-research.title": "瀏覽器研究",
  "preset.browser-research.subtitle": "ego lite 多空間網頁擷取與查核",

  // Chat & Export
  "chat.newChatTitle": "新對話",
  "chat.presetSessionTitle": "{preset} 工作階段",
  "chat.exportMeta": "模型：{model} · 匯出時間 {timestamp}",
  "chat.skillBadge": "技能：{title}",
  "chat.gatewayBadge": "閘道 · {label}",
  "chat.connected": "已連線",
  "chat.connectGatewayCta": "連線閘道以啟動即時串流",
  "chat.heroTitle": "今天想一起打造什麼？",
  "chat.heroDescBeforeStudio": "即時串接任何 OpenAI 或 Anthropic 相容閘道，直接在",
  "chat.heroDescBetween": "中即時渲染 3D WebGL 與 React 應用，或輸入 ",
  "chat.heroDescAfterAt": " 掛載技能與瀏覽器空間。",
  "chat.configureGatewayTitle": "設定你的 AI 閘道",
  "chat.configureGatewaySubtitle": "填寫閘道網址與 API 金鑰（或本機 Ollama）即可即時執行",
  "chat.mutedFromContext": "已從上下文排除",
  "chat.previousBranchAria": "上一個分支",
  "chat.nextBranchAria": "下一個分支",
  "chat.retryingAuto": "正在自動重試…",
  "chat.connectingGateway": "正在連線至閘道…",
  "chat.noResponse": "未收到回應 — 點擊「重試」切換模型或再試一次。",
  "chat.copyMessage": "複製訊息",
  "chat.retryTooltip": "切換模型並原地重試",
  "chat.retry": "重試",
  "chat.switchModelRetry": "切換模型並重試",
  "chat.filterModelPlaceholder": "篩選或輸入完整 API 模型 ID…",
  "chat.sameModel": "（目前）",
  "chat.retryWithModel": "使用 {model} 重試",
  "chat.forkTooltip": "從此訊息建立分支新對話",
  "chat.fork": "分支",
  "chat.restoreContext": "還原至上下文",
  "chat.excludeContext": "從後續提示中排除",
  "chat.unmute": "取消排除",
  "chat.mute": "排除",
  "chat.jumpToLatest": "跳至最新訊息",
  "chat.tokenUsage": "{prompt} + {completion} tok",

  // Code Block / Artifact Card
  "artifact.lineOne": "{count} 行",
  "artifact.lineOther": "{count} 行",
  "artifact.interactive": "互動式作品",
  "artifact.openStudio": "在即時工作室開啟",
  "artifact.downloadFile": "下載檔案",
  "artifact.downloadAria": "下載作品程式碼",

  // Live Agent Trace & Reasoning Card
  "trace.compiling": "正在整理上下文",
  "trace.runningBrowser": "正在執行瀏覽器工具",
  "trace.retryingGateway": "正在自動重試閘道",
  "trace.pausedApproval": "已暫停，等待核准",
  "trace.streaming": "正在串流回覆",
  "trace.reasoning": "深度推理中",
  "reasoning.thinking": "思考中 · {seconds}",
  "reasoning.thoughtFor": "已深度思考 {seconds}",
  "reasoning.label": "推理過程",

  // Starter Cards
  "starter.shenron.badge": "3D WebGL",
  "starter.shenron.title": "互動式 3D 神龍場景",
  "starter.shenron.prompt": "建立一個單檔自包含的 HTML Three.js / WebGL 互動式 3D 七龍珠神龍場景，包含發光翡翠龍鱗、蜿蜒游動的身軀、7 顆環繞旋轉的龍珠、大氣閃電光影以及滑鼠軌道攝影機控制。",
  "starter.dashboard.badge": "即時介面",
  "starter.dashboard.title": "遙測指標儀表板",
  "starter.dashboard.prompt": "設計一個精緻的互動式 HTML/CSS/JS 工作區指標儀表板，具備即時動態圖表、淺色/深色主題支援與互動式篩選控制項。",
  "starter.react.badge": "React TSX",
  "starter.react.title": "離線 React 元件",
  "starter.react.prompt": "撰寫一個簡潔的 React TSX 任務看板元件，支援免拖曳狀態切換、即時數據統計與俐落的視覺樣式。",
  "starter.svg.badge": "系統架構",
  "starter.svg.title": "系統架構圖 (SVG)",
  "starter.svg.prompt": "產生一張清晰且支援深淺色主題的 SVG 多代理工作區系統架構圖，呈現 SSE 即時串流與隔離沙箱執行流程。",

  // Composer
  "composer.phase.idle": "就緒",
  "composer.phase.compiling_prompt": "準備上下文",
  "composer.phase.streaming": "回應中",
  "composer.phase.executing_tool": "執行工具中",
  "composer.phase.awaiting_approval": "需要你的核准",
  "composer.phase.self_healing": "自動重試中",
  "composer.phase.completed": "已完成",
  "composer.phase.cancelled": "已停止",
  "composer.phase.failed": "執行失敗",
  "composer.mentionHeader": "掛載技能、空間或工具",
  "composer.mentionKind.preset": "技能",
  "composer.mentionKind.space": "空間",
  "composer.mentionKind.tool": "工具",
  "composer.thinking": "深度思考",
  "composer.thinkingEnabled": "已啟用推理過程",
  "composer.thinkingEnable": "啟用推理過程",
  "composer.browserEnabled": "已啟用瀏覽器工具",
  "composer.browserEnable": "啟用瀏覽器工具",
  "composer.dropFiles": "拖放圖片或程式碼檔案以附加",
  "composer.removeAttachmentAria": "移除附件",
  "composer.placeholder": "請 Prism 建置、分析或即時渲染…（輸入 @ 掛載技能，可拖放檔案或貼上圖片）",
  "composer.attachTooltip": "附加圖片或程式碼檔案",
  "composer.attachAria": "附加檔案",
  "composer.mentionTooltip": "提及技能或空間 (@)",
  "composer.mentionAria": "插入 @ 提及",
  "composer.toggleThinkingTooltip": "切換推理過程顯示",
  "composer.toggleBrowserTooltip": "啟用 ego lite 瀏覽器工具",
  "composer.removePresetAria": "移除預設",
  "composer.stopVoice": "停止語音輸入",
  "composer.startVoice": "語音輸入",
  "composer.enhanceTooltip": "透過閘道潤飾提示詞",
  "composer.enhance": "潤飾",
  "composer.stopResponseAria": "停止回應",
  "composer.sendMessageAria": "傳送訊息",
  "composer.readFileError": "讀取檔案失敗",

  // Split Workspace, ego lite Browser, Live Studio, HITL
  "split.resizeAria": "調整分割工作區寬度",
  "split.resizeTitle": "拖曳調整寬度 · 雙擊重設",
  "split.restoreWidth": "還原分割寬度",
  "split.expandStudio": "展開即時工作室",
  "split.restoreWidthAria": "還原寬度",
  "split.maximizeAria": "最大化工作區",
  "split.closeAria": "關閉右側工作區",
  "studio.title": "即時工作室",
  "studio.selectVersionAria": "選擇作品版本",
  "studio.noArtifact": "尚未選擇作品",
  "studio.stage": "預覽舞台",
  "studio.viewportFull": "全幅畫布",
  "studio.viewportTablet": "平板檢視 (768px)",
  "studio.viewportMobile": "手機檢視 (390px)",
  "studio.reloadStage": "重新載入舞台",
  "studio.reloadAria": "重新載入預覽",
  "studio.openNewTab": "在新分頁開啟",
  "studio.downloadHtml": "下載 HTML",
  "studio.copyHtml": "複製獨立 HTML",
  "studio.emptyTitle": "互動式即時工作室",
  "studio.emptyDescription": "對話中產生的任何 HTML、Three.js/WebGL 3D 場景、SVG 或 React 元件都會直接在此即時渲染，且在切換主題與瀏覽器空間時保持運作狀態。",
  "studio.console": "主控台 ({summary})",
  "studio.errorOne": "{count} 個錯誤",
  "studio.errorOther": "{count} 個錯誤",
  "studio.warnOne": "{count} 則警告",
  "studio.warnOther": "{count} 則警告",
  "studio.fixWithAi": "用 AI 修復",
  "studio.fixErrorPrompt": "即時工作室中的作品發生以下執行時期錯誤：\n```\n{error}\n```\n請協助修復並回傳更新後的完整可執行程式碼。",

  "browser.tabLabel": "ego lite ({count})",
  "browser.spaceNumber": "空間 #{index}",
  "browser.confirmCloseSpaceTitle": "再次點擊以關閉運作中的空間",
  "browser.closeSpaceTitle": "關閉空間",
  "browser.closeConfirm": "確定關閉?",
  "browser.newSpace": "新增空間",
  "browser.optionsTitle": "瀏覽器選項",
  "browser.optionsAria": "切換瀏覽器選項",
  "browser.selectorPlaceholder": "選填：要點擊的 CSS 選擇器…",
  "browser.autoClearAria": "讀取後自動清理快照",
  "browser.autoClear": "自動清理",
  "browser.viewLive": "即時畫面",
  "browser.viewDom": "DOM 快照",
  "browser.status.idle": "閒置",
  "browser.status.busy": "執行中",
  "browser.status.awaiting_approval": "待核准",
  "browser.viewportAlt": "ego lite 即時檢視畫面",
  "browser.emptySnapshot": "在上方輸入網址並點擊「執行」，即可擷取即時頁面快照。",
  "browser.executionLog": "執行紀錄",
  "browser.autoCleared": "已自動清理",
  "browser.protectedNotice": "受保護操作須經人工核准",
  "browser.testHitl": "測試核准",
  "browser.preparingSpace": "正在準備瀏覽器空間…",

  "hitl.remoteApprovalTitle": "遠端指令核准",
  "hitl.actionApprovalTitle": "需要操作核准",
  "hitl.morePending": "尚有 {count} 項待核准",
  "hitl.explicitConfirmation": "須明確確認後方可繼續",
  "hitl.rejectHalt": "拒絕並中止",
  "hitl.approveCommand": "核准指令",
  "hitl.approveAction": "核准操作",
  "hitl.risk.payment": "付款 / 結帳",
  "hitl.risk.send_communication": "對外傳送",
  "hitl.risk.delete_data": "破壞性刪除",
  "hitl.risk.captcha_or_2fa": "驗證碼 / 雙重驗證",
  "hitl.risk.external_submit": "外部提交",
  "hitl.risk.high_risk_ssh": "高風險 SSH",

  // Settings Drawer
  "settings.title": "設定",
  "settings.subtitle": "外觀主題、介面語言、即時 AI 閘道憑證與工作區規則",
  "settings.appearance": "外觀主題",
  "settings.appearanceDesc": "暖雪花石淺色或黑曜石深色",
  "settings.theme.system": "跟隨系統",
  "settings.theme.light": "淺色",
  "settings.theme.dark": "深色",
  "settings.gatewayBalance": "閘道餘額",
  "settings.transportTauri": "Tauri 原生",
  "settings.transportWeb": "Web 即時代理",
  "settings.test": "測試連線",
  "settings.testSuccessBeforeLatency": "連線成功，延遲 ",
  "settings.testSuccessBetween": " · 已偵測到 ",
  "settings.testSuccessAfterOne": " 個即時模型。",
  "settings.testSuccessAfterOther": " 個即時模型。",
  "settings.gatewayUrl": "閘道網址 (Gateway URL)",
  "settings.ollamaLocal": "本機 Ollama",
  "settings.apiKey": "API 金鑰 (API Key)",
  "settings.apiKeyPlaceholder": "sk-…（本機 Ollama 可留空）",
  "settings.defaultModel": "預設模型",
  "settings.syncing": "同步中…",
  "settings.syncModels": "同步模型",
  "settings.customModelOption": "{model}（自訂）",
  "settings.customInstructions": "全域自訂指令",
  "settings.customInstructionsDesc": "自動套用於所有對話，優先順序高於目前情境預設。",
  "settings.customInstructionsPlaceholder": "例如：回覆保持精簡、型別嚴謹，並清楚說明設計權衡…",
  "settings.advanced": "進階選項",
  "settings.autoRetriesSummary": "自動重試：{count} 次",
  "settings.autoRetriesTitle": "自動重試次數",
  "settings.autoRetriesDesc": "遇到閘道暫時中斷時最多自動重試 N 次",
  "settings.saveChanges": "儲存變更",

  // Model Command Palette
  "models.searchPlaceholder": "依名稱或完整 API 模型 ID 搜尋（例如 gpt-6.2-astra）…",
  "models.customIdTitle": "註冊持久化的自訂 API 模型 ID",
  "models.customId": "自訂 ID",
  "models.syncTitle": "從閘道重新整理可用模型清單",
  "models.sync": "同步",
  "models.syncing": "同步中",
  "models.registerTitle": "註冊自訂 API 模型 ID",
  "models.closeFormAria": "關閉自訂模型表單",
  "models.exactIdPlaceholder": "完整 API ID（例如 gpt-6.2-astra）",
  "models.displayNamePlaceholder": "顯示名稱（選填）",
  "models.saveUseModel": "儲存並使用模型",
  "models.filter.All": "全部",
  "models.filter.Pinned": "已釘選",
  "models.filter.Reasoning": "推理",
  "models.filter.Vision": "視覺",
  "models.filter.Fast": "快速",
  "models.filter.Tools": "工具",
  "models.filter.Custom": "自訂",
  "models.tag.Reasoning": "推理",
  "models.tag.Vision": "視覺",
  "models.tag.Fast": "快速",
  "models.tag.Tools": "工具",
  "models.tag.Code": "程式碼",
  "models.tag.Custom": "自訂",
  "models.tag.Gateway": "閘道",
  "models.noMatch": "沒有符合此篩選條件的模型。",
  "models.unpin": "取消釘選",
  "models.pinFavorite": "釘選常用模型",
  "models.pinAria": "釘選模型",
  "models.ctxWindow": "{size} 上下文",
  "models.copyIdTitle": "複製完整 API 模型 ID",
  "models.copyIdAria": "複製模型 ID {id}",
  "models.removeCustomTitle": "移除自訂模型",
  "models.removeCustomAria": "移除自訂模型 {id}",
  "models.quickCustomPrefix": "儲存並使用 API 模型 ID：",
  "models.quickCustomDesc": "永久儲存至模型目錄，並直接路由至你的閘道",
  "models.countOne": "{count} 個模型",
  "models.countOther": "{count} 個模型",
  "models.catalog": "內建目錄",
  "models.keyboardHint": "↑↓ 移動 · ↵ 選取",

  // Token Budget Drawer
  "budget.title": "上下文與 Token 預算",
  "budget.subtitle": "檢視傳送給模型的上下文構成，並排除冗餘對話輪次",
  "budget.activeContext": "目前上下文用量",
  "budget.layer.system": "系統協定",
  "budget.layer.rules": "全域自訂指令",
  "budget.layer.preset": "目前情境預設",
  "budget.layer.rag": "檢索增強上下文",
  "budget.layer.summary": "滾動摘要",
  "budget.layer.history": "對話歷史",
  "budget.savedByMuting": "排除輪次已節省",
  "budget.savedOutputs": "已轉存輸出",
  "budget.savedCountOne": "{count} 筆已轉存",
  "budget.savedCountOther": "{count} 筆已轉存",
  "budget.compactHint": "將較早的對話壓縮為滾動摘要以釋放上下文空間",
  "budget.compactHistory": "壓縮歷史",
  "budget.rollingSummary": "滾動摘要",
  "budget.activeTurns": "目前輪次 ({count})",
  "budget.uncheckHint": "取消勾選即可排除於上下文之外",
  "budget.noMessages": "此對話尚無訊息。",
  "budget.roleUser": "使用者",
  "budget.roleAssistant": "助理",
  "budget.muted": "已排除",
  "budget.included": "已包含",

  // SSH Drawer
  "ssh.title": "遠端終端機 (SSH)",
  "ssh.subtitle": "具自動安全檢查與核准防護的遠端終端機",
  "ssh.addHost": "新增主機",
  "ssh.editHost": "編輯 SSH 主機",
  "ssh.newHost": "新增 SSH 主機",
  "ssh.label": "名稱標籤",
  "ssh.port": "連接埠",
  "ssh.host": "主機位址",
  "ssh.username": "使用者名稱",
  "ssh.identityFile": "金鑰檔案（選填）",
  "ssh.startReadOnly": "預設以唯讀模式啟動",
  "ssh.startReadOnlyAria": "預設以唯讀模式啟動",
  "ssh.saveHost": "儲存主機",
  "ssh.status.connected": "已連線",
  "ssh.status.readonly": "唯讀",
  "ssh.status.disconnected": "未連線",
  "ssh.status.error": "錯誤",
  "ssh.confirmDeleteHost": "確認刪除主機",
  "ssh.cancelDeleteHost": "取消刪除主機",
  "ssh.deleteHost": "刪除主機",
  "ssh.toggleReadOnlyAria": "切換 SSH 唯讀模式",
  "ssh.readOnly": "唯讀模式",
  "ssh.readWrite": "讀寫模式（高風險指令將要求核准）",
  "ssh.runCommand": "執行指令",
  "ssh.approvalProtected": "受核准保護",
  "ssh.quick.uptime": "負載與磁碟",
  "ssh.quick.memory": "記憶體排行",
  "ssh.quick.logs": "近期紀錄",
  "ssh.exitCode": "結束碼 {code}",
  "ssh.noOutput": "（無輸出）",
  "ssh.savedOutput": "已轉存完整輸出",
  "ssh.viewFullOutput": "檢視完整輸出",
  "ssh.fullOutputChars": "完整輸出（共 {chars} 字元）",
  "ssh.emptyTitle": "尚未設定 SSH 主機",
  "ssh.emptyDesc": "連線至伺服器以進行唯讀診斷或受核准保護的維運指令。",
  "ssh.addSshHost": "新增 SSH 主機",

  // Toasts
  "toast.dismissAria": "關閉通知",
  "toast.syncedModelsOne": "已同步 {count} 個模型",
  "toast.syncedModelsOther": "已同步 {count} 個模型",
  "toast.syncedModelsSwitchedOne": "已同步 {count} 個模型 · 已切換至 {model}",
  "toast.syncedModelsSwitchedOther": "已同步 {count} 個模型 · 已切換至 {model}",
  "toast.modelSelected": "目前模型：{model}",
  "toast.customModelSaved": "已儲存自訂模型：{id}",
  "toast.customModelRemoved": "已移除自訂模型：{id}",
  "toast.requestFailed": "請求失敗",
  "toast.retryingAttempt": "正在重試（第 {attempt} 次）：{error}",
  "toast.presetActive": "已啟用預設：{preset}",
  "toast.presetCleared": "已清除預設",
  "toast.historyCompacted": "歷史對話已壓縮為滾動摘要",
  "toast.threadRenamed": "對話已重新命名",
  "toast.exportedMarkdown": "已匯出為 Markdown 檔案",
  "toast.forkedTo": "已分支至「{title}」",
  "toast.promptPolished": "已透過閘道潤飾提示詞",
  "toast.promptStructured": "提示詞已結構化整理",
  "toast.settingsSaved": "設定已儲存",
  "toast.sshHostSaved": "已儲存主機「{label}」",
  "toast.sshStatus": "SSH {label}：{status}",
  "toast.sshDisconnected": "已中斷 {label} 連線",
  "toast.approvalApproved": "已核准 — 繼續執行",
  "toast.approvalRejected": "已拒絕此操作",
  "toast.connectGatewayToRun": "請先設定閘道網址與 API 金鑰再開始即時執行",
};

const TRANSLATIONS: Record<Locale, Dictionary> = {
  en,
  "zh-CN": zhCN,
  "zh-TW": zhTW,
};

export const TRANSLATION_KEY_COUNT = Object.keys(en).length;

function isLocale(value: unknown): value is Locale {
  return value === "en" || value === "zh-CN" || value === "zh-TW";
}

export function normalizeBrowserLocale(lang: string | undefined | null): Locale {
  if (!lang) return "en";
  const normalized = lang.trim().toLowerCase().replace(/_/g, "-");
  if (!normalized) return "en";
  if (
    normalized === "zh-tw" ||
    normalized === "zh-hk" ||
    normalized === "zh-mo" ||
    normalized === "zh-hant" ||
    normalized.startsWith("zh-hant-") ||
    normalized.includes("-tw") ||
    normalized.includes("-hk") ||
    normalized.includes("-mo")
  ) {
    return normalized.startsWith("zh") ? "zh-TW" : "en";
  }
  if (normalized === "zh" || normalized.startsWith("zh-")) {
    return "zh-CN";
  }
  return "en";
}

export function detectInitialLocale(): Locale {
  if (typeof window !== "undefined") {
    try {
      const stored = window.localStorage.getItem(LOCALE_STORAGE_KEY);
      if (isLocale(stored)) return stored;
    } catch {
      // ignore storage errors
    }
    if (typeof navigator !== "undefined") {
      const primary = navigator.language || navigator.languages?.[0];
      return normalizeBrowserLocale(primary);
    }
  }
  return "en";
}

export type TranslateFn = (
  key: TranslationKey,
  params?: TranslationParams,
) => string;

export function createTranslator(locale: Locale): TranslateFn {
  const dict = TRANSLATIONS[locale] ?? TRANSLATIONS.en;
  return (key, params) => {
    const template = dict[key] ?? TRANSLATIONS.en[key] ?? key;
    if (!params) return template;
    return template.replace(/\{(\w+)\}/g, (match, token: string) => {
      const value = params[token];
      return value === undefined || value === null ? match : String(value);
    });
  };
}

export interface I18nContextValue {
  locale: Locale;
  setLocale: (next: Locale) => void;
  t: TranslateFn;
}

const fallbackTranslate = createTranslator("en");

const I18nContext = createContext<I18nContextValue>({
  locale: "en",
  setLocale: () => {},
  t: fallbackTranslate,
});

export function I18nProvider({ children }: { children: ReactNode }) {
  const [locale, setLocaleState] = useState<Locale>(() => detectInitialLocale());

  const setLocale = useCallback((next: Locale) => {
    if (!isLocale(next)) return;
    setLocaleState(next);
    try {
      window.localStorage.setItem(LOCALE_STORAGE_KEY, next);
    } catch {
      // ignore storage errors
    }
  }, []);

  useEffect(() => {
    if (typeof document !== "undefined") {
      document.documentElement.lang = locale;
      document.title = TRANSLATIONS[locale]["app.title"];
    }
  }, [locale]);

  const t = useMemo(() => createTranslator(locale), [locale]);

  const value = useMemo<I18nContextValue>(
    () => ({ locale, setLocale, t }),
    [locale, setLocale, t],
  );

  return createElement(I18nContext.Provider, { value }, children);
}

export function useI18n(): I18nContextValue {
  return useContext(I18nContext);
}

// --- Domain Localization Helpers ---

export function formatRelativeTimeLocalized(
  iso: string,
  t: TranslateFn,
): string {
  const ts = new Date(iso).getTime();
  if (!Number.isFinite(ts)) return t("time.justNow");
  const diffMs = Math.max(0, Date.now() - ts);
  const mins = Math.floor(diffMs / 60_000);
  if (mins < 1) return t("time.justNow");
  if (mins < 60) return t("time.minutesAgo", { count: mins });
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return t("time.hoursAgo", { count: hrs });
  const days = Math.floor(hrs / 24);
  return t("time.daysAgo", { count: days });
}

const PRESET_KEY_MAP: Record<
  string,
  { title: TranslationKey; subtitle: TranslationKey }
> = {
  "interactive-studio": {
    title: "preset.interactive-studio.title",
    subtitle: "preset.interactive-studio.subtitle",
  },
  "code-review": {
    title: "preset.code-review.title",
    subtitle: "preset.code-review.subtitle",
  },
  "academic-translation": {
    title: "preset.academic-translation.title",
    subtitle: "preset.academic-translation.subtitle",
  },
  "architecture-design": {
    title: "preset.architecture-design.title",
    subtitle: "preset.architecture-design.subtitle",
  },
  "browser-research": {
    title: "preset.browser-research.title",
    subtitle: "preset.browser-research.subtitle",
  },
};

export function translatePreset(
  preset: ScenarioPreset,
  t: TranslateFn,
): { title: string; subtitle: string } {
  const mapped = PRESET_KEY_MAP[preset.id];
  if (!mapped) {
    return { title: preset.title, subtitle: preset.subtitle };
  }
  return {
    title: t(mapped.title),
    subtitle: t(mapped.subtitle),
  };
}

const MODEL_TAG_KEY_MAP: Record<string, TranslationKey> = {
  Reasoning: "models.tag.Reasoning",
  Vision: "models.tag.Vision",
  Fast: "models.tag.Fast",
  Tools: "models.tag.Tools",
  Code: "models.tag.Code",
  Custom: "models.tag.Custom",
  Gateway: "models.tag.Gateway",
};

export function translateModelTag(tag: string, t: TranslateFn): string {
  const key = MODEL_TAG_KEY_MAP[tag];
  return key ? t(key) : tag;
}

export function translateSshStatus(
  status: SshProfile["status"],
  t: TranslateFn,
): string {
  switch (status) {
    case "connected":
      return t("ssh.status.connected");
    case "readonly":
      return t("ssh.status.readonly");
    case "error":
      return t("ssh.status.error");
    case "disconnected":
    default:
      return t("ssh.status.disconnected");
  }
}

export function translateBrowserStatus(
  status: BrowserSpaceState["status"],
  t: TranslateFn,
): string {
  switch (status) {
    case "busy":
      return t("browser.status.busy");
    case "awaiting_approval":
      return t("browser.status.awaiting_approval");
    case "idle":
    default:
      return t("browser.status.idle");
  }
}
