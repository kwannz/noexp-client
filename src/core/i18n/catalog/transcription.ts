import type { Catalog } from "./types";

// CREAO-15: Preview's offline transcription tool, run by whisper.cpp on this computer.
export const transcriptionCatalog = {
  "transcription.title": {
    en: "Offline transcription",
    zhCN: "离线转写",
    zhTW: "離線轉寫",
  },
  "transcription.help": {
    en: "Transcribed on this computer by {engine} with the model {model}; the audio is not uploaded. Clips up to {seconds} seconds.",
    zhCN: "由本机的 {engine} 使用模型 {model} 转写，音频不会上传。每段最长 {seconds} 秒。",
    zhTW: "由本機的 {engine} 使用模型 {model} 轉寫，音訊不會上傳。每段最長 {seconds} 秒。",
  },
  "transcription.checking": {
    en: "Looking for whisper.cpp on this computer…",
    zhCN: "正在查找本机的 whisper.cpp…",
    zhTW: "正在尋找本機的 whisper.cpp…",
  },
  "transcription.unavailable": {
    en: "Offline transcription is not available on this computer.",
    zhCN: "本机无法使用离线转写。",
    zhTW: "本機無法使用離線轉寫。",
  },
  "transcription.chooseFile": {
    en: "Choose audio file",
    zhCN: "选择音频文件",
    zhTW: "選擇音訊檔案",
  },
  "transcription.noFile": {
    en: "No audio file chosen.",
    zhCN: "尚未选择音频文件。",
    zhTW: "尚未選擇音訊檔案。",
  },
  "transcription.start": {
    en: "Transcribe",
    zhCN: "开始转写",
    zhTW: "開始轉寫",
  },
  "transcription.running": {
    en: "Transcribing…",
    zhCN: "正在转写…",
    zhTW: "正在轉寫…",
  },
  "transcription.result": {
    en: "Transcript (you can edit it)",
    zhCN: "转写结果（可编辑）",
    zhTW: "轉寫結果（可編輯）",
  },
  "transcription.addToDraft": {
    en: "Add to chat draft",
    zhCN: "加入对话草稿",
    zhTW: "加入對話草稿",
  },
  "transcription.added": {
    en: "Added to the end of the draft. Nothing was sent.",
    zhCN: "已加到草稿末尾，没有发送。",
    zhTW: "已加到草稿末尾，沒有傳送。",
  },
  "transcription.silent": {
    en: "No speech was recognized in this audio.",
    zhCN: "这段音频里没有识别到语音。",
    zhTW: "這段音訊中沒有辨識到語音。",
  },
  "transcription.tooLarge": {
    en: "The audio file is larger than {mib} MiB.",
    zhCN: "音频文件超过 {mib} MiB。",
    zhTW: "音訊檔案超過 {mib} MiB。",
  },
  "transcription.tooLong": {
    en: "The audio is longer than {seconds} seconds. Trim it and try again.",
    zhCN: "音频超过 {seconds} 秒，请剪短后重试。",
    zhTW: "音訊超過 {seconds} 秒，請剪短後重試。",
  },
  "transcription.noAudio": {
    en: "The file holds no audio.",
    zhCN: "这个文件里没有音频。",
    zhTW: "這個檔案中沒有音訊。",
  },
  "transcription.unreadable": {
    en: "This window cannot decode the audio file. Use a common format such as WAV, MP3 or M4A.",
    zhCN: "此窗口无法解码这个音频文件。请使用 WAV、MP3、M4A 等常见格式。",
    zhTW: "此視窗無法解碼這個音訊檔案。請使用 WAV、MP3、M4A 等常見格式。",
  },
} satisfies Catalog;
