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
} satisfies Catalog;
