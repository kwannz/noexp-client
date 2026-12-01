import { useEffect, useRef, useState } from "react";
import {
  Activity,
  BarChart3,
  BookOpen,
  Brain,
  Bug,
  CalendarClock,
  Check,
  ChevronDown,
  Gauge,
  Globe,
  Languages,
  ListTodo,
  Moon,
  PanelLeft,
  Plug,
  Settings2,
  Sparkles,
  Sun,
  Terminal,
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
import {
  Badge,
  Button,
  SegmentedControl,
  Tooltip,
} from "@/ui/primitives";
import { BackgroundTasksPill } from "@/features/workflows/BackgroundTasksPill";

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
  activeSshProfile: SshHostSummary | null;
  sshOpen: boolean;
  onToggleSshDrawer: () => void;
  splitOpen: boolean;
  splitTab: "browser" | "preview" | "terminal";
  hasReadyArtifact: boolean;
  onToggleSplit: (tab?: "browser" | "preview" | "terminal") => void;
  config: GlobalConfig | null;
  settingsOpen: boolean;
  onToggleSettings: () => void;
  resolvedTheme: ResolvedTheme;
  onToggleQuickTheme: () => void;
  pendingApprovalCount: number;
  gatewayConnected: boolean;
}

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
  activeSshProfile,
  sshOpen,
  onToggleSshDrawer,
  splitOpen,
  splitTab,
  hasReadyArtifact,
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
  const [langMenuOpen, setLangMenuOpen] = useState(false);
  const langWrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!langMenuOpen) return;
    const onDocMouseDown = (e: MouseEvent) => {
      if (
        langWrapRef.current &&
        !langWrapRef.current.contains(e.target as Node)
      ) {
        setLangMenuOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setLangMenuOpen(false);
      }
    };
    document.addEventListener("mousedown", onDocMouseDown);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("mousedown", onDocMouseDown);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [langMenuOpen]);

  const currentLocaleOption =
    LOCALE_OPTIONS.find((opt) => opt.code === locale) ?? LOCALE_OPTIONS[0];

  const totalTokens = budget?.totalContextTokens ?? 0;
  const utilPct = budget?.utilizationPct ?? 0;
  const utilColor =
    utilPct >= 80
      ? "text-accent-rose"
      : utilPct >= 50
        ? "text-accent-warm"
        : "text-accent-emerald";

  const gatewayHost = config?.gatewayBaseUrl
    ? extractGatewayHost(config.gatewayBaseUrl)
    : t("common.live");

  const sshActive =
    activeSshProfile !== null &&
    (activeSshProfile.state === "connected" ||
      activeSshProfile.state === "direct_available" ||
      Boolean(activeSshProfile.lastError));

  const sshDotColor = activeSshProfile?.lastError
    ? "bg-accent-rose"
    : activeSshProfile?.state === "connected"
      ? "bg-accent-emerald"
      : activeSshProfile?.state === "direct_available"
        ? "bg-accent-cool"
        : "bg-ink-muted";

  const budgetTooltip = budget
    ? t("nav.contextTooltip", {
        used: formatTokens(budget.totalContextTokens),
        total: formatContextWindow(budget.contextWindow),
        pct: utilPct.toFixed(1),
      })
    : t("nav.contextEmptyTooltip");

  return (
    <header className="h-[52px] shrink-0 flex items-center justify-between px-2.5 sm:px-3.5 bg-canvas/85 backdrop-blur-md border-b border-hairline z-50 select-none gap-2">
      {/* Left: Sidebar toggle + Cmd+K Model Palette trigger */}
      <div className="flex items-center gap-1.5 sm:gap-2 min-w-0">
        <Tooltip
          label={sidebarOpen ? t("nav.hideSidebar") : t("nav.showSidebar")}
          align="start"
        >
          <Button
            variant="ghost"
            size="icon"
            onClick={onToggleSidebar}
            className={cn(sidebarOpen && "text-ink-primary bg-subtle")}
            aria-label={t("nav.toggleSidebarAria")}
          >
            <PanelLeft className="h-4 w-4" />
          </Button>
        </Tooltip>

        <div className="hidden sm:block h-4 w-px bg-hairline mx-0.5" />

        <button
          type="button"
          onClick={onToggleModelPalette}
          className={cn(
            "group flex items-center gap-1.5 sm:gap-2 h-8 px-2 sm:px-2.5 rounded-lg bg-elevated/90 hover:bg-elevated border transition-all duration-[150ms] ease-spring active:scale-[0.98] min-w-0",
            modelPaletteOpen
              ? "border-strong"
              : "border-hairline hover:border-strong",
          )}
        >
          <span className="h-2 w-2 rounded-full bg-accent-warm shrink-0" />
          <span className="text-[12.5px] sm:text-[13px] font-medium text-ink-primary truncate max-w-[120px] sm:max-w-[155px]">
            {activeModel?.name ?? t("nav.selectModel")}
          </span>

          {activeModel && (
            <>
              <span className="hidden xl:inline-flex items-center gap-1">
                {activeModel.tags.slice(0, 2).map((tag) => (
                  <Badge
                    key={tag}
                    variant="neutral"
                    className="text-[10px] py-0.5"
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
                <span className="hidden sm:inline font-mono text-[11px] tabular-nums text-accent-warm bg-[var(--accent-warm-soft)] border border-accent-warm/25 px-1.5 py-0.5 rounded">
                  {activeModel.isEstimated ? "~" : ""}
                  {formatMultiplier(activeModel.billingMultiplier)}
                </span>
              </Tooltip>
            </>
          )}

          <span className="hidden md:inline-flex items-center gap-0.5 ml-0.5 px-1.5 py-0.5 rounded bg-subtle border border-hairline font-mono text-[10px] text-ink-muted">
            {formatShortcut("⌘K", "Ctrl+K")}
          </span>
          <ChevronDown
            className={cn(
              "h-3.5 w-3.5 text-ink-muted group-hover:text-ink-primary shrink-0 transition-transform duration-[180ms] ease-spring",
              modelPaletteOpen && "rotate-180",
            )}
          />
        </button>
      </div>

      {/* Right: SSH + Context Budget + Sliding Split Control + Balance + Language + Theme + Settings */}
      <div className="flex items-center gap-1 sm:gap-1.5 shrink-0">
        {/* SSH: Icon-only when idle/disconnected; expands to pill when connected/readonly/error */}
        <Tooltip
          label={
            sshActive && activeSshProfile
              ? t("nav.sshActiveTooltip", {
                  label: activeSshProfile.label,
                  status: translateSshStatus(activeSshProfile.state, t),
                })
              : t("nav.sshIdleTooltip")
          }
        >
          <button
            type="button"
            onClick={onToggleSshDrawer}
            aria-label={t("nav.toggleSshAria")}
            className={cn(
              "flex items-center justify-center gap-1.5 h-8 rounded-lg border transition-all duration-[150ms] ease-spring active:scale-[0.97]",
              sshActive ? "px-2 sm:px-2.5" : "w-8",
              sshOpen
                ? "bg-elevated border-strong text-ink-primary"
                : "bg-surface hover:bg-elevated border-hairline text-ink-secondary hover:text-ink-primary",
            )}
          >
            <Terminal className="h-3.5 w-3.5 text-accent-cool shrink-0" />
            {sshActive && activeSshProfile && (
              <>
                <span className="hidden md:inline font-mono text-[11px] text-ink-primary truncate max-w-[96px]">
                  {activeSshProfile.label}
                </span>
                <span
                  className={cn(
                    "h-1.5 w-1.5 rounded-full shrink-0",
                    sshDotColor,
                  )}
                />
              </>
            )}
          </button>
        </Tooltip>

        {/* U-03: Hide Context Usage pill when conversation is empty */}
        {hasMessages && (
          <Tooltip label={budgetTooltip}>
            <button
              type="button"
              onClick={onToggleBudgetDrawer}
              aria-label={t("nav.toggleBudgetAria")}
              className={cn(
                "flex items-center justify-center gap-1.5 h-8 rounded-lg border transition-all duration-[150ms] ease-spring active:scale-[0.97]",
                totalTokens > 0 ? "px-2 sm:px-2.5" : "w-8",
                budgetOpen
                  ? "bg-elevated border-strong text-ink-primary"
                  : "bg-surface hover:bg-elevated border-hairline text-ink-secondary hover:text-ink-primary",
              )}
            >
              <Gauge
                className={cn(
                  "h-3.5 w-3.5 shrink-0",
                  totalTokens > 0 ? utilColor : "text-ink-muted",
                )}
              />
              {totalTokens > 0 && (
                <span className="hidden sm:inline font-mono text-[11px] tabular-nums text-ink-primary">
                  {utilPct >= 50 && budget
                    ? `${formatTokens(budget.totalContextTokens)}/${formatContextWindow(budget.contextWindow)} (${Math.round(utilPct)}%)`
                    : `${Math.max(1, Math.round(utilPct))}%`}
                </span>
              )}
            </button>
          </Tooltip>
        )}

        {/* Skills Library Drawer Toggle (Goal Phase 2) */}
        {onToggleSkills && (
          <Tooltip label={t("nav.skillsTooltip")} align="end">
            <Button
              variant="ghost"
              size="icon"
              onClick={onToggleSkills}
              className={cn(skillsOpen && "text-ink-primary bg-subtle")}
              aria-label={t("nav.toggleSkillsAria")}
            >
              <BookOpen className="h-4 w-4 text-accent-warm" />
            </Button>
          </Tooltip>
        )}

        {/* Scheduled Jobs Drawer Toggle (Goal Phase 2) */}
        {onToggleSchedules && (
          <Tooltip label={t("nav.schedulesTooltip")} align="end">
            <Button
              variant="ghost"
              size="icon"
              onClick={onToggleSchedules}
              className={cn(schedulesOpen && "text-ink-primary bg-subtle")}
              aria-label={t("nav.toggleSchedulesAria")}
            >
              <CalendarClock className="h-4 w-4 text-accent-cool" />
            </Button>
          </Tooltip>
        )}

        {/* Todos & Work Tasks Drawer Toggle (Goal Phase 3) */}
        {onToggleTasks && (
          <Tooltip label={t("nav.tasksTooltip")} align="end">
            <Button
              variant="ghost"
              size="icon"
              onClick={onToggleTasks}
              className={cn(tasksOpen && "text-ink-primary bg-subtle")}
              aria-label={t("nav.toggleTasksAria")}
            >
              <ListTodo className="h-4 w-4 text-accent-emerald" />
            </Button>
          </Tooltip>
        )}

        {/* Memory Palaces Drawer Toggle (Section 6.6) */}
        {onToggleMemoryDrawer && (
          <Tooltip label={t("nav.memoryTooltip")} align="end">
            <Button
              variant="ghost"
              size="icon"
              onClick={onToggleMemoryDrawer}
              className={cn(memoryOpen && "text-ink-primary bg-subtle")}
              aria-label={t("nav.toggleMemoryAria")}
            >
              <Brain className="h-4 w-4 text-accent-warm" />
            </Button>
          </Tooltip>
        )}

        {/* MCP Plugins Drawer Toggle (Section 6.9) */}
        {onTogglePluginsDrawer && (
          <Tooltip label={t("nav.pluginsTooltip")} align="end">
            <Button
              variant="ghost"
              size="icon"
              onClick={onTogglePluginsDrawer}
              className={cn(pluginsOpen && "text-ink-primary bg-subtle")}
              aria-label={t("nav.togglePluginsAria")}
            >
              <Plug className="h-4 w-4 text-accent-emerald" />
            </Button>
          </Tooltip>
        )}

        {/* Diagnostics Drawer Toggle (Section 7.4 / Rule 18) */}
        {onToggleDiagnostics && (
          <Tooltip label={t("nav.diagnosticsTooltip")} align="end">
            <Button
              variant="ghost"
              size="icon"
              onClick={onToggleDiagnostics}
              className={cn(diagnosticsOpen && "text-ink-primary bg-subtle")}
              aria-label={t("nav.toggleDiagnosticsAria")}
            >
              <Activity className="h-4 w-4 text-ink-secondary" />
            </Button>
          </Tooltip>
        )}

        {/* Backend Monitor Drawer Toggle (Goal Phase 1) */}
        {onToggleMonitor && (
          <Tooltip label={t("nav.monitorTooltip")} align="end">
            <Button
              variant="ghost"
              size="icon"
              onClick={onToggleMonitor}
              className={cn(monitorOpen && "text-ink-primary bg-subtle")}
              aria-label={t("nav.toggleMonitorAria")}
            >
              <BarChart3 className="h-4 w-4 text-accent-cool" />
            </Button>
          </Tooltip>
        )}

        {/* Feedback & Issue Reports Drawer Toggle (Goal Phase 1) */}
        {onToggleFeedback && (
          <Tooltip label={t("nav.feedbackTooltip")} align="end">
            <Button
              variant="ghost"
              size="icon"
              onClick={onToggleFeedback}
              className={cn(feedbackOpen && "text-ink-primary bg-subtle")}
              aria-label={t("nav.toggleFeedbackAria")}
            >
              <Bug className="h-4 w-4 text-accent-rose" />
            </Button>
          </Tooltip>
        )}

        {/* Real-Time Background Tasks & Plan-First Workflow Pill (v0.4.0) */}
        {onToggleWorkflows && (
          <BackgroundTasksPill
            onClick={onToggleWorkflows}
            active={workflowsOpen}
          />
        )}

        {/* Split Workspace: Mobile compact toggle (<640px) + Sliding SegmentedControl (>=640px) */}
        <div className="sm:hidden">
          <Tooltip
            label={splitOpen ? t("nav.closeWorkspace") : t("nav.openWorkspace")}
            align="end"
          >
            <Button
              variant={splitOpen ? "default" : "outline"}
              size="icon"
              className="h-8 w-8 relative"
              onClick={() => onToggleSplit(splitOpen ? splitTab : "browser")}
              aria-label={t("nav.toggleWorkspaceAria")}
            >
              {splitTab === "preview" ? (
                <Sparkles className="h-3.5 w-3.5 text-accent-warm" />
              ) : splitTab === "terminal" ? (
                <Terminal className="h-3.5 w-3.5 text-accent-emerald" />
              ) : (
                <Globe className="h-3.5 w-3.5 text-accent-cool" />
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

        <div className="hidden sm:block">
          <SegmentedControl
            value={splitTab}
            active={splitOpen}
            onChange={(next) => onToggleSplit(next)}
            options={[
              {
                value: "browser",
                label: "ego lite",
                icon: <Globe className="h-3.5 w-3.5 text-accent-cool" />,
                dotColor:
                  pendingApprovalCount > 0 ? "bg-accent-rose" : undefined,
                dotPulse: pendingApprovalCount > 0,
              },
              {
                value: "preview",
                label: t("studio.title"),
                icon: <Sparkles className="h-3.5 w-3.5 text-accent-warm" />,
                dotColor:
                  hasReadyArtifact && !(splitOpen && splitTab === "preview")
                    ? "bg-accent-warm"
                    : undefined,
              },
              {
                value: "terminal",
                label: t("terminal.title"),
                icon: <Terminal className="h-3.5 w-3.5 text-accent-emerald" />,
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
                "hidden md:flex items-center gap-1.5 h-8 px-2.5 rounded-lg border transition-all duration-[150ms] ease-spring active:scale-[0.97]",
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
                  <span className="font-mono text-[11.5px] font-medium truncate max-w-[130px]">
                    {gatewayHost}
                  </span>
                </>
              )}
            </button>
          </Tooltip>
        )}

        {/* Compact Language Switcher Pill (EN / 简 / 繁) */}
        <div ref={langWrapRef} className="relative">
          <Tooltip
            label={t("lang.currentTooltip", {
              language: currentLocaleOption.nativeLabel,
            })}
            align="end"
          >
            <button
              type="button"
              onClick={() => setLangMenuOpen((v) => !v)}
              aria-haspopup="menu"
              aria-expanded={langMenuOpen}
              aria-label={t("lang.switchAria")}
              className={cn(
                "inline-flex items-center justify-center gap-1 h-8 px-2 rounded-lg border text-[11.5px] font-medium transition-all duration-[150ms] ease-spring active:scale-[0.97]",
                langMenuOpen
                  ? "bg-elevated border-strong text-ink-primary"
                  : "bg-surface hover:bg-elevated border-hairline text-ink-secondary hover:text-ink-primary",
              )}
            >
              <Languages className="h-3.5 w-3.5 text-ink-secondary shrink-0" />
              <span className="font-mono text-[11px] leading-none">
                {currentLocaleOption.shortLabel}
              </span>
            </button>
          </Tooltip>

          {langMenuOpen && (
            <div
              role="menu"
              aria-label={t("lang.switchAria")}
              className="absolute right-0 top-full mt-1.5 z-[60] w-[148px] rounded-xl bg-surface border border-hairline shadow-popover p-1 space-y-0.5 animate-surface-enter"
            >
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
                      setLangMenuOpen(false);
                    }}
                    className={cn(
                      "w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg text-[12px] transition-colors",
                      selected
                        ? "bg-elevated text-ink-primary font-medium"
                        : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
                    )}
                  >
                    <span className="flex items-center gap-2 min-w-0">
                      <span className="inline-flex items-center justify-center w-5 h-4 rounded bg-canvas border border-hairline font-mono text-[10px] text-ink-muted shrink-0">
                        {opt.shortLabel}
                      </span>
                      <span className="truncate">{opt.nativeLabel}</span>
                    </span>
                    {selected && (
                      <Check className="h-3.5 w-3.5 text-accent-warm shrink-0" />
                    )}
                  </button>
                );
              })}
            </div>
          )}
        </div>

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
            className="hidden sm:inline-flex"
            aria-label={t("nav.toggleThemeAria")}
          >
            {resolvedTheme === "dark" ? (
              <Sun
                key="sun"
                className="h-4 w-4 text-ink-secondary animate-icon-morph"
              />
            ) : (
              <Moon
                key="moon"
                className="h-4 w-4 text-ink-secondary animate-icon-morph"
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
            <Settings2 className="h-4 w-4" />
          </Button>
        </Tooltip>
      </div>
    </header>
  );
}
