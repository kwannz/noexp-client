/**
 * 职责：默认空会话首屏（CREAO 极简 1 行账号横幅、可折叠本机四项能力就绪条、可收起 4 列差异化引导卡与配方导入导出，`GTM-02` / `GTM-04`）。
 * 边界与依赖：归属 `src/app/`，连接 `@/core/account/*`、`@/features/workspace/store`、`@/features/skills/skillLogic` 与 `@/features/schedules/scheduleLogic`。
 * 核心不变量/约束：群聊房间（`isGroupRoom` 或 `groupBotCount > 0`）绝不渲染欢迎首屏；余额与能力状态 100% 取自后端实时响应；零 `as` 断言。
 */
import { useEffect, useRef, useState, type ChangeEvent, type ComponentType } from "react";
import { ArrowRight, Check, ChevronDown, ChevronUp, Copy, Download, Eye, EyeOff, FolderOpen, GitBranch, Globe, KeyRound, ListChecks, Loader2, Monitor, MousePointerClick, Play, RefreshCw, ShieldCheck, Terminal, Upload, type LucideProps } from "lucide-react";
import { describeBetaCredit, formatAccountMoney, resolveAccountDisplayState, SIGN_IN_PHASE_KEYS } from "@/core/account/accountFlow";
import { useCapabilityReadiness, type CapabilityId, type CapabilityReadinessItem } from "@/core/account/readiness";
import type { NoexpAccount } from "@/core/account/useNoexpAccount";
import type { AskRequest, ConversationTreeView, GlobalConfig, Skill, WorkflowState } from "@/core/bindings";
import { describeAppError, type ShowToast } from "@/core/errors";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { useSkillsCatalog } from "@/core/skillsCatalog";
import { ipc, isTauriRuntime } from "@/core/transport";
import { triggerTextDownload } from "@/ui/download";
import { PRESS_TRANSITION } from "@/ui/motion";
import { Badge, Button } from "@/ui/primitives";
import { cn, copyToClipboard } from "@/ui/utils";
import { exportScheduleDefinition, importScheduleDefinition, SCHEDULE_FILE_REASON_KEYS, ScheduleFileError } from "@/features/schedules/scheduleLogic";
import { exportSkillsToJson, parseImportedSkills } from "@/features/skills/skillLogic";
import { useWorkspaceSnapshot } from "@/features/workspace/store";
import "./workspaceHome.css";

export function showMainWelcome(view: {
  tree: ConversationTreeView | null;
  owner: string | null;
  ready: boolean;
  running: boolean;
  pendingApprovals: readonly Pick<AskRequest, "conversationId">[];
  activeWorkflow: Pick<WorkflowState, "conversationId" | "stage"> | null;
  toolsOpen: boolean;
  hasTurnError?: boolean;
  isGroupRoom?: boolean;
  groupBotCount?: number;
}): boolean {
  const {
    tree, owner, ready, running, pendingApprovals, activeWorkflow, toolsOpen,
    hasTurnError = false, isGroupRoom = false, groupBotCount = 0,
  } = view;
  if (isGroupRoom || groupBotCount > 0) return false;
  const hasActivePendingApproval = Boolean(
    owner && pendingApprovals.some((ask) => ask.conversationId === owner),
  );
  const hasActivePendingPlan = Boolean(
    owner && activeWorkflow && activeWorkflow.conversationId === owner && activeWorkflow.stage === "awaiting_approval",
  );
  return Boolean(owner && tree && tree.conversation.id === owner && !tree.conversation.parentConversationId
    && ready && !running && !hasActivePendingApproval && !hasActivePendingPlan && !toolsOpen && !hasTurnError
    && !tree.conversation.rootMessageId && tree.activePath.length === 0 && tree.interruptedRuns.length === 0);
}

