/**
 * 职责：设置抽屉内 `ai.noexp.net` 账户管理分区（设备授权登录、状态回显、余额概览、退出登录与后台页面跳转）。
 * 边界与依赖：归属 `src/features/settings/`，消费 `@/core/account/*` 共享账户契约，不反向暴露给其他特性模块。
 * 核心不变量/约束：桌面端通过 `ipc.openNoexpPage` 打开受控外链，Web 壳层使用 `noopener noreferrer` 安全外链。
 */
import { useEffect, useState } from "react";
import { Loader2 } from "lucide-react";
import type { GatewayPage } from "@/core/bindings";
import { useI18n, type Locale, type TranslationKey } from "@/core/i18n";
import { ipc } from "@/core/transport";
import { Button } from "@/ui/primitives";
import { copyToClipboard } from "@/ui/utils";
import { SaveErrorNotice } from "./SaveErrorNotice";
import { AccountOverview } from "./AccountOverview";
import { canSignInHere, SIGN_IN_PHASE_KEYS, signInPending } from "@/core/account/accountFlow";
import type { NoexpAccount } from "@/core/account/useNoexpAccount";

const REGISTER_FOLLOWUP: Record<Locale, string> = {
  en: 'Registration page opened in your browser. Once registered, click "Sign in" above to authorize this device.',
  "zh-CN": "已在浏览器打开注册页。完成注册后，点击上方「登录」即可自动授权绑定本机。",
  "zh-TW": "已在瀏覽器開啟註冊頁。完成註冊後，點擊上方「登入」即可自動授權綁定本機。",
};

interface AccountSectionProps {
  account: NoexpAccount;
  desktop: boolean;
  /** A nonempty unsaved Key must be saved or discarded before account login can replace it. */
  keyDraftDirty?: boolean;
  settingsBusy?: boolean;
  hostname?: string;
}

