import type { AccountSignInPayload, AccountStatus, AccountSummary, SignInStarted } from "@/core/bindings";

export interface AccountState {
  status: AccountStatus | null;
  loadError: unknown;
  summary: AccountSummary | null;
  summaryError: unknown;
  refreshing: boolean;
  generation: number;
  signIn: AccountSignInPayload | null;
  lastLoginId: string | null;
  started: SignInStarted | null;
}

export function initialAccountState(): AccountState {
  return { status: null, loadError: null, summary: null, summaryError: null, refreshing: false, generation: 0, signIn: null, lastLoginId: null, started: null };
}

export function signInPending(phase: AccountSignInPayload["phase"]): boolean {
  return phase === "opening" || phase === "waiting_browser" || phase === "exchanging" || phase === "setting_up";
}

export type AccountAction =
  | { type: "status"; generation: number; status: AccountStatus }
  | { type: "statusFailed"; generation: number; error: unknown }
  | { type: "refresh" }
  | { type: "summary"; generation: number; summary: AccountSummary }
  | { type: "summaryFailed"; generation: number; error: unknown }
  | { type: "invalidate" }
  | { type: "reset" }
  | { type: "started"; started: SignInStarted }
  | { type: "signIn"; event: AccountSignInPayload };

/** The view never keeps a balance after a refresh fails or a different account takes over. */
export function reduceAccount(state: AccountState, action: AccountAction): AccountState {
  switch (action.type) {
    case "status": {
      if (action.generation !== state.generation) return state;
      const pending = action.status.loginPending;
      const switched = !action.status.signedIn || state.status?.signedIn !== action.status.signedIn
        || state.status?.keySource !== action.status.keySource || state.status?.hasApiKey !== action.status.hasApiKey;
      const signIn = pending
        ? state.signIn?.loginId === pending.loginId ? state.signIn : { loginId: pending.loginId, phase: "waiting_browser" as const, errorCode: null }
        : state.signIn && signInPending(state.signIn.phase) ? null : state.signIn;
      return {
        ...state, status: action.status, loadError: null, signIn, lastLoginId: pending?.loginId ?? state.lastLoginId,
        started: pending ? state.started : null,
        ...(switched ? { generation: state.generation + 1, summary: null, refreshing: false } : {}),
      };
    }
    case "statusFailed":
      return action.generation === state.generation
        ? { ...state, generation: state.generation + 1, status: null, loadError: action.error, summary: null, summaryError: null, refreshing: false, signIn: null, started: null } : state;
    case "refresh":
      return { ...state, generation: state.generation + 1, summary: null, summaryError: null, refreshing: true };
    case "summary":
      return action.generation === state.generation && state.status?.signedIn && !(state.signIn && signInPending(state.signIn.phase))
        ? { ...state, summary: action.summary, summaryError: null, refreshing: false } : state;
    case "summaryFailed":
      return action.generation === state.generation
        ? { ...state, summary: null, summaryError: action.error, refreshing: false } : state;
    case "invalidate":
      return { ...state, generation: state.generation + 1, summary: null, summaryError: null, refreshing: false, started: null, signIn: null, lastLoginId: null };
    case "reset":
      return { ...initialAccountState(), generation: state.generation + 1 };
    case "started":
      if (state.signIn?.loginId === action.started.loginId && !signInPending(state.signIn.phase)) return state;
      return { ...state, generation: state.generation + 1, summary: null, summaryError: null, refreshing: false, started: action.started, lastLoginId: action.started.loginId, signIn: { loginId: action.started.loginId, phase: "waiting_browser", errorCode: null } };
    case "signIn":
      if (state.lastLoginId !== action.event.loginId) return state;
      if (state.signIn ? !signInPending(state.signIn.phase) : signInPending(action.event.phase)) return state;
      return { ...state, signIn: action.event, started: signInPending(action.event.phase) ? state.started : null,
        ...(signInPending(action.event.phase) ? {} : { generation: state.generation + 1, summary: null, refreshing: false }) };
  }
}

/** A loopback callback belongs to the browser's computer, so a remote LAN browser cannot use it. */
export function canSignInHere(desktop: boolean, hostname: string): boolean {
  return desktop || ["127.0.0.1", "localhost", "[::1]", "::1"].includes(hostname.toLowerCase());
}
