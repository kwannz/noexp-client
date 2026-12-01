import { useCallback } from "react";
import type { ApprovalRequest, PermissionMode } from "@/core/bindings";
import { useI18n, type Locale } from "@/core/i18n";

export const PERMISSION_MODE_ORDER: readonly PermissionMode[] = [
  "plan",
  "supervised",
  "auto_edit",
  "auto",
];

export function cyclePermissionMode(current: PermissionMode): PermissionMode {
  const idx = PERMISSION_MODE_ORDER.indexOf(current);
  if (idx < 0) return "supervised";
  return PERMISSION_MODE_ORDER[(idx + 1) % PERMISSION_MODE_ORDER.length];
}

const BLOCKED_PREFIX_BINARIES = new Set([
  "rm",
  "sudo",
  "su",
  "chmod",
  "chown",
  "dd",
  "mkfs",
  "curl",
  "wget",
  "sh",
  "bash",
  "zsh",
  "pwsh",
  "powershell",
  "cmd",
  "cmd.exe",
]);

const BLOCKED_GIT_SUBCOMMANDS = new Set([
  "push",
  "reset",
  "clean",
  "checkout",
  "rebase",
]);

/**
 * Derives a safe Claude Code-style command prefix (e.g. `pnpm test:*`, `cargo test:*`)
 * for session-level AllowSessionPrefix approval.
 * Always returns `null` for `fixed` layer redlines, file-edit previews, non-command kinds,
 * shell chaining/redirection, shell interpreters, or destructive commands/git subcommands.
 */