export function AccountSection({ account, desktop, keyDraftDirty = false, settingsBusy = false, hostname = typeof location === "undefined" ? "" : location.hostname }: AccountSectionProps) {
  const { locale, t } = useI18n();
  const { status, loadError } = account;
  const [deviceName, setDeviceName] = useState("");
  const [nameEdited, setNameEdited] = useState(false);
  const [opening, setOpening] = useState<GatewayPage | "sign_in" | null>(null);
  const [openError, setOpenError] = useState<unknown>(null);
  const [failedLink, setFailedLink] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [clearAppKey, setClearAppKey] = useState(false);
  const [registerOpened, setRegisterOpened] = useState(false);
  const local = canSignInHere(desktop, hostname);
  const pending = account.signIn !== null && signInPending(account.signIn.phase);
  const canOpenAuthorizationPage = status?.loginPending?.loginId === account.signIn?.loginId
    ? status?.loginPending?.canOpenAuthorizationPage : account.started !== null;
  const blocked = account.busy || pending || settingsBusy;
  useEffect(() => {
    if (!status?.signedIn) setClearAppKey(false);
    else setRegisterOpened(false);
  }, [status?.signedIn]);
  useEffect(() => {
    if (!nameEdited && status?.suggestedDeviceName) setDeviceName(status.suggestedDeviceName);
  }, [status?.suggestedDeviceName, nameEdited]);

  const openPage = async (page: GatewayPage | "sign_in", link: string | null) => {
    setOpening(page); setOpenError(null); setFailedLink(null); setCopied(false);
    try {
      if (page === "sign_in") await ipc.noexpSignInOpen(account.signIn!.loginId);
      else await ipc.openNoexpPage(page);
    }
    catch (error) { setOpenError(error); setFailedLink(link); }
    finally { setOpening(null); }
  };
  const copy = async (url: string) => { setCopied(await copyToClipboard(url)); };
  const linkClass = "inline-flex h-7 items-center rounded-[6px] border border-hairline px-2.5 text-xs font-medium text-ink-primary hover:bg-subtle hover:border-strong";
  const page = (name: GatewayPage, label: TranslationKey, onOpen?: () => void) => {
    const url = status?.pages[name];
    return url && (desktop
      ? <Button key={name} variant="outline" size="sm" disabled={opening !== null} onClick={() => { onOpen?.(); void openPage(name, url); }}>{opening === name && <Loader2 className="h-3.5 w-3.5 animate-spin" />}{t(label)}</Button>
      : <a key={name} href={url} target="_blank" rel="noopener noreferrer" onClick={onOpen} className={linkClass}>{t(label)}</a>);
  };

  return <section aria-busy={!status && !loadError} data-testid="account-section" className="rounded-xl bg-elevated/70 border border-hairline p-4 space-y-3">
    <div className="flex items-center justify-between gap-3"><h3 className="text-[13px] font-medium text-ink-primary">{t("account.title")}</h3>{status && page("purchase", "account.purchase")}</div>
    {loadError != null && <><SaveErrorNotice error={loadError} testId="account-status-error" /><Button variant="outline" size="sm" onClick={() => void account.retry()}>{t("account.retry")}</Button></>}
    {!status && !loadError && <p role="status" className="text-xs text-ink-secondary">{t("account.loading")}</p>}
    {status && <>
      <p className="text-xs text-ink-secondary">{status.signedIn ? t("account.signedIn") : t("account.signedOut")}</p>
      {status.hasApiKey && <p className="text-xs text-ink-secondary">{status.keySource === "app" ? t("account.appKey") : t("account.manualKey")}</p>}
      {!local && <p role="note" className="text-xs text-ink-secondary">{t("account.lanManual")}</p>}
      {local && (!status.signedIn || status.setupNeeded) && <div className="space-y-2.5">
        <div className="flex flex-wrap gap-2">
          {!status.signedIn && !pending && <Button variant="accent" size="sm" disabled={blocked || keyDraftDirty || !deviceName.trim()} onClick={() => void account.startSignIn(deviceName)}>{account.busy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}{t("account.signIn")}</Button>}
          {!status.signedIn && !pending && page("register", "account.register", () => setRegisterOpened(true))}
          {pending && <Button variant="outline" size="sm" disabled={account.busy || account.signIn?.phase === "setting_up"} onClick={() => void account.cancel()}>{t("account.cancel")}</Button>}
          {status.signedIn && status.setupNeeded && <Button variant="outline" size="sm" disabled={blocked || keyDraftDirty || !deviceName.trim()} onClick={() => void account.setup(deviceName)}>{t("account.setup")}</Button>}
        </div>
        {registerOpened && !status.signedIn && !pending && (
          <p role="status" data-testid="account-register-followup" className="rounded-lg border border-hairline bg-surface px-3 py-2 text-xs text-ink-secondary">
            {REGISTER_FOLLOWUP[locale]}
          </p>
        )}
        {keyDraftDirty && <p className="text-xs text-accent-warm">{t("account.unsavedKey")}</p>}
        {status.hasApiKey && <p className="text-xs text-ink-secondary">{t("account.replaceKey")}</p>}
        <label className="block text-xs text-ink-secondary">{t("account.deviceName")}
          <input value={deviceName} disabled={blocked} maxLength={120} onChange={event => { setNameEdited(true); setDeviceName(event.target.value); }} className="mt-1 w-full rounded-md border border-hairline bg-subtle px-2 py-1.5 text-ink-primary focus:outline-none focus:ring-1 focus:ring-primary/30" autoComplete="off" />
        </label>
      </div>}
      {account.signIn && <p role="status" aria-live="polite" className="text-xs text-ink-secondary">{t(SIGN_IN_PHASE_KEYS[account.signIn.phase])}</p>}
      {account.signIn?.errorCode && <SaveErrorNotice error={{ code: account.signIn.errorCode }} testId="account-sign-in-error" />}
      {pending && (desktop || account.started) && <div className="space-y-2">
        {account.started?.opened === false && <p className="text-xs text-ink-secondary">{t("account.openLink")}</p>}
        <div className="flex flex-wrap gap-2">
          {desktop
            ? <Button variant="outline" size="sm" disabled={opening !== null || !canOpenAuthorizationPage || account.signIn?.phase !== "waiting_browser"} onClick={() => void openPage("sign_in", account.started?.authorizeUrl ?? null)}>{opening === "sign_in" && <Loader2 className="h-3.5 w-3.5 animate-spin" />}{t("account.authorize")}</Button>
            : <a href={account.started!.authorizeUrl} target="_blank" rel="noopener noreferrer" className={linkClass}>{t("account.authorize")}</a>}
          {account.started && <Button variant="ghost" size="sm" onClick={() => void copy(account.started!.authorizeUrl)}>{copied ? t("account.linkCopied") : t("account.copyLink")}</Button>}
        </div>
      </div>}
      {account.actionError != null && <><SaveErrorNotice error={account.actionError} testId="account-action-error" /><Button variant="outline" size="sm" disabled={blocked} onClick={() => void account.retry()}>{t("account.retry")}</Button></>}
      {account.summaryError != null && <div className="space-y-1"><p className="text-xs text-ink-secondary">{t("account.unavailable")}</p><SaveErrorNotice error={account.summaryError} testId="account-summary-error" /></div>}
      {local && status.signedIn && <>
        {account.summary && <AccountOverview summary={account.summary} />}
        <Button variant="outline" size="sm" disabled={account.refreshing || blocked} onClick={() => void account.refresh()}>{account.refreshing && <Loader2 className="h-3.5 w-3.5 animate-spin" />}{t("account.refresh")}</Button>
        <div className="space-y-2 border-t border-hairline pt-3">
          {status.keySource === "app" && <label className="flex items-start gap-2 text-xs text-ink-secondary"><input type="checkbox" checked={clearAppKey} disabled={blocked} onChange={event => setClearAppKey(event.target.checked)} />{t("account.clearAppKey")}</label>}
          <p className="text-[11px] text-ink-muted">{t("account.signOutDetail")}</p>
          <Button variant="outline" size="sm" disabled={blocked} onClick={() => void account.signOut(clearAppKey)}>{t("account.signOut")}</Button>
        </div>
      </>}
      {account.remoteRevoked === false && <p role="alert" className="text-xs text-accent-warm">{t("account.revokeFailed")}</p>}
      <div className="flex flex-wrap gap-2">{page("usage", "account.usage")}{page("keys", "account.keys")}{page("connections", "account.connections")}</div>
    </>}
    {openError != null && <div className="space-y-1.5"><SaveErrorNotice error={openError} testId="account-open-error" />{failedLink && <div className="flex items-center gap-2 text-[11px]"><span className="min-w-0 truncate font-mono text-ink-secondary select-all">{failedLink}</span><Button variant="ghost" size="xs" onClick={() => void copy(failedLink)}>{copied ? t("account.linkCopied") : t("account.copyLink")}</Button></div>}</div>}
  </section>;
}
