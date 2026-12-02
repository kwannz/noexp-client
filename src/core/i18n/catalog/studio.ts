import type { Catalog } from "./types";

export const studioCatalog = {
  "studio.title": {
    en: "Preview",
    zhCN: "预览",
    zhTW: "預覽",
  },
  "studio.newerVersion": {
    en: "A newer version is available",
    zhCN: "有较新版本",
    zhTW: "有較新版本",
  },
  "studio.viewVersion": {
    en: "View v{version}",
    zhCN: "查看 v{version}",
    zhTW: "查看 v{version}",
  },
  "studio.selectVersionAria": {
    en: "Select artifact version",
    zhCN: "选择作品版本",
    zhTW: "選擇作品版本",
  },
  "studio.noArtifact": {
    en: "No artifact selected",
    zhCN: "尚未选择作品",
    zhTW: "尚未選擇作品",
  },
  "studio.stage": {
    en: "Preview",
    zhCN: "舞台",
    zhTW: "預覽舞台",
  },
  "studio.viewportFull": {
    en: "Full canvas",
    zhCN: "自适应画布",
    zhTW: "全幅畫布",
  },
  "studio.viewportTablet": {
    en: "Tablet (768px)",
    zhCN: "平板视口 (768px)",
    zhTW: "平板檢視 (768px)",
  },
  "studio.viewportMobile": {
    en: "Mobile (390px)",
    zhCN: "手机视口 (390px)",
    zhTW: "手機檢視 (390px)",
  },
  "studio.reloadStage": {
    en: "Reload preview",
    zhCN: "重新加载舞台",
    zhTW: "重新載入舞台",
  },
  "studio.reloadAria": {
    en: "Reload preview",
    zhCN: "重新加载预览",
    zhTW: "重新載入預覽",
  },
  "studio.downloadHtml": {
    en: "Download HTML",
    zhCN: "下载 HTML",
    zhTW: "下載 HTML",
  },
  "studio.copyHtml": {
    en: "Copy standalone HTML",
    zhCN: "复制独立 HTML",
    zhTW: "複製獨立 HTML",
  },
  "studio.emptyTitle": {
    en: "Interactive Preview",
    zhCN: "交互式预览",
    zhTW: "互動式預覽",
  },
  "studio.emptyDescription": {
    en: "Any HTML, Three.js/WebGL 3D scene, SVG, or React component generated in chat renders right here across theme switches and browser sessions.",
    zhCN: "对话中生成的 HTML、Three.js/WebGL 3D 场景、SVG 或 React 组件都会在这里实时渲染，并在切换主题和浏览器空间时保持运行状态。",
    zhTW: "對話中產生的任何 HTML、Three.js/WebGL 3D 場景、SVG 或 React 元件都會直接在此即時渲染，且在切換主題與瀏覽器空間時保持運作狀態。",
  },
  "studio.console": {
    en: "Console ({summary})",
    zhCN: "控制台 ({summary})",
    zhTW: "主控台 ({summary})",
  },
  "studio.errorOne": {
    en: "{count} error",
    zhCN: "{count} 个错误",
    zhTW: "{count} 個錯誤",
  },
  "studio.errorOther": {
    en: "{count} errors",
    zhCN: "{count} 个错误",
    zhTW: "{count} 個錯誤",
  },
  "studio.warnOne": {
    en: "{count} warning",
    zhCN: "{count} 条警告",
    zhTW: "{count} 則警告",
  },
  "studio.warnOther": {
    en: "{count} warnings",
    zhCN: "{count} 条警告",
    zhTW: "{count} 則警告",
  },
  "studio.fixWithAi": {
    en: "Fix with AI",
    zhCN: "用 AI 修复",
    zhTW: "用 AI 修復",
  },
  "studio.fixErrorPrompt": {
    en: "The preview artifact threw this runtime error:\n```\n{error}\n```\nPlease fix it and return the updated complete artifact.",
    zhCN: "实时工作室中的作品抛出了以下运行时错误：\n```\n{error}\n```\n请修复该错误并返回更新后的完整可运行代码。",
    zhTW: "即時工作室中的作品發生以下執行時期錯誤：\n```\n{error}\n```\n請協助修復並回傳更新後的完整可執行程式碼。",
  },
  "studio.localPreviewBadge": {
    en: "Local server",
    zhCN: "本地服务",
    zhTW: "本機服務",
  },
  "studio.closeLocalPreview": {
    en: "Return to artifact",
    zhCN: "返回产物视图",
    zhTW: "返回產物檢視",
  },
  // CREAO-13: an SVG artifact exported as a PNG on this device.
  "studio.exportPng": {
    en: "Export PNG",
    zhCN: "导出 PNG",
    zhTW: "匯出 PNG",
  },
  "studio.exportPngFailed": {
    en: "PNG export failed: {reason}",
    zhCN: "PNG 导出失败：{reason}",
    zhTW: "PNG 匯出失敗：{reason}",
  },
  "studio.pngInvalidSvg": {
    en: "This artifact is not a valid SVG document.",
    zhCN: "这个作品不是有效的 SVG 文档。",
    zhTW: "這個作品不是有效的 SVG 文件。",
  },
  "studio.pngDecodeFailed": {
    en: "The browser could not draw this SVG as an image.",
    zhCN: "浏览器无法把这个 SVG 绘制为图片。",
    zhTW: "瀏覽器無法把這個 SVG 繪製為圖片。",
  },
  "studio.pngEncodeFailed": {
    en: "The browser could not encode the PNG.",
    zhCN: "浏览器无法编码 PNG。",
    zhTW: "瀏覽器無法編碼 PNG。",
  },
} satisfies Catalog;
