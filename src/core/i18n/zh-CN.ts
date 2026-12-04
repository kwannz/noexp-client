/**
 * 职责：导出简体中文（`zh-CN`）静态词典映射。
 * 边界与依赖：依赖 `./catalog` 与 `./en`。
 * 核心不变量/约束：键集合与 `en`、`zhTW` 严格一致。
 */
import { localeColumn } from "./catalog";
import type { Dictionary } from "./en";
export const zhCN: Dictionary = localeColumn("zhCN");
