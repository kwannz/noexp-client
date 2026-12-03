import type { Catalog } from "./types";

export const modelsCatalog = {
  "models.sync": {
    en: "Sync",
    zhCN: "同步",
    zhTW: "同步",
  },
  "models.ctxWindow": {
    en: "{size} ctx",
    zhCN: "{size} 上下文",
    zhTW: "{size} 上下文",
  },
  "models.unconfiguredTitle": {
    en: "Gateway not configured",
    zhCN: "未配置网关",
    zhTW: "尚未設定閘道",
  },
  "models.unconfiguredDesc": {
    en: "Add your NOEXP API key in Settings to load the models your account offers.",
    zhCN: "请在设置中填写 NOEXP API 密钥，以载入你的账户可用的模型。",
    zhTW: "請在設定中輸入 NOEXP API 金鑰，以載入你的帳戶可用的模型。",
  },
  "models.unavailableTitle": {
    en: "Unable to fetch model list",
    zhCN: "无法获取模型列表",
    zhTW: "無法取得模型清單",
  },
  "models.syncedToast": {
    en: "Synced {count} models",
    zhCN: "已同步 {count} 个模型",
    zhTW: "已同步 {count} 個模型",
  },
  "models.paletteTitle": {
    en: "Model for this chat",
    zhCN: "此对话的模型",
    zhTW: "此對話的模型",
  },
  "models.listedByNoexp": {
    en: "Listed by NOEXP",
    zhCN: "NOEXP 已列出",
    zhTW: "NOEXP 已列出",
  },
  "models.unverified": {
    en: "Not verified — sync models to check",
    zhCN: "未验证——同步模型后检查",
    zhTW: "未驗證——同步模型後檢查",
  },
  "models.current": {
    en: "Current",
    zhCN: "当前",
    zhTW: "目前",
  },
  "models.chooseNeedsChat": {
    en: "Open a chat to choose its model.",
    zhCN: "先打开一个对话，再为它选择模型。",
    zhTW: "先開啟一個對話，再為它選擇模型。",
  },
  "models.priceUnavailable": {
    en: "Price not provided by the NOEXP model list",
    zhCN: "NOEXP 模型列表未提供价格",
    zhTW: "NOEXP 模型清單未提供價格",
  },
  "models.ctxUnpublished": {
    en: "Context window not published",
    zhCN: "上下文窗口未公布",
    zhTW: "上下文視窗未公布",
  },
  "models.notSyncedHint": {
    en: "Sync models to choose another model.",
    zhCN: "同步模型后才能选择其他模型。",
    zhTW: "同步模型後才能選擇其他模型。",
  },
  "models.switchedToast": {
    en: "This chat now uses {model}",
    zhCN: "此对话已改用 {model}",
    zhTW: "此對話已改用 {model}",
  },
  "models.searchPlaceholder": {
    en: "Filter models or jump to a tool…",
    zhCN: "筛选模型或跳转到工具…",
    zhTW: "篩選模型或跳轉到工具…",
  },
  "models.sectionModels": {
    en: "Models",
    zhCN: "模型",
    zhTW: "模型",
  },
  "models.sectionActions": {
    en: "Quick Actions",
    zhCN: "快捷操作",
    zhTW: "快速操作",
  },
  "models.filterEmpty": {
    en: "No matching models or actions.",
    zhCN: "没有匹配的模型或操作。",
    zhTW: "沒有符合的模型或操作。",
  },
} satisfies Catalog;
