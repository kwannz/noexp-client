import { useCallback } from "react";
import type { ScenarioPreset } from "@/core/bindings";
import { useI18n, type Locale } from "@/core/i18n";

export const SPECIALIST_ROLE_IDS = [
  "researcher",
  "builder",
  "operator",
  "verifier",
  "general",
  "research_scientist",
  "software_engineer",
  "operations_specialist",
] as const;

export function normalizeEntityTag(raw: string): string | null {
  const cleaned = raw
    .trim()
    .toLowerCase()
    .replace(/\s+/g, "-")
    .replace(/[^a-z0-9_\u4e00-\u9fff-]/g, "");
  return cleaned.length > 0 ? cleaned.slice(0, 32) : null;
}

/**
 * Safely injects a skill's checklist/summary into the composer draft without ever
 * overwriting existing user text.
 */
export function mergeSkillIntoDraft(
  currentDraft: string,
  skill: Pick<ScenarioPreset, "title" | "subtitle" | "checklist">,
): { nextDraft: string; mode: "populated" | "appended" } {
  const lines: string[] = [`[${skill.title}]`];
  if (skill.checklist.length > 0) {
    skill.checklist.forEach((item, idx) => {
      const trimmed = item.trim();
      if (trimmed) lines.push(`${idx + 1}. ${trimmed}`);
    });
  } else if (skill.subtitle.trim()) {
    lines.push(skill.subtitle.trim());
  }
  const block = lines.join("\n");
  if (!currentDraft.trim()) {
    return { nextDraft: `${block}\n\n`, mode: "populated" };
  }
  return {
    nextDraft: `${currentDraft.trimEnd()}\n\n${block}`,
    mode: "appended",
  };
}

