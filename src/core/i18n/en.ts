import { localeColumn, type TranslationKey } from "./catalog";

export type { TranslationKey } from "./catalog";
export type Dictionary = Record<TranslationKey, string>;

export const en: Dictionary = localeColumn("en");
