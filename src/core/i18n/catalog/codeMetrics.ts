import type { Catalog } from "./types";

export const codeMetricsCatalog = {
  "codeMetrics.refresh": {
    en: "Scan Now",
    zhCN: "重新扫描",
    zhTW: "重新掃描",
  },
  "codeMetrics.totalLoc": {
    en: "Total LOC",
    zhCN: "总代码行数",
    zhTW: "總程式碼行數",
  },
  "codeMetrics.totalFiles": {
    en: "{count} source files",
    zhCN: "共 {count} 个源文件",
    zhTW: "共 {count} 個原始檔",
  },
  "codeMetrics.rustLoc": {
    en: "Rust LOC",
    zhCN: "Rust 行数",
    zhTW: "Rust 行數",
  },
  "codeMetrics.tsLoc": {
    en: "TypeScript LOC",
    zhCN: "TypeScript 行数",
    zhTW: "TypeScript 行數",
  },
  "codeMetrics.testLoc": {
    en: "Test LOC",
    zhCN: "测试代码行数",
    zhTW: "測試程式碼行數",
  },
  "codeMetrics.kernelTotal": {
    en: "Kernel Lines",
    zhCN: "Kernel 总行数",
    zhTW: "Kernel 總行數",
  },
  "codeMetrics.kernelLines": {
    en: "{loc} lines",
    zhCN: "{loc} 行",
    zhTW: "{loc} 行",
  },
  "codeMetrics.maxFile": {
    en: "Largest File (excl. Kernel)",
    zhCN: "最大单文件（不含 Kernel）",
    zhTW: "最大單檔（不含 Kernel）",
  },
  "codeMetrics.maxFileLimit": {
    en: "{loc} / 1,000 lines",
    zhCN: "{loc} / 1,000 行",
    zhTW: "{loc} / 1,000 行",
  },
  "codeMetrics.completeness": {
    en: "Delivery Completeness",
    zhCN: "进度完整度",
    zhTW: "進度完整度",
  },
  "codeMetrics.locBreakdown": {
    en: "Codebase LOC Distribution",
    zhCN: "代码行数分布",
    zhTW: "程式碼行數分佈",
  },
  "codeMetrics.reuseTitle": {
    en: "Top Shared Modules by Import Reuse",
    zhCN: "公共模块复用热度排行",
    zhTW: "公共模組複用熱度排行",
  },
  "codeMetrics.reuseEmpty": {
    en: "No shared module import metrics collected yet.",
    zhCN: "暂无公共模块引用统计。",
    zhTW: "尚無公共模組引用統計。",
  },
  "codeMetrics.reuseImports": {
    en: "{count} imports",
    zhCN: "被引用 {count} 次",
    zhTW: "被引用 {count} 次",
  },
  "codeMetrics.reuseLines": {
    en: "{lines} LOC",
    zhCN: "{lines} 行",
    zhTW: "{lines} 行",
  },
} satisfies Catalog;
