import type { Catalog } from "./types";

export const envCatalog = {
  "env.title": {
    en: "Environment",
    zhCN: "环境",
    zhTW: "環境",
  },
  "env.loadFailed": {
    en: "Couldn't load the environment",
    zhCN: "无法加载环境",
    zhTW: "無法載入環境",
  },
  "env.retryLoad": {
    en: "Retry",
    zhCN: "重试",
    zhTW: "重試",
  },
  "env.local": {
    en: "Local",
    zhCN: "本地",
    zhTW: "本機",
  },
  "env.remote": {
    en: "Remote servers",
    zhCN: "远程服务器",
    zhTW: "遠端伺服器",
  },
  "env.connectServer": {
    en: "Connect remote server",
    zhCN: "连接远程服务器",
    zhTW: "連線遠端伺服器",
  },
  "env.destination": {
    en: "Server: user@host[:port] or an ~/.ssh/config alias",
    zhCN: "服务器：user@host[:port] 或 ~/.ssh/config 中的别名",
    zhTW: "伺服器：user@host[:port] 或 ~/.ssh/config 中的別名",
  },
  "env.destinationSpaces": {
    en: "A server address cannot contain spaces.",
    zhCN: "服务器地址不能包含空格。",
    zhTW: "伺服器位址不能包含空格。",
  },
  "env.destinationPort": {
    en: "Write the port as host:port, from 1 to 65535.",
    zhCN: "端口请写成 host:port，范围 1 到 65535。",
    zhTW: "連接埠請寫成 host:port，範圍 1 到 65535。",
  },
  "env.remoteDir": {
    en: "Remote folder",
    zhCN: "远程文件夹",
    zhTW: "遠端資料夾",
  },
  "env.remoteDirPlaceholder": {
    en: "Absolute path on the server (optional)",
    zhCN: "服务器上的绝对路径（可选）",
    zhTW: "伺服器上的絕對路徑（選填）",
  },
  "env.setRemoteDir": {
    en: "Set",
    zhCN: "设置",
    zhTW: "設定",
  },
  "env.keysFromConfig": {
    en: "Keys, IdentityFile and ProxyJump come from ~/.ssh/config. noexp never asks for or stores a password. A first connection or a changed host key asks you to confirm the fingerprint.",
    zhCN: "密钥、IdentityFile 与 ProxyJump 取自 ~/.ssh/config。noexp 从不询问或保存密码。首次连接或主机密钥变化时，会请你确认指纹。",
    zhTW: "金鑰、IdentityFile 與 ProxyJump 取自 ~/.ssh/config。noexp 從不詢問或儲存密碼。首次連線或主機金鑰變更時，會請你確認指紋。",
  },
  "env.connecting": {
    en: "Connecting…",
    zhCN: "正在连接…",
    zhTW: "正在連線…",
  },
  "env.connect": {
    en: "Connect",
    zhCN: "连接",
    zhTW: "連線",
  },
  "env.released": {
    en: "Disconnected {host}: no conversation uses it now, so its commands and port forwards were stopped.",
    zhCN: "已断开 {host}：已没有对话使用它，它的命令与端口转发已停止。",
    zhTW: "已中斷 {host}：已沒有對話使用它，它的指令與連接埠轉發已停止。",
  },
  "env.releaseFailed": {
    en: "The conversation is now local, but disconnecting the server failed: {error}",
    zhCN: "对话已切换到本地，但断开服务器失败：{error}",
    zhTW: "對話已切換到本機，但中斷伺服器連線失敗：{error}",
  },
  "env.failedHint": {
    en: "Reconnecting gave up after 5 minutes. Retry when the server is reachable.",
    zhCN: "重连 5 分钟后已放弃。服务器可达后请点重试。",
    zhTW: "重新連線 5 分鐘後已放棄。伺服器可連上後請點重試。",
  },
  "env.stoppedHint": {
    en: "You disconnected this server. Connect it again to use it.",
    zhCN: "你已断开此服务器。重新连接后才能使用。",
    zhTW: "你已中斷此伺服器。重新連線後才能使用。",
  },
  "env.localPortSame": {
    en: "Local port (same)",
    zhCN: "本地端口（相同）",
    zhTW: "本機連接埠（相同）",
  },
  "env.deleteServerConfirm": {
    en: "Remove this server?",
    zhCN: "移除此服务器？",
    zhTW: "移除此伺服器？",
  },
  "env.remoteFilesReadOnly": {
    en: "Remote files are read-only here. Content read from the server is untrusted.",
    zhCN: "这里的远程文件为只读。从服务器读取的内容不可信。",
    zhTW: "這裡的遠端檔案為唯讀。從伺服器讀取的內容不可信。",
  },
  "env.remoteNotReady": {
    en: "{host} is not connected. Retry it from the environment switcher.",
    zhCN: "{host} 未连接。请在环境切换器中重试。",
    zhTW: "{host} 未連線。請在環境切換器中重試。",
  },
  "env.untrustedSource": {
    en: "Untrusted remote content · {source}",
    zhCN: "不可信的远程内容 · {source}",
    zhTW: "不可信的遠端內容 · {source}",
  },
  "env.remoteTerminalHint": {
    en: "Commands run on {host} in its remote folder. Risky commands always need your confirmation, in every permission mode.",
    zhCN: "命令在 {host} 的远程文件夹中运行。有风险的命令在任何权限模式下都需要你确认。",
    zhTW: "指令在 {host} 的遠端資料夾中執行。有風險的指令在任何權限模式下都需要你確認。",
  },
  "env.previewRefused": {
    en: "Port {port} cannot be shown in the preview.",
    zhCN: "端口 {port} 无法在预览中显示。",
    zhTW: "連接埠 {port} 無法在預覽中顯示。",
  },
} satisfies Catalog;
