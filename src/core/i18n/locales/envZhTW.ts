import type { envEn } from "./envEn";

export const envZhTW: Record<keyof typeof envEn, string> = {
  "env.title": "環境",
  "env.local": "本機",
  "env.remote": "遠端伺服器",
  "env.connectServer": "連線遠端伺服器",
  "env.destination": "伺服器：user@host[:port] 或 ~/.ssh/config 中的別名",
  "env.destinationSpaces": "伺服器位址不能包含空格。",
  "env.destinationPort": "連接埠請寫成 host:port，範圍 1 到 65535。",
  "env.remoteDir": "遠端資料夾",
  "env.remoteDirPlaceholder": "伺服器上的絕對路徑（選填）",
  "env.setRemoteDir": "設定",
  "env.keysFromConfig":
    "金鑰、IdentityFile 與 ProxyJump 取自 ~/.ssh/config。noexp 從不詢問或儲存密碼。首次連線或主機金鑰變更時，會請你確認指紋。",
  "env.connecting": "正在連線…",
  "env.connect": "連線",
  "env.released": "已中斷 {host}：已沒有對話使用它，它的指令與連接埠轉發已停止。",
  "env.releaseFailed": "對話已切換到本機，但中斷伺服器連線失敗：{error}",
  "env.failedHint": "重新連線 5 分鐘後已放棄。伺服器可連上後請點重試。",
  "env.stoppedHint": "你已中斷此伺服器。重新連線後才能使用。",
  "env.localPortSame": "本機連接埠（相同）",
  "env.deleteServerConfirm": "移除此伺服器？",
  "env.remoteFilesReadOnly": "這裡的遠端檔案為唯讀。從伺服器讀取的內容不可信。",
  "env.remoteNotReady": "{host} 未連線。請在環境切換器中重試。",
  "env.untrustedSource": "不可信的遠端內容 · {source}",
  "env.remoteTerminalHint": "指令在 {host} 的遠端資料夾中執行。有風險的指令在任何權限模式下都需要你確認。",
  "env.previewRefused": "連接埠 {port} 無法在預覽中顯示。",
};
