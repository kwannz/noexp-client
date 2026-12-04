/**
 * 职责：导出繁体中文（`zh-TW`）静态词典映射。
 * 边界与依赖：依赖 `./catalog` 与 `./en`。
 * 核心不变量/约束：键集合与 `en`、`zhCN` 严格一致。
 */
import { localeColumn } from "./catalog";
import type { Dictionary } from "./en";
export const zhTW: Dictionary = localeColumn("zhTW");
