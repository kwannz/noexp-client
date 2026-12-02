/** The three UI languages, as named inside catalog entries. */
export type CatalogLocale = "en" | "zhCN" | "zhTW";

/** One namespace's keys, each with its text in all three languages. */
export type Catalog = Record<string, Record<CatalogLocale, string>>;
