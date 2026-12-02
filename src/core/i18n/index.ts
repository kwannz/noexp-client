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
import type { Skill, SshHostState } from "@/core/bindings";
import { logWarn } from "@/core/log";

export type Locale = "en" | "zh-CN" | "zh-TW";

const LOCALE_STORAGE_KEY = "noexp-locale";
const LEGACY_LOCALE_STORAGE_KEY = "prism-locale";

export interface LocaleOption {
  code: Locale;
  shortLabel: string;
  nativeLabel: string;
}

export const LOCALE_OPTIONS: readonly LocaleOption[] = [
  { code: "en", shortLabel: "EN", nativeLabel: "English" },
  { code: "zh-CN", shortLabel: "简", nativeLabel: "简体中文" },
  { code: "zh-TW", shortLabel: "繁", nativeLabel: "繁體中文" },
] as const;

export type TranslationParams = Record<string, string | number>;
import { en, type Dictionary, type TranslationKey } from "./en";
import { zhCN } from "./zh-CN";
import { zhTW } from "./zh-TW";

export type { TranslationKey } from "./en";

const TRANSLATIONS: Record<Locale, Dictionary> = {
  en,
  "zh-CN": zhCN,
  "zh-TW": zhTW,
};

function isLocale(value: unknown): value is Locale {
  return value === "en" || value === "zh-CN" || value === "zh-TW";
}

function normalizeBrowserLocale(lang: string | undefined | null): Locale {
  if (!lang) return "en";
  const normalized = lang.trim().toLowerCase().replace(/_/g, "-");
  if (!normalized) return "en";
  if (
    normalized === "zh-tw" ||
    normalized === "zh-hk" ||
    normalized === "zh-mo" ||
    normalized === "zh-hant" ||
    normalized.startsWith("zh-hant-") ||
    normalized.includes("-tw") ||
    normalized.includes("-hk") ||
    normalized.includes("-mo")
  ) {
    return normalized.startsWith("zh") ? "zh-TW" : "en";
  }
  if (normalized === "zh" || normalized.startsWith("zh-")) {
    return "zh-CN";
  }
  return "en";
}

export function detectInitialLocale(): Locale {
  if (typeof window !== "undefined") {
    try {
      const stored = window.localStorage.getItem(LOCALE_STORAGE_KEY);
      if (isLocale(stored)) return stored;
      const legacy = window.localStorage.getItem(LEGACY_LOCALE_STORAGE_KEY);
      if (isLocale(legacy)) {
        window.localStorage.setItem(LOCALE_STORAGE_KEY, legacy);
        return legacy;
      }
    } catch (err) {
      logWarn("i18n", "read_stored_locale_failed", err);
    }
    if (typeof navigator !== "undefined") {
      const primary = navigator.language || navigator.languages?.[0];
      return normalizeBrowserLocale(primary);
    }
  }
  return "en";
}

export type TranslateFn = (
  key: TranslationKey,
  params?: TranslationParams,
) => string;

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

const fallbackTranslate = createTranslator("en");

const I18nContext = createContext<I18nContextValue>({
  locale: "en",
  setLocale: () => {},
  t: fallbackTranslate,
});

export function I18nProvider({ children, initialLocale = "en" }: { children: ReactNode; initialLocale?: Locale }) {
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
      document.title = TRANSLATIONS[locale]["app.title"];
    }
  }, [locale]);

  const t = useMemo(() => createTranslator(locale), [locale]);

  const value = useMemo<I18nContextValue>(
    () => ({ locale, setLocale, t }),
    [locale, setLocale, t],
  );

  return createElement(I18nContext.Provider, { value }, children);
}

export function useI18n(): I18nContextValue {
  return useContext(I18nContext);
}

// --- Domain Localization Helpers ---

export function formatRelativeTimeLocalized(
  iso: string,
  t: TranslateFn,
): string {
  const ts = new Date(iso).getTime();
  if (!Number.isFinite(ts)) return t("time.justNow");
  const diffMs = Math.max(0, Date.now() - ts);
  const mins = Math.floor(diffMs / 60_000);
  if (mins < 1) return t("time.justNow");
  if (mins < 60) return t("time.minutesAgo", { count: mins });
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return t("time.hoursAgo", { count: hrs });
  const days = Math.floor(hrs / 24);
  return t("time.daysAgo", { count: days });
}

const PRESET_KEY_MAP: Record<
  string,
  { title: TranslationKey; subtitle: TranslationKey }
> = {
  "interactive-studio": {
    title: "preset.interactive-studio.title",
    subtitle: "preset.interactive-studio.subtitle",
  },
  "code-review": {
    title: "preset.code-review.title",
    subtitle: "preset.code-review.subtitle",
  },
  "academic-translation": {
    title: "preset.academic-translation.title",
    subtitle: "preset.academic-translation.subtitle",
  },
  "architecture-design": {
    title: "preset.architecture-design.title",
    subtitle: "preset.architecture-design.subtitle",
  },
  "browser-research": {
    title: "preset.browser-research.title",
    subtitle: "preset.browser-research.subtitle",
  },
};

export function translatePreset(
  preset: Skill,
  t: TranslateFn,
): { title: string; subtitle: string } {
  const mapped = PRESET_KEY_MAP[preset.id];
  if (!mapped) {
    return { title: preset.title, subtitle: preset.subtitle };
  }
  return {
    title: t(mapped.title),
    subtitle: t(mapped.subtitle),
  };
}

const MODEL_TAG_KEY_MAP: Record<string, TranslationKey> = {
  Reasoning: "models.tag.Reasoning",
  Vision: "models.tag.Vision",
  Fast: "models.tag.Fast",
  Tools: "models.tag.Tools",
  Code: "models.tag.Code",
  Custom: "models.tag.Custom",
  Gateway: "models.tag.Gateway",
};

export function translateModelTag(tag: string, t: TranslateFn): string {
  const key = MODEL_TAG_KEY_MAP[tag];
  return key ? t(key) : tag;
}

export function translateSshStatus(
  status: SshHostState,
  t: TranslateFn,
): string {
  switch (status) {
    case "connected":
      return t("ssh.status.connected");
    case "connecting":
      return t("ssh.status.connecting");
    case "reconnecting":
      return t("ssh.status.reconnecting");
    case "failed":
      return t("ssh.status.failed");
    case "direct_available":
      return t("ssh.status.readonly");
    case "disconnected":
    default:
      return t("ssh.status.disconnected");
  }
}

