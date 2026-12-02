/**
 * UI-04: the app shell's own state, read by the tools and drawers that need it instead of
 * being passed down from App. App writes it; every drawer selects only what it shows.
 */
import { useCallback, type SetStateAction } from "react";
import { create } from "zustand";
import type { GlobalConfig } from "@/core/bindings";
import { describeAppError, type ShowToast, type ThreePartErrorView } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import type { ToastMessage } from "@/app/ErrorToast";

export type MainChatSelection =
  | { id: string | null; phase: "loading" | "ready" }
  | { id: null; phase: "failed"; error: unknown };

interface ShellState {
  /** The main task the centre shows; `id` is the active conversation. */
  mainSelection: MainChatSelection;
  config: GlobalConfig | null;
  toast: ToastMessage | null;
  /** The task the Skills drawer applies a skill to (the main task or its side chat). */
  skillsOwner: string | null;
  /** Bumped when Settings should focus the API key field. */
  settingsFocusApiKeyNonce: number;
  setMainSelection: (next: SetStateAction<MainChatSelection>) => void;
  setConfig: (next: SetStateAction<GlobalConfig | null>) => void;
  notify: (kind: "info" | "error", text: string, errorView?: ThreePartErrorView) => void;
  dismissToast: () => void;
  setSkillsOwner: (owner: string | null) => void;
  requestApiKeyFocus: () => void;
}

const resolve = <T>(next: SetStateAction<T>, previous: T): T =>
  typeof next === "function" ? (next as (previous: T) => T)(previous) : next;

let toastSeq = 0;

export const useShellStore = create<ShellState>((set) => ({
  mainSelection: { phase: "loading", id: null },
  config: null,
  toast: null,
  skillsOwner: null,
  settingsFocusApiKeyNonce: 0,
  setMainSelection: (next) => set((s) => ({ mainSelection: resolve(next, s.mainSelection) })),
  setConfig: (next) => set((s) => ({ config: resolve(next, s.config) })),
  notify: (kind, text, errorView) => set({ toast: { id: ++toastSeq, kind, text, errorView } }),
  dismissToast: () => set({ toast: null }),
  setSkillsOwner: (skillsOwner) => set({ skillsOwner }),
  requestApiKeyFocus: () => set((s) => ({ settingsFocusApiKeyNonce: s.settingsFocusApiKeyNonce + 1 })),
}));

/** The active main conversation, for drawers that work on it. */
export const selectActiveConversationId = (s: ShellState) => s.mainSelection.id;

/** The one way to show a toast. */
export function useShowToast(): ShowToast {
  const { t } = useI18n();
  return useCallback<ShowToast>((content: unknown, kind: "info" | "error" = "info", meta?: { runId?: string | null }) => {
    if (kind === "error") {
      const errorView = describeAppError(content, t, meta?.runId);
      useShellStore.getState().notify("error", errorView.summary, errorView);
      return;
    }
    useShellStore.getState().notify("info", typeof content === "string" ? content : describeAppError(content, t).summary);
  }, [t]);
}
