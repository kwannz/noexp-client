import type { Catalog } from "./types";

export const sshCatalog = {
  "ssh.startReadOnly": {
    en: "Start in Read-Only Mode",
    zhCN: "默认以只读模式启动",
    zhTW: "預設以唯讀模式啟動",
  },
  "ssh.startReadOnlyAria": {
    en: "Start in read-only mode",
    zhCN: "默认以只读模式启动",
    zhTW: "預設以唯讀模式啟動",
  },
  "ssh.status.connected": {
    en: "connected",
    zhCN: "已连接",
    zhTW: "已連線",
  },
  "ssh.status.disconnected": {
    en: "Offline",
    zhCN: "离线",
    zhTW: "離線",
  },
  "ssh.deleteHost": {
    en: "Delete host",
    zhCN: "删除主机",
    zhTW: "刪除主機",
  },
  "ssh.toggleReadOnlyAria": {
    en: "Toggle SSH read-only mode",
    zhCN: "切换 SSH 只读模式",
    zhTW: "切換 SSH 唯讀模式",
  },
  "ssh.readOnly": {
    en: "Read-Only",
    zhCN: "只读模式",
    zhTW: "唯讀模式",
  },
  "ssh.readWrite": {
    en: "Read-Write (asks on risky commands)",
    zhCN: "读写模式（高危命令将请求审批）",
    zhTW: "讀寫模式（高風險指令將要求核准）",
  },
  "ssh.status.directAvailable": {
    en: "Available",
    zhCN: "可用",
    zhTW: "可用",
  },
  "ssh.status.connecting": {
    en: "Connecting",
    zhCN: "连接中",
    zhTW: "連線中",
  },
  "ssh.status.reconnecting": {
    en: "Reconnecting",
    zhCN: "正在重连",
    zhTW: "正在重連",
  },
  "ssh.status.failed": {
    en: "Connection failed",
    zhCN: "连接失败",
    zhTW: "連線失敗",
  },
  "ssh.status.stopped": {
    en: "Stopped",
    zhCN: "已停止",
    zhTW: "已停止",
  },
  "ssh.reconnectingAttempt": {
    en: "Reconnecting (attempt {attempt})",
    zhCN: "正在重连（第 {attempt} 次）",
    zhTW: "正在重連（第 {attempt} 次）",
  },
  "ssh.retryConnect": {
    en: "Retry",
    zhCN: "重试连接",
    zhTW: "重試連線",
  },
  "ssh.portForwards.title": {
    en: "Port Forwards",
    zhCN: "端口转发",
    zhTW: "連接埠轉發",
  },
  "ssh.portForwards.localPort": {
    en: "Local port",
    zhCN: "本地端口",
    zhTW: "本機連接埠",
  },
  "ssh.portForwards.remotePort": {
    en: "Remote port",
    zhCN: "远端端口",
    zhTW: "遠端連接埠",
  },
  "ssh.portForwards.add": {
    en: "Forward",
    zhCN: "添加转发",
    zhTW: "新增轉發",
  },
  "ssh.portForwards.empty": {
    en: "No active port forwards on this host.",
    zhCN: "该主机暂无活动端口转发。",
    zhTW: "此主機目前沒有啟用的連接埠轉發。",
  },
  "ssh.portForwards.sessionOnly": {
    en: "Forwards last until you disconnect or close noexp; they are not restored on the next start.",
    zhCN: "转发在断开连接或关闭 noexp 时结束，下次启动不会恢复。",
    zhTW: "轉發在中斷連線或關閉 noexp 時結束，下次啟動不會恢復。",
  },
  "ssh.portForwards.openPreview": {
    en: "Open in Preview",
    zhCN: "在预览打开",
    zhTW: "在預覽開啟",
  },
  "ssh.portForwards.cancel": {
    en: "Cancel forward",
    zhCN: "取消转发",
    zhTW: "取消轉發",
  },
  "ssh.portForwards.forwardedToast": {
    en: "Forwarded 127.0.0.1:{localPort} -> localhost:{remotePort}",
    zhCN: "已转发 127.0.0.1:{localPort} -> localhost:{remotePort}",
    zhTW: "已轉發 127.0.0.1:{localPort} -> localhost:{remotePort}",
  },
  "ssh.directAvailableHint": {
    en: "Direct per-command connection on this platform (no persistent background socket needed).",
    zhCN: "当前平台按命令直连执行（无需常驻后台复用套接字）。",
    zhTW: "目前平台依指令直連執行（無需常駐背景複用 Socket）。",
  },
  "ssh.cancelledRemoteNotice": {
    en: "Stopped waiting — the remote command may still be running.",
    zhCN: "已停止等待，远端命令可能仍在运行。",
    zhTW: "已停止等待，遠端指令可能仍在執行。",
  },
} satisfies Catalog;
