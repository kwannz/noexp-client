import { useEffect, useRef, useState } from "react";
import {
  Activity,
  BarChart3,
  BookOpen,
  Bot,
  Brain,
  Bug,
  CalendarClock,
  Check,
  ChevronDown,
  Cpu,
  FileDiff,
  Gauge,
  Globe,
  Languages,
  Layers,
  ListTodo,
  Monitor,
  Moon,
  PanelLeft,
  Plug,
  Settings2,
  Shield,
  SlidersHorizontal,
  Sparkles,
  Sun,
  Terminal,
  Wrench,
} from "lucide-react";
import type {
  GlobalConfig,
  ModelSpec,
  SshHostSummary,
  TokenBudget,
} from "@/core/bindings";
import type { ResolvedTheme } from "@/core/theme";
import {
  LOCALE_OPTIONS,
  translateModelTag,
  translateSshStatus,
  useI18n,
} from "@/core/i18n";
import { extractGatewayHost } from "@/core/models";
import {
  cn,
  formatContextWindow,
  formatMultiplier,
  formatShortcut,
  formatTokens,
} from "@/ui/utils";
import { BrandMark } from "@/ui/BrandMark";
import {
  Badge,
  Button,
  SegmentedControl,
  Tooltip,
} from "@/ui/primitives";
import { BackgroundTasksPill } from "@/features/workflows/BackgroundTasksPill";
import { useWorkflowStore, partitionBackgroundTasks } from "@/features/workflows/store";
import {
  buildTopNavSystemMenuEntries,
  deriveTopNavGroupIndicators,
} from "@/app/topNavLogic";
import type { SplitPaneTab } from "@/app/useCodeWorkspaceActions";

interface TopNavProps {
  sidebarOpen: boolean;
  onToggleSidebar: () => void;
  activeModel: ModelSpec | null;
  modelPaletteOpen: boolean;
  onToggleModelPalette: () => void;
  budget: TokenBudget | null;
  hasMessages?: boolean;
  budgetOpen: boolean;
  onToggleBudgetDrawer: () => void;
  memoryOpen?: boolean;
  onToggleMemoryDrawer?: () => void;
  skillsOpen?: boolean;
  onToggleSkills?: () => void;
  schedulesOpen?: boolean;
  onToggleSchedules?: () => void;
  tasksOpen?: boolean;
  onToggleTasks?: () => void;
  pluginsOpen?: boolean;
  onTogglePluginsDrawer?: () => void;
  diagnosticsOpen?: boolean;
  onToggleDiagnostics?: () => void;
  monitorOpen?: boolean;
  onToggleMonitor?: () => void;
  feedbackOpen?: boolean;
  onToggleFeedback?: () => void;
  workflowsOpen?: boolean;
  onToggleWorkflows?: () => void;
  rulesOpen?: boolean;
  onOpenRules?: () => void;
  rolesOpen?: boolean;
  onOpenRoles?: () => void;
  activeSshProfile: SshHostSummary | null;
  sshOpen: boolean;
  onToggleSshDrawer: () => void;
  splitOpen: boolean;
  splitTab: SplitPaneTab;
  hasReadyArtifact: boolean;
  dirtyDiffCount?: number;
  onToggleSplit: (tab?: SplitPaneTab) => void;
  config: GlobalConfig | null;
  settingsOpen: boolean;
  onToggleSettings: () => void;
  resolvedTheme: ResolvedTheme;
  onToggleQuickTheme: () => void;
  pendingApprovalCount: number;
  gatewayConnected: boolean;
}

type OpenMenuKind = "tools" | "system" | null;

