import type { Catalog } from "./types";

export const composerSkillCatalog = {
  "composerSkill.button": {
    en: "Skills",
    zhCN: "技能",
    zhTW: "技能",
  },
  "composerSkill.title": {
    en: "Quick Skill Picker",
    zhCN: "快捷技能选择",
    zhTW: "快捷技能選擇",
  },
  "composerSkill.searchPlaceholder": {
    en: "Filter skills…",
    zhCN: "筛选技能…",
    zhTW: "篩選技能…",
  },
  "composerSkill.empty": {
    en: "No matching skills.",
    zhCN: "无匹配技能。",
    zhTW: "無符合技能。",
  },
  "composerSkill.applyAndInject": {
    en: "Apply + Checklist",
    zhCN: "应用并附加清单",
    zhTW: "套用並附加清單",
  },
  "composerSkill.mountOnly": {
    en: "Mount only",
    zhCN: "仅挂载",
    zhTW: "僅掛載",
  },
  "composerSkill.appendedNotice": {
    en: "Applied {title} and appended checklist below your draft.",
    zhCN: "已应用「{title}」，检查清单已附加到草稿末尾（保留原草稿）。",
    zhTW: "已套用「{title}」，檢查清單已附加至草稿尾端（保留原草稿）。",
  },
  "composerSkill.populatedNotice": {
    en: "Applied {title} template to composer.",
    zhCN: "已将「{title}」模板填入输入框。",
    zhTW: "已將「{title}」模板填入輸入框。",
  },
} satisfies Catalog;
