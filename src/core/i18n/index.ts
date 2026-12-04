/**
 * 职责：前端三语国际化上下文（`I18nProvider`、`useI18n`）、翻译函数构造与相对时间本地化。
 * 边界与依赖：仅依赖 React、`@/core/log` 与 `./{en,zh-CN,zh-TW}` 静态词典，不依赖任何业务 `features/`。
 * 核心不变量/约束：语种严格限定为 `en | zh-CN | zh-TW`；未知占位符保留原样，本地存储异常仅记告警不抛崩。
 */
import {
  createContext,
  createElement,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { logWarn } from "@/core/log";
import { en, type Dictionary, type TranslationKey } from "./en";
import { zhCN } from "./zh-CN";
import { zhTW } from "./zh-TW";

export type { TranslationKey };
export type Locale = "en" | "zh-CN" | "zh-TW";
export type TranslationParams = Record<string, string | number>;
export type TranslateFn = (key: TranslationKey, params?: TranslationParams) => string;

const LOCALE_STORAGE_KEY = "noexp-locale";

export interface LocaleOption {
  code: Locale;
  shortLabel: string;
  nativeLabel: string;
}

export const LOCALE_OPTIONS: readonly LocaleOption[] = [
  { code: "en", shortLabel: "EN", nativeLabel: "English" },
  { code: "zh-CN", shortLabel: "简", nativeLabel: "简体中文" },
  { code: "zh-TW", shortLabel: "繁", nativeLabel: "繁體中文" },
];

const TRANSLATIONS: Record<Locale, Dictionary> = { en, "zh-CN": zhCN, "zh-TW": zhTW };

function isLocale(value: unknown): value is Locale {
  return value === "en" || value === "zh-CN" || value === "zh-TW";
}

function normalizeBrowserLocale(lang: string | undefined | null): Locale {
  const n = lang?.trim().toLowerCase().replace(/_/g, "-") ?? "";
  if (!n.startsWith("zh")) return "en";
  if (n.startsWith("zh-hant") || /-(?:tw|hk|mo)\b/.test(n)) return "zh-TW";
  return "zh-CN";
}

export function detectInitialLocale(): Locale {
  if (typeof window === "undefined") return "en";
  try {
    const stored = window.localStorage.getItem(LOCALE_STORAGE_KEY);
    if (isLocale(stored)) return stored;
  } catch (err) {
    logWarn("i18n", "read_stored_locale_failed", err);
  }
  return typeof navigator !== "undefined"
    ? normalizeBrowserLocale(navigator.language || navigator.languages?.[0])
    : "en";
}

export function createTranslator(locale: Locale): TranslateFn {
  const dict = TRANSLATIONS[locale] ?? TRANSLATIONS.en;
  return (key, params) => {
    const template = dict[key] ?? TRANSLATIONS.en[key] ?? key;
    if (!params) return template;
    return template.replace(/\{(\w+)\}/g, (match, token: string) => {
      const value = params[token];
      return value === undefined || value === null ? match : String(value);
    });
  };
}

export interface I18nContextValue {
  locale: Locale;
  setLocale: (next: Locale) => void;
  t: TranslateFn;
}

const I18nContext = createContext<I18nContextValue>({
  locale: "en",
  setLocale: () => {},
  t: createTranslator("en"),
});

export function I18nProvider({
  children,
  initialLocale = "en",
}: {
  children: ReactNode;
  initialLocale?: Locale;
}) {
  const [locale, setLocaleState] = useState<Locale>(initialLocale);
  const setLocale = useCallback((next: Locale) => {
    if (!isLocale(next)) return;
    setLocaleState(next);
    try {
      window.localStorage.setItem(LOCALE_STORAGE_KEY, next);
    } catch (err) {
      logWarn("i18n", "persist_locale_failed", err);
    }
  }, []);

  useEffect(() => {
    if (typeof document !== "undefined") {
      document.documentElement.lang = locale;
      document.title = TRANSLATIONS[locale]["app.title"] ?? "noexp";
    }
  }, [locale]);

  const t = useMemo(() => createTranslator(locale), [locale]);
  const value = useMemo<I18nContextValue>(() => ({ locale, setLocale, t }), [locale, setLocale, t]);
  return createElement(I18nContext.Provider, { value }, children);
}

export function useI18n(): I18nContextValue {
  return useContext(I18nContext);
}

export function formatRelativeTimeLocalized(iso: string, t: TranslateFn): string {
  const ts = new Date(iso).getTime();
  if (!Number.isFinite(ts)) return t("time.justNow");
  const mins = Math.floor(Math.max(0, Date.now() - ts) / 60_000);
  if (mins < 1) return t("time.justNow");
  if (mins < 60) return t("time.minutesAgo", { count: mins });
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return t("time.hoursAgo", { count: hrs });
  return t("time.daysAgo", { count: Math.floor(hrs / 24) });
}
