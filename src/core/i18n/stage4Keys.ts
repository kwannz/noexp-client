import { useCallback } from "react";
import {
  useI18n,
  type Locale,
  type TranslationParams,
} from "@/core/i18n";

/**
 * Standalone trilingual i18n bundle for Stage 4B (Context Budget & Compaction,
 * Unified 6.2 Confirmation Card, 6.8 OpenSSH Alias Panel & R-13 Cancel Notice).
 * Merged into en.ts / zh-CN.ts / zh-TW.ts during Stage 4C integration.
 */
export const STAGE4_I18N = {
  en: {
    // C-01 Context Budget Honesty
    "budget.unavailable": "Budget unavailable",
    "budget.unavailableHint":
      "Send a message or load a conversation to measure actual context usage.",
    "budget.windowUnknown": "Window size unavailable",
    "budget.windowEstimated": "Estimated window",
    "budget.calibration": "Calibration ×{factor}",

    // C-05 Compaction Breakdown & Restore
    "budget.compactionTitle": "Automatic Compaction",
    "budget.compactionSavedTotal": "Saved by compaction",
    "budget.compactionLevel.tool_output_trim": "Level 2 · Cleared Tool Outputs",
    "budget.compactionLevel.segment_summary": "Level 3 · Model Summary",
    "budget.compactionLevel.deep_summary": "Level 3 · Deep Summary",
    "budget.compactionSegments": "Compacted Segments ({count})",
    "budget.compactionEmpty":
      "No compacted segments yet. Older turns remain intact and can be restored anytime after compaction.",
    "budget.compactionMessages": "{count} messages",
    "budget.compactionRestore": "Restore to context",
    "budget.compactionRestoring": "Restoring…",
    "budget.compactionRestored": "Restored",
    "budget.compactionRestoredToast": "Compacted segment restored to context",
    "budget.manualExclusionsHint":
      "Manual exclusions below are separate from automatic compaction.",

    // 6.2 Unified Confirmation Card
    "ask.kind.guard_action": "Safety Rule",
    "ask.kind.site_access": "Site Access",
    "ask.kind.enable_capability": "Enable Capability",
    "ask.kind.trust_host": "Trust SSH Host",
    "ask.layer.fixed": "Fixed Rule",
    "ask.layer.default": "Default Rule",
    "ask.layer.custom": "User Rule",
    "ask.whyLabel": "Why confirmation is required",
    "ask.ruleLabel": "Matched rule",
    "ask.matchedContentLabel": "Matched content",
    "ask.fingerprintLabel": "SSH host fingerprint",
    "ask.mergedItemsTitle": "Combined items in this run ({count})",
    "ask.approveOnce": "Approve once",
    "ask.approveForRun": "Allow for this run",
    "ask.trustHostApprove": "Trust host & continue",

    // 6.8 OpenSSH Alias Panel & R-13 Cancel Notice
    "ssh.aliasSelectLabel": "SSH Config Alias (~/.ssh/config)",
    "ssh.aliasSelectPlaceholder": "Select an alias from ~/.ssh/config…",
    "ssh.aliasCustomOption": "Or enter alias manually…",
    "ssh.aliasRefresh": "Refresh aliases",
    "ssh.aliasEmptyHint":
      "No aliases found in ~/.ssh/config. Add a Host block there so noexp can connect using OpenSSH.",
    "ssh.aliasConfigNote":
      "Host address, user, and keys are read strictly from ~/.ssh/config. If a key requires a passphrase or 2FA, pre-connect once in your terminal.",
    "ssh.status.directAvailable": "Available",
    "ssh.directAvailableHint":
      "Direct per-command connection on this platform (no persistent background socket needed).",
    "ssh.stopWaiting": "Stop waiting",
    "ssh.cancelledTitle": "Stopped waiting",
    "ssh.cancelledRemoteNotice":
      "Stopped waiting — the remote command may still be running.",
  },
  "zh-CN": {
    // C-01 上下文占用真实显示
    "budget.unavailable": "暂未获取上下文占用",
    "budget.unavailableHint": "加载对话或发送消息后将显示真实的上下文占用数据。",
    "budget.windowUnknown": "窗口大小未知",
    "budget.windowEstimated": "估算窗口",
    "budget.calibration": "校准系数 ×{factor}",

    // C-05 压缩统计与一键重新纳入
    "budget.compactionTitle": "自动压缩明细",
    "budget.compactionSavedTotal": "自动压缩已节省",
    "budget.compactionLevel.tool_output_trim": "第 2 级 · 旧工具输出清理",
    "budget.compactionLevel.segment_summary": "第 3 级 · 模型分段摘要",
    "budget.compactionLevel.deep_summary": "第 3 级 · 深度摘要",
    "budget.compactionSegments": "已压缩段落（{count}）",
    "budget.compactionEmpty":
      "暂无已压缩段落。触发压缩后原文永久保留，可随时按段重新纳入上下文。",
    "budget.compactionMessages": "{count} 条消息",
    "budget.compactionRestore": "重新纳入",
    "budget.compactionRestoring": "恢复中…",
    "budget.compactionRestored": "已重新纳入",
    "budget.compactionRestoredToast": "已将该压缩段落重新纳入上下文",
    "budget.manualExclusionsHint":
      "下方为手动设置“不发给模型”的消息，与上方自动压缩相互独立。",

    // 6.2 统一确认卡片
    "ask.kind.guard_action": "安全规则确认",
    "ask.kind.site_access": "站点访问确认",
    "ask.kind.enable_capability": "启用能力确认",
    "ask.kind.trust_host": "信任 SSH 主机",
    "ask.layer.fixed": "固定底线规则",
    "ask.layer.default": "默认规则",
    "ask.layer.custom": "用户规则",
    "ask.whyLabel": "为什么需要你确认",
    "ask.ruleLabel": "命中规则",
    "ask.matchedContentLabel": "命中内容",
    "ask.fingerprintLabel": "SSH 主机指纹",
    "ask.mergedItemsTitle": "本次运行合并确认项（{count}）",
    "ask.approveOnce": "仅允许本次",
    "ask.approveForRun": "本次运行均允许",
    "ask.trustHostApprove": "信任主机并继续",

    // 6.8 OpenSSH 别名面板与 R-13 取消提示
    "ssh.aliasSelectLabel": "OpenSSH 配置别名（~/.ssh/config）",
    "ssh.aliasSelectPlaceholder": "从 ~/.ssh/config 选择主机别名…",
    "ssh.aliasCustomOption": "或手动输入别名…",
    "ssh.aliasRefresh": "刷新别名",
    "ssh.aliasEmptyHint":
      "未在 ~/.ssh/config 中发现可用 Host 别名。请先在配置文件中添加 Host 条目。",
    "ssh.aliasConfigNote":
      "主机地址、用户与密钥完全读取 ~/.ssh/config。若密钥带口令或 2FA，请先在终端完成一次预连接。",
    "ssh.status.directAvailable": "可用",
    "ssh.directAvailableHint":
      "当前平台按命令直连执行（无需常驻后台复用套接字）。",
    "ssh.stopWaiting": "停止等待",
    "ssh.cancelledTitle": "已停止等待",
    "ssh.cancelledRemoteNotice": "已停止等待，远端命令可能仍在运行。",
  },
  "zh-TW": {
    // C-01 上下文佔用真實顯示
    "budget.unavailable": "暫未取得上下文佔用",
    "budget.unavailableHint": "載入對話或傳送訊息後將顯示真實的上下文佔用資料。",
    "budget.windowUnknown": "視窗大小未知",
    "budget.windowEstimated": "估算視窗",
    "budget.calibration": "校準係數 ×{factor}",

    // C-05 壓縮統計與一鍵重新納入
    "budget.compactionTitle": "自動壓縮明細",
    "budget.compactionSavedTotal": "自動壓縮已節省",
    "budget.compactionLevel.tool_output_trim": "第 2 級 · 舊工具輸出清理",
    "budget.compactionLevel.segment_summary": "第 3 級 · 模型分段摘要",
    "budget.compactionLevel.deep_summary": "第 3 級 · 深度摘要",
    "budget.compactionSegments": "已壓縮段落（{count}）",
    "budget.compactionEmpty":
      "暫無已壓縮段落。觸發壓縮後原文永久保留，可隨時按段重新納入上下文。",
    "budget.compactionMessages": "{count} 則訊息",
    "budget.compactionRestore": "重新納入",
    "budget.compactionRestoring": "還原中…",
    "budget.compactionRestored": "已重新納入",
    "budget.compactionRestoredToast": "已將該壓縮段落重新納入上下文",
    "budget.manualExclusionsHint":
      "下方為手動設定「不發給模型」的訊息，與上方自動壓縮相互獨立。",

    // 6.2 統一確認卡片
    "ask.kind.guard_action": "安全規則確認",
    "ask.kind.site_access": "網站存取確認",
    "ask.kind.enable_capability": "啟用能力確認",
    "ask.kind.trust_host": "信任 SSH 主機",
    "ask.layer.fixed": "固定底線規則",
    "ask.layer.default": "預設規則",
    "ask.layer.custom": "使用者規則",
    "ask.whyLabel": "為什麼需要你確認",
    "ask.ruleLabel": "命中規則",
    "ask.matchedContentLabel": "命中內容",
    "ask.fingerprintLabel": "SSH 主機指紋",
    "ask.mergedItemsTitle": "本次執行合併確認項（{count}）",
    "ask.approveOnce": "僅允許本次",
    "ask.approveForRun": "本次執行均允許",
    "ask.trustHostApprove": "信任主機並繼續",

    // 6.8 OpenSSH 別名面板與 R-13 取消提示
    "ssh.aliasSelectLabel": "OpenSSH 設定別名（~/.ssh/config）",
    "ssh.aliasSelectPlaceholder": "從 ~/.ssh/config 選擇主機別名…",
    "ssh.aliasCustomOption": "或手動輸入別名…",
    "ssh.aliasRefresh": "重新整理別名",
    "ssh.aliasEmptyHint":
      "未在 ~/.ssh/config 中發現可用 Host 別名。請先在設定檔中新增 Host 條目。",
    "ssh.aliasConfigNote":
      "主機位址、使用者與金鑰完全讀取 ~/.ssh/config。若金鑰含密碼或 2FA，請先在終端完成一次預連線。",
    "ssh.status.directAvailable": "可用",
    "ssh.directAvailableHint":
      "目前平台依指令直連執行（無需常駐背景複用 Socket）。",
    "ssh.stopWaiting": "停止等待",
    "ssh.cancelledTitle": "已停止等待",
    "ssh.cancelledRemoteNotice": "已停止等待，遠端指令可能仍在執行。",
  },
} as const;

export type Stage4Key = keyof (typeof STAGE4_I18N)["en"];

export function translateStage4(
  locale: Locale,
  key: Stage4Key,
  params?: TranslationParams,
): string {
  const dict = STAGE4_I18N[locale] ?? STAGE4_I18N.en;
  const template: string = dict[key] ?? STAGE4_I18N.en[key] ?? key;
  if (!params) return template;
  return template.replace(/\{(\w+)\}/g, (match, token: string) => {
    const value = params[token];
    return value === undefined || value === null ? match : String(value);
  });
}

export function useStage4I18n() {
  const { locale } = useI18n();
  const t4 = useCallback(
    (key: Stage4Key, params?: TranslationParams) =>
      translateStage4(locale, key, params),
    [locale],
  );
  return { locale, t4 };
}