export const GOAL_P2_I18N = {
  en: {
    // Skills Library (skills.*)
    "skills.title": "Skills Library",
    "skills.subtitle":
      "Browse, customize, import, and apply reusable skills across conversations",
    "skills.category.all": "All",
    "skills.category.research": "Research",
    "skills.category.development": "Engineering",
    "skills.category.operations": "Operations",
    "skills.category.analysis": "Analysis",
    "skills.category.general": "General",
    "skills.category.custom": "Custom",
    "skills.searchPlaceholder": "Search skills by name, tag, or role…",
    "skills.newSkill": "New Skill",
    "skills.importExport": "Import / Export",
    "skills.exportJson": "Export JSON",
    "skills.exportMarkdown": "Export Markdown",
    "skills.importLabel": "Paste JSON or Markdown to import",
    "skills.importPlaceholder": "Paste exported JSON array or Markdown skill notes…",
    "skills.importAction": "Import Skills",
    "skills.importSuccess": "Imported {count} skill(s).",
    "skills.empty": "No skills match the current filter.",
    "skills.usageCount": "{count} uses",
    "skills.recommendedRole": "Role: {role}",
    "skills.checklistTitle": "Checklist ({count})",
    "skills.applyButton": "Apply",
    "skills.duplicateButton": "Duplicate",
    "skills.editButton": "Edit",
    "skills.deleteButton": "Delete",
    "skills.editorNewTitle": "Create Custom Skill",
    "skills.editorEditTitle": "Edit Skill",
    "skills.fieldTitle": "Title",
    "skills.fieldSubtitle": "Summary",
    "skills.fieldCategory": "Category",
    "skills.fieldVersion": "Version",
    "skills.fieldRole": "Recommended Role",
    "skills.fieldTags": "Tags",
    "skills.fieldTagPlaceholder": "Add tag and press Enter…",
    "skills.fieldChecklist": "Checklist (one item per line)",
    "skills.fieldPrompt": "System Instructions",
    "skills.saveButton": "Save Skill",
    "skills.cancelButton": "Cancel",
    "skills.savedNotice": "Skill saved.",
    "skills.deletedNotice": "Skill deleted.",
    "skills.refresh": "Refresh",

    // Schedules Loop (schedules.*)
    "schedules.title": "Scheduled Tasks",
    "schedules.subtitle":
      "Run recurring or one-shot agent loops automatically with persistent history",
    "schedules.newJob": "New Schedule",
    "schedules.refresh": "Refresh",
    "schedules.empty": "No scheduled jobs configured yet.",
    "schedules.enabled": "Active",
    "schedules.paused": "Paused",
    "schedules.runNow": "Run now",
    "schedules.running": "Running…",
    "schedules.edit": "Edit",
    "schedules.delete": "Delete",
    "schedules.nextRun": "Next: {time}",
    "schedules.lastRun": "Last: {time}",
    "schedules.runCount": "{count} runs",
    "schedules.historyToggle": "History ({count})",
    "schedules.historyEmpty": "No executions recorded yet.",
    "schedules.inspectTrace": "Trace",
    "schedules.trigger.interval": "Interval",
    "schedules.trigger.cron": "Cron (5-field)",
    "schedules.trigger.once": "One-shot",
    "schedules.unit.seconds": "Seconds",
    "schedules.unit.minutes": "Minutes",
    "schedules.unit.hours": "Hours",
    "schedules.fieldName": "Job Name",
    "schedules.fieldPrompt": "Prompt",
    "schedules.fieldSkill": "Bind Skill (optional)",
    "schedules.fieldSkillNone": "None",
    "schedules.fieldRole": "Specialist Role (optional)",
    "schedules.fieldRoleNone": "Default",
    "schedules.fieldTrigger": "Trigger",
    "schedules.fieldIntervalValue": "Every",
    "schedules.fieldCronExpr": "Cron Expression (min hour dom mon dow)",
    "schedules.fieldOnceAt": "Run At (ISO / local time)",
    "schedules.fieldTags": "Tags",
    "schedules.fieldTagPlaceholder": "Add tag and press Enter…",
    "schedules.cronPresetsLabel": "Presets:",
    "schedules.saveJob": "Save Schedule",
    "schedules.cancel": "Cancel",
    "schedules.savedNotice": "Schedule saved.",
    "schedules.triggeredNotice": "Manual run finished ({status}).",
    "schedules.role.researcher": "Researcher",
    "schedules.role.builder": "Builder",
    "schedules.role.operator": "Operator",
    "schedules.role.verifier": "Verifier",
    "schedules.role.general": "General",
    "schedules.role.research_scientist": "Research Scientist",
    "schedules.role.software_engineer": "Software Engineer",
    "schedules.role.operations_specialist": "Operations Specialist",

    // Sidebar Multi-Tags (sidebarTags.*)
    "sidebarTags.allTags": "All",
    "sidebarTags.manageAria": "Edit conversation tags",
    "sidebarTags.addPlaceholder": "Tag + Enter…",
    "sidebarTags.noTaggedThreads": "No conversations with tag #{tag}.",

    // Composer Skill Quick Picker (composerSkill.*)
    "composerSkill.button": "Skills",
    "composerSkill.title": "Quick Skill Picker",
    "composerSkill.searchPlaceholder": "Filter skills…",
    "composerSkill.empty": "No matching skills.",
    "composerSkill.applyAndInject": "Apply + Checklist",
    "composerSkill.mountOnly": "Mount only",
    "composerSkill.appendedNotice":
      "Applied {title} and appended checklist below your draft.",
    "composerSkill.populatedNotice": "Applied {title} template to composer.",
  },
  "zh-CN": {
    "skills.title": "技能库",
    "skills.subtitle": "按领域浏览、定制、导入导出并一键应用可复用技能",
    "skills.category.all": "全部",
    "skills.category.research": "科研",
    "skills.category.development": "开发",
    "skills.category.operations": "运营",
    "skills.category.analysis": "分析",
    "skills.category.general": "通用",
    "skills.category.custom": "自定义",
    "skills.searchPlaceholder": "按名称、标签或推荐角色搜索技能…",
    "skills.newSkill": "新建技能",
    "skills.importExport": "导入 / 导出",
    "skills.exportJson": "导出 JSON",
    "skills.exportMarkdown": "导出 Markdown",
    "skills.importLabel": "粘贴 JSON 或 Markdown 导入技能",
    "skills.importPlaceholder": "粘贴导出的 JSON 数组或 Markdown 技能定义…",
    "skills.importAction": "导入技能",
    "skills.importSuccess": "已导入 {count} 个技能。",
    "skills.empty": "没有符合当前筛选条件的技能。",
    "skills.usageCount": "已用 {count} 次",
    "skills.recommendedRole": "推荐角色：{role}",
    "skills.checklistTitle": "检查清单（{count}）",
    "skills.applyButton": "应用到对话",
    "skills.duplicateButton": "复制定制",
    "skills.editButton": "编辑",
    "skills.deleteButton": "删除",
    "skills.editorNewTitle": "新建自定义技能",
    "skills.editorEditTitle": "编辑技能",
    "skills.fieldTitle": "技能名称",
    "skills.fieldSubtitle": "一句话简介",
    "skills.fieldCategory": "所属分类",
    "skills.fieldVersion": "版本号",
    "skills.fieldRole": "推荐角色",
    "skills.fieldTags": "标签",
    "skills.fieldTagPlaceholder": "输入标签后按回车添加…",
    "skills.fieldChecklist": "默认检查清单（每行一条）",
    "skills.fieldPrompt": "系统指令模板",
    "skills.saveButton": "保存技能",
    "skills.cancelButton": "取消",
    "skills.savedNotice": "技能已保存。",
    "skills.deletedNotice": "技能已删除。",
    "skills.refresh": "刷新",

    "schedules.title": "定时任务循环",
    "schedules.subtitle": "持久化周期或单次后台任务，到期自动唤醒执行并记录轨迹",
    "schedules.newJob": "新建定时任务",
    "schedules.refresh": "刷新",
    "schedules.empty": "暂未配置定时任务。",
    "schedules.enabled": "运行中",
    "schedules.paused": "已暂停",
    "schedules.runNow": "立即运行",
    "schedules.running": "执行中…",
    "schedules.edit": "编辑",
    "schedules.delete": "删除",
    "schedules.nextRun": "下次：{time}",
    "schedules.lastRun": "上次：{time}",
    "schedules.runCount": "已执行 {count} 次",
    "schedules.historyToggle": "执行历史（{count}）",
    "schedules.historyEmpty": "暂无执行记录。",
    "schedules.inspectTrace": "查看轨迹",
    "schedules.trigger.interval": "固定间隔",
    "schedules.trigger.cron": "5 段 Cron",
    "schedules.trigger.once": "单次定时",
    "schedules.unit.seconds": "秒",
    "schedules.unit.minutes": "分钟",
    "schedules.unit.hours": "小时",
    "schedules.fieldName": "任务名称",
    "schedules.fieldPrompt": "执行指令",
    "schedules.fieldSkill": "绑定技能（可选）",
    "schedules.fieldSkillNone": "不绑定",
    "schedules.fieldRole": "专项角色（可选）",
    "schedules.fieldRoleNone": "默认主助手",
    "schedules.fieldTrigger": "触发方式",
    "schedules.fieldIntervalValue": "每隔",
    "schedules.fieldCronExpr": "5 段 Cron 表达式（分 时 日 月 周）",
    "schedules.fieldOnceAt": "触发时间（ISO / 本地时间）",
    "schedules.fieldTags": "标签",
    "schedules.fieldTagPlaceholder": "输入标签后按回车添加…",
    "schedules.cronPresetsLabel": "常用预设：",
    "schedules.saveJob": "保存定时任务",
    "schedules.cancel": "取消",
    "schedules.savedNotice": "定时任务已保存。",
    "schedules.triggeredNotice": "手动执行完成（{status}）。",
    "schedules.role.researcher": "调研",
    "schedules.role.builder": "构建",
    "schedules.role.operator": "操作",
    "schedules.role.verifier": "验收",
    "schedules.role.general": "通用",
    "schedules.role.research_scientist": "科研专家",
    "schedules.role.software_engineer": "研发工程师",
    "schedules.role.operations_specialist": "运营专家",

    "sidebarTags.allTags": "全部",
    "sidebarTags.manageAria": "编辑对话标签",
    "sidebarTags.addPlaceholder": "添加标签回车…",
    "sidebarTags.noTaggedThreads": "暂无包含 #{tag} 标签的对话。",

    "composerSkill.button": "技能",
    "composerSkill.title": "快捷技能选择",
    "composerSkill.searchPlaceholder": "筛选技能…",
    "composerSkill.empty": "无匹配技能。",
    "composerSkill.applyAndInject": "应用并附加清单",
    "composerSkill.mountOnly": "仅挂载",
    "composerSkill.appendedNotice": "已应用「{title}」，检查清单已附加到草稿末尾（保留原草稿）。",
    "composerSkill.populatedNotice": "已将「{title}」模板填入输入框。",
  },
  "zh-TW": {
    "skills.title": "技能庫",
    "skills.subtitle": "按領域瀏覽、客製、匯入匯出並一鍵套用可重複使用技能",
    "skills.category.all": "全部",
    "skills.category.research": "科研",
    "skills.category.development": "開發",
    "skills.category.operations": "營運",
    "skills.category.analysis": "分析",
    "skills.category.general": "通用",
    "skills.category.custom": "自訂",
    "skills.searchPlaceholder": "按名稱、標籤或推薦角色搜尋技能…",
    "skills.newSkill": "新增技能",
    "skills.importExport": "匯入 / 匯出",
    "skills.exportJson": "匯出 JSON",
    "skills.exportMarkdown": "匯出 Markdown",
    "skills.importLabel": "貼上 JSON 或 Markdown 匯入技能",
    "skills.importPlaceholder": "貼上匯出的 JSON 陣列或 Markdown 技能定義…",
    "skills.importAction": "匯入技能",
    "skills.importSuccess": "已匯入 {count} 個技能。",
    "skills.empty": "沒有符合目前篩選條件的技能。",
    "skills.usageCount": "已用 {count} 次",
    "skills.recommendedRole": "推薦角色：{role}",
    "skills.checklistTitle": "檢查清單（{count}）",
    "skills.applyButton": "套用到對話",
    "skills.duplicateButton": "複製客製",
    "skills.editButton": "編輯",
    "skills.deleteButton": "刪除",
    "skills.editorNewTitle": "新增自訂技能",
    "skills.editorEditTitle": "編輯技能",
    "skills.fieldTitle": "技能名稱",
    "skills.fieldSubtitle": "一句話簡介",
    "skills.fieldCategory": "所屬分類",
    "skills.fieldVersion": "版本號",
    "skills.fieldRole": "推薦角色",
    "skills.fieldTags": "標籤",
    "skills.fieldTagPlaceholder": "輸入標籤後按 Enter 新增…",
    "skills.fieldChecklist": "預設檢查清單（每行一條）",
    "skills.fieldPrompt": "系統指令模板",
    "skills.saveButton": "儲存技能",
    "skills.cancelButton": "取消",
    "skills.savedNotice": "技能已儲存。",
    "skills.deletedNotice": "技能已刪除。",
    "skills.refresh": "重新整理",

    "schedules.title": "排程任務循環",
    "schedules.subtitle": "持久化週期或單次背景任務，到期自動喚醒執行並記錄軌跡",
    "schedules.newJob": "新增排程任務",
    "schedules.refresh": "重新整理",
    "schedules.empty": "尚未設定排程任務。",
    "schedules.enabled": "執行中",
    "schedules.paused": "已暫停",
    "schedules.runNow": "立即執行",
    "schedules.running": "執行中…",
    "schedules.edit": "編輯",
    "schedules.delete": "刪除",
    "schedules.nextRun": "下次：{time}",
    "schedules.lastRun": "上次：{time}",
    "schedules.runCount": "已執行 {count} 次",
    "schedules.historyToggle": "執行歷史（{count}）",
    "schedules.historyEmpty": "尚無執行記錄。",
    "schedules.inspectTrace": "檢視軌跡",
    "schedules.trigger.interval": "固定間隔",
    "schedules.trigger.cron": "5 段 Cron",
    "schedules.trigger.once": "單次定時",
    "schedules.unit.seconds": "秒",
    "schedules.unit.minutes": "分鐘",
    "schedules.unit.hours": "小時",
    "schedules.fieldName": "任務名稱",
    "schedules.fieldPrompt": "執行指令",
    "schedules.fieldSkill": "綁定技能（可選）",
    "schedules.fieldSkillNone": "不綁定",
    "schedules.fieldRole": "專項角色（可選）",
    "schedules.fieldRoleNone": "預設主助手",
    "schedules.fieldTrigger": "觸發方式",
    "schedules.fieldIntervalValue": "每隔",
    "schedules.fieldCronExpr": "5 段 Cron 表達式（分 時 日 月 週）",
    "schedules.fieldOnceAt": "觸發時間（ISO / 本地時間）",
    "schedules.fieldTags": "標籤",
    "schedules.fieldTagPlaceholder": "輸入標籤後按 Enter 新增…",
    "schedules.cronPresetsLabel": "常用預設：",
    "schedules.saveJob": "儲存排程任務",
    "schedules.cancel": "取消",
    "schedules.savedNotice": "排程任務已儲存。",
    "schedules.triggeredNotice": "手動執行完成（{status}）。",
    "schedules.role.researcher": "調研",
    "schedules.role.builder": "構建",
    "schedules.role.operator": "操作",
    "schedules.role.verifier": "驗收",
    "schedules.role.general": "通用",
    "schedules.role.research_scientist": "科研專家",
    "schedules.role.software_engineer": "研發工程師",
    "schedules.role.operations_specialist": "營運專家",

    "sidebarTags.allTags": "全部",
    "sidebarTags.manageAria": "編輯對話標籤",
    "sidebarTags.addPlaceholder": "新增標籤 Enter…",
    "sidebarTags.noTaggedThreads": "尚無包含 #{tag} 標籤的對話。",

    "composerSkill.button": "技能",
    "composerSkill.title": "快捷技能選擇",
    "composerSkill.searchPlaceholder": "篩選技能…",
    "composerSkill.empty": "無符合技能。",
    "composerSkill.applyAndInject": "套用並附加清單",
    "composerSkill.mountOnly": "僅掛載",
    "composerSkill.appendedNotice": "已套用「{title}」，檢查清單已附加至草稿尾端（保留原草稿）。",
    "composerSkill.populatedNotice": "已將「{title}」模板填入輸入框。",
  },
} as const;

export type GoalP2Key = keyof (typeof GOAL_P2_I18N)["en"];

export function translateGoalP2(
  locale: Locale,
  key: GoalP2Key,
  vars?: Record<string, string | number>,
): string {
  const dict = GOAL_P2_I18N[locale] ?? GOAL_P2_I18N.en;
  let template: string = dict[key] ?? GOAL_P2_I18N.en[key] ?? key;
  if (vars) {
    for (const [k, v] of Object.entries(vars)) {
      template = template.replaceAll(`{${k}}`, String(v));
    }
  }
  return template;
}

export function useGoalP2I18n() {
  const { locale } = useI18n();
  const tp = useCallback(
    (key: GoalP2Key, vars?: Record<string, string | number>) =>
      translateGoalP2(locale, key, vars),
    [locale],
  );
  return { locale, tp };
}
