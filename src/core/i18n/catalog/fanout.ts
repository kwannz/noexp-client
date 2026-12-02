import type { Catalog } from "./types";

export const fanoutCatalog = {
  "fanout.button": {
    en: "Compare agent results",
    zhCN: "对比代理结果",
    zhTW: "比較代理結果",
  },
  "fanout.title": {
    en: "Compare parallel agents",
    zhCN: "并行代理对比",
    zhTW: "平行代理比較",
  },
  "fanout.launcherDesc": {
    en: "Run the prompt in separate Git worktrees, each agent on the model you choose. Review the changes and merge the branch you choose.",
    zhCN: "各代理在独立 Git 工作树中用你选定的模型处理同一提示。你可以检查每份改动，并选择要合并的分支。",
    zhTW: "各代理在獨立 Git 工作樹中用你選定的模型處理同一提示。你可以檢查每份變更，並選擇要合併的分支。",
  },
  "fanout.agentModel": {
    en: "Agent {n} model",
    zhCN: "代理 {n} 的模型",
    zhTW: "代理 {n} 的模型",
  },
  "fanout.promptLabel": {
    en: "Prompt",
    zhCN: "任务提示词",
    zhTW: "任務提示詞",
  },
  "fanout.promptPlaceholder": {
    en: "Describe the change for each agent to work on.",
    zhCN: "描述要交给各代理的改动。",
    zhTW: "描述要交給各代理的變更。",
  },
  "fanout.workerCount": {
    en: "Number of agents",
    zhCN: "代理数量",
    zhTW: "代理數量",
  },
  "fanout.workerLabel": {
    en: "Agent {index}",
    zhCN: "代理 {index}",
    zhTW: "代理 {index}",
  },
  "fanout.start": {
    en: "Run Comparison",
    zhCN: "开始并行对比",
    zhTW: "開始並行對比",
  },
  "fanout.starting": {
    en: "Running in parallel...",
    zhCN: "并行执行中...",
    zhTW: "並行執行中...",
  },
  "fanout.cancel": {
    en: "Cancel",
    zhCN: "取消",
    zhTW: "取消",
  },
  "fanout.requiresGit": {
    en: "Select a Git workspace to run agents in separate worktrees.",
    zhCN: "请选择 Git 工作区，以便在独立工作树里运行各代理。",
    zhTW: "請選擇 Git 工作區，以便在獨立工作樹中執行各代理。",
  },
  "fanout.mergeSelected": {
    en: "Merge Selected",
    zhCN: "合并当前候选",
    zhTW: "合併目前候選",
  },
  "fanout.merging": {
    en: "Merging...",
    zhCN: "正在合并...",
    zhTW: "正在合併...",
  },
  "fanout.discardAll": {
    en: "Discard All",
    zhCN: "全部丢弃",
    zhTW: "全部丟棄",
  },
  "fanout.discarding": {
    en: "Discarding...",
    zhCN: "正在清理...",
    zhTW: "正在清理...",
  },
  "fanout.replyHeading": {
    en: "Agent reply",
    zhCN: "代理回复",
    zhTW: "代理回覆",
  },
  "fanout.noReply": {
    en: "No text reply produced.",
    zhCN: "该分支未产生文本回复。",
    zhTW: "此分支未產生文字回覆。",
  },
  "fanout.diffHeading": {
    en: "Git Diff ({count} file(s))",
    zhCN: "Git 差异（{count} 个文件）",
    zhTW: "Git 差異（{count} 個檔案）",
  },
  "fanout.noDiff": {
    en: "No file changes on this branch.",
    zhCN: "该分支没有文件改动。",
    zhTW: "此分支沒有檔案改動。",
  },
  "fanout.tokensLabel": {
    en: "{tokens} tok",
    zhCN: "{tokens} tok",
    zhTW: "{tokens} tok",
  },
  "fanout.tokensUnavailable": {
    en: "—",
    zhCN: "—",
    zhTW: "—",
  },
  "fanout.durationLabel": {
    en: "{duration}",
    zhCN: "{duration}",
    zhTW: "{duration}",
  },
  "fanout.status.pending": {
    en: "Pending",
    zhCN: "等待中",
    zhTW: "等待中",
  },
  "fanout.status.running": {
    en: "Running",
    zhCN: "运行中",
    zhTW: "執行中",
  },
  "fanout.status.completed": {
    en: "Ready",
    zhCN: "就绪",
    zhTW: "就緒",
  },
  "fanout.status.incomplete": {
    en: "Incomplete",
    zhCN: "未完成",
    zhTW: "未完成",
  },
  "fanout.status.unverified": {
    en: "Unverified",
    zhCN: "未校验",
    zhTW: "未校驗",
  },
  "fanout.status.passed": {
    en: "Passed",
    zhCN: "通过",
    zhTW: "通過",
  },
  "fanout.status.failed": {
    en: "Failed",
    zhCN: "失败",
    zhTW: "失敗",
  },
  "fanout.status.cancelled": {
    en: "Cancelled",
    zhCN: "已取消",
    zhTW: "已取消",
  },
  "fanout.status.interrupted": {
    en: "Interrupted",
    zhCN: "已中断",
    zhTW: "已中斷",
  },
  "fanout.status.merged": {
    en: "Merged",
    zhCN: "已合并",
    zhTW: "已合併",
  },
  "fanout.status.conflict": {
    en: "Conflict",
    zhCN: "存在冲突",
    zhTW: "存在衝突",
  },
  "fanout.status.merge_failed": {
    en: "Merge Failed",
    zhCN: "合并失败",
    zhTW: "合併失敗",
  },
  "fanout.status.discarded": {
    en: "Discarded",
    zhCN: "已丢弃",
    zhTW: "已丟棄",
  },
  "fanout.conflictBanner": {
    en: "Merge conflict detected. Changes were NOT overwritten or auto-resolved. Conflicting files: {files}",
    zhCN: "检测到合并冲突，未自动覆写或解决。冲突文件：{files}",
    zhTW: "偵測到合併衝突，未自動覆寫或解決。衝突檔案：{files}",
  },
  "fanout.mergeFailedBanner": {
    en: "Merge failed: {reason}",
    zhCN: "合并失败：{reason}",
    zhTW: "合併失敗：{reason}",
  },
  "fanout.mergedBanner": {
    en: "Merged selected candidate into workspace and cleaned up all temporary worktrees.",
    zhCN: "已将所选候选合并至工作区，并彻底清理全部临时工作树与分支。",
    zhTW: "已將所選候選合併至工作區，並徹底清理全部暫存工作樹與分支。",
  },
  "fanout.interruptedBanner": {
    en: "Comparison was interrupted by restart. Inspect partial results or discard all temporary branches.",
    zhCN: "并行对比因重启而中断。可查看部分结果或全部丢弃以清理临时分支。",
    zhTW: "並行對比因重新啟動而中斷。可檢視部分結果或全部丟棄以清理暫存分支。",
  },
  "fanout.emptySession": {
    en: "No active parallel comparison.",
    zhCN: "当前没有进行中的并行对比。",
    zhTW: "目前沒有進行中的並行對比。",
  },
  "fanout.loadFailed": {
    en: "Could not read this task's parallel comparison: {reason}",
    zhCN: "无法读取此任务的并行对比：{reason}",
    zhTW: "無法讀取此任務的並行對比：{reason}",
  },
  "fanout.lateActionFailed": {
    en: "A merge or discard of this comparison failed after you left this task: {reason}",
    zhCN: "离开此任务后，这次并行对比的合并或丢弃失败了：{reason}",
    zhTW: "離開此任務後，這次並行對比的合併或丟棄失敗了：{reason}",
  },
  "fanout.retry": {
    en: "Retry",
    zhCN: "重试",
    zhTW: "重試",
  },
  "fanout.discardedNotice": {
    en: "The comparison was discarded. Running agents were stopped and their temporary branches removed.",
    zhCN: "已丢弃这次并行对比。运行中的代理已停止，临时分支已删除。",
    zhTW: "已丟棄這次並行對比。執行中的代理已停止，暫存分支已刪除。",
  },
  "fanout.keepsRunning": {
    en: "Agents keep running if you close this window. Follow them in Review.",
    zhCN: "关闭此窗口后代理会继续运行，可在“改动审查”中查看进度。",
    zhTW: "關閉此視窗後代理會繼續執行，可在「改動審查」中查看進度。",
  },
} satisfies Catalog;