export function TopNav({
  sidebarOpen,
  onToggleSidebar,
  activeModel,
  modelPaletteOpen,
  onToggleModelPalette,
  budget,
  hasMessages = false,
  budgetOpen,
  onToggleBudgetDrawer,
  memoryOpen = false,
  onToggleMemoryDrawer,
  skillsOpen = false,
  onToggleSkills,
  schedulesOpen = false,
  onToggleSchedules,
  tasksOpen = false,
  onToggleTasks,
  pluginsOpen = false,
  onTogglePluginsDrawer,
  diagnosticsOpen = false,
  onToggleDiagnostics,
  monitorOpen = false,
  onToggleMonitor,
  feedbackOpen = false,
  onToggleFeedback,
  workflowsOpen = false,
  onToggleWorkflows,
  rulesOpen = false,
  onOpenRules,
  rolesOpen = false,
  onOpenRoles,
  activeSshProfile,
  sshOpen,
  onToggleSshDrawer,
  splitOpen,
  splitTab,
  hasReadyArtifact,
  dirtyDiffCount = 0,
  onToggleSplit,
  config,
  settingsOpen,
  onToggleSettings,
  resolvedTheme,
  onToggleQuickTheme,
  pendingApprovalCount,
  gatewayConnected,
}: TopNavProps) {
  const { locale, setLocale, t } = useI18n();
  const [openMenu, setOpenMenu] = useState<OpenMenuKind>(null);
  const menusWrapRef = useRef<HTMLDivElement>(null);

  const bgTasks = useWorkflowStore((s) => s.tasks);
  const runningBackgroundTasks = partitionBackgroundTasks(bgTasks).active.length;

  useEffect(() => {
    if (!openMenu) return;
    const onDocMouseDown = (e: MouseEvent) => {
      if (
        menusWrapRef.current &&
        !menusWrapRef.current.contains(e.target as Node)
      ) {
        setOpenMenu(null);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpenMenu(null);
      }
    };
    document.addEventListener("mousedown", onDocMouseDown);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("mousedown", onDocMouseDown);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [openMenu]);

  const totalTokens = budget?.totalContextTokens ?? 0;
  const utilPct = budget?.utilizationPct ?? 0;
  const budgetCompactLabel =
    totalTokens > 0 ? `${Math.max(1, Math.round(utilPct))}%` : null;
  const budgetUsageLabel =
    totalTokens > 0
      ? utilPct >= 50 && budget
        ? `${formatTokens(budget.totalContextTokens)}/${formatContextWindow(budget.contextWindow)} (${Math.round(utilPct)}%)`
        : `${Math.max(1, Math.round(utilPct))}%`
      : null;
  const budgetAriaLabel = budgetUsageLabel
    ? `${t("nav.toggleBudgetAria")} ${budgetUsageLabel}`
    : t("nav.toggleBudgetAria");
  const utilColor =
    utilPct >= 80
      ? "text-accent-rose"
      : utilPct >= 50
        ? "text-accent-warm"
        : "text-ink-muted";

  const gatewayHost = config?.gatewayBaseUrl
    ? extractGatewayHost(config.gatewayBaseUrl)
    : t("common.live");

  const sshError = Boolean(activeSshProfile?.lastError);
  const sshActive =
    activeSshProfile !== null &&
    (activeSshProfile.state === "connected" ||
      activeSshProfile.state === "direct_available" ||
      sshError);

  const sshDotColor = sshError
    ? "bg-accent-rose"
    : activeSshProfile?.state === "connected"
      ? "bg-accent-emerald"
      : activeSshProfile?.state === "direct_available"
        ? "bg-accent-cool"
        : "bg-ink-muted";

  const groupIndicators = deriveTopNavGroupIndicators({
    skillsOpen,
    schedulesOpen,
    tasksOpen,
    memoryOpen,
    pluginsOpen,
    workflowsOpen,
    sshOpen,
    budgetOpen,
    diagnosticsOpen,
    monitorOpen,
    feedbackOpen,
    rulesOpen,
    rolesOpen,
    sshActive,
    sshError,
    runningBackgroundTasks,
  });

  const budgetTooltip = budget
    ? t("nav.contextTooltip", {
        used: formatTokens(budget.totalContextTokens),
        total: formatContextWindow(budget.contextWindow),
        pct: utilPct.toFixed(1),
      })
    : t("nav.contextEmptyTooltip");

  const runMenuAction = (fn?: () => void) => {
    setOpenMenu(null);
    fn?.();
  };

  return (
    <header className="h-[52px] shrink-0 flex items-center justify-between px-2 sm:px-3.5 bg-sidebar/95 backdrop-blur-md border-b border-hairline z-50 select-none gap-1.5 sm:gap-2 overflow-visible">
      {/* Left: Sidebar toggle + L5 BrandMark + Cmd+K Model Selector */}
      <div className="flex items-center gap-1 sm:gap-2 min-w-0 flex-1">
        <Tooltip
          label={sidebarOpen ? t("nav.hideSidebar") : t("nav.showSidebar")}
          align="start"
        >
          <Button
            variant="ghost"
            size="icon"
            onClick={onToggleSidebar}
            className={cn("shrink-0", sidebarOpen && "text-ink-primary bg-subtle")}
            aria-label={t("nav.toggleSidebarAria")}
          >
            <PanelLeft className="h-4 w-4" strokeWidth={1.5} />
          </Button>
        </Tooltip>

        <BrandMark size={17} showWordmark className="hidden lg:inline-flex shrink-0" />
        <BrandMark size={17} className="hidden sm:inline-flex lg:hidden shrink-0" />

        <div className="hidden sm:block h-4 w-px bg-hairline mx-0.5 shrink-0" />

        <button
          type="button"
          onClick={onToggleModelPalette}
          className={cn(
            "group flex items-center gap-1.5 h-8 px-2 sm:px-2.5 rounded-[6px] bg-surface hover:bg-elevated border transition-all duration-[150ms] ease-spring active:scale-[0.98] min-w-0 max-w-full",
            modelPaletteOpen
              ? "border-strong"
              : "border-hairline hover:border-strong",
          )}
        >
          <Cpu
            className="h-3.5 w-3.5 text-ink-muted group-hover:text-ink-primary shrink-0"
            strokeWidth={1.5}
          />
          <span className="text-[12.5px] sm:text-[13px] font-medium text-ink-primary truncate max-w-[96px] sm:max-w-[132px] xl:max-w-[168px]">
            {activeModel?.name ?? t("nav.selectModel")}
          </span>

          {activeModel && (
            <>
              <span className="hidden xl:inline-flex items-center gap-1 shrink-0">
                {activeModel.tags.slice(0, 2).map((tag) => (
                  <Badge
                    key={tag}
                    variant="neutral"
                    className="text-[10px] py-0.5 whitespace-nowrap"
                  >
                    {translateModelTag(tag, t)}
                  </Badge>
                ))}
              </span>
              <Tooltip
                label={
                  activeModel.isEstimated
                    ? `${t("nav.multiplierTooltip", { mult: activeModel.billingMultiplier.toFixed(1) })} · ${t("nav.estimatedModel")}`
                    : t("nav.multiplierTooltip", {
                        mult: activeModel.billingMultiplier.toFixed(1),
                      })
                }
              >
                <span className="hidden lg:inline shrink-0 whitespace-nowrap font-mono text-[11px] tabular-nums text-ink-secondary bg-subtle border border-hairline px-1.5 py-0.5 rounded-[4px]">
                  {activeModel.isEstimated ? "~" : ""}
                  {formatMultiplier(activeModel.billingMultiplier)}
                </span>
              </Tooltip>
            </>
          )}

          <span className="hidden xl:inline-flex shrink-0 whitespace-nowrap items-center gap-0.5 ml-0.5 px-1.5 py-0.5 rounded-[4px] bg-subtle border border-hairline font-mono text-[10px] text-ink-muted">
            {formatShortcut("⌘K", "Ctrl+K")}
          </span>
          <ChevronDown
            className={cn(
              "h-3.5 w-3.5 text-ink-muted group-hover:text-ink-primary shrink-0 transition-transform duration-[180ms] ease-spring",
              modelPaletteOpen && "rotate-180",
            )}
            strokeWidth={1.5}
          />
        </button>
      </div>

      {/* Right: Streamlined Tools & System Menus + Live Signals + Split Control + Gateway + Theme + Settings */}
      <div className="flex items-center gap-1 sm:gap-1.5 shrink-0">
        {/* Consolidated Tools & System Dropdown Menus */}
        <div ref={menusWrapRef} className="flex items-center gap-1 shrink-0">
          {/* Tools Menu (Skills, Schedules, Tasks, Memory, Plugins, Workflows, SSH) */}
          <div className="relative">
            <button
              type="button"
              data-testid="topnav-tools-trigger"
              aria-haspopup="menu"
              aria-expanded={openMenu === "tools"}
              aria-label={t("nav.toolsMenu")}
              onClick={() =>
                setOpenMenu((curr) => (curr === "tools" ? null : "tools"))
              }
              className={cn(
                "inline-flex items-center gap-1 sm:gap-1.5 h-8 px-1.5 sm:px-2 lg:px-2.5 rounded-[6px] border text-[12px] font-medium whitespace-nowrap shrink-0 transition-all duration-[150ms] ease-spring active:scale-[0.97]",
                openMenu === "tools" || groupIndicators.toolsActive
                  ? "bg-elevated border-strong text-ink-primary"
                  : "bg-transparent hover:bg-subtle border-transparent hover:border-hairline text-ink-secondary hover:text-ink-primary",
              )}
            >
              <Wrench
                className={cn(
                  "h-3.5 w-3.5 shrink-0",
                  groupIndicators.toolsActive
                    ? "text-accent-warm"
                    : "text-ink-muted",
                )}
                strokeWidth={1.5}
              />
              <span className="hidden lg:inline whitespace-nowrap">{t("nav.toolsMenu")}</span>
              {groupIndicators.toolsAttentionTone && (
                <span
                  className={cn(
                    "h-1.5 w-1.5 rounded-full shrink-0",
                    groupIndicators.toolsAttentionTone === "rose"
                      ? "bg-accent-rose"
                      : groupIndicators.toolsAttentionTone === "cool"
                        ? "bg-accent-cool"
                        : "bg-accent-emerald",
                  )}
                />
              )}
              <ChevronDown
                className={cn(
                  "hidden lg:inline h-3 w-3 text-ink-muted transition-transform duration-[150ms]",
                  openMenu === "tools" && "rotate-180",
                )}
                strokeWidth={1.5}
              />
            </button>

            {openMenu === "tools" && (
              <div
                role="menu"
                aria-label={t("nav.toolsMenu")}
                data-testid="topnav-tools-menu"
                className="absolute right-0 top-full mt-1.5 z-[60] w-[224px] rounded-lg bg-surface border border-hairline shadow-popover p-1 space-y-0.5 animate-surface-enter"
              >
                {onToggleSkills && (
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => runMenuAction(onToggleSkills)}
                    className={cn(
                      "w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-[5px] text-[12px] transition-colors",
                      skillsOpen
                        ? "bg-elevated text-ink-primary font-medium"
                        : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                    )}
                  >
                    <span className="flex items-center gap-2 min-w-0">
                      <BookOpen className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />
                      <span className="truncate">{t("nav.skillsTooltip")}</span>
                    </span>
                    {skillsOpen && <Check className="h-3 w-3 text-accent-warm shrink-0" />}
                  </button>
                )}
                {onToggleSchedules && (
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => runMenuAction(onToggleSchedules)}
                    className={cn(
                      "w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-[5px] text-[12px] transition-colors",
                      schedulesOpen
                        ? "bg-elevated text-ink-primary font-medium"
                        : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                    )}
                  >
                    <span className="flex items-center gap-2 min-w-0">
                      <CalendarClock className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />
                      <span className="truncate">{t("nav.schedulesTooltip")}</span>
                    </span>
                    {schedulesOpen && <Check className="h-3 w-3 text-accent-warm shrink-0" />}
                  </button>
                )}
                {onToggleTasks && (
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => runMenuAction(onToggleTasks)}
                    className={cn(
                      "w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-[5px] text-[12px] transition-colors",
                      tasksOpen
                        ? "bg-elevated text-ink-primary font-medium"
                        : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                    )}
                  >
                    <span className="flex items-center gap-2 min-w-0">
                      <ListTodo className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />
                      <span className="truncate">{t("nav.tasksTooltip")}</span>
                    </span>
                    {tasksOpen && <Check className="h-3 w-3 text-accent-warm shrink-0" />}
                  </button>
                )}
                {onToggleMemoryDrawer && (
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => runMenuAction(onToggleMemoryDrawer)}
                    className={cn(
                      "w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-[5px] text-[12px] transition-colors",
                      memoryOpen
                        ? "bg-elevated text-ink-primary font-medium"
                        : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                    )}
                  >
                    <span className="flex items-center gap-2 min-w-0">
                      <Brain className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />
                      <span className="truncate">{t("nav.memoryTooltip")}</span>
                    </span>
                    {memoryOpen && <Check className="h-3 w-3 text-accent-warm shrink-0" />}
                  </button>
                )}
                {onTogglePluginsDrawer && (
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => runMenuAction(onTogglePluginsDrawer)}
                    className={cn(
                      "w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-[5px] text-[12px] transition-colors",
                      pluginsOpen
                        ? "bg-elevated text-ink-primary font-medium"
                        : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                    )}
                  >
                    <span className="flex items-center gap-2 min-w-0">
                      <Plug className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />
                      <span className="truncate">{t("nav.pluginsTooltip")}</span>
                    </span>
                    {pluginsOpen && <Check className="h-3 w-3 text-accent-warm shrink-0" />}
                  </button>
                )}
                {onToggleWorkflows && (
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => runMenuAction(onToggleWorkflows)}
                    className={cn(
                      "w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-[5px] text-[12px] transition-colors",
                      workflowsOpen
                        ? "bg-elevated text-ink-primary font-medium"
                        : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                    )}
                  >
                    <span className="flex items-center gap-2 min-w-0">
                      <Layers className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />
                      <span className="truncate">{t("nav.workflowsItem")}</span>
                    </span>
                    {runningBackgroundTasks > 0 && (
                      <Badge variant="cool" className="font-mono text-[10px]">
                        {runningBackgroundTasks}
                      </Badge>
                    )}
                  </button>
                )}
                <div className="my-1 border-t border-hairline" />
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => runMenuAction(onToggleSshDrawer)}
                  className={cn(
                    "w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-[5px] text-[12px] transition-colors",
                    sshOpen
                      ? "bg-elevated text-ink-primary font-medium"
                      : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                  )}
                >
                  <span className="flex items-center gap-2 min-w-0">
                    <Terminal className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />
                    <span className="truncate">
                      {sshActive && activeSshProfile
                        ? `${activeSshProfile.label} · ${translateSshStatus(activeSshProfile.state, t)}`
                        : t("nav.sshIdleTooltip")}
                    </span>
                  </span>
                  {sshActive && (
                    <span className={cn("h-1.5 w-1.5 rounded-full shrink-0", sshDotColor)} />
                  )}
                </button>
              </div>
            )}
          </div>

          {/* System Menu (Diagnostics, Monitor, Feedback, Rules, Roles, Language) */}
          <div className="relative">
            <button
              type="button"
              data-testid="topnav-system-trigger"
              aria-haspopup="menu"
              aria-expanded={openMenu === "system"}
              aria-label={t("nav.systemMenu")}
              onClick={() =>
                setOpenMenu((curr) => (curr === "system" ? null : "system"))
              }
              className={cn(
                "inline-flex items-center gap-1 sm:gap-1.5 h-8 px-1.5 sm:px-2 lg:px-2.5 rounded-[6px] border text-[12px] font-medium whitespace-nowrap shrink-0 transition-all duration-[150ms] ease-spring active:scale-[0.97]",
                openMenu === "system" || groupIndicators.systemActive
                  ? "bg-elevated border-strong text-ink-primary"
                  : "bg-transparent hover:bg-subtle border-transparent hover:border-hairline text-ink-secondary hover:text-ink-primary",
              )}
            >
              <SlidersHorizontal
                className={cn(
                  "h-3.5 w-3.5 shrink-0",
                  groupIndicators.systemActive
                    ? "text-accent-warm"
                    : "text-ink-muted",
                )}
                strokeWidth={1.5}
              />
              <span className="hidden lg:inline whitespace-nowrap">{t("nav.systemMenu")}</span>
              <ChevronDown
                className={cn(
                  "hidden lg:inline h-3 w-3 text-ink-muted transition-transform duration-[150ms]",
                  openMenu === "system" && "rotate-180",
                )}
                strokeWidth={1.5}
              />
            </button>

            {openMenu === "system" && (
              <div
                role="menu"
                aria-label={t("nav.systemMenu")}
                data-testid="topnav-system-menu"
                className="absolute right-0 top-full mt-1.5 z-[60] w-[224px] rounded-lg bg-surface border border-hairline shadow-popover p-1 space-y-0.5 animate-surface-enter"
              >
                {buildTopNavSystemMenuEntries({
                  budgetOpen,
                  budgetCompactLabel,
                  onToggleBudgetDrawer,
                  diagnosticsOpen,
                  onToggleDiagnostics,
                  monitorOpen,
                  onToggleMonitor,
                  feedbackOpen,
                  onToggleFeedback,
                  rulesOpen,
                  onOpenRules,
                  rolesOpen,
                  onOpenRoles,
                }).map((entry) => {
                  const meta = {
                    budget: {
                      label: t("nav.contextEmptyTooltip"),
                      icon: <Gauge className={cn("h-3.5 w-3.5 shrink-0", utilColor)} strokeWidth={1.5} />,
                    },
                    diagnostics: {
                      label: t("nav.diagnosticsTooltip"),
                      icon: <Activity className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />,
                    },
                    monitor: {
                      label: t("nav.monitorTooltip"),
                      icon: <BarChart3 className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />,
                    },
                    feedback: {
                      label: t("nav.feedbackTooltip"),
                      icon: <Bug className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />,
                    },
                    rules: {
                      label: t("nav.rulesItem"),
                      icon: <Shield className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />,
                    },
                    roles: {
                      label: t("nav.rolesItem"),
                      icon: <Bot className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />,
                    },
                  }[entry.id];
                  return (
                    <button
                      key={entry.id}
                      type="button"
                      role="menuitem"
                      onClick={() => runMenuAction(entry.onSelect)}
                      className={cn(
                        "w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-[5px] text-[12px] transition-colors",
                        entry.active
                          ? "bg-elevated text-ink-primary font-medium"
                          : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                      )}
                    >
                      <span className="flex items-center gap-2 min-w-0">
                        {meta.icon}
                        <span className="truncate">{meta.label}</span>
                      </span>
                      {entry.active ? (
                        <Check className="h-3 w-3 text-accent-warm shrink-0" />
                      ) : entry.badgeText ? (
                        <span className="font-mono text-[10.5px] tabular-nums text-ink-muted shrink-0">
                          {entry.badgeText}
                        </span>
                      ) : null}
                    </button>
                  );
                })}

                <div className="my-1 border-t border-hairline" />

                {/* Inline Compact Language Selector (EN / 简 / 繁) */}
                <div className="px-2 py-1 space-y-1.5">
                  <div className="flex items-center gap-1.5 text-[10.5px] font-medium uppercase tracking-wider text-ink-muted">
                    <Languages className="h-3 w-3" strokeWidth={1.5} />
                    <span>{t("nav.languageLabel")}</span>
                  </div>
                  <div className="grid grid-cols-3 gap-1">
                    {LOCALE_OPTIONS.map((opt) => {
                      const selected = opt.code === locale;
                      return (
                        <button
                          key={opt.code}
                          type="button"
                          role="menuitemradio"
                          aria-checked={selected}
                          onClick={() => {
                            setLocale(opt.code);
                            setOpenMenu(null);
                          }}
                          className={cn(
                            "h-6 rounded-[5px] border font-mono text-[11px] transition-colors",
                            selected
                              ? "bg-elevated border-accent-warm/50 text-ink-primary font-medium"
                              : "bg-canvas border-hairline text-ink-secondary hover:text-ink-primary",
                          )}
                        >
                          {opt.shortLabel}
                        </button>
                      );
                    })}
                  </div>
                </div>
              </div>
            )}
          </div>
        </div>

        {/* U-03: Hide Context Usage pill when conversation is empty */}
        {hasMessages && (
          <Tooltip label={budgetTooltip}>
            <button
              type="button"
              onClick={onToggleBudgetDrawer}
              aria-label={budgetAriaLabel}
              className={cn(
                "flex items-center justify-center gap-1.5 h-8 rounded-[6px] border whitespace-nowrap shrink-0 transition-all duration-[150ms] ease-spring active:scale-[0.97]",
                totalTokens > 0 ? "px-2 sm:px-2.5" : "w-8",
                budgetOpen
                  ? "bg-elevated border-strong text-ink-primary"
                  : "bg-surface hover:bg-elevated border-hairline text-ink-secondary hover:text-ink-primary",
              )}
            >
              <Gauge
                className={cn("h-3.5 w-3.5 shrink-0", utilColor)}
                strokeWidth={1.5}
              />
              {budgetUsageLabel && (
                <>
                  <span className="hidden xl:inline font-mono text-[11px] tabular-nums text-ink-primary">
                    {budgetUsageLabel}
                  </span>
                  <span className="hidden sm:inline xl:hidden font-mono text-[11px] tabular-nums text-ink-primary">
                    {budgetCompactLabel}
                  </span>
                </>
              )}
            </button>
          </Tooltip>
        )}

        {/* Real-Time Background Tasks Pill (visible compactly when active or on xl screens) */}
        {onToggleWorkflows && runningBackgroundTasks > 0 && (
          <BackgroundTasksPill
            onClick={onToggleWorkflows}
            active={workflowsOpen}
          />
        )}

        {/* Split Workspace: Mobile/tablet compact toggle (<768px) + Monochrome Icon+Text SegmentedControl (>=768px) */}
        <div className="md:hidden shrink-0">
          <Tooltip
            label={splitOpen ? t("nav.closeWorkspace") : t("nav.openWorkspace")}
            align="end"
          >
            <Button
              variant={splitOpen ? "default" : "outline"}
              size="icon"
              className="h-8 w-8 relative"
              onClick={() => onToggleSplit(splitOpen ? splitTab : "diff")}
              aria-label={t("nav.toggleWorkspaceAria")}
            >
              {splitTab === "diff" ? (
                <FileDiff className="h-3.5 w-3.5 text-ink-secondary" strokeWidth={1.5} />
              ) : splitTab === "preview" ? (
                <Sparkles className="h-3.5 w-3.5 text-ink-secondary" strokeWidth={1.5} />
              ) : splitTab === "terminal" ? (
                <Terminal className="h-3.5 w-3.5 text-ink-secondary" strokeWidth={1.5} />
              ) : splitTab === "desktop" ? (
                <Monitor className="h-3.5 w-3.5 text-ink-secondary" strokeWidth={1.5} />
              ) : (
                <Globe className="h-3.5 w-3.5 text-ink-secondary" strokeWidth={1.5} />
              )}
              {(pendingApprovalCount > 0 || hasReadyArtifact) && (
                <span
                  className={cn(
                    "absolute top-1 right-1 h-1.5 w-1.5 rounded-full",
                    pendingApprovalCount > 0
                      ? "bg-accent-rose animate-pulse"
                      : "bg-accent-warm",
                  )}
                />
              )}
            </Button>
          </Tooltip>
        </div>

        <div className="hidden md:block shrink-0">
          <SegmentedControl
            size="xs"
            value={splitTab}
            active={splitOpen}
            onChange={(next) => onToggleSplit(next)}
            options={[
              {
                value: "diff",
                label: t("nav.diffTab"),
                icon: <FileDiff className="h-3.5 w-3.5 text-ink-muted" strokeWidth={1.5} />,
                dotColor: dirtyDiffCount > 0 ? "bg-accent-warm" : undefined,
              },
              {
                value: "preview",
                label: t("studio.title"),
                icon: <Sparkles className="h-3.5 w-3.5 text-ink-muted" strokeWidth={1.5} />,
                dotColor:
                  hasReadyArtifact && !(splitOpen && splitTab === "preview")
                    ? "bg-accent-warm"
                    : undefined,
              },
              {
                value: "browser",
                label: "ego lite",
                icon: <Globe className="h-3.5 w-3.5 text-ink-muted" strokeWidth={1.5} />,
                dotColor:
                  pendingApprovalCount > 0 ? "bg-accent-rose" : undefined,
                dotPulse: pendingApprovalCount > 0,
              },
              {
                value: "terminal",
                label: t("nav.terminalShort"),
                icon: <Terminal className="h-3.5 w-3.5 text-ink-muted" strokeWidth={1.5} />,
              },
              {
                value: "desktop",
                label: t("computer.tabTitle"),
                icon: <Monitor className="h-3.5 w-3.5 text-ink-muted" strokeWidth={1.5} />,
              },
            ]}
          />
        </div>

        {/* Live Gateway Status Capsule (U-04: hide duplicate CTA on empty-chat welcome screen) */}
        {(gatewayConnected || hasMessages) && (
          <Tooltip
            label={
              !gatewayConnected
                ? t("nav.gatewayNotConfigured")
                : t("nav.gatewayConnected", {
                    host: config?.gatewayBaseUrl || t("common.live"),
                  })
            }
            align="end"
          >
            <button
              type="button"
              onClick={onToggleSettings}
              className={cn(
                "hidden xl:flex items-center gap-1.5 h-8 px-2.5 rounded-[6px] border whitespace-nowrap shrink-0 transition-all duration-[150ms] ease-spring active:scale-[0.97]",
                !gatewayConnected
                  ? "bg-[var(--accent-warm-soft)] border-accent-warm/45 text-accent-warm"
                  : "bg-surface hover:bg-elevated border-hairline text-ink-primary",
              )}
            >
              {!gatewayConnected ? (
                <>
                  <span className="h-2 w-2 rounded-full bg-accent-warm" />
                  <span className="text-[11.5px] font-medium">
                    {t("nav.connectApi")}
                  </span>
                </>
              ) : (
                <>
                  <span className="h-1.5 w-1.5 rounded-full bg-accent-emerald shrink-0" />
                  <span className="font-mono text-[11.5px] font-medium truncate max-w-[120px]">
                    {gatewayHost}
                  </span>
                </>
              )}
            </button>
          </Tooltip>
        )}

        {/* Quick Theme Cycle (Dark <-> Light) */}
        <Tooltip
          label={
            resolvedTheme === "dark"
              ? t("nav.switchToLight")
              : t("nav.switchToDark")
          }
          align="end"
        >
          <Button
            variant="ghost"
            size="icon"
            onClick={onToggleQuickTheme}
            className="shrink-0"
            aria-label={t("nav.toggleThemeAria")}
          >
            {resolvedTheme === "dark" ? (
              <Sun
                key="sun"
                className="h-4 w-4 text-ink-muted hover:text-ink-primary animate-icon-morph"
                strokeWidth={1.5}
              />
            ) : (
              <Moon
                key="moon"
                className="h-4 w-4 text-ink-muted hover:text-ink-primary animate-icon-morph"
                strokeWidth={1.5}
              />
            )}
          </Button>
        </Tooltip>

        {/* Settings Drawer Toggle */}
        <Tooltip label={t("nav.settingsTooltip")} align="end">
          <Button
            variant="ghost"
            size="icon"
            onClick={onToggleSettings}
            className={cn(settingsOpen && "text-ink-primary bg-subtle")}
            aria-label={t("nav.toggleSettingsAria")}
          >
            <Settings2 className="h-4 w-4" strokeWidth={1.5} />
          </Button>
        </Tooltip>
      </div>
    </header>
  );
}
