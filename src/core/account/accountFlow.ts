/**
 * 职责：`ai.noexp.net` 账户状态机纯归约器、本机回调可达性判定、金额/试用额度格式化与六态展示模型推导（`GTM-01`）。
 * 边界与依赖：归属 `src/core/account/` 公共核心层，仅依赖 `@/core/bindings` 与 `@/core/i18n` 类型，零 `src/features/*` 引用。
 * 核心不变量/约束：刷新失败、切换账号或退出登录必须递增 `generation` 并清空旧余额，绝不保留陈旧或猜测金额。
 */
import type { AccountSignInPayload, AccountStatus, AccountSummary, SignInPhase, SignInStarted } from "@/core/bindings";
import type { TranslateFn, TranslationKey } from "@/core/i18n";

export interface AccountState {
  local?: boolean;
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

export const SIGN_IN_PHASE_KEYS: Record<SignInPhase, TranslationKey> = {
  opening: "account.phaseOpening", waiting_browser: "account.phaseWaiting", exchanging: "account.phaseExchanging",
  setting_up: "account.phaseSettingUp", done: "account.phaseDone", declined: "account.phaseDeclined",
  cancelled: "account.phaseCancelled", timed_out: "account.phaseTimedOut", failed: "account.phaseFailed",
};

export function initialAccountState(): AccountState {
  return { status: null, loadError: null, summary: null, summaryError: null, refreshing: false, generation: 0, signIn: null, lastLoginId: null, started: null };
}

export function signInPending(phase: SignInPhase): boolean {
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

export function reduceAccount(state: AccountState, action: AccountAction): AccountState {
  switch (action.type) {
    case "status": {
      if (action.generation !== state.generation) return state;
      const pending = action.status.loginPending;
      const switched = !action.status.signedIn || state.status?.signedIn !== action.status.signedIn
        || state.status?.keySource !== action.status.keySource || state.status?.hasApiKey !== action.status.hasApiKey;
      const signIn: AccountSignInPayload | null = pending
        ? state.signIn?.loginId === pending.loginId ? state.signIn : { loginId: pending.loginId, phase: "waiting_browser", errorCode: null }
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
      return action.generation === state.generation ? { ...state, summary: null, summaryError: action.error, refreshing: false } : state;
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
      return {
        ...state, signIn: action.event, started: signInPending(action.event.phase) ? state.started : null,
        ...(signInPending(action.event.phase) ? {} : { generation: state.generation + 1, summary: null, refreshing: false }),
      };
  }
}

export function canSignInHere(desktop: boolean, hostname: string): boolean {
  return desktop || ["127.0.0.1", "localhost", "[::1]", "::1"].includes(hostname.toLowerCase());
}

export function formatAccountMoney(amount: number, currency: string, locale: string, maxFractionDigits = 4): string {
  try { return new Intl.NumberFormat(locale, { style: "currency", currency, maximumFractionDigits: maxFractionDigits }).format(amount); }
  catch { return `${currency || "USD"} ${amount.toFixed(2)}`; }
}

export function describeBetaCredit(summary: AccountSummary, locale: string, t: TranslateFn, maxFractionDigits = 8): string {
  const { betaCredit: credit, currency } = summary;
  if (credit.status === "granted" && credit.amount !== null) return t("account.creditGranted", { amount: formatAccountMoney(credit.amount, currency, locale, maxFractionDigits) });
  if (credit.status === "budget_exhausted") return t("account.creditExhausted");
  if (credit.status === "not_granted") return t("account.creditNotGranted");
  if (credit.status === "disabled") return t("account.creditDisabled");
  return t("account.creditUnavailable");
}

export type AccountDisplayView =
  | { kind: "lan"; hasApiKey: boolean }
  | { kind: "signing_in"; phase: SignInPhase; loginId: string; authorizeUrl: string | null; canOpen: boolean; opened: boolean | null }
  | { kind: "signed_out"; statusLoaded: boolean; hasApiKey: boolean; suggestedDeviceName: string | null; terminalSignIn: AccountSignInPayload | null; error: unknown }
  | { kind: "balance_ok"; summary: AccountSummary; setupNeeded: boolean }
  | { kind: "balance_low"; summary: AccountSummary; setupNeeded: boolean }
  | { kind: "balance_unavailable"; refreshing: boolean; setupNeeded: boolean; error: unknown };

export function resolveAccountDisplayState(state: AccountState, local: boolean): AccountDisplayView {
  if (!local) return { kind: "lan", hasApiKey: Boolean(state.status?.hasApiKey) };
  if (state.signIn && signInPending(state.signIn.phase)) {
    const canOpen = state.status?.loginPending?.loginId === state.signIn.loginId
      ? state.status.loginPending.canOpenAuthorizationPage : state.started !== null;
    return { kind: "signing_in", phase: state.signIn.phase, loginId: state.signIn.loginId, authorizeUrl: state.started?.authorizeUrl ?? null, canOpen, opened: state.started ? state.started.opened : null };
  }
  if (!state.status?.signedIn) {
    return {
      kind: "signed_out", statusLoaded: state.status !== null, hasApiKey: Boolean(state.status?.hasApiKey),
      suggestedDeviceName: state.status?.suggestedDeviceName ?? null, terminalSignIn: state.signIn,
      error: state.loadError ?? (state.signIn?.errorCode ? { code: state.signIn.errorCode } : null),
    };
  }
  if (!state.summary) return { kind: "balance_unavailable", refreshing: state.refreshing, setupNeeded: state.status.setupNeeded, error: state.summaryError };
  const low = state.summary.lowBalanceThreshold !== null ? state.summary.balance < state.summary.lowBalanceThreshold : state.summary.balance <= 0;
  return low ? { kind: "balance_low", summary: state.summary, setupNeeded: state.status.setupNeeded } : { kind: "balance_ok", summary: state.summary, setupNeeded: state.status.setupNeeded };
}
