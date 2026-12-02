import type { Catalog } from "./types";

export const worktreeCleanupCatalog = {
  "worktreeCleanup.notice": {
    en: "{count} temporary Git worktree(s) from earlier tasks could not be removed at startup. They stay on disk or registered in Git until you remove them.",
    zhCN: "启动时有 {count} 个之前任务留下的临时 Git 工作树未能删除，在你手动删除之前，它们仍留在磁盘上或登记在 Git 中。",
    zhTW: "啟動時有 {count} 個先前任務留下的臨時 Git 工作樹未能刪除，在你手動刪除之前，它們仍留在磁碟上或登記在 Git 中。",
  },
  "worktreeCleanup.hint": {
    en: "In the repository each one belongs to, run git worktree unlock <path> if it is locked, then git worktree remove --force <path>, git worktree prune and git branch -D <branch>.",
    zhCN: "在它所属的仓库中：若已锁定，先运行 git worktree unlock <路径>，再运行 git worktree remove --force <路径>、git worktree prune 与 git branch -D <分支>。",
    zhTW: "在它所屬的儲存庫中：若已鎖定，先執行 git worktree unlock <路徑>，再執行 git worktree remove --force <路徑>、git worktree prune 與 git branch -D <分支>。",
  },
  "worktreeCleanup.unknown": {
    en: "Could not read whether the startup cleanup of temporary Git worktrees succeeded.",
    zhCN: "无法读取启动时临时 Git 工作树的清理结果。",
    zhTW: "無法讀取啟動時臨時 Git 工作樹的清理結果。",
  },
  "worktreeCleanup.repository": {
    en: "Repository: {path}",
    zhCN: "所属仓库：{path}",
    zhTW: "所屬儲存庫：{path}",
  },
  "worktreeCleanup.branch": {
    en: "Branch: {branch}",
    zhCN: "分支：{branch}",
    zhTW: "分支：{branch}",
  },
  "worktreeCleanup.notCheckedAgain": {
    en: "Git already removed this worktree's folder, so the app will not list this leftover again after a restart.",
    zhCN: "Git 已删除该工作树的文件夹，重启后应用不会再列出这项残留。",
    zhTW: "Git 已刪除該工作樹的資料夾，重新啟動後應用程式不會再列出這項殘留。",
  },
  "worktreeCleanup.step.scan": {
    en: "Could not read the folder of temporary worktrees",
    zhCN: "无法读取存放临时工作树的文件夹",
    zhTW: "無法讀取存放臨時工作樹的資料夾",
  },
  "worktreeCleanup.step.worktreeRemove": {
    en: "Git could not remove the worktree",
    zhCN: "Git 未能删除该工作树",
    zhTW: "Git 未能刪除該工作樹",
  },
  "worktreeCleanup.step.worktreePrune": {
    en: "Git could not clear its records of removed worktrees",
    zhCN: "Git 未能清理已删除工作树的登记",
    zhTW: "Git 未能清理已刪除工作樹的登記",
  },
  "worktreeCleanup.step.branchLookup": {
    en: "Could not check whether the worktree's branch exists",
    zhCN: "无法确认该工作树的分支是否存在",
    zhTW: "無法確認該工作樹的分支是否存在",
  },
  "worktreeCleanup.step.branchDelete": {
    en: "Git could not delete the worktree's branch",
    zhCN: "Git 未能删除该工作树的分支",
    zhTW: "Git 未能刪除該工作樹的分支",
  },
  "worktreeCleanup.step.directoryRemove": {
    en: "Could not delete the worktree's folder",
    zhCN: "未能删除该工作树的文件夹",
    zhTW: "未能刪除該工作樹的資料夾",
  },
} satisfies Catalog;
