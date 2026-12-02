import type { Catalog } from "./types";

// CREAO-05: local slide decks in Preview.
export const slidesCatalog = {
  "slides.title": {
    en: "Slide deck",
    zhCN: "幻灯片",
    zhTW: "投影片",
  },
  "slides.theme": {
    en: "Slide theme",
    zhCN: "幻灯片主题",
    zhTW: "投影片主題",
  },
  "slides.paper": {
    en: "Paper",
    zhCN: "纸",
    zhTW: "紙",
  },
  "slides.ink": {
    en: "Ink",
    zhCN: "墨",
    zhTW: "墨",
  },
  "slides.prev": {
    en: "Previous slide",
    zhCN: "上一页",
    zhTW: "上一頁",
  },
  "slides.next": {
    en: "Next slide",
    zhCN: "下一页",
    zhTW: "下一頁",
  },
  "slides.outline": {
    en: "Slide outline",
    zhCN: "幻灯片大纲",
    zhTW: "投影片大綱",
  },
  "slides.help": {
    en: "Start each page with its title. Enter --- on a line by itself to start the next page. Edits are saved on this device.",
    zhCN: "每页第一行写标题，另起一行输入 --- 即可分页。修改保存在当前设备。",
    zhTW: "每頁第一行寫標題，另起一行輸入 --- 即可分頁。變更儲存在目前裝置。",
  },
  "slides.import": {
    en: "Append outline",
    zhCN: "追加大纲",
    zhTW: "附加大綱",
  },
  "slides.fileLimit": {
    en: "Choose a text file up to 256 KiB.",
    zhCN: "请选择不超过 256 KiB 的文本文件。",
    zhTW: "請選擇不超過 256 KiB 的文字檔。",
  },
  "slides.toChat": {
    en: "Draft in chat",
    zhCN: "在对话中起草",
    zhTW: "在對話中起草",
  },
  "slides.modelRequest": {
    en: "Create a presentation on my topic. Return a fenced code block marked slides. Start each page with a title, put concise supporting text on the following lines, and separate pages with --- on its own line. Use the following notes or ask me for my topic.",
    zhCN: "请为我的主题起草演示文稿，回复一个标记为 slides 的围栏代码块。每页首行写标题，其后写简洁正文，页与页之间另起一行写 ---。参考下方材料，如果没有材料请先询问主题。",
    zhTW: "請為我的主題起草簡報，回覆一個標記為 slides 的圍欄程式碼區塊。每頁首行寫標題，其後寫簡潔正文，頁與頁之間另起一行寫 ---。請參考下方資料，若沒有資料請先詢問主題。",
  },
  "slides.export": {
    en: "Export",
    zhCN: "导出",
    zhTW: "匯出",
  },
  "slides.overflow": {
    en: "Page {page} has too much text for the preview or PDF. Divide it with ---.",
    zhCN: "第 {page} 页文字超出预览和 PDF 版面，请用 --- 分页。",
    zhTW: "第 {page} 頁文字超出預覽與 PDF 版面，請用 --- 分頁。",
  },
  "slides.previewError": {
    en: "This device could not display the slide preview.",
    zhCN: "当前设备无法显示幻灯片预览。",
    zhTW: "目前裝置無法顯示投影片預覽。",
  },
  "slides.storageError": {
    en: "Local draft storage is unavailable. Download the MD file to keep your changes.",
    zhCN: "本地草稿存储不可用。请下载 MD 文件保留修改。",
    zhTW: "本機草稿儲存無法使用。請下載 MD 檔案保留變更。",
  },
  "slides.notKept": {
    en: "This deck does not come from a chat message, so edits are not kept on this device. Download the MD file to keep them.",
    zhCN: "这份幻灯片不来自对话消息，修改不会保存在本设备上。请下载 MD 文件保留修改。",
    zhTW: "這份投影片不是來自對話訊息，變更不會保存在本裝置上。請下載 MD 檔案保留變更。",
  },
  "slides.exportError": {
    en: "Export failed.",
    zhCN: "导出失败。",
    zhTW: "匯出失敗。",
  },
  "slides.fromReply": {
    en: "Turn this reply into slides",
    zhCN: "将这条回复做成幻灯片",
    zhTW: "將這則回覆製成投影片",
  },
} satisfies Catalog;
