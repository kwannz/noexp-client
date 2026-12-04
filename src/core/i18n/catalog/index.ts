/**
 * 职责：汇总全部紧凑三语领域词典并按语种提取单语键值表。
 * 边界与依赖：仅依赖 `./types` 与各领域词典，供 `src/core/i18n/{en,zh-CN,zh-TW}.ts` 调用。
 * 核心不变量/约束：`TranslationKey` 精确覆盖全部注册词条且零 `as` 类型断言。
 */
import type { CatalogEntry, CatalogLocale } from "./types";
import { commonCatalog } from "./common";
import { chatCatalog } from "./chat";
import { workspaceCatalog } from "./workspace";
import { toolsCatalog } from "./tools";
import { systemCatalog } from "./system";

const CATALOG = {
  ...commonCatalog,
  ...chatCatalog,
  ...workspaceCatalog,
  ...toolsCatalog,
  ...systemCatalog,
};

export type TranslationKey = keyof typeof CATALOG;

const CATALOG_ENTRIES: ReadonlyArray<readonly [string, CatalogEntry]> = Object.entries(CATALOG);

export function localeColumn(locale: CatalogLocale): Record<string, string> {
  const column: Record<string, string> = {};
  for (const [key, entry] of CATALOG_ENTRIES) {
    column[key] = entry[locale];
  }
  return column;
}
