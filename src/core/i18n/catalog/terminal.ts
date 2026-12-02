import type { Catalog } from "./types";

export const terminalCatalog = {
  "terminal.title": {
    en: "Local Terminal",
    zhCN: "受管本地终端",
    zhTW: "受管本機終端",
  },
  "terminal.noWorkspace": {
    en: "No workspace bound — commands run in default directory",
    zhCN: "未绑定工作区 — 命令将在默认目录执行",
    zhTW: "未綁定工作區 — 命令將在預設目錄執行",
  },
  "terminal.commandPlaceholder": {
    en: "Run a local shell command and press Enter…",
    zhCN: "输入本地命令并按回车执行…",
    zhTW: "輸入本機命令並按 Enter 執行…",
  },
  "terminal.runButton": {
    en: "Run",
    zhCN: "执行",
    zhTW: "執行",
  },
  "terminal.stopButton": {
    en: "Stop",
    zhCN: "停止",
    zhTW: "停止",
  },
  "terminal.stopFoundNothing": {
    en: "Nothing was stopped: the app has no running command for this entry. It may have already finished.",
    zhCN: "没有停止任何命令：应用里没有这条记录对应的运行中命令，它可能已经结束。",
    zhTW: "沒有停止任何命令：應用程式裡沒有這筆紀錄對應的執行中命令，它可能已經結束。",
  },
  "terminal.clearButton": {
    en: "Clear",
    zhCN: "清空",
    zhTW: "清空",
  },
  "terminal.empty": {
    en: "Run a command below to inspect live stdout/stderr output.",
    zhCN: "在下方输入命令以查看实时 stdout/stderr 流式输出。",
    zhTW: "在下方輸入命令以檢視即時 stdout/stderr 串流輸出。",
  },
  "terminal.runningBadge": {
    en: "Running",
    zhCN: "运行中",
    zhTW: "執行中",
  },
  "terminal.cancelledBadge": {
    en: "Cancelled",
    zhCN: "已取消",
    zhTW: "已取消",
  },
  "terminal.exitCode": {
    en: "Exit {code}",
    zhCN: "退出码 {code}",
    zhTW: "結束碼 {code}",
  },
  "terminal.viewFullOutput": {
    en: "View full stored output",
    zhCN: "查看完整已保存输出",
    zhTW: "檢視完整已儲存輸出",
  },
  "terminal.hideFullOutput": {
    en: "Hide full output",
    zhCN: "收起完整输出",
    zhTW: "收起完整輸出",
  },
  "terminal.openAddress": {
    en: "Open in ego lite",
    zhCN: "在 ego lite 中打开",
    zhTW: "在 ego lite 中開啟",
  },
  "terminal.openAddressInPreview": {
    en: "Open in preview",
    zhCN: "在预览中打开",
    zhTW: "在預覽中開啟",
  },
  "terminal.browserBusy": {
    en: "This conversation's ego lite session is busy. Open the address again when it finishes.",
    zhCN: "这个对话的浏览会话正在运行。结束后可再次打开这个地址。",
    zhTW: "這個對話的瀏覽會話正在執行。結束後可再次開啟這個網址。",
  },
  "terminal.loadingOutput": {
    en: "Loading stored output…",
    zhCN: "正在加载已保存输出…",
    zhTW: "正在載入已儲存輸出…",
  },
} satisfies Catalog;
