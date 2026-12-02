import type { Catalog } from "./types";

export const groupCatalog = {
  "group.title": {
    en: "Group chat",
    zhCN: "群聊",
    zhTW: "群聊",
  },
  "group.empty": {
    en: "No members yet. Add models to answer together.",
    zhCN: "还没有成员。添加几个模型一起回答。",
    zhTW: "還沒有成員。加入幾個模型一起回答。",
  },
  "group.edit": {
    en: "Edit members",
    zhCN: "编辑成员",
    zhTW: "編輯成員",
  },
  "group.add": {
    en: "Add member",
    zhCN: "添加成员",
    zhTW: "新增成員",
  },
  "group.save": {
    en: "Save members",
    zhCN: "保存成员",
    zhTW: "儲存成員",
  },
  "group.saving": {
    en: "Saving…",
    zhCN: "保存中…",
    zhTW: "儲存中…",
  },
  "group.cancelEdit": {
    en: "Cancel",
    zhCN: "取消",
    zhTW: "取消",
  },
  "group.remove": {
    en: "Remove {name}",
    zhCN: "移除 {name}",
    zhTW: "移除 {name}",
  },
  "group.nameLabel": {
    en: "Member name",
    zhCN: "成员名字",
    zhTW: "成員名稱",
  },
  "group.modelLabel": {
    en: "Model",
    zhCN: "模型",
    zhTW: "模型",
  },
  "group.chooseModel": {
    en: "Choose a model",
    zhCN: "选择模型",
    zhTW: "選擇模型",
  },
  "group.roleLabel": {
    en: "Role",
    zhCN: "角色",
    zhTW: "角色",
  },
  "group.noRole": {
    en: "No role",
    zhCN: "不指定角色",
    zhTW: "不指定角色",
  },
  "group.effortLabel": {
    en: "Reasoning effort",
    zhCN: "推理强度",
    zhTW: "推理強度",
  },
  "group.defaultEffort": {
    en: "Default",
    zhCN: "默认",
    zhTW: "預設",
  },
  "group.modeLabel": {
    en: "Who answers",
    zhCN: "谁来回答",
    zhTW: "誰來回答",
  },
  "group.mode.round_robin": {
    en: "Take turns",
    zhCN: "轮流",
    zhTW: "輪流",
  },
  "group.mode.parallel": {
    en: "All at once",
    zhCN: "同时回答",
    zhTW: "同時回答",
  },
  "group.mode.moderator": {
    en: "Moderator decides",
    zhCN: "主持人决定",
    zhTW: "主持人決定",
  },
  "group.moderatorLabel": {
    en: "Moderator",
    zhCN: "主持人",
    zhTW: "主持人",
  },
  "group.syncModelsFirst": {
    en: "Sync models in Settings to choose from your key's model list.",
    zhCN: "先在设置里同步模型，才能从你的密钥可用的模型中选择。",
    zhTW: "先在設定裡同步模型，才能從你的金鑰可用的模型中選擇。",
  },
  "group.running": {
    en: "Members are answering…",
    zhCN: "成员正在回答…",
    zhTW: "成員正在回答…",
  },
  "group.noMemberReply": {
    en: "No reply from this member. The round result above says why.",
    zhCN: "这名成员没有回复。原因见上方本轮结果。",
    zhTW: "這名成員沒有回覆。原因見上方本輪結果。",
  },
  "group.palaceLabel": {
    en: "Memory palace",
    zhCN: "记忆宫殿",
    zhTW: "記憶宮殿",
  },
  "group.newPalace": {
    en: "New palace for this member",
    zhCN: "为该成员新建",
    zhTW: "為該成員新建",
  },
  "group.parallelReadOnly": {
    en: "Answering together: members can only read, not change files or save memory.",
    zhCN: "同时回答：成员只能读取，不能改文件或保存记忆。",
    zhTW: "同時回答：成員只能讀取，不能改檔案或儲存記憶。",
  },
  "group.palaceDeleted": {
    en: "This palace was deleted; saving creates a new one.",
    zhCN: "这个宫殿已删除，保存时会新建一个。",
    zhTW: "這個宮殿已刪除，儲存時會新建一個。",
  },
  "group.notice.memoryNotSaved": {
    en: "{name}: memory was not saved ({code})",
    zhCN: "{name}：记忆未保存（{code}）",
    zhTW: "{name}：記憶未儲存（{code}）",
  },
  "group.formerMember": {
    en: "Former member",
    zhCN: "已移除的成员",
    zhTW: "已移除的成員",
  },
  "group.attachmentsUnsupported": {
    en: "Group messages can't carry attachments yet. Remove them and send again.",
    zhCN: "群消息暂不支持附件。请移除附件后再发送。",
    zhTW: "群組訊息暫不支援附件。請移除附件後再傳送。",
  },
  "group.end.completed": {
    en: "done",
    zhCN: "完成",
    zhTW: "完成",
  },
  "group.end.cancelled": {
    en: "stopped",
    zhCN: "已停止",
    zhTW: "已停止",
  },
  "group.end.failed": {
    en: "failed ({code})",
    zhCN: "失败（{code}）",
    zhTW: "失敗（{code}）",
  },
  "group.end.unavailable": {
    en: "unavailable",
    zhCN: "不可用",
    zhTW: "無法使用",
  },
  "group.stop.finished": {
    en: "Round finished.",
    zhCN: "本轮已完成。",
    zhTW: "本輪已完成。",
  },
  "group.stop.turnLimit": {
    en: "Round stopped at the turn limit.",
    zhCN: "已达到本轮回合上限，已停止。",
    zhTW: "已達本輪回合上限，已停止。",
  },
  "group.stop.cancelled": {
    en: "Round stopped.",
    zhCN: "本轮已停止。",
    zhTW: "本輪已停止。",
  },
  "group.stop.needsUser": {
    en: "The moderator needs your answer to continue.",
    zhCN: "主持人需要你回答后才能继续。",
    zhTW: "主持人需要你回答後才能繼續。",
  },
  "group.stop.moderatorError": {
    en: "The moderator's reply couldn't be used: {message}",
    zhCN: "主持人的回复无法使用：{message}",
    zhTW: "主持人的回覆無法使用：{message}",
  },
} satisfies Catalog;
