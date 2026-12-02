import type { Catalog } from "./types";

// CREAO-08: Preview's local video studio, which records images from this device into a video.
// CREAO-14: the video.ffmpeg* keys, for the MP4 export FFmpeg encodes when the window cannot record.
export const videoCatalog = {
  "video.title": {
    en: "Video studio",
    zhCN: "视频工作室",
    zhTW: "影片工作室",
  },
  "video.import": {
    en: "Add images",
    zhCN: "添加图片",
    zhTW: "新增圖片",
  },
  "video.empty": {
    en: "Add images from this device to start a sequence. They stay on this device.",
    zhCN: "添加本机上的图片，开始编排序列。图片不会离开本机。",
    zhTW: "新增本機上的圖片，開始編排序列。圖片不會離開本機。",
  },
  "video.preview": {
    en: "Play preview",
    zhCN: "播放预览",
    zhTW: "播放預覽",
  },
  "video.stop": {
    en: "Stop",
    zhCN: "停止",
    zhTW: "停止",
  },
  "video.export": {
    en: "Export video",
    zhCN: "导出视频",
    zhTW: "匯出影片",
  },
  "video.total": {
    en: "{seconds} s · {width} × {height}",
    zhCN: "{seconds} 秒 · {width} × {height}",
    zhTW: "{seconds} 秒 · {width} × {height}",
  },
  "video.importing": {
    en: "Reading images…",
    zhCN: "正在读取图片…",
    zhTW: "正在讀取圖片…",
  },
  "video.previewing": {
    en: "Playing the sequence…",
    zhCN: "正在播放序列…",
    zhTW: "正在播放序列…",
  },
  "video.exporting": {
    en: "Encoding on this device in real time. Keep this window visible.",
    zhCN: "正在本机实时编码。请保持此窗口可见。",
    zhTW: "正在本機即時編碼。請保持此視窗可見。",
  },
  "video.stopped": {
    en: "Stopped. No file was made, and the sequence is ready to edit.",
    zhCN: "已停止。没有生成文件，序列可以继续编辑。",
    zhTW: "已停止。沒有產生檔案，序列可以繼續編輯。",
  },
  "video.unsupported": {
    en: "This window cannot record video, so export is off. You can still arrange and preview the sequence.",
    zhCN: "此窗口无法录制视频，因此不能导出。仍可编排和预览序列。",
    zhTW: "此視窗無法錄製影片，因此無法匯出。仍可編排與預覽序列。",
  },
  "video.ffmpegChecking": {
    en: "This window cannot record video. Checking for FFmpeg on the computer running noexp…",
    zhCN: "此窗口无法录制视频。正在检查运行 noexp 的电脑上的 FFmpeg…",
    zhTW: "此視窗無法錄製影片。正在檢查執行 noexp 的電腦上的 FFmpeg…",
  },
  "video.ffmpegReady": {
    en: "This window cannot record video, so {name} ({codec}) on the computer running noexp encodes the MP4. Up to {images} images and {seconds} seconds.",
    zhCN: "此窗口无法录制视频，因此由运行 noexp 的电脑上的 {name}（{codec}）编码 MP4。最多 {images} 张图片、{seconds} 秒。",
    zhTW: "此視窗無法錄製影片，因此由執行 noexp 的電腦上的 {name}（{codec}）編碼 MP4。最多 {images} 張圖片、{seconds} 秒。",
  },
  "video.ffmpegExporting": {
    en: "Encoding with FFmpeg on the computer running noexp…",
    zhCN: "正在用运行 noexp 的电脑上的 FFmpeg 编码…",
    zhTW: "正在用執行 noexp 的電腦上的 FFmpeg 編碼…",
  },
  "video.ffmpegFallback": {
    en: "This window's recording failed, so FFmpeg on the computer running noexp encoded this video instead.",
    zhCN: "此窗口录制失败，因此改由运行 noexp 的电脑上的 FFmpeg 编码了这段视频。",
    zhTW: "此視窗錄製失敗，因此改由執行 noexp 的電腦上的 FFmpeg 編碼了這段影片。",
  },
  "video.unreadable": {
    en: "Could not read these images: {files}",
    zhCN: "无法读取这些图片：{files}",
    zhTW: "無法讀取這些圖片：{files}",
  },
  "video.keepVisible": {
    en: "Stopped because this window was hidden or stopped drawing, so the video would not keep the durations. No file was made. Keep the window visible and try again.",
    zhCN: "此窗口被隐藏或停止绘制，视频无法保持设定的时长，因此已停止，没有生成文件。请保持窗口可见后重试。",
    zhTW: "此視窗被隱藏或停止繪製，影片無法維持設定的時長，因此已停止，沒有產生檔案。請保持視窗可見後重試。",
  },
  "video.minDuration": {
    en: "Set each image's duration to at least 0.1 seconds.",
    zhCN: "每张图片的时长至少为 0.1 秒。",
    zhTW: "每張圖片的時長至少為 0.1 秒。",
  },
  "video.download": {
    en: "Download {name}",
    zhCN: "下载 {name}",
    zhTW: "下載 {name}",
  },
  "video.sequence": {
    en: "Image sequence",
    zhCN: "图片序列",
    zhTW: "圖片序列",
  },
  "video.duration": {
    en: "Duration in seconds for {name}",
    zhCN: "{name} 的时长（秒）",
    zhTW: "{name} 的時長（秒）",
  },
  "video.seconds": {
    en: "s",
    zhCN: "秒",
    zhTW: "秒",
  },
  "video.up": {
    en: "Move {name} earlier",
    zhCN: "将 {name} 前移",
    zhTW: "將 {name} 前移",
  },
  "video.down": {
    en: "Move {name} later",
    zhCN: "将 {name} 后移",
    zhTW: "將 {name} 後移",
  },
  "video.remove": {
    en: "Remove {name}",
    zhCN: "移除 {name}",
    zhTW: "移除 {name}",
  },
} satisfies Catalog;
