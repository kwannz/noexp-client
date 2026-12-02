import type { Catalog } from "./types";

export const workspaceCatalog = {
  "workspace.addedLine": {
    en: "Added line {line} in {path}",
    zhCN: "{path} 第 {line} 行（新增）",
    zhTW: "{path} 第 {line} 行（新增）",
  },
  "workspace.removedLine": {
    en: "Removed line {line} in {path}",
    zhCN: "{path} 第 {line} 行（删除）",
    zhTW: "{path} 第 {line} 行（刪除）",
  },
  "workspace.quoteLine": {
    en: "Add line to draft",
    zhCN: "将此行加入草稿",
    zhTW: "將此行加入草稿",
  },
  "workspace.quoteAdded": {
    en: "Added to the draft",
    zhCN: "已加入草稿",
    zhTW: "已加入草稿",
  },
  "workspace.bindPlaceholder": {
    en: "Bind local project folder path…",
    zhCN: "输入本地项目目录路径以绑定…",
    zhTW: "輸入本機專案目錄路徑以綁定…",
  },
  "workspace.bindButton": {
    en: "Bind",
    zhCN: "绑定",
    zhTW: "綁定",
  },
  "workspace.unbindButton": {
    en: "Unbind",
    zhCN: "解绑",
    zhTW: "解綁",
  },
  "workspace.unboundLabel": {
    en: "No project bound",
    zhCN: "未绑定项目",
    zhTW: "未綁定專案",
  },
  "workspace.dirtyCount": {
    en: "{count} dirty",
    zhCN: "{count} 处变更",
    zhTW: "{count} 處變更",
  },
  "workspace.cleanRepo": {
    en: "Clean",
    zhCN: "干净",
    zhTW: "乾淨",
  },
  "workspace.noCheckpoints": {
    en: "This folder is not a Git repository, so turns get no checkpoints and cannot be rolled back. Initialize Git to turn checkpoints on.",
    zhCN: "这个文件夹不是 Git 仓库，每轮不会建立存档点，也无法退回。初始化 Git 后开始建立存档点。",
    zhTW: "這個資料夾不是 Git 倉庫，每輪不會建立存檔點，也無法退回。初始化 Git 後開始建立存檔點。",
  },
  "workspace.worktreeButton": {
    en: "Worktree",
    zhCN: "Worktree",
    zhTW: "Worktree",
  },
  "workspace.worktreeTitle": {
    en: "Create Isolated Git Worktree",
    zhCN: "新建隔离 Git Worktree",
    zhTW: "新建隔離 Git Worktree",
  },
  "workspace.worktreePlaceholder": {
    en: "Branch name (e.g. feat/auth-fix)…",
    zhCN: "分支名（如 feat/auth-fix）…",
    zhTW: "分支名（如 feat/auth-fix）…",
  },
  "workspace.worktreeCreate": {
    en: "Create",
    zhCN: "创建并切换",
    zhTW: "建立並切換",
  },
  "workspace.worktreeInvalidBranch": {
    en: "Invalid branch name (no spaces, '..', or leading '-').",
    zhCN: "分支名不合法（不能含空格、'..' 或以 '-' 开头）。",
    zhTW: "分支名不合法（不能含空格、'..' 或以 '-' 開頭）。",
  },
  "workspace.worktreeCreated": {
    en: "Switched to isolated worktree.",
    zhCN: "已切换至隔离 Worktree。",
    zhTW: "已切換至隔離 Worktree。",
  },
  "workspace.diffButton": {
    en: "Diff & Checkpoints",
    zhCN: "Diff 与检查点",
    zhTW: "Diff 與檢查點",
  },
  "workspace.drawerTitle": {
    en: "Workspace Diff & Checkpoints",
    zhCN: "工作区 Diff 与检查点",
    zhTW: "工作區 Diff 與檢查點",
  },
  "workspace.drawerSubtitle": {
    en: "Inspect uncommitted Git changes and safely roll back turn checkpoints",
    zhCN: "查看未提交的 Git 变更，并在需要时安全回退至历史检查点",
    zhTW: "檢視未提交的 Git 變更，並在需要時安全回退至歷史檢查點",
  },
  "workspace.tabDiff": {
    en: "Git Diff",
    zhCN: "Git Diff",
    zhTW: "Git Diff",
  },
  "workspace.tabCheckpoints": {
    en: "Checkpoints ({count})",
    zhCN: "检查点（{count}）",
    zhTW: "檢查點（{count}）",
  },
  "workspace.tabHooks": {
    en: "Hooks ({count})",
    zhCN: "钩子（{count}）",
    zhTW: "鉤子（{count}）",
  },
  "workspace.hooksEmpty": {
    en: "No global or repository lifecycle hooks configured.",
    zhCN: "尚未配置全局或仓库生命周期钩子。",
    zhTW: "尚未設定全域或倉庫生命週期鉤子。",
  },
  "workspace.hooksPendingTitle": {
    en: "Repository hooks require approval (.noexp/hooks.json)",
    zhCN: "仓库钩子需要确认（.noexp/hooks.json）",
    zhTW: "倉庫鉤子需要確認（.noexp/hooks.json）",
  },
  "workspace.hooksPendingDesc": {
    en: "Review all commands and the SHA-256 digest before enabling repository hooks. Any file modification revokes approval automatically.",
    zhCN: "启用仓库钩子前请核对全部命令与 SHA-256 摘要；文件发生任何改动后批准将自动失效。",
    zhTW: "啟用倉庫鉤子前請核對全部命令與 SHA-256 摘要；檔案發生任何變更後核准將自動失效。",
  },
  "workspace.hooksApproveButton": {
    en: "Approve Hooks",
    zhCN: "批准仓库钩子",
    zhTW: "核准倉庫鉤子",
  },
  "workspace.hooksApprovedNotice": {
    en: "Repository hooks approved for current SHA-256.",
    zhCN: "已批准当前 SHA-256 对应的仓库钩子。",
    zhTW: "已核准目前 SHA-256 對應的倉庫鉤子。",
  },
  "workspace.hooksSourceGlobal": {
    en: "Global",
    zhCN: "全局",
    zhTW: "全域",
  },
  "workspace.hooksApprovedBadge": {
    en: "Approved",
    zhCN: "已批准",
    zhTW: "已核准",
  },
  "workspace.hooksUnapprovedBadge": {
    en: "Unapproved",
    zhCN: "未批准",
    zhTW: "未核准",
  },
  "workspace.diffEmpty": {
    en: "Working tree has no uncommitted changes.",
    zhCN: "当前工作区没有未提交的变更。",
    zhTW: "目前工作區沒有未提交的變更。",
  },
  "workspace.changedFiles": {
    en: "{count} changed files",
    zhCN: "共 {count} 个变更文件",
    zhTW: "共 {count} 個變更檔案",
  },
  "workspace.checkpointLabelPlaceholder": {
    en: "Checkpoint label (e.g. Before refactor)…",
    zhCN: "检查点备注（如 重构前备份）…",
    zhTW: "檢查點備註（如 重構前備份）…",
  },
  "workspace.checkpointCreate": {
    en: "Save Checkpoint",
    zhCN: "保存检查点",
    zhTW: "儲存檢查點",
  },
  "workspace.checkpointCreated": {
    en: "Checkpoint saved.",
    zhCN: "检查点已保存。",
    zhTW: "檢查點已儲存。",
  },
  "workspace.checkpointEmpty": {
    en: "No turn checkpoints saved yet.",
    zhCN: "暂无保存的检查点。",
    zhTW: "尚無儲存的檢查點。",
  },
  "workspace.rollbackButton": {
    en: "Rollback",
    zhCN: "回退",
    zhTW: "回退",
  },
  "workspace.rollbackConfirmTitle": {
    en: "Restore workspace to this checkpoint?",
    zhCN: "确认将工作区回退到此检查点？",
    zhTW: "確認將工作區回退至此檢查點？",
  },
  "workspace.rollbackConfirmAction": {
    en: "Confirm Rollback",
    zhCN: "确认回退",
    zhTW: "確認回退",
  },
  "workspace.rollbackCancel": {
    en: "Cancel",
    zhCN: "取消",
    zhTW: "取消",
  },
  "workspace.rollbackDone": {
    en: "Workspace restored to checkpoint.",
    zhCN: "工作区已回退至检查点。",
    zhTW: "工作區已回退至檢查點。",
  },
  "workspace.contextFiles": {
    en: "Context: {files}",
    zhCN: "上下文：{files}",
    zhTW: "上下文：{files}",
  },
  "workspace.refresh": {
    en: "Refresh",
    zhCN: "刷新",
    zhTW: "重新整理",
  },
} satisfies Catalog;
