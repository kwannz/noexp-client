/**
 * 职责：导出英文（`en`）静态词典映射与 `TranslationKey` 类型。
 * 边界与依赖：依赖 `./catalog`，供 `src/core/i18n/index.ts` 与测试直接读取。
 * 核心不变量/约束：键集合与 `zhCN`、`zhTW` 严格一致。
 */
import { localeColumn } from "./catalog";
export type { TranslationKey } from "./catalog";
export type Dictionary = Record<string, string>;
export const en: Dictionary = localeColumn("en");
