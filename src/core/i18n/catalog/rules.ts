import type { Catalog } from "./types";

export const rulesCatalog = {
  "rules.title": {
    en: "Safety Rules",
    zhCN: "安全规则",
    zhTW: "安全規則",
  },
  "rules.subtitle": {
    en: "Fixed safeguards are read-only; customize default exceptions or add Ask/Deny rules",
    zhCN: "固定底线规则只读；可为默认规则添加例外或新增“确认/拒绝”用户规则",
    zhTW: "固定底線規則唯讀；可為預設規則新增例外或新增「確認/拒絕」使用者規則",
  },
  "rules.fixedSection": {
    en: "Fixed Safeguards (Read-only)",
    zhCN: "固定底线规则（只读）",
    zhTW: "固定底線規則（唯讀）",
  },
  "rules.fixedHint": {
    en: "Payment, credential/2FA, and destructive delete checks cannot be exempted.",
    zhCN: "支付、凭据/验证码与破坏性删除检查不可豁免。",
    zhTW: "付款、憑證/驗證碼與破壞性刪除檢查不可豁免。",
  },
  "rules.defaultSection": {
    en: "Default Rules & Scoped Exceptions",
    zhCN: "默认规则与站点/主机例外",
    zhTW: "預設規則與網站/主機例外",
  },
  "rules.addException": {
    en: "Add Exception",
    zhCN: "添加例外",
    zhTW: "新增例外",
  },
  "rules.exceptionRulePlaceholder": {
    en: "Select default rule…",
    zhCN: "选择默认规则…",
    zhTW: "選擇預設規則…",
  },
  "rules.exceptionScopePlaceholder": {
    en: "Site origin or SSH host (e.g. https://staging.example)",
    zhCN: "站点来源或 SSH 主机（如 https://staging.example）",
    zhTW: "網站來源或 SSH 主機（如 https://staging.example）",
  },
  "rules.exceptionNotePlaceholder": {
    en: "Optional reason",
    zhCN: "备注原因（可选）",
    zhTW: "備註原因（選填）",
  },
  "rules.noExceptions": {
    en: "No scoped exceptions configured.",
    zhCN: "暂未配置任何默认规则例外。",
    zhTW: "尚未設定任何預設規則例外。",
  },
  "rules.userSection": {
    en: "Custom Rules (Ask or Deny only)",
    zhCN: "用户规则（仅支持确认或拒绝）",
    zhTW: "使用者規則（僅支援確認或拒絕）",
  },
  "rules.userHint": {
    en: "Custom rules can only tighten safety by requiring confirmation or blocking matching actions.",
    zhCN: "用户规则只能收紧防护：要求确认或直接拒绝命中操作，不可放行。",
    zhTW: "使用者規則只能收緊防護：要求確認或直接拒絕命中操作，不可放行。",
  },
  "rules.ruleNamePlaceholder": {
    en: "Rule name",
    zhCN: "规则名称",
    zhTW: "規則名稱",
  },
  "rules.rulePatternPlaceholder": {
    en: "Pattern or regex (e.g. DROP DATABASE)",
    zhCN: "匹配关键词或正则（如 DROP DATABASE）",
    zhTW: "比對關鍵字或正規表示式（如 DROP DATABASE）",
  },
  "rules.target.all": {
    en: "All tools",
    zhCN: "全部工具",
    zhTW: "全部工具",
  },
  "rules.target.browser": {
    en: "Browser",
    zhCN: "浏览器",
    zhTW: "瀏覽器",
  },
  "rules.target.ssh": {
    en: "SSH",
    zhCN: "SSH",
    zhTW: "SSH",
  },
  "rules.target.plugin": {
    en: "Plugin",
    zhCN: "插件",
    zhTW: "外掛",
  },
  "rules.action.ask": {
    en: "Ask confirmation",
    zhCN: "要求确认",
    zhTW: "要求確認",
  },
  "rules.action.deny": {
    en: "Deny",
    zhCN: "直接拒绝",
    zhTW: "直接拒絕",
  },
  "rules.addRule": {
    en: "Add Rule",
    zhCN: "添加规则",
    zhTW: "新增規則",
  },
  "rules.noUserRules": {
    en: "No custom rules added yet.",
    zhCN: "暂未添加自定义规则。",
    zhTW: "尚未新增自訂規則。",
  },
  "rules.resetDefaults": {
    en: "Reset to Defaults",
    zhCN: "一键恢复默认",
    zhTW: "一鍵還原預設",
  },
  "rules.resetDone": {
    en: "Safety rules restored to factory defaults",
    zhCN: "已恢复全部安全规则至出厂默认",
    zhTW: "已還原全部安全規則至出廠預設",
  },
  "rules.saved": {
    en: "Safety rule saved",
    zhCN: "已保存安全规则",
    zhTW: "已儲存安全規則",
  },
  "rules.exceptionSaved": {
    en: "Exception saved",
    zhCN: "已保存默认规则例外",
    zhTW: "已儲存預設規則例外",
  },
} satisfies Catalog;