const CHARCOAL_BUTTON = cn(
  "inline-flex shrink-0 items-center gap-1.5 h-8 px-3.5 rounded-full bg-[#1f1f1f] text-white text-xs font-medium hover:bg-[#333333] active:scale-[0.98] duration-fast focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#1f1f1f]/30 focus-visible:ring-offset-2 focus-visible:ring-offset-canvas dark:bg-primary dark:text-primary-ink dark:hover:opacity-90",
  PRESS_TRANSITION,
);
const CHARCOAL_XS_BUTTON = cn(
  "inline-flex shrink-0 items-center gap-1 h-6 px-2.5 rounded-md bg-[#1f1f1f] text-white text-[11px] font-medium hover:bg-[#333333] active:scale-[0.98] duration-fast disabled:opacity-45 disabled:pointer-events-none dark:bg-primary dark:text-primary-ink",
  PRESS_TRANSITION,
);
const NEUTRAL_PILL_BUTTON = cn(
  "inline-flex shrink-0 items-center gap-1.5 h-7 px-3 rounded-full border border-[#e5e2dc] dark:border-hairline bg-[#faf9f7] dark:bg-canvas text-xs font-medium text-ink-primary hover:bg-[#f1efe9] dark:hover:bg-subtle hover:border-[#d5d0c7] active:scale-[0.98] duration-fast focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/25",
  PRESS_TRANSITION,
);
const LINK_BUTTON = "inline-flex h-7 items-center rounded-full border border-[#e5e2dc] dark:border-hairline bg-surface px-3 text-xs font-medium text-ink-primary hover:bg-subtle";

const READINESS_COLLAPSED_KEY = "noexp-home-readiness-collapsed";
const CARDS_HIDDEN_KEY = "noexp-home-cards-hidden";

const CAP_LABEL: Record<CapabilityId, TranslationKey> = { ego: "home.capEgo", computer: "home.capComputer", ssh: "home.capSsh", git: "home.capGit" };
const CAP_GUIDE: Record<CapabilityId, readonly [TranslationKey, TranslationKey]> = {
  ego: ["home.capGuideEgoPerm", "home.capGuideEgoMissing"], computer: ["home.capGuideComputerPerm", "home.capGuideComputerMissing"],
  ssh: ["home.capGuideSshPerm", "home.capGuideSshMissing"], git: ["home.capGuideGitPerm", "home.capGuideGitMissing"],
};
const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

function readStoredFlag(key: string): boolean {
  try {
    return typeof localStorage !== "undefined" && localStorage.getItem(key) === "1";
  } catch {
    return false;
  }
}

function writeStoredFlag(key: string, value: boolean): void {
  try {
    if (typeof localStorage !== "undefined") localStorage.setItem(key, value ? "1" : "0");
  } catch (err) {
    logWarn("home", "storage_write_failed", err);
  }
}

function tr(locale: string, en: string, zhCN: string, zhTW: string): string {
  if (locale === "zh-CN") return zhCN;
  if (locale === "zh-TW") return zhTW;
  return en;
}

export interface WorkspaceHomeActionsProps {
  conversationId: string | null; bound: boolean; account: NoexpAccount; config: GlobalConfig | null; activeSkill: Skill | null;
  isGroupRoom?: boolean; groupBotCount?: number;
  onSaveConfig: (next: GlobalConfig) => Promise<true | { error: unknown }>; onApplySkill: (skill: Skill) => void;
  onFiles: () => void; onBrowser: () => void; onComputer: () => void; onWorkflow: () => void;
  onOpenSsh?: () => void;
  onOpenDiagnostics: () => void; onOpenSettings: () => void; showToast: ShowToast;
}

