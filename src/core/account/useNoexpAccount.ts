/**
 * 职责：全局共享的 `ai.noexp.net` 账户生命周期 Hook（OAuth 登录、余额刷新、前台回焦防抖同步与配置写锁协调，`GTM-01`）。
 * 边界与依赖：归属 `src/core/account/`，仅依赖 `@/core/{bindings,i18n,log,transport}` 与 `./accountFlow`，零 `src/features/*` 依赖。
 * 核心不变量/约束：由 `App.tsx` 挂载唯一活跃实例向下透传，确保顶栏、首屏、对话恢复与设置抽屉零重复轮询且过期响应绝不覆写新账号。
 */
import { useCallback, useEffect, useRef, useState } from "react";
import type { AccountSignInPayload, GlobalConfig } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { ipc, isTauriRuntime } from "@/core/transport";
import { subscribeTransportResync } from "@/core/transport/httpShell";
import { canSignInHere, initialAccountState, reduceAccount, signInPending, type AccountAction } from "./accountFlow";

const FOREGROUND_REFRESH_DEBOUNCE_MS = 350;

export function useNoexpAccount(open: boolean, onCredentialsChanged?: (config: GlobalConfig) => void) {
  const { t } = useI18n();
  const local = canSignInHere(isTauriRuntime(), typeof location === "undefined" ? "" : location.hostname);
  const [state, setState] = useState(initialAccountState);
  const current = useRef(state);
  const [actionError, setActionError] = useState<unknown>(null);
  const [busy, setBusyState] = useState(false);
  const operationPending = useRef(false);
  const operations = useRef(new Set<symbol>());
  const settingsWrite = useRef<symbol | null>(null);
  const [credentialsReady, setCredentialsReadyState] = useState(false);
  const credentialsReadyRef = useRef(false);
  const setBusy = useCallback((value: boolean) => { operationPending.current = value; setBusyState(value); }, []);
  const setCredentialsReady = useCallback((value: boolean) => { credentialsReadyRef.current = value; setCredentialsReadyState(value); }, []);
  const [remoteRevoked, setRemoteRevoked] = useState<boolean | null>(null);
  const active = useRef(open);
  const epoch = useRef(0);
  const boundary = useRef(0);
  const statusRequest = useRef(0);
  const credentialRequest = useRef(0);
  const changed = useRef(onCredentialsChanged);
  changed.current = onCredentialsChanged;
  const events = useRef(new Map<string, AccountSignInPayload>());
  const refreshInFlight = useRef<{ generation: number; promise: Promise<void> } | null>(null);
  const valid = useCallback((session: number) => active.current && epoch.current === session, []);
  const update = useCallback((action: AccountAction) => {
    current.current = reduceAccount(current.current, action);
    setState(current.current);
    return current.current;
  }, []);
  const invalidate = useCallback((reset = false) => {
    ++boundary.current; ++statusRequest.current; ++credentialRequest.current;
    setCredentialsReady(false);
    refreshInFlight.current = null;
    update({ type: reset ? "reset" : "invalidate" });
  }, [update, setCredentialsReady]);
  const report = useCallback((event: string, error: unknown, session: number) => {
    logWarn("account", event, error);
    if (valid(session)) setActionError(error);
  }, [valid]);

  const refreshStatus = useCallback(async () => {
    const session = epoch.current;
    const request = ++statusRequest.current;
    const generation = current.current.generation;
    try {
      const status = await ipc.noexpAccountStatus();
      if (valid(session) && request === statusRequest.current) update({ type: "status", generation, status });
      return status;
    } catch (error) {
      logWarn("account", "status_failed", error);
      if (valid(session) && request === statusRequest.current) update({ type: "statusFailed", generation, error });
      return null;
    }
  }, [update, valid]);

  const refresh = useCallback((): Promise<void> => {
    if (!local || !current.current.status?.signedIn || !active.current
      || (current.current.signIn && signInPending(current.current.signIn.phase))) return Promise.resolve();
    if (refreshInFlight.current?.generation === current.current.generation) return refreshInFlight.current.promise;
    const session = epoch.current;
    const generation = update({ type: "refresh" }).generation;
    const task = ipc.noexpAccountRefresh().then(
      summary => { if (valid(session)) update({ type: "summary", generation, summary }); },
      async error => {
        logWarn("account", "summary_failed", error);
        if (valid(session) && current.current.generation === generation) {
          update({ type: "summaryFailed", generation, error });
          await refreshStatus();
        }
      },
    ).finally(() => { if (refreshInFlight.current?.promise === task) refreshInFlight.current = null; });
    refreshInFlight.current = { generation, promise: task };
    return task;
  }, [local, refreshStatus, update, valid]);

  const syncCredentials = useCallback(async () => {
    const session = epoch.current;
    const request = ++credentialRequest.current;
    const config = await ipc.getConfig();
    if (valid(session) && request === credentialRequest.current) {
      changed.current?.(config);
      setCredentialsReady(true);
    }
  }, [valid, setCredentialsReady]);

  const reload = useCallback(async (credentials: boolean) => {
    if (settingsWrite.current) return;
    const session = epoch.current;
    const revision = boundary.current;
    if (credentials) setCredentialsReady(false);
    await refreshStatus();
    if (!valid(session) || revision !== boundary.current) return;
    if (credentials) {
      try { await syncCredentials(); }
      catch (error) { report("credential_read_failed", error, session); }
    }
    if (valid(session) && revision === boundary.current) await refresh();
  }, [refreshStatus, syncCredentials, refresh, report, valid, setCredentialsReady]);

  useEffect(() => {
    active.current = open;
    const session = ++epoch.current;
    invalidate(true);
    setActionError(null); setRemoteRevoked(null);
    if (!open) return;
    const cleanup: Array<() => void> = [];
    let timer: ReturnType<typeof setTimeout> | undefined;
    let needsCredentials = false;
    const fail = (error: unknown) => report("event_subscription_failed", error, session);
    const receive = (event: AccountSignInPayload) => {
      if (!valid(session)) return;
      events.current.set(event.loginId, event);
      if (events.current.size > 8) {
        const oldest = events.current.keys().next().value;
        if (oldest !== undefined) events.current.delete(oldest);
      }
      update({ type: "signIn", event });
      if (!signInPending(event.phase)) {
        ++boundary.current; ++credentialRequest.current; ++statusRequest.current;
        setCredentialsReady(false);
        void reload(true);
      }
    };
    const attach = (promise: Promise<() => void>) => void promise.then(unlisten => {
      if (!valid(session)) unlisten(); else cleanup.push(unlisten);
    }, fail);
    const schedule = (credentials: boolean) => {
      needsCredentials ||= credentials;
      clearTimeout(timer);
      timer = setTimeout(() => {
        if (!valid(session)) return;
        const sync = needsCredentials;
        needsCredentials = false;
        void reload(sync);
      }, FOREGROUND_REFRESH_DEBOUNCE_MS);
    };
    const foreground = () => schedule(true);
    const visible = () => { if (document.visibilityState === "visible") foreground(); };
    if (local) {
      attach(ipc.listen("account:sign_in", receive));
      attach(ipc.listen("run:done", () => schedule(false)));
      attach(ipc.listen("run:error", (ev) => { if (ev.terminal) schedule(false); }));
    }
    cleanup.push(subscribeTransportResync(() => { ++credentialRequest.current; setCredentialsReady(false); foreground(); }));
    window.addEventListener("focus", foreground);
    document.addEventListener("visibilitychange", visible);
    void reload(true);
    return () => {
      active.current = false;
      ++epoch.current;
      invalidate(true);
      clearTimeout(timer);
      cleanup.forEach(unlisten => unlisten());
      window.removeEventListener("focus", foreground);
      document.removeEventListener("visibilitychange", visible);
    };
  }, [open, local, invalidate, reload, report, update, valid, setBusy, setCredentialsReady]);

  const perform = async (action: (session: number) => Promise<void>) => {
    const session = epoch.current;
    const operation = Symbol();
    operations.current.add(operation);
    setBusy(true); setActionError(null);
    try {
      if (!local) throw { code: "ACC-040" };
      await action(session);
    } catch (error) {
      report("action_failed", error, session);
      if (valid(session)) await reload(true);
    } finally {
      operations.current.delete(operation);
      setBusy(operations.current.size > 0);
      if (active.current && epoch.current !== session) await reload(true);
    }
  };
  const startSignIn = (deviceName: string) => perform(async (session) => {
    invalidate(); setRemoteRevoked(null);
    const started = await ipc.noexpSignInStart({ deviceName, callbackCopy: {
      titleOk: t("account.callbackOkTitle"), bodyOk: t("account.callbackOkBody"),
      titleFail: t("account.callbackFailTitle"), bodyFail: t("account.callbackFailBody"),
      titleDeclined: t("account.callbackDeclinedTitle"), bodyDeclined: t("account.callbackDeclinedBody"),
    } });
    if (!valid(session)) return;
    update({ type: "started", started });
    const event = events.current.get(started.loginId);
    if (event) {
      update({ type: "signIn", event });
      if (!signInPending(event.phase)) await reload(true);
    }
  });
  const cancel = () => perform(async (session) => {
    const loginId = current.current.signIn?.loginId;
    if (loginId) {
      await ipc.noexpSignInCancel(loginId);
      if (valid(session)) await refreshStatus();
    }
  });
  const setup = (deviceName: string) => perform(async (session) => {
    invalidate();
    try { await ipc.noexpAccountSetup(deviceName); }
    finally { if (valid(session)) await reload(true); }
  });
  const signOut = (clearAppKey: boolean) => perform(async (session) => {
    invalidate();
    try {
      const result = await ipc.noexpSignOut(clearAppKey);
      if (valid(session)) setRemoteRevoked(result.remoteRevoked);
    } finally { if (valid(session)) await reload(true); }
  });
  const canSaveSettings = () => active.current && credentialsReadyRef.current && !!current.current.status
    && !settingsWrite.current && !operationPending.current && !current.current.status.loginPending
    && !(current.current.signIn && signInPending(current.current.signIn.phase));
  const saveSettings = async <T,>(save: () => Promise<T>): Promise<T | null> => {
    if (!canSaveSettings()) return null;
    const write = Symbol();
    settingsWrite.current = write;
    invalidate();
    try { return await save(); }
    finally {
      if (settingsWrite.current === write) {
        settingsWrite.current = null;
        invalidate();
        if (active.current) await reload(true);
      }
    }
  };
  const credentialsBusy = !credentialsReady || !state.status || busy || !!state.status.loginPending
    || !!(state.signIn && signInPending(state.signIn.phase));
  return {
    ...state, local, actionError, busy, remoteRevoked, credentialsBusy,
    canSaveSettings, saveSettings, retry: () => reload(true), refresh, refreshStatus,
    startSignIn, cancel, setup, signOut,
  };
}

export type NoexpAccount = ReturnType<typeof useNoexpAccount>;
