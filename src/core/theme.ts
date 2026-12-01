import { useCallback, useEffect, useState } from "react";

export type ThemePreference = "system" | "light" | "dark";
export type ResolvedTheme = "light" | "dark";
export type ThemePreset = "warm" | "codex" | "orchid";

export const THEME_PRESETS: readonly ThemePreset[] = [
  "warm",
  "codex",
  "orchid",
] as const;

const STORAGE_KEY = "noexp-theme";
const LEGACY_STORAGE_KEY = "prism-theme";
const PRESET_STORAGE_KEY = "noexp-theme-preset";

function getSystemDark(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return true;
  }
  return window.matchMedia("(prefers-color-scheme: dark)").matches;
}

export function normalizeThemePreset(value: unknown): ThemePreset {
  if (value === "warm" || value === "codex" || value === "orchid") {
    return value;
  }
  return "warm";
}

export function readStoredPreference(): ThemePreference {
  if (typeof window === "undefined" || typeof localStorage === "undefined") {
    return "system";
  }
  try {
    const val = localStorage.getItem(STORAGE_KEY);
    if (val === "light" || val === "dark" || val === "system") return val;
    const legacy = localStorage.getItem(LEGACY_STORAGE_KEY);
    if (legacy === "light" || legacy === "dark" || legacy === "system") {
      localStorage.setItem(STORAGE_KEY, legacy);
      return legacy;
    }
  } catch (err) {
    console.warn("[noexp/theme] failed to read theme preference:", err);
  }
  return "system";
}

export function readStoredPreset(): ThemePreset {
  if (typeof window === "undefined" || typeof localStorage === "undefined") {
    return "warm";
  }
  try {
    return normalizeThemePreset(localStorage.getItem(PRESET_STORAGE_KEY));
  } catch (err) {
    console.warn("[noexp/theme] failed to read theme preset:", err);
  }
  return "warm";
}

export function useTheme() {
  const [preference, setPreferenceState] = useState<ThemePreference>(() =>
    readStoredPreference(),
  );
  const [preset, setPresetState] = useState<ThemePreset>(() =>
    readStoredPreset(),
  );
  const [systemDark, setSystemDark] = useState<boolean>(() => getSystemDark());

  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
      return;
    }
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    setSystemDark(mq.matches);
    const onChange = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    if (typeof mq.addEventListener === "function") {
      mq.addEventListener("change", onChange);
      return () => mq.removeEventListener("change", onChange);
    }
    // Legacy WebKit / Safari fallback
    const legacyMq = mq as MediaQueryList & {
      addListener?: (cb: (e: MediaQueryListEvent) => void) => void;
      removeListener?: (cb: (e: MediaQueryListEvent) => void) => void;
    };
    legacyMq.addListener?.(onChange);
    return () => legacyMq.removeListener?.(onChange);
  }, []);

  useEffect(() => {
    if (typeof window === "undefined") return;
    const onStorage = (e: StorageEvent) => {
      if (e.key === STORAGE_KEY) {
        if (
          e.newValue === "light" ||
          e.newValue === "dark" ||
          e.newValue === "system"
        ) {
          setPreferenceState(e.newValue);
        }
      } else if (e.key === PRESET_STORAGE_KEY) {
        setPresetState(normalizeThemePreset(e.newValue));
      }
    };
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, []);

  const resolvedTheme: ResolvedTheme =
    preference === "system" ? (systemDark ? "dark" : "light") : preference;

  useEffect(() => {
    if (typeof document === "undefined") return;
    const root = document.documentElement;
    const isDark = resolvedTheme === "dark";
    root.classList.toggle("dark", isDark);
    root.classList.toggle("light", !isDark);
    root.dataset.theme = resolvedTheme;
    root.dataset.themePreset = preset;
    root.style.colorScheme = resolvedTheme;
  }, [resolvedTheme, preset]);

  const setTheme = useCallback((next: ThemePreference) => {
    setPreferenceState(next);
    if (typeof localStorage === "undefined") return;
    try {
      localStorage.setItem(STORAGE_KEY, next);
      localStorage.setItem(LEGACY_STORAGE_KEY, next);
    } catch (err) {
      console.warn("[noexp/theme] failed to persist theme preference:", err);
    }
  }, []);

  const setPreset = useCallback((next: ThemePreset) => {
    const clean = normalizeThemePreset(next);
    setPresetState(clean);
    if (typeof localStorage === "undefined") return;
    try {
      localStorage.setItem(PRESET_STORAGE_KEY, clean);
    } catch (err) {
      console.warn("[noexp/theme] failed to persist theme preset:", err);
    }
  }, []);

  const toggleQuickTheme = useCallback(() => {
    setTheme(resolvedTheme === "dark" ? "light" : "dark");
  }, [resolvedTheme, setTheme]);

  return {
    theme: preference,
    resolvedTheme,
    preset,
    setTheme,
    setPreset,
    toggleQuickTheme,
  };
}
