import type { Catalog } from "./types";

export const schedulesCatalog = {
  "schedules.drawerTitle": {
    en: "Scheduled Tasks",
    zhCN: "定时任务",
    zhTW: "排程任務",
  },
  "schedules.title": {
    en: "Scheduled Tasks",
    zhCN: "定时任务循环",
    zhTW: "排程任務循環",
  },
  "schedules.subtitle": {
    en: "Run recurring or one-shot agent loops automatically with persistent history",
    zhCN: "持久化周期或单次后台任务，到期自动唤醒执行并记录轨迹",
    zhTW: "持久化週期或單次背景任務，到期自動喚醒執行並記錄軌跡",
  },
  "schedules.reuseRequest": {
    en: "Reuse a request from this conversation",
    zhCN: "从当前对话创建任务",
    zhTW: "從目前對話建立任務",
  },
  "schedules.chooseRequest": {
    en: "Choose a request to edit…",
    zhCN: "选择一条请求并编辑…",
    zhTW: "選擇一則請求並編輯…",
  },
  "schedules.enableAutomatic": {
    en: "Run automatically on this schedule",
    zhCN: "按此计划自动运行",
    zhTW: "依此排程自動執行",
  },
  "schedules.newJob": {
    en: "New Schedule",
    zhCN: "新建定时任务",
    zhTW: "新增排程任務",
  },
  "schedules.refresh": {
    en: "Refresh",
    zhCN: "刷新",
    zhTW: "重新整理",
  },
  "schedules.empty": {
    en: "No scheduled jobs configured yet.",
    zhCN: "暂未配置定时任务。",
    zhTW: "尚未設定排程任務。",
  },
  "schedules.enabled": {
    en: "Active",
    zhCN: "运行中",
    zhTW: "執行中",
  },
  "schedules.paused": {
    en: "Paused",
    zhCN: "已暂停",
    zhTW: "已暫停",
  },
  "schedules.runNow": {
    en: "Run now",
    zhCN: "立即运行",
    zhTW: "立即執行",
  },
  "schedules.running": {
    en: "Running…",
    zhCN: "执行中…",
    zhTW: "執行中…",
  },
  "schedules.edit": {
    en: "Edit",
    zhCN: "编辑",
    zhTW: "編輯",
  },
  "schedules.delete": {
    en: "Delete",
    zhCN: "删除",
    zhTW: "刪除",
  },
  "schedules.nextRun": {
    en: "Next: {time}",
    zhCN: "下次：{time}",
    zhTW: "下次：{time}",
  },
  "schedules.lastRun": {
    en: "Last: {time}",
    zhCN: "上次：{time}",
    zhTW: "上次：{time}",
  },
  "schedules.runCount": {
    en: "{count} runs",
    zhCN: "已执行 {count} 次",
    zhTW: "已執行 {count} 次",
  },
  "schedules.historyToggle": {
    en: "History ({count})",
    zhCN: "执行历史（{count}）",
    zhTW: "執行歷史（{count}）",
  },
  "schedules.historyEmpty": {
    en: "No executions recorded yet.",
    zhCN: "暂无执行记录。",
    zhTW: "尚無執行記錄。",
  },
  "schedules.inspectTrace": {
    en: "Trace",
    zhCN: "查看轨迹",
    zhTW: "檢視軌跡",
  },
  "schedules.trigger.interval": {
    en: "Interval",
    zhCN: "固定间隔",
    zhTW: "固定間隔",
  },
  "schedules.trigger.cron": {
    en: "Cron (5-field)",
    zhCN: "5 段 Cron",
    zhTW: "5 段 Cron",
  },
  "schedules.trigger.once": {
    en: "One-shot",
    zhCN: "单次定时",
    zhTW: "單次定時",
  },
  "schedules.unit.seconds": {
    en: "Seconds",
    zhCN: "秒",
    zhTW: "秒",
  },
  "schedules.unit.minutes": {
    en: "Minutes",
    zhCN: "分钟",
    zhTW: "分鐘",
  },
  "schedules.unit.hours": {
    en: "Hours",
    zhCN: "小时",
    zhTW: "小時",
  },
  "schedules.fieldName": {
    en: "Job Name",
    zhCN: "任务名称",
    zhTW: "任務名稱",
  },
  "schedules.fieldPrompt": {
    en: "Prompt",
    zhCN: "执行指令",
    zhTW: "執行指令",
  },
  "schedules.fieldSkill": {
    en: "Bind Skill (optional)",
    zhCN: "绑定技能（可选）",
    zhTW: "綁定技能（可選）",
  },
  "schedules.fieldSkillNone": {
    en: "None",
    zhCN: "不绑定",
    zhTW: "不綁定",
  },
  "schedules.fieldRole": {
    en: "Specialist Role (optional)",
    zhCN: "专项角色（可选）",
    zhTW: "專項角色（可選）",
  },
  "schedules.fieldRoleNone": {
    en: "Default",
    zhCN: "默认主助手",
    zhTW: "預設主助手",
  },
  "schedules.fieldTrigger": {
    en: "Trigger",
    zhCN: "触发方式",
    zhTW: "觸發方式",
  },
  "schedules.fieldIntervalValue": {
    en: "Every",
    zhCN: "每隔",
    zhTW: "每隔",
  },
  "schedules.fieldCronExpr": {
    en: "Cron Expression (min hour dom mon dow)",
    zhCN: "5 段 Cron 表达式（分 时 日 月 周）",
    zhTW: "5 段 Cron 表達式（分 時 日 月 週）",
  },
  "schedules.fieldOnceAt": {
    en: "Run At (ISO / local time)",
    zhCN: "触发时间（ISO / 本地时间）",
    zhTW: "觸發時間（ISO / 本地時間）",
  },
  "schedules.fieldTags": {
    en: "Tags",
    zhCN: "标签",
    zhTW: "標籤",
  },
  "schedules.fieldTagPlaceholder": {
    en: "Add tag and press Enter…",
    zhCN: "输入标签后按回车添加…",
    zhTW: "輸入標籤後按 Enter 新增…",
  },
  "schedules.cronPresetsLabel": {
    en: "Presets:",
    zhCN: "常用预设：",
    zhTW: "常用預設：",
  },
  "schedules.saveJob": {
    en: "Save Schedule",
    zhCN: "保存定时任务",
    zhTW: "儲存排程任務",
  },
  "schedules.cancel": {
    en: "Cancel",
    zhCN: "取消",
    zhTW: "取消",
  },
  "schedules.savedNotice": {
    en: "Schedule saved.",
    zhCN: "定时任务已保存。",
    zhTW: "排程任務已儲存。",
  },
  "schedules.triggeredNotice": {
    en: "Manual run finished ({status}).",
    zhCN: "手动执行完成（{status}）。",
    zhTW: "手動執行完成（{status}）。",
  },
  "schedules.role.researcher": {
    en: "Researcher",
    zhCN: "调研",
    zhTW: "調研",
  },
  "schedules.role.builder": {
    en: "Builder",
    zhCN: "构建",
    zhTW: "構建",
  },
  "schedules.role.operator": {
    en: "Operator",
    zhCN: "操作",
    zhTW: "操作",
  },
  "schedules.role.verifier": {
    en: "Verifier",
    zhCN: "验收",
    zhTW: "驗收",
  },
  "schedules.role.general": {
    en: "General",
    zhCN: "通用",
    zhTW: "通用",
  },
  "schedules.role.research_scientist": {
    en: "Research Scientist",
    zhCN: "科研专家",
    zhTW: "科研專家",
  },
  "schedules.role.software_engineer": {
    en: "Software Engineer",
    zhCN: "研发工程师",
    zhTW: "研發工程師",
  },
  "schedules.role.operations_specialist": {
    en: "Operations Specialist",
    zhCN: "运营专家",
    zhTW: "營運專家",
  },
  "schedules.importFile": {
    en: "Import task file",
    zhCN: "导入任务文件",
    zhTW: "匯入任務檔案",
  },
  "schedules.importPreview": {
    en: "Imported from a task file. Check it and save: it is saved paused, and it runs in a new conversation of its own.",
    zhCN: "已从任务文件导入。检查后保存：保存后处于暂停状态，并在一个新的独立对话中运行。",
    zhTW: "已從任務檔案匯入。檢查後儲存：儲存後處於暫停狀態，並在一個新的獨立對話中執行。",
  },
  "schedules.invalidFile": {
    en: "This is not a task file that can be imported: {reason}",
    zhCN: "这个文件不是可导入的任务文件：{reason}",
    zhTW: "這個檔案不是可匯入的任務檔案：{reason}",
  },
  "schedules.fileReason.notJson": {
    en: "the file is not valid JSON",
    zhCN: "文件不是有效的 JSON",
    zhTW: "檔案不是有效的 JSON",
  },
  "schedules.fileReason.notTaskFile": {
    en: "it was not exported from Scheduled Tasks",
    zhCN: "它不是从定时任务导出的文件",
    zhTW: "它不是從排程任務匯出的檔案",
  },
  "schedules.fileReason.unsupportedVersion": {
    en: "it was exported by a version of noexp that this one cannot read",
    zhCN: "它由当前版本无法读取的 noexp 版本导出",
    zhTW: "它由目前版本無法讀取的 noexp 版本匯出",
  },
  "schedules.fileReason.noJob": {
    en: "it does not contain a task",
    zhCN: "文件中没有任务",
    zhTW: "檔案中沒有任務",
  },
  "schedules.fileReason.badTags": {
    en: "its tags must be a list of text",
    zhCN: "标签必须是一组文本",
    zhTW: "標籤必須是一組文字",
  },
  "schedules.fileReason.badTimeout": {
    en: "its time limit must be a whole number of seconds, at least 1",
    zhCN: "时间上限必须是不小于 1 的整数秒",
    zhTW: "時間上限必須是不小於 1 的整數秒",
  },
  "schedules.fileReason.badTrigger": {
    en: "its schedule is not an interval, a Cron expression or a single run",
    zhCN: "运行时间既不是间隔，也不是 Cron 表达式或单次运行",
    zhTW: "執行時間既不是間隔，也不是 Cron 運算式或單次執行",
  },
  "schedules.fileReason.badField": {
    en: "its {field} entry must be text",
    zhCN: "其中的 {field} 必须是文本",
    zhTW: "其中的 {field} 必須是文字",
  },
  "schedules.fileReason.invalidJob": {
    en: "the task in it has no name or prompt, or its schedule is not valid",
    zhCN: "其中的任务缺少名称或提示词，或运行时间无效",
    zhTW: "其中的任務缺少名稱或提示詞，或執行時間無效",
  },
  "schedules.exportFile": {
    en: "Export {name} as a task file",
    zhCN: "将「{name}」导出为任务文件",
    zhTW: "將「{name}」匯出為任務檔案",
  },
  "schedules.onceInput": {
    en: "Extra input for this run only",
    zhCN: "仅用于本次运行的补充内容",
    zhTW: "僅用於本次執行的補充內容",
  },
  "schedules.onceHint": {
    en: "Added after the prompt when you click Run now. The saved prompt does not change.",
    zhCN: "点击“立即运行”时附加在提示词之后，不会修改已保存的提示词。",
    zhTW: "點擊「立即執行」時附加在提示詞之後，不會修改已儲存的提示詞。",
  },
  "schedules.fieldModel": {
    en: "Model",
    zhCN: "模型",
    zhTW: "模型",
  },
  "schedules.fieldModelConversation": {
    en: "The conversation's model",
    zhCN: "对话当前的模型",
    zhTW: "對話目前的模型",
  },
  "schedules.missingReference": {
    en: "{id} (not available here)",
    zhCN: "{id}（此处不可用）",
    zhTW: "{id}（此處不可用）",
  },
  "schedules.missingReferenceSave": {
    en: "{id} is not available here. Choose another one, or none, before saving.",
    zhCN: "{id} 在此处不可用。保存前请改选其他项或不选。",
    zhTW: "{id} 在此處不可用。儲存前請改選其他項或不選。",
  },
  "schedules.versions": {
    en: "Configuration versions",
    zhCN: "配置版本",
    zhTW: "設定版本",
  },
  "schedules.versionsOf": {
    en: "Configuration versions of {name}",
    zhCN: "「{name}」的配置版本",
    zhTW: "「{name}」的設定版本",
  },
  "schedules.versionsTitle": {
    en: "Configuration versions · {name}",
    zhCN: "配置版本 · {name}",
    zhTW: "設定版本 · {name}",
  },
  "schedules.versionsHint": {
    en: "The latest {limit} configurations are kept. Restoring one saves it as a new version and keeps the on/off switch, the linked chat and the run history.",
    zhCN: "保留最近 {limit} 个配置。恢复某个版本会把它保存为新版本，启停开关、关联对话和运行记录保持不变。",
    zhTW: "保留最近 {limit} 個設定。還原某個版本會將它儲存為新版本，啟停開關、關聯對話與執行紀錄維持不變。",
  },
  "schedules.versionOption": {
    en: "Version {version} · {date}",
    zhCN: "版本 {version} · {date}",
    zhTW: "版本 {version} · {date}",
  },
  "schedules.versionCurrent": {
    en: "Current",
    zhCN: "当前",
    zhTW: "目前",
  },
  "schedules.versionsLoading": {
    en: "Loading configuration versions…",
    zhCN: "正在读取配置版本…",
    zhTW: "正在讀取設定版本…",
  },
  "schedules.versionsFailed": {
    en: "Configuration versions could not be loaded: {reason}",
    zhCN: "无法读取配置版本：{reason}",
    zhTW: "無法讀取設定版本：{reason}",
  },
  "schedules.versionTimeout": {
    en: "time limit {secs} s",
    zhCN: "时限 {secs} 秒",
    zhTW: "時限 {secs} 秒",
  },
  "schedules.restoreVersion": {
    en: "Restore as the current version",
    zhCN: "恢复为当前版本",
    zhTW: "還原為目前版本",
  },
  "schedules.versionRestored": {
    en: "Version {version} is now the current configuration of {name}.",
    zhCN: "版本 {version} 已成为「{name}」的当前配置。",
    zhTW: "版本 {version} 已成為「{name}」的目前設定。",
  },
  "schedules.versionStale": {
    en: "This task changed after its versions were loaded, so nothing was restored. The list has been reloaded; choose again.",
    zhCN: "加载版本后这个任务又被修改过，因此没有恢复任何内容。列表已重新读取，请重新选择。",
    zhTW: "載入版本後這個任務又被修改過，因此沒有還原任何內容。清單已重新讀取，請重新選擇。",
  },
  "schedules.missingReferenceRestore": {
    en: "{id} is not available here, so this version cannot be restored.",
    zhCN: "{id} 在此处不可用，因此无法恢复这个版本。",
    zhTW: "{id} 在此處不可用，因此無法還原這個版本。",
  },
} satisfies Catalog;
