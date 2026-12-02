import { useCallback, useEffect, useState } from "react";
import { logWarn } from "@/core/log";
import { subscribeMediaQuery } from "@/core/mediaQuery";

export type ThemePreference = "system" | "light" | "dark";
export type ResolvedTheme = "light" | "dark";
export type ThemePreset = "paper" | "warm" | "codex" | "orchid";

/** Paper & Ink is the default (CREAO-UI-01, ADR-019); the others stay selectable in Settings. */
export const THEME_PRESETS: readonly ThemePreset[] = [
  "paper",
  "warm",
  "codex",
  "orchid",
] as const;

const STORAGE_KEY = "noexp-theme";
const PRESET_STORAGE_KEY = "noexp-theme-preset";

function getSystemDark(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return true;
  }
  return window.matchMedia("(prefers-color-scheme: dark)").matches;
}

function normalizeThemePreset(value: unknown): ThemePreset {
  if (value === "paper" || value === "warm" || value === "codex" || value === "orchid") {
    return value;
  }
  return "paper";
}

function readStoredPreference(): ThemePreference {
  if (typeof window === "undefined" || typeof localStorage === "undefined") {
    return "system";
  }
  try {
    const val = localStorage.getItem(STORAGE_KEY);
    if (val === "light" || val === "dark" || val === "system") return val;
  } catch (err) {
    logWarn("theme", "read_preference_failed", err);
  }
  return "system";
}

function readStoredPreset(): ThemePreset {
  if (typeof window === "undefined" || typeof localStorage === "undefined") {
    return "paper";
  }
  try {
    return normalizeThemePreset(localStorage.getItem(PRESET_STORAGE_KEY));
  } catch (err) {
    logWarn("theme", "read_preset_failed", err);
  }
  return "paper";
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
    setSystemDark(getSystemDark());
    return subscribeMediaQuery("(prefers-color-scheme: dark)", () =>
      setSystemDark(getSystemDark()),
    );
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
    } catch (err) {
      logWarn("theme", "persist_preference_failed", err);
    }
  }, []);

  const setPreset = useCallback((next: ThemePreset) => {
    const clean = normalizeThemePreset(next);
    setPresetState(clean);
    if (typeof localStorage === "undefined") return;
    try {
      localStorage.setItem(PRESET_STORAGE_KEY, clean);
    } catch (err) {
      logWarn("theme", "persist_preset_failed", err);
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
