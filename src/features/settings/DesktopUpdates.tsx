import { createContext, useContext, useEffect, useId, useLayoutEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { Download } from "lucide-react";
import { useStore } from "zustand";
import { describeErrorSummary } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { Button } from "@/ui/primitives";
import { canCheckUpdate, desktopUpdaterForRuntime, isUpdateEndpoint, pendingSourceChange, updateEndpoint } from "./desktopUpdateFlow";

type Updater = NonNullable<ReturnType<typeof desktopUpdaterForRuntime>>;
const UpdateContext = createContext<Updater | null>(null);

export function DesktopUpdateProvider({ children, settingsOpen }: { children: ReactNode; settingsOpen: boolean }) {
  const [updater] = useState(desktopUpdaterForRuntime);
  useEffect(() => updater?.start(), [updater]);
  if (!updater) return <>{children}</>;
  return (
    <UpdateContext.Provider value={updater}>
      {children}
      {!settingsOpen && <UpdateNotice updater={updater} />}
    </UpdateContext.Provider>
  );
}

function UpdateNotice({ updater }: { updater: Updater }) {
  const { t } = useI18n();
  const visible = useStore(updater.store, state => state.notice || state.reviewing);
  if (!visible) return null;
  return (
    <aside aria-label={t("update.title")} className="fixed bottom-4 right-4 z-[35] max-h-[75vh] w-[min(360px,calc(100vw-32px))] overflow-auto rounded-xl border border-strong bg-surface p-4 text-[13px] text-ink-primary shadow-popover">
      <ReleaseActions updater={updater} />
    </aside>
  );
}

function ReleaseActions({ updater }: { updater: Updater }) {
  const { t } = useI18n();
  const state = useStore(updater.store);
  const busy = state.phase === "installing" || state.phase === "restarting";
  const later = useRef<HTMLButtonElement>(null);
  const review = useRef<HTMLButtonElement>(null);
  const wasReviewing = useRef(false);
  useLayoutEffect(() => {
    if (state.reviewing) later.current?.focus({ preventScroll: true });
    else if (wasReviewing.current) review.current?.focus({ preventScroll: true });
    wasReviewing.current = state.reviewing;
  }, [state.reviewing]);
  if (!state.release && !state.reviewing) return null;
  return (
    <div className="space-y-2">
      {state.release && <p role="status" className="font-medium">{t("update.available", { version: state.release.version })}</p>}
      {state.reviewing && state.release && !busy && (
        <div className="space-y-2 border-l-2 border-accent-warm pl-3">
          <p className="text-ink-secondary">{t("update.restartRisk")}</p>
          {state.release.notes && <p className="max-h-36 overflow-auto whitespace-pre-wrap break-words text-ink-secondary">{state.release.notes}</p>}
          <div className="flex justify-end">
            <Button type="button" size="sm" variant="accent" onClick={() => updater.install()}>{t("update.install")}</Button>
          </div>
        </div>
      )}
      {busy && <p role="status">{t(state.phase === "restarting" ? "update.restarting" : "update.installing")}</p>}
      {state.reviewing && state.error != null && <p role="alert" className="break-words text-accent-rose">{describeErrorSummary(state.error, t)}</p>}
      {!busy && (
        <div className="flex flex-wrap items-center gap-2">
          {state.release && <Button ref={review} type="button" size="sm" disabled={state.reviewing} onClick={() => updater.dispatch({ type: "review" })}>{t("update.review")}</Button>}
          {(state.notice || state.reviewing) && <Button ref={later} type="button" size="sm" variant="ghost" onKeyDown={event => { if (event.repeat && event.key === "Enter") event.preventDefault(); }} onClick={() => updater.dispatch({ type: "defer" })}>
            {t(state.release ? "update.later" : "common.close")}
          </Button>}
        </div>
      )}
    </div>
  );
}

const noUpdateState = () => null;
const noSubscription = () => () => {};

export function useDesktopUpdateEditor(open: boolean) {
  const updater = useContext(UpdateContext);
  const state = useSyncExternalStore(updater?.store.subscribe ?? noSubscription,
    updater?.store.getState ?? noUpdateState, noUpdateState);
  useEffect(() => {
    if (!open) updater?.dispatch({ type: "discardDraft" });
  }, [open, updater]);
  if (!updater || !state) return null;
  const draft = state.draft ?? state.info?.customEndpoint ?? "";
  const sourceChange = pendingSourceChange(state, draft);
  return { updater, state, draft, sourceChange, edited: state.draft !== null && !!sourceChange,
    invalid: !!draft.trim() && !isUpdateEndpoint(draft.trim()) };
}

type Editor = NonNullable<ReturnType<typeof useDesktopUpdateEditor>>;

export function DesktopUpdateSettings({ editor, savingSettings }: { editor: Editor | null; savingSettings: boolean }) {
  return editor ? <UpdateSettings editor={editor} savingSettings={savingSettings} /> : null;
}

function UpdateSettings({ editor, savingSettings }: { editor: Editor; savingSettings: boolean }) {
  const { t } = useI18n();
  const { updater, state, draft, sourceChange, invalid } = editor;
  const fieldId = useId();
  const installing = state.phase === "installing" || state.phase === "restarting";
  const external = state.info?.packageKind === "packageManager";
  const noKey = state.info && !state.info.enabled;
  const showCheck = !external && !noKey;
  const sourceError = state.info?.sourceError;
  const saving = state.phase === "saving";
  return (
    <section className="space-y-2.5 rounded-xl border border-hairline bg-surface px-3.5 py-3 text-xs text-ink-primary" aria-label={t("update.title")}>
      <div className="flex items-center justify-between gap-2">
        <h3 className="flex items-center gap-2 text-[13px] font-semibold"><Download className="h-4 w-4 text-ink-secondary" />{t("update.title")}</h3>
        {state.info?.currentVersion && (
          <span data-testid="update-current-version" className="font-mono text-[11px] text-ink-muted">
            {t("update.currentVersion", { version: state.info.currentVersion })}
          </span>
        )}
      </div>
      {external && <p className="text-ink-secondary">{t("update.managed")}</p>}
      {state.info && (!external || sourceError) && (
        <>
          {!external && <p className="text-ink-secondary">{t(noKey ? "update.noKey" : "update.schedule")}</p>}
          {sourceError && <div role="alert" className="space-y-1 break-words text-accent-rose">
            <p>{t("update.repairSource")}</p><p>{sourceError}</p>
          </div>}
          {(!noKey || sourceError) && (
            <>
              <label className="block font-medium" htmlFor={fieldId}>{t("update.source")}</label>
              <div className="flex flex-wrap items-center gap-2">
                <input id={fieldId} type="url" value={draft} placeholder={state.info.defaultEndpoint ?? undefined} disabled={saving || savingSettings || installing}
                  spellCheck={false} autoCapitalize="none" autoCorrect="off" aria-invalid={invalid}
                  onChange={e => updater.dispatch({ type: "edit", value: e.target.value })}
                  className="min-w-28 flex-1 rounded-md border border-hairline bg-canvas px-2 py-1.5 text-xs text-ink-primary" />
                {sourceError && !(editor.edited && !draft.trim()) && <Button type="button" size="sm" variant="ghost"
                  disabled={saving || savingSettings || installing} onClick={() => updater.dispatch({ type: "edit", value: "" })}>{t("common.clear")}</Button>}
                {editor.edited && <span role="status" className="text-ink-muted">{t("common.unsaved")}</span>}
              </div>
              {(invalid || (!draft && state.info.defaultEndpoint && !isUpdateEndpoint(state.info.defaultEndpoint))) && <p role="alert" className="text-accent-rose">{t("update.invalidSource")}</p>}
              {state.info.defaultEndpoint && <p className="text-ink-muted">{t("update.sourceDefault")}</p>}
            </>
          )}
          {!noKey && !sourceError && !updateEndpoint(state) && <p className="text-ink-secondary">{t("update.missingSource")}</p>}
        </>
      )}
      {showCheck && (
        <div className="flex flex-wrap items-center gap-2">
          <Button size="sm" variant="outline" disabled={saving || !!sourceChange || (state.info ? !canCheckUpdate(state) : state.phase !== "error") || state.phase === "checking" || state.reviewing || installing}
            onClick={() => updater.check()}>{t("update.check")}</Button>
          {state.phase === "loading" && <span role="status">{t("update.loading")}</span>}
          {state.phase === "checking" && <span role="status">{t("update.checking")}</span>}
          {state.phase === "current" && <span role="status">{t("update.current")}</span>}
        </div>
      )}
      {!state.reviewing && state.error != null && <p role="alert" className="break-words text-accent-rose">{describeErrorSummary(state.error, t)}</p>}
      {!sourceChange && <ReleaseActions updater={updater} />}
    </section>
  );
}