export function WorkspaceHomeActions({
  conversationId, bound, account, config, activeSkill, isGroupRoom = false, groupBotCount = 0,
  onSaveConfig, onApplySkill, onFiles, onBrowser, onComputer, onWorkflow, onOpenSsh, onOpenDiagnostics, onOpenSettings, showToast,
}: WorkspaceHomeActionsProps) {
  const { t, locale } = useI18n();
  const desktop = isTauriRuntime();
  const view = resolveAccountDisplayState(account, account.local);
  const deviceName = account.status?.suggestedDeviceName?.trim() || t("account.defaultDeviceName");
  const registerUrl = account.status?.pages.register ?? null;
  const purchaseUrl = account.status?.pages.purchase ?? null;
  const usageUrl = account.status?.pages.usage ?? null;

  const [authUi, setAuthUi] = useState({ copied: false, opening: false });
  const [registerOpened, setRegisterOpened] = useState(false);
  const [keyUi, setKeyUi] = useState<{ value: string; saving: boolean; error: string | null }>({ value: "", saving: false, error: null });
  const [recipe, setRecipe] = useState<{ open: boolean; text: string; busy: boolean; error: string | null }>({ open: false, text: "", busy: false, error: null });
  const [readinessCollapsed, setReadinessCollapsed] = useState(() => readStoredFlag(READINESS_COLLAPSED_KEY));
  const [cardsHidden, setCardsHidden] = useState(() => readStoredFlag(CARDS_HIDDEN_KEY));
  const fileInputRef = useRef<HTMLInputElement>(null);
  const manualKeyDetailsRef = useRef<HTMLDetailsElement>(null);

  useEffect(() => {
    if (view.kind !== "signed_out") setRegisterOpened(false);
  }, [view.kind]);

  useEffect(() => {
    if (config?.hasApiKey && manualKeyDetailsRef.current) {
      manualKeyDetailsRef.current.open = false;
    }
  }, [config?.hasApiKey]);

  const { status: workspaceStatus, error: workspaceError } = useWorkspaceSnapshot(conversationId);
  const readiness = useCapabilityReadiness(!isGroupRoom && groupBotCount === 0, workspaceStatus, workspaceError);
  const skills = useSkillsCatalog((s) => s.skills);

  if (isGroupRoom || groupBotCount > 0) return null;

  const toggleReadinessCollapsed = () => {
    setReadinessCollapsed((prev) => {
      const next = !prev;
      writeStoredFlag(READINESS_COLLAPSED_KEY, next);
      return next;
    });
  };

  const toggleCardsHidden = () => {
    setCardsHidden((prev) => {
      const next = !prev;
      writeStoredFlag(CARDS_HIDDEN_KEY, next);
      return next;
    });
  };

  const handleSaveManualKey = async () => {
    const trimmed = keyUi.value.trim();
    if (!trimmed || !config || keyUi.saving || account?.credentialsBusy) return;
    setKeyUi((s) => ({ ...s, saving: true, error: null }));
    try {
      const next = { ...config, apiKey: trimmed, hasApiKey: true, gatewayMigrationNotice: false };
      const res = account ? await account.saveSettings(() => onSaveConfig(next)) : await onSaveConfig(next);
      if (res === null) {
        setKeyUi((s) => ({ ...s, saving: false }));
        return;
      }
      setKeyUi(res === true ? { value: "", saving: false, error: null } : { value: keyUi.value, saving: false, error: describeAppError(res.error, t).summary });
    } catch (err) { setKeyUi((s) => ({ ...s, saving: false, error: describeAppError(err, t).summary })); }
  };

  const handleExportRecipe = async () => {
    setRecipe((s) => ({ ...s, error: null }));
    try {
      if (activeSkill || skills.length > 0) {
        triggerTextDownload(exportSkillsToJson(activeSkill ? [activeSkill] : skills), activeSkill ? "noexp-recipe.json" : "noexp-skills.json", "application/json;charset=utf-8");
      } else {
        const jobs = await ipc.listScheduleJobs();
        triggerTextDownload(jobs.length > 0 ? exportScheduleDefinition(jobs[0]) : exportSkillsToJson([]), jobs.length > 0 ? "noexp-schedule.json" : "noexp-skills.json", "application/json;charset=utf-8");
      }
      showToast(t("home.recipeExported"));
    } catch (err) { logWarn("recipe", "export_recipe_failed", err); showToast(err, "error"); }
  };

  const applyImportedRecipeText = async (raw: string) => {
    const trimmed = raw.trim();
    if (!trimmed) return;
    setRecipe((s) => ({ ...s, busy: true, error: null }));
    try {
      let isSchedule = false;
      if (trimmed.startsWith("{")) {
        try { const p: unknown = JSON.parse(trimmed); isSchedule = isRecord(p) && p.format === "noexp.schedule"; } catch { isSchedule = false; }
      }
      if (isSchedule) {
        const saved = await ipc.saveScheduleJob({ ...importScheduleDefinition(trimmed), enabled: false });
        setRecipe({ open: false, text: "", busy: false, error: null });
        showToast(t("home.recipeImportedSchedule", { name: saved.name }));
        return;
      }
      const parsed = parseImportedSkills(trimmed);
      if (!parsed.ok) { setRecipe((s) => ({ ...s, busy: false, error: parsed.error })); return; }
      const imported = await ipc.importSkills(parsed.skills);
      await useSkillsCatalog.getState().refresh();
      if (imported[0]) onApplySkill(imported[0]);
      setRecipe({ open: false, text: "", busy: false, error: null });
      showToast(t("home.recipeImportedSkills", { count: imported.length }));
    } catch (err) {
      setRecipe((s) => ({ ...s, busy: false, error: err instanceof ScheduleFileError ? t(SCHEDULE_FILE_REASON_KEYS[err.reason]) : describeAppError(err, t).summary }));
    }
  };

  const onRecipeFile = async (ev: ChangeEvent<HTMLInputElement>) => {
    const file = ev.target.files?.[0];
    ev.target.value = "";
    if (!file) return;
    try { await applyImportedRecipeText(await file.text()); }
    catch (err) { setRecipe((s) => ({ ...s, error: describeAppError(err, t).summary })); }
  };

  const points: Array<{ id: string; title: TranslationKey; description: TranslationKey; action: TranslationKey; steps: ComponentType<LucideProps>[]; onClick: () => void }> = [
    { id: "files", title: "home.filesCardTitle", description: bound ? "home.filesBound" : "home.filesCardDesc", action: bound ? "home.browseFiles" : "home.chooseFolder", steps: [FolderOpen, GitBranch], onClick: onFiles },
    { id: "browser", title: "browser.tabName", description: "home.browserDesc", action: "home.browserAction", steps: [Globe, MousePointerClick], onClick: onBrowser },
    { id: "computer", title: "home.capComputerTitle", description: "home.capComputerDesc", action: "home.capComputerAction", steps: [Monitor, ShieldCheck], onClick: desktop ? onComputer : onOpenDiagnostics },
    { id: "workflow", title: "home.workflowCardTitle", description: "home.workflowCardDesc", action: "home.workflowAction", steps: [Terminal, ListChecks, Play], onClick: onWorkflow },
  ];
  const activeError = account.actionError ?? (view.kind === "signed_out" || view.kind === "balance_unavailable" ? view.error : null);
  const capAction = (item: CapabilityReadinessItem) =>
    item.id === "ego" ? onBrowser() : item.id === "computer" ? (desktop ? onComputer() : onOpenDiagnostics()) : item.id === "ssh" ? (onOpenSsh ?? onWorkflow)() : onFiles();

  const signedOutSummary = tr(
    locale,
    "Sign in to sync your NOEXP balance, models, and beta credit.",
    "一键登录 NOEXP，同步实时余额、模型目录与内测额度。",
    "一鍵登入 NOEXP，同步即時餘額、模型目錄與內測額度。",
  );

  return <>
    <section
      data-testid="home-account-hero"
      data-account-state={view.kind}
      className="rounded-xl border border-[#e8e5df] dark:border-hairline bg-surface px-4 py-2.5 space-y-2"
    >
      {view.kind === "lan" && (
        <div className="flex flex-wrap items-center justify-between gap-3">
          <p role="note" className="text-xs text-ink-secondary min-w-0 flex-1">{t("account.lanManual")}</p>
          <Button variant="outline" size="sm" onClick={onOpenSettings}><KeyRound className="h-3.5 w-3.5" />{t("toast.openSettings")}</Button>
        </div>
      )}
      {view.kind === "signing_in" && (
        <div className="space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-xs font-medium text-ink-primary">
              <Loader2 className="h-3.5 w-3.5 animate-spin text-ink-muted shrink-0" />
              <span role="status" aria-live="polite">{t(SIGN_IN_PHASE_KEYS[view.phase])}</span>
            </div>
            <Button variant="outline" size="xs" disabled={account.busy || view.phase === "setting_up"} onClick={() => void account.cancel()}>{t("account.cancel")}</Button>
          </div>
          {(desktop || view.authorizeUrl) && (
            <div className="flex flex-wrap items-center gap-2">
              {desktop ? (
                <Button variant="outline" size="xs" disabled={authUi.opening || !view.canOpen || view.phase !== "waiting_browser"} onClick={() => {
                  setAuthUi((s) => ({ ...s, opening: true }));
                  void ipc.noexpSignInOpen(view.loginId).catch((err) => { logWarn("account", "home_reopen_failed", err); showToast(err, "error"); }).finally(() => setAuthUi((s) => ({ ...s, opening: false })));
                }}>{authUi.opening && <Loader2 className="h-3 w-3 animate-spin" />}{t("account.authorize")}</Button>
              ) : view.authorizeUrl ? <a href={view.authorizeUrl} target="_blank" rel="noopener noreferrer" className={LINK_BUTTON}>{t("account.authorize")}</a> : null}
              {view.authorizeUrl && (
                <Button variant="ghost" size="xs" onClick={() => void copyToClipboard(view.authorizeUrl!).then((copied) => setAuthUi((s) => ({ ...s, copied })))}>
                  {authUi.copied ? <Check className="h-3 w-3 text-accent-emerald" /> : <Copy className="h-3 w-3" />}{t(authUi.copied ? "account.linkCopied" : "account.copyLink")}
                </Button>
              )}
            </div>
          )}
        </div>
      )}
      {view.kind === "signed_out" && (
        <div className="space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2.5 max-sm:flex-col max-sm:items-stretch">
            <div className="min-w-0 flex-1 flex flex-wrap items-baseline gap-x-2.5 gap-y-0.5">
              <span className="text-[13px] font-medium text-ink-primary shrink-0">{t("account.title")}</span>
              <span className="text-xs text-ink-secondary truncate">{signedOutSummary}</span>
              {view.terminalSignIn && <span role="status" className="text-xs text-ink-muted">{t(SIGN_IN_PHASE_KEYS[view.terminalSignIn.phase])}</span>}
            </div>
            <div className="flex flex-wrap items-center gap-2 shrink-0">
              {registerUrl && (desktop ? (
                <Button size="sm" variant="outline" data-testid="home-register-btn" className="rounded-full" onClick={() => { setRegisterOpened(true); void ipc.openNoexpPage("register").catch((err) => showToast(err, "error")); }}>
                  {t("account.register")}
                </Button>
              ) : (
                <a data-testid="home-register-btn" href={registerUrl} target="_blank" rel="noopener noreferrer" onClick={() => setRegisterOpened(true)} className={LINK_BUTTON}>
                  {t("account.register")}
                </a>
              ))}
              <button type="button" data-testid="home-sign-in-btn" disabled={account.busy} onClick={() => void account.startSignIn(deviceName)} className={CHARCOAL_BUTTON}>
                {account.busy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}{t("account.signInHero")}<ArrowRight className="h-3.5 w-3.5" strokeWidth={1.8} aria-hidden="true" />
              </button>
            </div>
          </div>
          {registerOpened && (
            <p data-testid="home-register-followup" role="status" aria-live="polite" className="text-xs text-ink-secondary bg-subtle/60 rounded-lg px-2.5 py-1.5">
              {tr(
                locale,
                'Registration page opened in your browser. Once registered, click "Sign in with NOEXP" above to bind this device.',
                "已在浏览器打开注册页。完成注册后，点击上方「使用 NOEXP 一键登录」即可自动授权绑定本机。",
                "已在瀏覽器開啟註冊頁。完成註冊後，點擊上方「使用 NOEXP 一鍵登入」即可自動授權綁定本機。",
              )}
            </p>
          )}
          <details ref={manualKeyDetailsRef} data-testid="home-manual-key-disclosure" className="pt-1.5 border-t border-hairline/60 text-xs">
            <summary className="cursor-pointer select-none text-ink-muted hover:text-ink-secondary list-none inline-flex items-center gap-1.5">
              <KeyRound className="h-3 w-3" /><span>{t("account.manualKeyDisclosure")}</span>
              {config?.hasApiKey && (
                <Badge variant="neutral" className="ml-1">{tr(locale, "Configured", "已配置", "已配置")}</Badge>
              )}
            </summary>
            <form onSubmit={(e) => { e.preventDefault(); void handleSaveManualKey(); }} className="mt-2 flex flex-wrap items-center gap-2">
              <input type="password" value={keyUi.value} onChange={(e) => setKeyUi((s) => ({ ...s, value: e.target.value }))} placeholder={t("account.manualKeyPlaceholder")} autoComplete="off"
                className="h-8 min-w-0 flex-1 rounded-lg border border-hairline bg-canvas px-2.5 font-mono text-xs text-ink-primary focus:border-strong focus:outline-none" />
              <Button type="submit" size="sm" variant="outline" disabled={keyUi.saving || account?.credentialsBusy || !keyUi.value.trim() || !config}>{t(keyUi.saving ? "common.saving" : "common.save")}</Button>
              <Button type="button" size="sm" variant="ghost" onClick={onOpenSettings}>{t("settings.title")}</Button>
            </form>
            {keyUi.error && <p role="alert" className="mt-1 text-xs text-accent-rose">{keyUi.error}</p>}
          </details>
        </div>
      )}
      {(view.kind === "balance_ok" || view.kind === "balance_low" || view.kind === "balance_unavailable") && (
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0 flex-1 space-y-0.5">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-xs font-medium text-ink-secondary">{t("account.balance")}</span>
              <span data-testid="home-account-balance" className="text-sm font-semibold font-mono tabular-nums text-ink-primary">
                {view.kind === "balance_unavailable" ? t(view.refreshing ? "common.loading" : "account.unavailable") : formatAccountMoney(view.summary.balance, view.summary.currency, locale)}
              </span>
              {view.kind === "balance_low" && <Badge variant="warm">{t("account.lowBalanceShort")}</Badge>}
              {(view.kind === "balance_ok" || view.kind === "balance_low") && view.summary.appGroup && (
                <Badge variant="neutral">{view.summary.appGroup.name}</Badge>
              )}
            </div>
            {(view.kind === "balance_ok" || view.kind === "balance_low") && (
              <div className="flex flex-wrap items-center gap-x-3 gap-y-0.5">
                <p data-testid="home-account-usage" className="text-[11.5px] text-ink-secondary tabular-nums">
                  {t("account.monthSummaryCompact", {
                    charge: formatAccountMoney(view.summary.month.actualCost, view.summary.currency, locale, 4),
                    requests: new Intl.NumberFormat(locale).format(view.summary.month.requests),
                    tokens: new Intl.NumberFormat(locale).format(view.summary.month.totalTokens),
                  })}
                </p>
                <p data-testid="home-account-credit" className="text-[11.5px] text-ink-muted">{describeBetaCredit(view.summary, locale, t, 4)}</p>
              </div>
            )}
          </div>
          <div className="flex flex-wrap items-center gap-1.5 shrink-0">
            {view.setupNeeded && (
              <button type="button" className={CHARCOAL_XS_BUTTON} disabled={account.busy} onClick={() => void account.setup(deviceName)}>
                {t("account.setup")}
              </button>
            )}
            {usageUrl && (desktop
              ? <Button size="xs" variant="outline" onClick={() => void ipc.openNoexpPage("usage").catch((err) => showToast(err, "error"))}>{t("account.usage")}</Button>
              : <a href={usageUrl} target="_blank" rel="noopener noreferrer" className={LINK_BUTTON}>{t("account.usage")}</a>)}
            {purchaseUrl && (desktop
              ? (view.kind === "balance_low"
                ? <button type="button" className={CHARCOAL_XS_BUTTON} onClick={() => void ipc.openNoexpPage("purchase").catch((err) => showToast(err, "error"))}>{t("account.purchase")}</button>
                : <Button size="xs" variant="outline" onClick={() => void ipc.openNoexpPage("purchase").catch((err) => showToast(err, "error"))}>{t("account.purchase")}</Button>)
              : <a href={purchaseUrl} target="_blank" rel="noopener noreferrer" className={LINK_BUTTON}>{t("account.purchase")}</a>)}
            <Button size="xs" variant="ghost" disabled={account.refreshing || account.busy} onClick={() => void account.refresh()} aria-label={t("account.refresh")}>
              <RefreshCw className={cn("h-3 w-3", account.refreshing && "animate-spin")} />
            </Button>
          </div>
        </div>
      )}
      {activeError != null && <p role="alert" data-testid="home-account-error" className="text-xs text-accent-rose">{describeAppError(activeError, t).summary}</p>}
    </section>

    <section
      data-testid="home-readiness-strip"
      aria-label={t("home.readinessTitle")}
      className="mt-2.5 rounded-xl border border-[#e8e5df] dark:border-hairline bg-surface px-3.5 py-2"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-1.5 min-w-0 flex-1">
          <span className="text-[11px] font-medium text-ink-muted mr-1 shrink-0">{t("home.readinessTitle")}</span>
          {!readinessCollapsed && readiness.items.map((item) => {
            const checking = readiness.loading && !readiness.probed;
            const [permKey, missingKey] = CAP_GUIDE[item.id];
            const label = t(checking ? "home.capStateChecking" : item.state === "ready" ? "home.capStateReady" : item.state === "permission_required" ? "home.capStatePermission" : "home.capStateMissing");
            return (
              <button
                key={item.id}
                type="button"
                data-capability-id={item.id}
                data-capability-state={checking ? "checking" : item.state}
                title={item.state === "ready" ? (item.detail ?? undefined) : t(item.state === "permission_required" ? permKey : missingKey)}
                onClick={() => capAction(item)}
                className={cn(
                  "inline-flex items-center gap-1.5 rounded-full border border-[#e8e5df] dark:border-hairline bg-[#faf9f7] dark:bg-canvas px-2.5 py-1 text-[11.5px] text-ink-primary hover:bg-[#f1efe9] dark:hover:bg-subtle duration-fast",
                  PRESS_TRANSITION,
                )}
              >
                <span
                  aria-hidden="true"
                  className={cn(
                    "h-1.5 w-1.5 rounded-full shrink-0",
                    checking ? "bg-ink-muted" : item.state === "ready" ? "bg-accent-emerald" : item.state === "permission_required" ? "bg-amber-500" : "bg-ink-muted/50",
                  )}
                />
                <span className="font-medium truncate">{t(CAP_LABEL[item.id])}</span>
                <span className="text-ink-muted text-[10.5px] hidden sm:inline">· {label}</span>
              </button>
            );
          })}
        </div>
        <div className="flex items-center gap-1 shrink-0">
          {!readinessCollapsed && (
            <button
              type="button"
              disabled={readiness.loading}
              onClick={() => void readiness.recheck()}
              title={t("home.readinessRecheck")}
              aria-label={t("home.readinessRecheck")}
              className="inline-flex h-6 w-6 items-center justify-center rounded-md text-ink-muted hover:bg-subtle hover:text-ink-primary disabled:opacity-50"
            >
              <RefreshCw className={cn("h-3 w-3", readiness.loading && "animate-spin")} />
            </button>
          )}
          <button
            type="button"
            data-testid="home-readiness-toggle"
            aria-expanded={!readinessCollapsed}
            onClick={toggleReadinessCollapsed}
            title={readinessCollapsed ? tr(locale, "Show capabilities", "展开能力状态", "展開能力狀態") : tr(locale, "Collapse capabilities", "收起能力状态", "收起能力狀態")}
            className="inline-flex h-6 items-center gap-1 rounded-md px-1.5 text-[11px] text-ink-muted hover:bg-subtle hover:text-ink-primary"
          >
            {readinessCollapsed ? <ChevronDown className="h-3.5 w-3.5" /> : <ChevronUp className="h-3.5 w-3.5" />}
          </button>
        </div>
      </div>
    </section>

    <section aria-labelledby="home-can-do" className="mt-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-baseline gap-2.5 min-w-0">
          <h2 id="home-can-do" className="font-display text-xs font-semibold uppercase tracking-[0.1em] text-ink-secondary">
            {t("home.canDo")}
          </h2>
          {!cardsHidden && <p className="text-xs text-ink-muted truncate hidden sm:block">{t("home.canDoHint")}</p>}
        </div>
        <div className="flex items-center gap-1.5">
          {!cardsHidden && (
            <>
              <Button size="xs" variant="ghost" data-testid="home-export-recipe" onClick={() => void handleExportRecipe()} className="text-ink-secondary hover:text-ink-primary"><Download className="h-3 w-3" />{t("home.recipeExport")}</Button>
              <Button size="xs" variant="ghost" data-testid="home-import-recipe" onClick={() => setRecipe((s) => ({ ...s, open: !s.open }))} className="text-ink-secondary hover:text-ink-primary"><Upload className="h-3 w-3" />{t("home.recipeImport")}</Button>
              <input ref={fileInputRef} type="file" accept=".json,.md,application/json,text/markdown" className="hidden" onChange={(e) => void onRecipeFile(e)} />
            </>
          )}
          <button
            type="button"
            data-testid="home-cards-toggle"
            onClick={toggleCardsHidden}
            className="inline-flex h-6 items-center gap-1 rounded-md px-2 text-[11px] text-ink-muted hover:bg-subtle hover:text-ink-primary"
          >
            {cardsHidden ? <Eye className="h-3 w-3" /> : <EyeOff className="h-3 w-3" />}
            <span>{cardsHidden ? tr(locale, "Show cards", "显示引导卡", "顯示引導卡") : tr(locale, "Hide", "隐藏", "隱藏")}</span>
          </button>
        </div>
      </div>

      {!cardsHidden && recipe.open && (
        <div data-testid="home-import-recipe-panel" className="mt-3 rounded-xl border border-[#e8e5df] dark:border-hairline bg-surface p-3 space-y-2 text-xs">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-ink-secondary">{t("home.recipeImportHint")}</span>
            <Button size="xs" variant="outline" onClick={() => fileInputRef.current?.click()}><Upload className="h-3 w-3" />{t("home.recipeImportSelectFile")}</Button>
          </div>
          <textarea rows={3} value={recipe.text} onChange={(e) => setRecipe((s) => ({ ...s, text: e.target.value }))} placeholder={t("skills.importPlaceholder")}
            className="w-full rounded-lg border border-hairline bg-canvas p-2 font-mono text-[11px] text-ink-primary placeholder:text-ink-muted focus:border-strong focus:outline-none" />
          {recipe.error && <p role="alert" className="text-accent-rose">{recipe.error}</p>}
          <div className="flex justify-end gap-1.5">
            <Button size="xs" variant="ghost" onClick={() => setRecipe((s) => ({ ...s, open: false, error: null }))}>{t("common.cancel")}</Button>
            <button type="button" className={CHARCOAL_XS_BUTTON} disabled={recipe.busy || !recipe.text.trim()} onClick={() => void applyImportedRecipeText(recipe.text)}>{t("skills.importAction")}</button>
          </div>
        </div>
      )}

      {!cardsHidden && (
        <div className="mt-3 grid grid-cols-2 lg:grid-cols-4 gap-3 max-sm:grid-cols-1">
          {points.map((point) => (
            <article
              key={point.id}
              data-home-start={point.id}
              className="flex min-w-0 flex-col overflow-hidden rounded-2xl border border-[#e8e5df] dark:border-hairline bg-surface hover:border-[#d5d0c7] dark:hover:border-strong hover:shadow-card-hover transition-[border-color,box-shadow] duration-base"
            >
              <div aria-hidden="true" className="flex h-16 items-center justify-center gap-2 bg-[#f6f5f2] dark:bg-sidebar-active/60">
                {point.steps.map((Step, index) => (
                  <span key={index} className="flex items-center gap-2">
                    {index > 0 && <ArrowRight className="h-3 w-3 text-ink-muted" strokeWidth={1.5} />}
                    <span className="grid h-7 w-7 place-items-center rounded-lg border border-[#e8e5df] dark:border-hairline bg-surface text-neutral-600 dark:text-ink-secondary">
                      <Step className="h-3.5 w-3.5" strokeWidth={1.6} />
                    </span>
                  </span>
                ))}
              </div>
              <div className="flex flex-1 flex-col p-3.5">
                <h3 className="text-[13px] font-semibold text-ink-primary">{t(point.title)}</h3>
                <p className="mt-1 line-clamp-2 flex-1 text-xs leading-relaxed text-ink-secondary">{t(point.description)}</p>
                <button type="button" onClick={point.onClick} className={cn(NEUTRAL_PILL_BUTTON, "mt-3 self-start")}>
                  {t(point.action)}<ArrowRight className="h-3 w-3 text-ink-muted" strokeWidth={1.7} aria-hidden="true" />
                </button>
              </div>
            </article>
          ))}
        </div>
      )}
    </section>
  </>;
}
