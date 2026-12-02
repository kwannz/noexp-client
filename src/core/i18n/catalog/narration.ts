import type { Catalog } from "./types";

// CREAO-09: Preview's narration tool, rendered by this computer's speech engine.
export const narrationCatalog = {
  "narration.title": {
    en: "Narration",
    zhCN: "配音",
    zhTW: "配音",
  },
  "narration.fromReply": {
    en: "Narrate this reply",
    zhCN: "为这条回复配音",
    zhTW: "為這則回覆配音",
  },
  "narration.script": {
    en: "Narration script",
    zhCN: "配音文稿",
    zhTW: "配音文稿",
  },
  "narration.help": {
    en: "Rendered on this computer by its speech engine ({engine}) with its default voice. Code blocks and Markdown symbols from the reply are left out.",
    zhCN: "由本机的语音引擎（{engine}）用默认语音生成。回复里的代码块和 Markdown 符号不会朗读。",
    zhTW: "由本機的語音引擎（{engine}）以預設語音產生。回覆中的程式碼區塊與 Markdown 符號不會朗讀。",
  },
  "narration.checking": {
    en: "Looking for this computer's speech engine…",
    zhCN: "正在查找本机的语音引擎…",
    zhTW: "正在尋找本機的語音引擎…",
  },
  "narration.unavailable": {
    en: "This computer has no speech engine that can render narration.",
    zhCN: "本机没有可用于生成配音的语音引擎。",
    zhTW: "本機沒有可用來產生配音的語音引擎。",
  },
  "narration.count": {
    en: "{count} / {max} characters",
    zhCN: "{count} / {max} 字",
    zhTW: "{count} / {max} 字",
  },
  "narration.tooLong": {
    en: "Shorten the script to {max} characters or fewer.",
    zhCN: "请把文稿缩短到 {max} 字以内。",
    zhTW: "請將文稿縮短至 {max} 字以內。",
  },
  "narration.empty": {
    en: "The script is empty. Write what should be read aloud.",
    zhCN: "文稿为空，请写下要朗读的内容。",
    zhTW: "文稿為空，請寫下要朗讀的內容。",
  },
  "narration.render": {
    en: "Render audio",
    zhCN: "生成音频",
    zhTW: "產生音訊",
  },
  "narration.rendering": {
    en: "Rendering…",
    zhCN: "正在生成…",
    zhTW: "正在產生…",
  },
  "narration.audio": {
    en: "Narration audio",
    zhCN: "配音音频",
    zhTW: "配音音訊",
  },
  "narration.download": {
    en: "Download WAV",
    zhCN: "下载 WAV",
    zhTW: "下載 WAV",
  },
} satisfies Catalog;
