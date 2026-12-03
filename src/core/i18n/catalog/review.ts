import type { Catalog } from "./types";

export const reviewCatalog = {
  "review.tabTitle": {
    en: "Review",
    zhCN: "改动审查",
    zhTW: "改動審查",
  },
  "review.scopeWorkingTree": {
    en: "Working tree",
    zhCN: "工作区改动",
    zhTW: "工作區改動",
  },
  "review.scopeThisTurn": {
    en: "This turn",
    zhCN: "这一轮",
    zhTW: "這一輪",
  },
  "review.scopeConversation": {
    en: "Conversation",
    zhCN: "整个对话",
    zhTW: "整個對話",
  },
  "review.refresh": {
    en: "Refresh",
    zhCN: "刷新",
    zhTW: "重新整理",
  },
  "review.selectCheckpoint": {
    en: "Select checkpoint",
    zhCN: "选择存档点",
    zhTW: "選擇存檔點",
  },
  "review.latestTurnCheckpoint": {
    en: "Latest turn checkpoint",
    zhCN: "最新一轮存档点",
    zhTW: "最新一輪存檔點",
  },
  "review.rollbackToTurn": {
    en: "Rollback before turn",
    zhCN: "退回到本轮前",
    zhTW: "退回到本輪前",
  },
  "review.alsoTruncateChat": {
    en: "Also truncate chat",
    zhCN: "同时截断对话",
    zhTW: "同時截斷對話",
  },
  "review.confirmRollback": {
    en: "Confirm rollback",
    zhCN: "确认退回",
    zhTW: "確認退回",
  },
  "review.filesChanged": {
    en: "{count} file(s) changed",
    zhCN: "已改动 {count} 个文件",
    zhTW: "已改動 {count} 個檔案",
  },
  "review.sendToAgent": {
    en: "Send to agent ({count})",
    zhCN: "发给助手（{count}）",
    zhTW: "發給助手（{count}）",
  },
  "review.revertFile": {
    en: "Revert this file",
    zhCN: "退回这个文件",
    zhTW: "退回這個檔案",
  },
  "review.confirmRevert": {
    en: "Confirm revert",
    zhCN: "确认退回",
    zhTW: "確認退回",
  },
  "review.binaryOrModeOnly": {
    en: "No textual diff hunks (binary or file-mode change).",
    zhCN: "无文本差异块（二进制或文件权限改动）。",
    zhTW: "無文字差異區塊（二進位或檔案權限改動）。",
  },
  "review.untrackedFileHint": {
    en: "New untracked file (open in Files to view contents).",
    zhCN: "新建的未跟踪文件（可在文件中打开查看内容）。",
    zhTW: "新建的未追蹤檔案（可在檔案中開啟檢視內容）。",
  },
  "review.clickLineToAnnotate": {
    en: "Click to annotate this line (Shift+click for range)",
    zhCN: "点击为该行添加批注（按住 Shift 点击可选范围）",
    zhTW: "點擊為該行新增批註（按住 Shift 點擊可選範圍）",
  },
  "review.annotateSelection": {
    en: "Annotate {path}:{lines}",
    zhCN: "批注 {path}:{lines}",
    zhTW: "批註 {path}:{lines}",
  },
  "review.shiftClickRangeHint": {
    en: "Shift+click to extend range",
    zhCN: "按住 Shift 点击可扩展行范围",
    zhTW: "按住 Shift 點擊可擴展行範圍",
  },
  "review.annotationPlaceholder": {
    en: "Write your review feedback for the assistant...",
    zhCN: "写下你给助手的修改建议……",
    zhTW: "寫下你給助手的修改建議……",
  },
  "review.addAnnotation": {
    en: "Add note",
    zhCN: "暂存批注",
    zhTW: "暫存批註",
  },
  "review.removeAnnotation": {
    en: "Remove annotation",
    zhCN: "删除批注",
    zhTW: "刪除批註",
  },
  "review.noWorkspaceTitle": {
    en: "No workspace bound",
    zhCN: "尚未绑定工作区",
    zhTW: "尚未綁定工作區",
  },
  "review.noWorkspaceBody": {
    en: "Bind a local directory above to review changes and checkpoints.",
    zhCN: "请在上方绑定本地目录以查看改动审查与存档点。",
    zhTW: "請在上方綁定本地目錄以檢視改動審查與存檔點。",
  },
  "review.notGitTitle": {
    en: "Not a Git repository",
    zhCN: "当前目录不是 Git 仓库",
    zhTW: "目前目錄不是 Git 倉庫",
  },
  "review.notGitBody": {
    en: "Diff review, checkpoints, and commits require a Git repository. Initialize Git here to start per-turn checkpoints; no commit is created.",
    zhCN: "改动审查、存档点与提交功能需要 Git 仓库支持。在这里初始化 Git 后开始建立每轮存档点，不会创建提交。",
    zhTW: "改動審查、存檔點與提交功能需要 Git 倉庫支援。在這裡初始化 Git 後開始建立每輪存檔點，不會建立提交。",
  },
  "review.emptyDiffTitle": {
    en: "No changes in this scope",
    zhCN: "当前范围没有改动",
    zhTW: "目前範圍沒有改動",
  },
  "review.emptyDiffBody": {
    en: "Working tree matches the selected checkpoint.",
    zhCN: "工作区内容与所选存档点一致。",
    zhTW: "工作區內容與所選存檔點一致。",
  },
  "review.commitSubjectPlaceholder": {
    en: "Commit subject (required)",
    zhCN: "提交标题（必填）",
    zhTW: "提交標題（必填）",
  },
  "review.commitBodyPlaceholder": {
    en: "Optional commit description...",
    zhCN: "可选提交说明……",
    zhTW: "可選提交說明……",
  },
  "review.generateCommitMessage": {
    en: "Generate message",
    zhCN: "生成说明",
    zhTW: "產生說明",
  },
  "review.commitDraftReady": {
    en: "Draft generated via {model}",
    zhCN: "已由 {model} 生成提交说明",
    zhTW: "已由 {model} 產生提交說明",
  },
  "review.commitButton": {
    en: "Commit ({count})",
    zhCN: "提交（{count}）",
    zhTW: "提交（{count}）",
  },
  "review.commitSuccess": {
    en: "Committed {sha}",
    zhCN: "已提交 {sha}",
    zhTW: "已提交 {sha}",
  },
  "review.pushButton": {
    en: "Push",
    zhCN: "推送",
    zhTW: "推送",
  },
  "review.openInFiles": {
    en: "Open in Files",
    zhCN: "在文件中打开",
    zhTW: "在檔案中開啟",
  },
  "review.commitNothingToCommit": {
    en: "No changes to commit",
    zhCN: "暂无待提交改动",
    zhTW: "暫無待提交改動",
  },
  "review.diffTruncated": {
    en: "Diff output was truncated at 512 KiB; open the file to view all lines.",
    zhCN: "差异内容已在 512 KiB 处截断；请在文件中打开查看完整内容。",
    zhTW: "差異內容已在 512 KiB 處截斷；請在檔案中開啟檢視完整內容。",
  },
  "review.clickLineToQuoteOrAnnotate": {
    en: "Click line number to quote or annotate (Shift+click for range)",
    zhCN: "点击行号可引用或批注（按住 Shift 点击可选范围）",
    zhTW: "點擊行號可引用或批註（按住 Shift 點擊可選範圍）",
  },
  "review.statusAdded": {
    en: "Added",
    zhCN: "新增",
    zhTW: "新增",
  },
  "review.statusModified": {
    en: "Modified",
    zhCN: "修改",
    zhTW: "修改",
  },
  "review.statusDeleted": {
    en: "Deleted",
    zhCN: "删除",
    zhTW: "刪除",
  },
  "review.statusRenamed": {
    en: "Renamed",
    zhCN: "重命名",
    zhTW: "重新命名",
  },
  "review.statusCopied": {
    en: "Copied",
    zhCN: "复制",
    zhTW: "複製",
  },
  "review.statusUntracked": {
    en: "Untracked",
    zhCN: "未跟踪",
    zhTW: "未追蹤",
  },
  "review.statusChanged": {
    en: "Changed",
    zhCN: "变更",
    zhTW: "變更",
  },
} satisfies Catalog;
