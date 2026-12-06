/**
 * 职责：默认空会话首屏（一键登录 NOEXP 引导卡与真实余额/试用额度、四项本机能力真实就绪条、4 张核心差异化引导卡及可分享配方导入导出，`GTM-02` / `GTM-04`）。
 * 边界与依赖：归属 `src/app/`，连接 `@/core/account/*`、`@/features/workspace/store`、`@/features/skills/skillLogic` 与 `@/features/schedules/scheduleLogic`。
 * 核心不变量/约束：余额与能力状态 100% 取自后端实时响应（缺失时明示不可用，零写死数字）；配方导入导出复用既有 CREAO-10 / Skill JSON 格式。
 */
import { useRef, useState, type ChangeEvent, type ComponentType } from "react";
import { ArrowRight, Check, Copy, CornerDownRight, Download, FolderOpen, GitBranch, Globe, KeyRound, ListChecks, Loader2, Monitor, MousePointerClick, Play, RefreshCw, ShieldCheck, Terminal, Upload, type LucideProps } from "lucide-react";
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
}): boolean {
  const { tree, owner, ready, running, pendingApprovals, activeWorkflow, toolsOpen, hasTurnError = false } = view;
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

const DARK_BUTTON = cn(
  "inline-flex shrink-0 items-center gap-1.5 h-8 px-3 rounded-md bg-primary text-primary-ink text-sm font-medium hover:opacity-90 active:scale-[0.98] duration-fast focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/40 focus-visible:ring-offset-2 focus-visible:ring-offset-canvas",
  PRESS_TRANSITION,
);
const LINK_BUTTON = "inline-flex h-7 items-center rounded-md border border-hairline px-2.5 text-xs font-medium text-ink-primary hover:bg-subtle";
const CAP_LABEL: Record<CapabilityId, TranslationKey> = { ego: "home.capEgo", computer: "home.capComputer", ssh: "home.capSsh", git: "home.capGit" };
const CAP_GUIDE: Record<CapabilityId, readonly [TranslationKey, TranslationKey]> = {
  ego: ["home.capGuideEgoPerm", "home.capGuideEgoMissing"], computer: ["home.capGuideComputerPerm", "home.capGuideComputerMissing"],
  ssh: ["home.capGuideSshPerm", "home.capGuideSshMissing"], git: ["home.capGuideGitPerm", "home.capGuideGitMissing"],
};
const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

export interface WorkspaceHomeActionsProps {
  conversationId: string | null; bound: boolean; account: NoexpAccount; config: GlobalConfig | null; activeSkill: Skill | null;
  onSaveConfig: (next: GlobalConfig) => Promise<true | { error: unknown }>; onApplySkill: (skill: Skill) => void;
  onFiles: () => void; onBrowser: () => void; onComputer: () => void; onWorkflow: () => void;
  onOpenDiagnostics: () => void; onOpenSettings: () => void; showToast: ShowToast;
}

export function WorkspaceHomeActions({
  conversationId, bound, account, config, activeSkill, onSaveConfig, onApplySkill,
  onFiles, onBrowser, onComputer, onWorkflow, onOpenDiagnostics, onOpenSettings, showToast,
}: WorkspaceHomeActionsProps) {
  const { t, locale } = useI18n();
  const desktop = isTauriRuntime();
  const view = resolveAccountDisplayState(account, account.local);
  const deviceName = account.status?.suggestedDeviceName?.trim() || t("account.defaultDeviceName");
  const registerUrl = account.status?.pages.register ?? null;
  const purchaseUrl = account.status?.pages.purchase ?? null;
  const usageUrl = account.status?.pages.usage ?? null;

  const [authUi, setAuthUi] = useState({ copied: false, opening: false });
  const [keyUi, setKeyUi] = useState<{ value: string; saving: boolean; error: string | null }>({ value: "", saving: false, error: null });
  const [recipe, setRecipe] = useState<{ open: boolean; text: string; busy: boolean; error: string | null }>({ open: false, text: "", busy: false, error: null });
  const fileInputRef = useRef<HTMLInputElement>(null);

  const { status: workspaceStatus, error: workspaceError } = useWorkspaceSnapshot(conversationId);
  const readiness = useCapabilityReadiness(true, workspaceStatus, workspaceError);
  const skills = useSkillsCatalog((s) => s.skills);

  const handleSaveManualKey = async () => {
    const trimmed = keyUi.value.trim();
    if (!trimmed || !config || keyUi.saving) return;
    setKeyUi((s) => ({ ...s, saving: true, error: null }));
    try {
      const next = { ...config, apiKey: trimmed, hasApiKey: true, gatewayMigrationNotice: false };
      const res = (await account.saveSettings(() => onSaveConfig(next))) ?? (await onSaveConfig(next));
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
    item.id === "ego" ? onBrowser() : item.id === "computer" ? (desktop ? onComputer() : onOpenDiagnostics()) : item.id === "ssh" ? onWorkflow() : onFiles();

  return <>
    <section data-testid="home-account-hero" data-account-state={view.kind} className="rounded-xl border border-hairline bg-surface px-4 py-3.5 space-y-2.5">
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
              <Loader2 className="h-3.5 w-3.5 animate-spin text-accent-warm shrink-0" />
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
        <div className="space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-3 max-sm:flex-col max-sm:items-stretch">
            <div className="min-w-0 flex-1 space-y-0.5">
              <div className="flex items-center gap-2">
                <span className="text-sm font-medium text-ink-primary">{t("account.title")}</span>
                {view.hasApiKey && <Badge variant="emerald">{t("chat.connected")}</Badge>}
              </div>
              <p className="text-xs text-ink-secondary">{t("account.heroSignedOutHint", { device: deviceName })}</p>
              {view.terminalSignIn && <p role="status" className="text-xs text-accent-warm">{t(SIGN_IN_PHASE_KEYS[view.terminalSignIn.phase])}</p>}
            </div>
            <div className="flex flex-wrap items-center gap-2 shrink-0">
              {registerUrl && (desktop ? (
                <Button size="sm" variant="outline" data-testid="home-register-btn" onClick={() => void ipc.openNoexpPage("register").catch((err) => showToast(err, "error"))}>
                  {t("account.register")}
                </Button>
              ) : (
                <a data-testid="home-register-btn" href={registerUrl} target="_blank" rel="noopener noreferrer" className={LINK_BUTTON}>
                  {t("account.register")}
                </a>
              ))}
              <button type="button" data-testid="home-sign-in-btn" disabled={account.busy} onClick={() => void account.startSignIn(deviceName)} className={DARK_BUTTON}>
                {account.busy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}{t("account.signInHero")}<ArrowRight className="h-3.5 w-3.5" strokeWidth={1.8} aria-hidden="true" />
              </button>
            </div>
          </div>
          <details data-testid="home-manual-key-disclosure" className="pt-1 border-t border-hairline/70 text-xs">
            <summary className="cursor-pointer select-none text-ink-muted hover:text-ink-secondary list-none inline-flex items-center gap-1.5">
              <KeyRound className="h-3 w-3" /><span>{t("account.manualKeyDisclosure")}</span>
            </summary>
            <div className="mt-2 flex flex-wrap items-center gap-2">
              <input type="password" value={keyUi.value} onChange={(e) => setKeyUi((s) => ({ ...s, value: e.target.value }))} placeholder={t("account.manualKeyPlaceholder")} autoComplete="off"
                className="h-8 min-w-0 flex-1 rounded-md border border-hairline bg-elevated px-2.5 font-mono text-xs text-ink-primary focus:border-accent-warm focus:outline-none" />
              <Button size="sm" variant="outline" disabled={keyUi.saving || !keyUi.value.trim() || !config} onClick={() => void handleSaveManualKey()}>{t(keyUi.saving ? "common.saving" : "common.save")}</Button>
              <Button size="sm" variant="ghost" onClick={onOpenSettings}>{t("settings.title")}</Button>
            </div>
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
              <>
                <p data-testid="home-account-usage" className="text-[11.5px] text-ink-secondary tabular-nums">
                  {t("account.monthSummaryCompact", {
                    charge: formatAccountMoney(view.summary.month.actualCost, view.summary.currency, locale, 4),
                    requests: new Intl.NumberFormat(locale).format(view.summary.month.requests),
                    tokens: new Intl.NumberFormat(locale).format(view.summary.month.totalTokens),
                  })}
                </p>
                <p data-testid="home-account-credit" className="text-xs text-ink-secondary">{describeBetaCredit(view.summary, locale, t, 4)}</p>
              </>
            )}
          </div>
          <div className="flex flex-wrap items-center gap-1.5 shrink-0">
            {view.setupNeeded && <Button size="xs" variant="accent" disabled={account.busy} onClick={() => void account.setup(deviceName)}>{t("account.setup")}</Button>}
            {usageUrl && (desktop
              ? <Button size="xs" variant="outline" onClick={() => void ipc.openNoexpPage("usage").catch((err) => showToast(err, "error"))}>{t("account.usage")}</Button>
              : <a href={usageUrl} target="_blank" rel="noopener noreferrer" className={LINK_BUTTON}>{t("account.usage")}</a>)}
            {purchaseUrl && (desktop
              ? <Button size="xs" variant={view.kind === "balance_low" ? "accent" : "outline"} onClick={() => void ipc.openNoexpPage("purchase").catch((err) => showToast(err, "error"))}>{t("account.purchase")}</Button>
              : <a href={purchaseUrl} target="_blank" rel="noopener noreferrer" className={LINK_BUTTON}>{t("account.purchase")}</a>)}
            <Button size="xs" variant="ghost" disabled={account.refreshing || account.busy} onClick={() => void account.refresh()} aria-label={t("account.refresh")}>
              <RefreshCw className={cn("h-3 w-3", account.refreshing && "animate-spin")} />
            </Button>
          </div>
        </div>
      )}
      {activeError != null && <p role="alert" data-testid="home-account-error" className="text-xs text-accent-rose">{describeAppError(activeError, t).summary}</p>}
    </section>

    <section data-testid="home-readiness-strip" aria-label={t("home.readinessTitle")} className="mt-3 rounded-xl border border-hairline bg-surface px-3.5 py-2.5">
      <div className="flex items-center justify-between gap-2 mb-2">
        <span className="text-[11px] font-semibold uppercase tracking-[0.08em] text-ink-muted">{t("home.readinessTitle")}</span>
        <button type="button" disabled={readiness.loading} onClick={() => void readiness.recheck()} className="inline-flex items-center gap-1 text-[11px] text-ink-secondary hover:text-ink-primary disabled:opacity-50">
          <RefreshCw className={cn("h-3 w-3", readiness.loading && "animate-spin")} /><span>{t("home.readinessRecheck")}</span>
        </button>
      </div>
      <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
        {readiness.items.map((item) => {
          const checking = readiness.loading && !readiness.probed;
          const [permKey, missingKey] = CAP_GUIDE[item.id];
          const label = t(checking ? "home.capStateChecking" : item.state === "ready" ? "home.capStateReady" : item.state === "permission_required" ? "home.capStatePermission" : "home.capStateMissing");
          return (
            <button key={item.id} type="button" data-capability-id={item.id} data-capability-state={checking ? "checking" : item.state}
              title={item.state === "ready" ? (item.detail ?? undefined) : t(item.state === "permission_required" ? permKey : missingKey)} onClick={() => capAction(item)}
              className={cn("flex flex-col items-start gap-1 rounded-lg border border-hairline bg-canvas/60 px-2.5 py-2 text-left hover:bg-subtle duration-fast", PRESS_TRANSITION)}>
              <div className="flex w-full items-center justify-between gap-1.5">
                <span className="text-xs font-medium text-ink-primary truncate">{t(CAP_LABEL[item.id])}</span>
                <span aria-hidden="true" className={cn("h-1.5 w-1.5 rounded-full shrink-0", checking ? "bg-ink-muted" : item.state === "ready" ? "bg-accent-emerald" : item.state === "permission_required" ? "bg-accent-warm" : "bg-ink-muted/60")} />
              </div>
              <span className={cn("text-[11px] leading-snug line-clamp-1", !checking && item.state === "permission_required" ? "text-accent-warm" : "text-ink-muted")}>{label}</span>
            </button>
          );
        })}
      </div>
    </section>

    <section aria-labelledby="home-can-do" className="mt-6">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h2 id="home-can-do" className="flex items-center gap-2 font-display text-xs font-semibold uppercase tracking-[0.12em] text-ink-primary">
            <CornerDownRight className="h-3.5 w-3.5 text-accent-warm" strokeWidth={1.8} aria-hidden="true" />{t("home.canDo")}
          </h2>
          <p className="mt-1 text-xs text-ink-secondary">{t("home.canDoHint")}</p>
        </div>
        <div className="flex items-center gap-1.5">
          <Button size="xs" variant="outline" data-testid="home-export-recipe" onClick={() => void handleExportRecipe()}><Download className="h-3 w-3" />{t("home.recipeExport")}</Button>
          <Button size="xs" variant="outline" data-testid="home-import-recipe" onClick={() => setRecipe((s) => ({ ...s, open: !s.open }))}><Upload className="h-3 w-3" />{t("home.recipeImport")}</Button>
          <input ref={fileInputRef} type="file" accept=".json,.md,application/json,text/markdown" className="hidden" onChange={(e) => void onRecipeFile(e)} />
        </div>
      </div>
      {recipe.open && (
        <div data-testid="home-import-recipe-panel" className="mt-3 rounded-xl border border-hairline bg-surface p-3 space-y-2 text-xs">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-ink-secondary">{t("home.recipeImportHint")}</span>
            <Button size="xs" variant="outline" onClick={() => fileInputRef.current?.click()}><Upload className="h-3 w-3" />{t("home.recipeImportSelectFile")}</Button>
          </div>
          <textarea rows={3} value={recipe.text} onChange={(e) => setRecipe((s) => ({ ...s, text: e.target.value }))} placeholder={t("skills.importPlaceholder")}
            className="w-full rounded-lg border border-hairline bg-elevated p-2 font-mono text-[11px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none" />
          {recipe.error && <p role="alert" className="text-accent-rose">{recipe.error}</p>}
          <div className="flex justify-end gap-1.5">
            <Button size="xs" variant="ghost" onClick={() => setRecipe((s) => ({ ...s, open: false, error: null }))}>{t("common.cancel")}</Button>
            <Button size="xs" variant="accent" disabled={recipe.busy || !recipe.text.trim()} onClick={() => void applyImportedRecipeText(recipe.text)}>{t("skills.importAction")}</Button>
          </div>
        </div>
      )}
      <div className="mt-3.5 grid grid-cols-2 lg:grid-cols-4 gap-3 max-sm:grid-cols-1">
        {points.map((point) => (
          <article key={point.id} data-home-start={point.id} className="flex min-w-0 flex-col overflow-hidden rounded-2xl border border-hairline bg-surface hover:border-strong hover:shadow-card-hover transition-[border-color,box-shadow] duration-base">
            <div aria-hidden="true" className="flex h-20 items-center justify-center gap-2 bg-sidebar-active/65 max-md:h-16">
              {point.steps.map((Step, index) => (
                <span key={index} className="flex items-center gap-2">
                  {index > 0 && <ArrowRight className="h-3 w-3 text-ink-muted" strokeWidth={1.6} />}
                  <span className="grid h-8 w-8 place-items-center rounded-lg border border-hairline bg-surface text-ink-secondary shadow-sm"><Step className="h-4 w-4" strokeWidth={1.6} /></span>
                </span>
              ))}
            </div>
            <div className="flex flex-1 flex-col p-3.5">
              <h3 className="text-[13px] font-semibold text-ink-primary">{t(point.title)}</h3>
              <p className="mt-1 line-clamp-2 flex-1 text-xs leading-relaxed text-ink-secondary">{t(point.description)}</p>
              <button type="button" onClick={point.onClick} className={cn(DARK_BUTTON, "mt-3 self-start h-7 rounded-full text-xs")}>
                {t(point.action)}<ArrowRight className="h-3 w-3" strokeWidth={1.8} aria-hidden="true" />
              </button>
            </div>
          </article>
        ))}
      </div>
      <p className="mt-3 text-center text-[11.5px] text-ink-muted">{t("home.slashStudioHint")}</p>
    </section>
  </>;
}
