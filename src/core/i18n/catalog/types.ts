/**
 * 职责：定义三语 UI 词典条目与语种键类型。
 * 边界与依赖：纯类型模块，供 `src/core/i18n/catalog/*` 与 `src/core/i18n/index.ts` 使用。
 * 核心不变量/约束：每个词条必须同时提供 `en`、`zhCN`、`zhTW` 三个非空译文。
 */
export type CatalogLocale = "en" | "zhCN" | "zhTW";
export type CatalogEntry = Readonly<Record<CatalogLocale, string>>;
export type Catalog = Readonly<Record<string, CatalogEntry>>;
