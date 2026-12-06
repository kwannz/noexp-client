import { invoke } from "@tauri-apps/api/core";
import { createStore } from "zustand/vanilla";
import { toCommandError } from "@/core/errors";
import { isTauriRuntime } from "@/core/transport";

interface UpdateInfo {
  enabled: boolean;
  currentVersion?: string;
  defaultEndpoint: string | null;
  customEndpoint: string | null;
  sourceError: string | null;
  packageKind: "native" | "packageManager";
}
interface Release { version: string; notes: string | null }
type Phase = "loading" | "ready" | "saving" | "checking" | "current" | "available" | "installing" | "restarting" | "error";
interface UpdateState {
  info: UpdateInfo | null;
  phase: Phase;
  draft: string | null;
  generation: number;
  release: Release | null;
  deferred: string | null;
  notice: boolean;
  reviewing: boolean;
  /** The raw failure of the last step, shown through `describeAppError`. */
  error: unknown;
}
type UpdateAction =
  | { type: "edit"; value: string }
  | { type: "reset" | "discardDraft" | "save" | "check" | "defer" | "review" | "install" }
  | { type: "configured"; info: UpdateInfo }
  | { type: "saved"; generation: number; custom: string | null }
  | { type: "checked"; generation: number; release: Release | null }
  | { type: "installed"; generation: number }
  | { type: "failed"; generation: number; error: unknown };

export function isUpdateEndpoint(value: string): boolean {
  if (!/^https:\/\//i.test(value) || /[\s\\#]/.test(value)) return false;
  try {
    const url = new URL(value);
    return !!url.hostname && !url.username && !url.password;
  } catch {
    return false;
  }
}
export function pendingSourceChange(state: UpdateState, draft: string): "clear" | "save" | null {
  const value = draft.trim();
  if (state.info?.sourceError && !value) return "clear";
  return value !== (state.info?.customEndpoint ?? "") ? "save" : null;
}
export function updateEndpoint(state: UpdateState): string {
  if (state.info?.sourceError) return "";
  return state.info?.customEndpoint || state.info?.defaultEndpoint || "";
}
export function canCheckUpdate(state: UpdateState): boolean {
  return !!state.info?.enabled && state.info.packageKind === "native" && isUpdateEndpoint(updateEndpoint(state));
}
export function initialUpdateState(): UpdateState {
  return { info: null, draft: null, generation: 0, phase: "loading", release: null, deferred: null, notice: false, reviewing: false, error: null };
}

export function reduceUpdate(state: UpdateState, action: UpdateAction): UpdateState {
  if ("generation" in action && action.generation !== state.generation) return state;
  const installing = state.phase === "installing" || state.phase === "restarting";
  switch (action.type) {
    case "reset":
      return { ...initialUpdateState(), generation: state.generation + 1 };
    case "configured":
      return { ...initialUpdateState(), info: action.info, generation: state.generation + 1, phase: "ready" };
    case "edit":
      if (!state.info || installing || state.phase === "saving") return state;
      return { ...state, draft: action.value };
    case "discardDraft":
      return state.draft === null ? state : { ...state, draft: null };
    case "save":
      if (!state.info || installing || state.phase === "saving") return state;
      return { ...state, phase: "saving", generation: state.generation + 1, error: null, notice: false, release: null, reviewing: false };
    case "saved":
      if (!state.info || state.phase !== "saving") return state;
      return { ...state, info: { ...state.info, customEndpoint: action.custom, sourceError: null }, draft: null, phase: "ready", deferred: null };
    case "check":
      if (!canCheckUpdate(state) || installing || state.phase === "saving" || state.phase === "checking" || state.reviewing) return state;
      return { ...state, generation: state.generation + 1, phase: "checking", error: null, notice: false, release: null };
    case "checked":
      if (state.phase !== "checking") return state;
      return { ...state, phase: action.release ? "available" : "current", release: action.release,
        notice: !!action.release && action.release.version !== state.deferred };
    case "review":
      if (!state.release || state.phase !== "available") return state;
      return { ...state, reviewing: true, notice: false };
    case "defer":
      if (installing) return state;
      return { ...state, deferred: state.release?.version ?? state.deferred, reviewing: false, notice: false };
    case "install":
      if (!state.reviewing || !state.release || state.phase !== "available") return state;
      return { ...state, phase: "installing", generation: state.generation + 1 };
    case "installed":
      return state.phase === "installing" ? { ...state, phase: "restarting" } : state;
    case "failed":
      return { ...state, phase: "error", release: null, notice: false, error: action.error };
  }
}

const checkIntervalMs = 6 * 60 * 60 * 1000;

class DesktopUpdater {
  readonly store = createStore<UpdateState>(() => initialUpdateState());
  private active = false;
  private tail = Promise.resolve();

  dispatch(action: UpdateAction) {
    const before = this.store.getState();
    const next = reduceUpdate(before, action);
    if (next === before) return null;
    this.store.setState(next, true);
    return next;
  }

  // The native updater holds the same offer lock during checks, source writes and installation.
  private run(generation: number, task: () => Promise<void | boolean>): Promise<boolean> {
    const result = this.tail.then(async () => {
      if (!this.active || this.store.getState().generation !== generation) return false;
      try {
        return (await task()) !== false;
      } catch (err) {
        // The desktop_* commands reject with the backend's coded error (UPD-001..UPD-013).
        this.dispatch({ type: "failed", generation, error: toCommandError(err) });
        return false;
      }
    });
    this.tail = result.then(() => undefined);
    return result;
  }

  start() {
    this.active = true;
    this.loadInfo();
    const timer = window.setInterval(() => this.check(), checkIntervalMs);
    return () => {
      window.clearInterval(timer);
      this.active = false;
      this.dispatch({ type: "reset" });
    };
  }

  private loadInfo() {
    const generation = this.dispatch({ type: "reset" })!.generation;
    this.run(generation, async () => {
      const info = await invoke<UpdateInfo>("desktop_update_info");
      if (this.store.getState().generation !== generation) return;
      this.dispatch({ type: "configured", info });
      this.check();
    });
  }

  async saveDraft(): Promise<boolean> {
    if (!this.active) return false;
    const state = this.store.getState();
    const value = state.draft ?? state.info?.customEndpoint ?? "";
    if (!pendingSourceChange(state, value)) return true;
    const custom = value.trim() || null;
    if (custom && !isUpdateEndpoint(custom)) return false;
    const saving = this.dispatch({ type: "save" });
    if (!saving) return false;
    return this.run(saving.generation, async () => {
      await invoke<void>("desktop_set_update_source", { endpoint: custom });
      if (!this.dispatch({ type: "saved", generation: saving.generation, custom })) return false;
      this.check();
      return true;
    });
  }

  check() {
    if (!this.active) return;
    const current = this.store.getState();
    if (!current.info) {
      if (current.phase === "error") this.loadInfo();
      return;
    }
    const state = this.dispatch({ type: "check" });
    if (!state) return;
    this.run(state.generation, async () => {
      const release = await invoke<Release | null>("desktop_check_update", { endpoint: updateEndpoint(state) });
      this.dispatch({ type: "checked", generation: state.generation, release });
    });
  }

  install() {
    if (!this.active) return;
    const state = this.dispatch({ type: "install" });
    const release = state?.release;
    if (!state || !release) return;
    this.run(state.generation, async () => {
      await invoke("desktop_install_update", { endpoint: updateEndpoint(state), version: release.version });
      this.dispatch({ type: "installed", generation: state.generation });
    });
  }
}

export function desktopUpdaterForRuntime() {
  return isTauriRuntime() ? new DesktopUpdater() : null;
}
