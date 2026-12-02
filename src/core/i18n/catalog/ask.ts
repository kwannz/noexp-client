import type { Catalog } from "./types";

export const askCatalog = {
  "ask.loadFailed": {
    en: "Couldn't read the requests waiting for your confirmation, so some may be missing: {error}",
    zhCN: "无法读取等待你确认的请求，可能有请求没有显示：{error}",
    zhTW: "無法讀取等待你確認的請求，可能有請求沒有顯示：{error}",
  },
  "ask.remoteApprovalTitle": {
    en: "Confirmation needed: remote command",
    zhCN: "需要你确认：远程命令",
    zhTW: "需要你確認：遠端指令",
  },
  "ask.actionApprovalTitle": {
    en: "Confirmation needed",
    zhCN: "需要你确认",
    zhTW: "需要你確認",
  },
  "ask.morePending": {
    en: "+{count} more pending",
    zhCN: "另有 {count} 项待审批",
    zhTW: "尚有 {count} 項待核准",
  },
  "ask.explicitConfirmation": {
    en: "Explicit confirmation required",
    zhCN: "需要明确确认后方可继续",
    zhTW: "須明確確認後方可繼續",
  },
  "ask.rejectHalt": {
    en: "Decline",
    zhCN: "拒绝并中止",
    zhTW: "拒絕並中止",
  },
  "ask.approveCommand": {
    en: "Allow Command",
    zhCN: "允许执行",
    zhTW: "核准指令",
  },
  "ask.approveAction": {
    en: "Allow Action",
    zhCN: "允许操作",
    zhTW: "允許操作",
  },
  "ask.risk.payment": {
    en: "PAYMENT / CHECKOUT",
    zhCN: "支付 / 结账",
    zhTW: "付款 / 結帳",
  },
  "ask.risk.send_communication": {
    en: "OUTBOUND SEND",
    zhCN: "对外发送",
    zhTW: "對外傳送",
  },
  "ask.risk.delete_data": {
    en: "DESTRUCTIVE DELETE",
    zhCN: "破坏性删除",
    zhTW: "破壞性刪除",
  },
  "ask.risk.captcha_or_2fa": {
    en: "CAPTCHA / 2FA",
    zhCN: "验证码 / 双重认证",
    zhTW: "驗證碼 / 雙重驗證",
  },
  "ask.risk.external_submit": {
    en: "EXTERNAL SUBMIT",
    zhCN: "外部提交",
    zhTW: "外部提交",
  },
  "ask.risk.high_risk_ssh": {
    en: "HIGH-RISK SSH",
    zhCN: "高危 SSH",
    zhTW: "高風險 SSH",
  },
  "ask.risk.computer_control": {
    en: "DESKTOP CONTROL",
    zhCN: "桌面操控",
    zhTW: "桌面操控",
  },
  "ask.kind.guard_action": {
    en: "Safety Rule",
    zhCN: "安全规则确认",
    zhTW: "安全規則確認",
  },
  "ask.kind.site_access": {
    en: "Site Access",
    zhCN: "站点访问确认",
    zhTW: "網站存取確認",
  },
  "ask.kind.enable_capability": {
    en: "Enable Capability",
    zhCN: "启用能力确认",
    zhTW: "啟用能力確認",
  },
  "ask.kind.trust_host": {
    en: "Trust SSH Host",
    zhCN: "信任 SSH 主机",
    zhTW: "信任 SSH 主機",
  },
  "ask.layer.fixed": {
    en: "Fixed Rule",
    zhCN: "固定底线规则",
    zhTW: "固定底線規則",
  },
  "ask.layer.default": {
    en: "Default Rule",
    zhCN: "默认规则",
    zhTW: "預設規則",
  },
  "ask.layer.custom": {
    en: "User Rule",
    zhCN: "用户规则",
    zhTW: "使用者規則",
  },
  "ask.whyLabel": {
    en: "Why confirmation is required",
    zhCN: "为什么需要你确认",
    zhTW: "為什麼需要你確認",
  },
  "ask.ruleLabel": {
    en: "Matched rule",
    zhCN: "命中规则",
    zhTW: "命中規則",
  },
  "ask.matchedContentLabel": {
    en: "Matched content",
    zhCN: "命中内容",
    zhTW: "命中內容",
  },
  "ask.fingerprintLabel": {
    en: "SSH host fingerprint",
    zhCN: "SSH 主机指纹",
    zhTW: "SSH 主機指紋",
  },
  "ask.mergedItemsTitle": {
    en: "Combined items in this run ({count})",
    zhCN: "本次运行合并确认项（{count}）",
    zhTW: "本次執行合併確認項（{count}）",
  },
  "ask.approveOnce": {
    en: "Approve once",
    zhCN: "仅允许本次",
    zhTW: "僅允許本次",
  },
  "ask.approveForRun": {
    en: "Allow for this run",
    zhCN: "本次运行均允许",
    zhTW: "本次執行均允許",
  },
  "ask.trustHostApprove": {
    en: "Trust host & continue",
    zhCN: "信任主机并继续",
    zhTW: "信任主機並繼續",
  },
  "ask.allowSessionPrefix": {
    en: "Allow prefix for session ({prefix})",
    zhCN: "本会话允许此前缀（{prefix}）",
    zhTW: "本對話允許此前綴（{prefix}）",
  },
  "ask.allowConversationFileEdits": {
    en: "Allow file edits in this conversation",
    zhCN: "本对话内改文件不再问",
    zhTW: "本對話內改檔不再詢問",
  },
  "ask.risk.local_terminal": {
    en: "LOCAL TERMINAL",
    zhCN: "本地终端",
    zhTW: "本地終端",
  },
  "ask.approvedToast": {
    en: "Approved — continuing",
    zhCN: "已批准，正在继续",
    zhTW: "已核准，正在繼續",
  },
  "ask.declinedToast": {
    en: "Action declined",
    zhCN: "已拒绝该操作",
    zhTW: "已拒絕此操作",
  },
  "ask.why.collaborateCommand": {
    en: "Collaborate mode requires confirmation before running: {cmd}",
    zhCN: "协作模式下，执行以下命令前需要你的确认：{cmd}",
    zhTW: "協作模式下，執行以下命令前需要你的確認：{cmd}",
  },
  "ask.why.sandboxUnavailable": {
    en: "OS sandbox is unavailable ({reason}); explicit confirmation is required for every command.",
    zhCN: "系统沙箱不可用（{reason}），每条命令执行前都需要你明确确认。",
    zhTW: "系統沙箱不可用（{reason}），每條命令執行前都需要你明確確認。",
  },
} satisfies Catalog;