export function deriveCommandPrefixCandidate(
  request: Pick<
    ApprovalRequest,
    "ruleLayer" | "kind" | "category" | "actionsPreview" | "matchedSnippet" | "summary"
  >,
): string | null {
  if (request.ruleLayer === "fixed") return null;
  if (
    request.kind === "trust_host" ||
    request.kind === "site_access" ||
    request.kind === "enable_capability"
  ) {
    return null;
  }
  if (request.category === "payment") return null;

  const firstPreview = request.actionsPreview[0]?.trim() || "";
  if (/^(?:write|edit|create|delete)\s+file:/i.test(firstPreview)) {
    return null;
  }

  const explicitSessionItem = request.actionsPreview.find((item) =>
    /^session_prefix:/i.test(item.trim()),
  );
  const rawSource = explicitSessionItem
    ? explicitSessionItem.trim().replace(/^session_prefix:\s*/i, "")
    : firstPreview || request.matchedSnippet?.trim() || "";
  if (!rawSource) return null;

  const cleaned = rawSource
    .replace(/^(?:run\s+command|terminal|ssh|exec|cmd):\s*/i, "")
    .replace(/^\$\s+/, "")
    .replace(/:\*\s*$/, "")
    .trim();
  if (!cleaned) return null;

  // Reject any shell chaining, redirection, command substitution, or newlines
  if (/[;|&><$`\r\n]/.test(cleaned)) return null;

  const tokens = cleaned.split(/\s+/).filter(Boolean);
  if (tokens.length === 0) return null;
  const cmd = tokens[0];
  const cmdLower = cmd.toLowerCase();
  if (BLOCKED_PREFIX_BINARIES.has(cmdLower)) {
    return null;
  }

  const sub = tokens[1];
  if (
    cmdLower === "git" &&
    tokens.slice(1).some((tok) => BLOCKED_GIT_SUBCOMMANDS.has(tok.toLowerCase()))
  ) {
    return null;
  }

  if (sub && /^[a-zA-Z0-9._:-]+$/.test(sub) && !sub.startsWith("-")) {
    return `${cmd} ${sub}:*`;
  }
  return `${cmd}:*`;
}

export const ROUND3_P1_I18N = {
  en: {
    // Permission Modes (perm.*)
    "perm.mode.plan": "Plan",
    "perm.mode.supervised": "Supervised",
    "perm.mode.auto_edit": "Auto Edit",
    "perm.mode.auto": "Auto",
    "perm.desc.plan": "Read-only planning. Blocks all file writes and mutating commands.",
    "perm.desc.supervised": "Ask before every file write or terminal command.",
    "perm.desc.auto_edit": "Auto-approve workspace file edits; still ask before terminal commands.",
    "perm.desc.auto": "Auto-run sandboxed edits & allowed commands; fixed safety redlines still require confirmation.",
    "perm.cycleTooltip": "Permission mode: {mode} (Shift+Tab to cycle)",
    "perm.selectorTitle": "Permission Mode",
    "perm.shiftTabHint": "Shift+Tab",

    // Ask Session Prefix (ask.*)
    "ask.allowSessionPrefix": "Allow prefix for session ({prefix})",

    // Managed Local Terminal (terminal.*)
    "terminal.title": "Local Terminal",
    "terminal.noWorkspace": "No workspace bound — commands run in default directory",
    "terminal.commandPlaceholder": "Run a local shell command and press Enter…",
    "terminal.runButton": "Run",
    "terminal.stopButton": "Stop",
    "terminal.clearButton": "Clear",
    "terminal.empty": "Run a command below to inspect live stdout/stderr output.",
    "terminal.runningBadge": "Running",
    "terminal.cancelledBadge": "Cancelled",
    "terminal.exitCode": "Exit {code}",
    "terminal.viewFullOutput": "View full stored output",
    "terminal.hideFullOutput": "Hide full output",
    "terminal.loadingOutput": "Loading stored output…",

    // Workspace Bar, Worktree, Diff & Checkpoints (workspace.*)
    "workspace.bindPlaceholder": "Bind local project folder path…",
    "workspace.bindButton": "Bind",
    "workspace.unbindButton": "Unbind",
    "workspace.unboundLabel": "No project bound",
    "workspace.dirtyCount": "{count} dirty",
    "workspace.cleanRepo": "Clean",
    "workspace.worktreeButton": "Worktree",
    "workspace.worktreeTitle": "Create Isolated Git Worktree",
    "workspace.worktreePlaceholder": "Branch name (e.g. feat/auth-fix)…",
    "workspace.worktreeCreate": "Create",
    "workspace.worktreeInvalidBranch": "Invalid branch name (no spaces, '..', or leading '-').",
    "workspace.worktreeCreated": "Switched to isolated worktree.",
    "workspace.diffButton": "Diff & Checkpoints",
    "workspace.drawerTitle": "Workspace Diff & Checkpoints",
    "workspace.drawerSubtitle": "Inspect uncommitted Git changes and safely roll back turn checkpoints",
    "workspace.tabDiff": "Git Diff",
    "workspace.tabCheckpoints": "Checkpoints ({count})",
    "workspace.diffEmpty": "Working tree has no uncommitted changes.",
    "workspace.changedFiles": "{count} changed files",
    "workspace.checkpointLabelPlaceholder": "Checkpoint label (e.g. Before refactor)…",
    "workspace.checkpointCreate": "Save Checkpoint",
    "workspace.checkpointCreated": "Checkpoint saved.",
    "workspace.checkpointEmpty": "No turn checkpoints saved yet.",
    "workspace.rollbackButton": "Rollback",
    "workspace.rollbackConfirmTitle": "Restore workspace to this checkpoint?",
    "workspace.rollbackConfirmAction": "Confirm Rollback",
    "workspace.rollbackCancel": "Cancel",
    "workspace.rollbackDone": "Workspace restored to checkpoint.",
    "workspace.cliAvailable": "{name} ready",
    "workspace.cliMissing": "{name} not found",
    "workspace.contextFiles": "Context: {files}",
    "workspace.refresh": "Refresh",

    // Permissions Settings Section (permSettings.*)
    "permSettings.title": "Permissions & Command Sandbox",
    "permSettings.subtitle": "Configure default permission mode, verification discipline, and command prefix rules",
    "permSettings.defaultModeLabel": "Default Permission Mode",
    "permSettings.strictGroundingTitle": "Strict Evidence Grounding",
    "permSettings.strictGroundingDesc": "Require reading existing files before edits and verify claimed test/build completions against real command receipts.",
    "permSettings.allowPrefixesLabel": "Allowed Command Prefixes",
    "permSettings.denyPrefixesLabel": "Denied Command Prefixes",
    "permSettings.prefixPlaceholder": "e.g. pnpm test:* or cargo check:*",
    "permSettings.addPrefix": "Add",
    "permSettings.precedenceNote": "Deny prefixes always override allow prefixes. Built-in fixed safety redlines (rm -rf, credential leaks, .env, .git/hooks) can never be auto-approved.",
  },
  "zh-CN": {
    "perm.mode.plan": "仅规划",
    "perm.mode.supervised": "逐步确认",
    "perm.mode.auto_edit": "自动改文件",
    "perm.mode.auto": "沙箱自动",
    "perm.desc.plan": "纯只读规划，硬阻断一切写文件与变更命令。",
    "perm.desc.supervised": "每次写入文件或执行终端命令前都请求确认。",
    "perm.desc.auto_edit": "工作区边界内自动写入文件，执行终端命令仍需确认。",
    "perm.desc.auto": "沙箱内常规读写与白名单命令自动执行，固定安全底线永不跳过确认。",
    "perm.cycleTooltip": "当前权限模式：{mode}（按 Shift+Tab 循环切换）",
    "perm.selectorTitle": "权限模式",
    "perm.shiftTabHint": "Shift+Tab",

    "ask.allowSessionPrefix": "本会话允许此前缀（{prefix}）",

    "terminal.title": "受管本地终端",
    "terminal.noWorkspace": "未绑定工作区 — 命令将在默认目录执行",
    "terminal.commandPlaceholder": "输入本地命令并按回车执行…",
    "terminal.runButton": "执行",
    "terminal.stopButton": "停止",
    "terminal.clearButton": "清空",
    "terminal.empty": "在下方输入命令以查看实时 stdout/stderr 流式输出。",
    "terminal.runningBadge": "运行中",
    "terminal.cancelledBadge": "已取消",
    "terminal.exitCode": "退出码 {code}",
    "terminal.viewFullOutput": "查看完整已保存输出",
    "terminal.hideFullOutput": "收起完整输出",
    "terminal.loadingOutput": "正在加载已保存输出…",

    "workspace.bindPlaceholder": "输入本地项目目录路径以绑定…",
    "workspace.bindButton": "绑定",
    "workspace.unbindButton": "解绑",
    "workspace.unboundLabel": "未绑定项目",
    "workspace.dirtyCount": "{count} 处变更",
    "workspace.cleanRepo": "干净",
    "workspace.worktreeButton": "Worktree",
    "workspace.worktreeTitle": "新建隔离 Git Worktree",
    "workspace.worktreePlaceholder": "分支名（如 feat/auth-fix）…",
    "workspace.worktreeCreate": "创建并切换",
    "workspace.worktreeInvalidBranch": "分支名不合法（不能含空格、'..' 或以 '-' 开头）。",
    "workspace.worktreeCreated": "已切换至隔离 Worktree。",
    "workspace.diffButton": "Diff 与检查点",
    "workspace.drawerTitle": "工作区 Diff 与检查点",
    "workspace.drawerSubtitle": "查看未提交的 Git 变更，并在需要时安全回退至历史检查点",
    "workspace.tabDiff": "Git Diff",
    "workspace.tabCheckpoints": "检查点（{count}）",
    "workspace.diffEmpty": "当前工作区没有未提交的变更。",
    "workspace.changedFiles": "共 {count} 个变更文件",
    "workspace.checkpointLabelPlaceholder": "检查点备注（如 重构前备份）…",
    "workspace.checkpointCreate": "保存检查点",
    "workspace.checkpointCreated": "检查点已保存。",
    "workspace.checkpointEmpty": "暂无保存的检查点。",
    "workspace.rollbackButton": "回退",
    "workspace.rollbackConfirmTitle": "确认将工作区回退到此检查点？",
    "workspace.rollbackConfirmAction": "确认回退",
    "workspace.rollbackCancel": "取消",
    "workspace.rollbackDone": "工作区已回退至检查点。",
    "workspace.cliAvailable": "{name} 可用",
    "workspace.cliMissing": "未检测到 {name}",
    "workspace.contextFiles": "上下文：{files}",
    "workspace.refresh": "刷新",

    "permSettings.title": "权限模式与命令沙箱",
    "permSettings.subtitle": "配置全局默认权限模式、防幻觉核验开关与命令前缀白/黑名单",
    "permSettings.defaultModeLabel": "默认权限模式",
    "permSettings.strictGroundingTitle": "严格证据核验（防幻觉）",
    "permSettings.strictGroundingDesc": "强制修改已存在文件前先读取，并核对回复宣称的测试/构建结论是否具备真实命令回执。",
    "permSettings.allowPrefixesLabel": "允许的命令前缀（白名单）",
    "permSettings.denyPrefixesLabel": "禁止的命令前缀（黑名单）",
    "permSettings.prefixPlaceholder": "例如 pnpm test:* 或 cargo check:*",
    "permSettings.addPrefix": "添加",
    "permSettings.precedenceNote": "黑名单前缀永远优先于白名单；内置固定安全底线（如 rm -rf、凭据外泄、.env、.git/hooks）永不自动放行。",
  },
  "zh-TW": {
    "perm.mode.plan": "僅規劃",
    "perm.mode.supervised": "逐步確認",
    "perm.mode.auto_edit": "自動改檔",
    "perm.mode.auto": "沙箱自動",
    "perm.desc.plan": "純唯讀規劃，硬阻斷一切寫檔與變更命令。",
    "perm.desc.supervised": "每次寫入檔案或執行終端命令前皆請求確認。",
    "perm.desc.auto_edit": "工作區邊界內自動寫入檔案，執行終端命令仍需確認。",
    "perm.desc.auto": "沙箱內常規讀寫與白名單命令自動執行，固定安全底線永不跳過確認。",
    "perm.cycleTooltip": "目前權限模式：{mode}（按 Shift+Tab 循環切換）",
    "perm.selectorTitle": "權限模式",
    "perm.shiftTabHint": "Shift+Tab",

    "ask.allowSessionPrefix": "本對話允許此前綴（{prefix}）",

    "terminal.title": "受管本機終端",
    "terminal.noWorkspace": "未綁定工作區 — 命令將在預設目錄執行",
    "terminal.commandPlaceholder": "輸入本機命令並按 Enter 執行…",
    "terminal.runButton": "執行",
    "terminal.stopButton": "停止",
    "terminal.clearButton": "清空",
    "terminal.empty": "在下方輸入命令以檢視即時 stdout/stderr 串流輸出。",
    "terminal.runningBadge": "執行中",
    "terminal.cancelledBadge": "已取消",
    "terminal.exitCode": "結束碼 {code}",
    "terminal.viewFullOutput": "檢視完整已儲存輸出",
    "terminal.hideFullOutput": "收起完整輸出",
    "terminal.loadingOutput": "正在載入已儲存輸出…",

    "workspace.bindPlaceholder": "輸入本機專案目錄路徑以綁定…",
    "workspace.bindButton": "綁定",
    "workspace.unbindButton": "解綁",
    "workspace.unboundLabel": "未綁定專案",
    "workspace.dirtyCount": "{count} 處變更",
    "workspace.cleanRepo": "乾淨",
    "workspace.worktreeButton": "Worktree",
    "workspace.worktreeTitle": "新建隔離 Git Worktree",
    "workspace.worktreePlaceholder": "分支名（如 feat/auth-fix）…",
    "workspace.worktreeCreate": "建立並切換",
    "workspace.worktreeInvalidBranch": "分支名不合法（不能含空格、'..' 或以 '-' 開頭）。",
    "workspace.worktreeCreated": "已切換至隔離 Worktree。",
    "workspace.diffButton": "Diff 與檢查點",
    "workspace.drawerTitle": "工作區 Diff 與檢查點",
    "workspace.drawerSubtitle": "檢視未提交的 Git 變更，並在需要時安全回退至歷史檢查點",
    "workspace.tabDiff": "Git Diff",
    "workspace.tabCheckpoints": "檢查點（{count}）",
    "workspace.diffEmpty": "目前工作區沒有未提交的變更。",
    "workspace.changedFiles": "共 {count} 個變更檔案",
    "workspace.checkpointLabelPlaceholder": "檢查點備註（如 重構前備份）…",
    "workspace.checkpointCreate": "儲存檢查點",
    "workspace.checkpointCreated": "檢查點已儲存。",
    "workspace.checkpointEmpty": "尚無儲存的檢查點。",
    "workspace.rollbackButton": "回退",
    "workspace.rollbackConfirmTitle": "確認將工作區回退至此檢查點？",
    "workspace.rollbackConfirmAction": "確認回退",
    "workspace.rollbackCancel": "取消",
    "workspace.rollbackDone": "工作區已回退至檢查點。",
    "workspace.cliAvailable": "{name} 可用",
    "workspace.cliMissing": "未偵測到 {name}",
    "workspace.contextFiles": "上下文：{files}",
    "workspace.refresh": "重新整理",

    "permSettings.title": "權限模式與命令沙箱",
    "permSettings.subtitle": "設定全域預設權限模式、防幻覺核驗開關與命令前綴白/黑名單",
    "permSettings.defaultModeLabel": "預設權限模式",
    "permSettings.strictGroundingTitle": "嚴格證據核驗（防幻覺）",
    "permSettings.strictGroundingDesc": "強制修改已存在檔案前先讀取，並核對回覆宣稱的測試/建置結論是否具備真實命令回執。",
    "permSettings.allowPrefixesLabel": "允許的命令前綴（白名單）",
    "permSettings.denyPrefixesLabel": "禁止的命令前綴（黑名單）",
    "permSettings.prefixPlaceholder": "例如 pnpm test:* 或 cargo check:*",
    "permSettings.addPrefix": "新增",
    "permSettings.precedenceNote": "黑名單前綴永遠優先於白名單；內建固定安全底線（如 rm -rf、憑證外洩、.env、.git/hooks）永不自動放行。",
  },
} as const;

export type Round3P1Key = keyof (typeof ROUND3_P1_I18N)["en"];

export function translateRound3P1(
  locale: Locale,
  key: Round3P1Key,
  vars?: Record<string, string | number>,
): string {
  const dict = ROUND3_P1_I18N[locale] ?? ROUND3_P1_I18N.en;
  let template: string = dict[key] ?? ROUND3_P1_I18N.en[key] ?? key;
  if (vars) {
    for (const [k, v] of Object.entries(vars)) {
      template = template.replaceAll(`{${k}}`, String(v));
    }
  }
  return template;
}

export function useRound3P1I18n() {
  const { locale } = useI18n();
  const tr = useCallback(
    (key: Round3P1Key, vars?: Record<string, string | number>) =>
      translateRound3P1(locale, key, vars),
    [locale],
  );
  return { locale, tr };
}
