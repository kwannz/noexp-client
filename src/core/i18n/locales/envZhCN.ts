import type { envEn } from "./envEn";

export const envZhCN: Record<keyof typeof envEn, string> = {
  "env.title": "环境",
  "env.local": "本地",
  "env.remote": "远程服务器",
  "env.connectServer": "连接远程服务器",
  "env.destination": "服务器：user@host[:port] 或 ~/.ssh/config 中的别名",
  "env.destinationSpaces": "服务器地址不能包含空格。",
  "env.destinationPort": "端口请写成 host:port，范围 1 到 65535。",
  "env.remoteDir": "远程文件夹",
  "env.remoteDirPlaceholder": "服务器上的绝对路径（可选）",
  "env.setRemoteDir": "设置",
  "env.keysFromConfig":
    "密钥、IdentityFile 与 ProxyJump 取自 ~/.ssh/config。noexp 从不询问或保存密码。首次连接或主机密钥变化时，会请你确认指纹。",
  "env.connecting": "正在连接…",
  "env.connect": "连接",
  "env.released": "已断开 {host}：已没有对话使用它，它的命令与端口转发已停止。",
  "env.releaseFailed": "对话已切换到本地，但断开服务器失败：{error}",
  "env.failedHint": "重连 5 分钟后已放弃。服务器可达后请点重试。",
  "env.stoppedHint": "你已断开此服务器。重新连接后才能使用。",
  "env.localPortSame": "本地端口（相同）",
  "env.deleteServerConfirm": "移除此服务器？",
  "env.remoteFilesReadOnly": "这里的远程文件为只读。从服务器读取的内容不可信。",
  "env.remoteNotReady": "{host} 未连接。请在环境切换器中重试。",
  "env.untrustedSource": "不可信的远程内容 · {source}",
  "env.remoteTerminalHint": "命令在 {host} 的远程文件夹中运行。有风险的命令在任何权限模式下都需要你确认。",
  "env.previewRefused": "端口 {port} 无法在预览中显示。",
};
