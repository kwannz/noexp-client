/**
 * 职责：应用全局唯一的工具注册表（UI-04 / ADR-010 / ADR-019），驱动侧边栏入口、TopNav 快捷按钮、右侧工作区页签与抽屉挂载。
 * 边界与依赖：位于 `src/app/` 组装层，汇总各业务工具入口与 `@/core/layoutStore`。
 * 核心不变量/约束：每个工具在全应用有且仅有一个入口；桌面专属工具（`desktop`）在 Web/LAN 壳下不渲染页签且不挂载。
 */
import type { ComponentType } from "react";
import {
  Activity, BarChart3, BookOpen, Bot, Brain, Bug, FolderOpen, Gauge, GitPullRequest, Globe,
  ListTodo, Monitor, Plug, Settings2, Sparkles, Terminal, type LucideIcon,
} from "lucide-react";
import { useI18n, type TranslationKey } from "@/core/i18n";
import type { SplitPaneTab } from "@/core/layoutModel";
import { useLayoutStore, type DrawerId, type EntityPageId } from "@/core/layoutStore";
import { ipc } from "@/core/transport";
import { useChatStore } from "@/features/chat/store";
import { TokenBudgetDrawer } from "@/features/context/TokenBudgetDrawer";
import { resolveBudgetWindowDisplay } from "@/features/context/contextLogic";
import { MemoryPalaceDrawer } from "@/features/memory/MemoryPalaceDrawer";
import { DiagnosticsDrawer } from "@/features/diagnostics/DiagnosticsDrawer";
import { MonitorDrawer } from "@/features/monitor/MonitorDrawer";
import { FeedbackDrawer } from "@/features/feedback/FeedbackDrawer";
import { PluginsDrawer } from "@/features/plugins/PluginsDrawer";
import { RolesDrawer } from "@/features/roles/RolesDrawer";
import { RulesDrawer } from "@/features/rules/RulesDrawer";
import { DesktopUpdateProvider } from "@/features/settings/DesktopUpdates";
import { SettingsDrawer, requestSettingsClose } from "@/features/settings/SettingsDrawer";
import { SkillsDrawer } from "@/features/skills/SkillsDrawer";
import { BackgroundTasksPill } from "@/features/workflows/BackgroundTasksPill";
import { TasksHubDrawer } from "@/app/TasksHubDrawer";
import {
  inspectHotspot, inspectRun, openFeedbackInbox, quickReportFromDiagnostics, quickReportHotspot,
  reportFromDiagnostics, reportHotspot,
} from "@/app/diagnosticsRouting";
import { selectActiveConversationId, useShellStore, useShowToast } from "@/app/shellStore";
import { useToolServices } from "@/app/toolServices";
import { PRESS_TRANSITION } from "@/ui/motion";
import { Button, SegmentedControl, Tooltip } from "@/ui/primitives";
import { cn, formatContextWindow, formatShortcut, formatTokens } from "@/ui/utils";

export interface ToolShortcut {
  key: string;
  mac: string;
  other: string;
}

export interface DrawerToolProps {
  open: boolean;
  onClose: () => void;
}

export interface TopNavButtonProps {
  tool: ButtonDrawerTool;
  active: boolean;
  onClick: () => void;
  tooltipSide?: "top" | "bottom";
  tooltipAlign?: "start" | "center" | "end";
}

interface ToolBase {
  labelKey: TranslationKey;
  icon: LucideIcon;
  shortcut?: ToolShortcut;
}

interface DrawerToolBase extends ToolBase {
  id: DrawerId;
  opens: "drawer";
  component: ComponentType<DrawerToolProps>;
  onEntry?: () => void;
  requestClose?: () => void;
  afterClose?: () => void;
}

export interface NavDrawerTool extends DrawerToolBase {
  entry: "sidebar";
}

export interface ButtonDrawerTool extends DrawerToolBase {
  entry: "topnav-button" | "sidebar-footer";
  button: ComponentType<TopNavButtonProps>;
}

export type DrawerTool = NavDrawerTool | ButtonDrawerTool;

export interface EntityTool extends ToolBase {
  id: EntityPageId;
  opens: "page";
  pagePath: "/apps" | "/integrations" | "/skills";
  entry: "sidebar";
  component: ComponentType<DrawerToolProps>;
  onEntry?: () => void;
}

export type SurfaceTool = DrawerTool | EntityTool;

export interface ToolAreaTool extends ToolBase {
  id: SplitPaneTab;
  opens: "tool-area";
  entry: "tool-area";
  desktopOnly?: boolean;
}

export type ToolDefinition = SurfaceTool | ToolAreaTool;
export type ToolId = ToolDefinition["id"];

function BudgetTool({ open, onClose }: DrawerToolProps) {
  const conversationId = useShellStore(selectActiveConversationId);
  const tree = useChatStore((s) => (conversationId ? s.trees[conversationId] ?? null : null));
  const services = useToolServices();
  return (
    <TokenBudgetDrawer
      open={open}
      onClose={onClose}
      conversationId={conversationId}
      budget={tree?.budget ?? null}
      activePath={tree?.activePath ?? []}
      onToggleMute={services.toggleMute}
      onCompactHistory={services.compactHistory}
      onListCompactionSegments={services.listCompactionSegments}
      onRestoreCompactedSegment={services.restoreCompactedSegment}
    />
  );
}

function DeveloperSettingsPanel({ open, onClose, accountEmail }: {
  open: boolean;
  onClose: () => void;
  accountEmail?: string | null;
}) {
  const { t } = useI18n();
  const diagnosticsTab = useLayoutStore((s) => s.diagnosticsTab);
  const setDiagnosticsTab = useLayoutStore((s) => s.setDiagnosticsTab);
  const activeTab = diagnosticsTab;
  return (
    <div className="space-y-4">
      <div data-testid="developer-diagnostics-tabs" className="pb-1">
        <SegmentedControl<"trace" | "monitor"> value={activeTab} onChange={setDiagnosticsTab} size="xs" className="w-full" options={[
          { value: "trace", label: t("diag.tab.trace"), icon: <Activity className="h-3.5 w-3.5 text-ink-secondary" /> },
          { value: "monitor", label: t("diag.tab.monitor"), icon: <BarChart3 className="h-3.5 w-3.5 text-accent-cool" /> },
        ]} />
      </div>
      {activeTab === "trace" ? (
        <DiagnosticsDrawer embedded open={open && activeTab === "trace"} onClose={onClose}
          onReportIssue={reportFromDiagnostics}
          onQuickReport={(prefill) => { void quickReportFromDiagnostics(prefill, { accountEmail }); }} />
      ) : (
        <MonitorDrawer embedded open={open && activeTab === "monitor"} onClose={onClose}
          onInspectRun={inspectRun} onInspectHotspot={inspectHotspot} onReportHotspot={reportHotspot}
          onQuickReportHotspot={(hotspot) => { void quickReportHotspot(hotspot, { accountEmail }); }}
          onOpenFeedbackInbox={openFeedbackInbox} />
      )}
    </div>
  );
}

function SettingsTool({ open, onClose }: DrawerToolProps) {
  const config = useShellStore((s) => s.config);
  const focusApiKeyNonce = useShellStore((s) => s.settingsFocusApiKeyNonce);
  const settingsSection = useLayoutStore((s) => s.settingsSection);
  const showGatewaySendGuide = useChatStore((s) => Object.keys(s.pendingGatewaySends).length > 0);
  const showToast = useShowToast();
  const services = useToolServices();
  const { account, catalog, theme, saveConfig } = services;
  const accountEmail = services.account?.summary?.email?.trim() || null;
  return (
    <DesktopUpdateProvider settingsOpen={open}>
      <SettingsDrawer
        open={open}
        onClose={onClose}
        account={account}
        isSyncingModels={catalog.syncing}
        focusApiKeyNonce={focusApiKeyNonce}
        showGatewaySendGuide={showGatewaySendGuide}
        config={config}
        models={catalog.models}
        modelCatalogStatus={catalog.status}
        modelCatalogError={catalog.error}
        theme={theme.preference}
        onThemeChange={theme.setPreference}
        themePreset={theme.preset}
        onThemePresetChange={theme.setPreset}
        onSaveConfig={saveConfig}
        onAccountConfigChanged={(next) => { useShellStore.getState().setConfig(next); if (next.hasApiKey) void catalog.sync(); }}
        onSyncModels={catalog.sync}
        onTestConnection={ipc.testGatewayConnection}
        rulesSlot={<RulesDrawer embedded open={open && settingsSection === "rules"} onClose={onClose} onNotice={showToast} />}
        developerSlot={<DeveloperSettingsPanel open={open && settingsSection === "developer"} onClose={onClose} accountEmail={accountEmail} />}
      />
    </DesktopUpdateProvider>
  );
}

function MemoryTool({ open, onClose }: DrawerToolProps) {
  return <MemoryPalaceDrawer open={open} onClose={onClose} conversationId={useShellStore(selectActiveConversationId)} onNotice={useShowToast()} />;
}

function FeedbackTool({ open, onClose }: DrawerToolProps) {
  const services = useToolServices();
  const activeConvId = useShellStore((s) => s.mainSelection.id);
  return (
    <FeedbackDrawer
      open={open}
      onClose={onClose}
      accountSignedIn={services.account?.status?.signedIn ?? false}
      accountEmail={services.account?.summary?.email?.trim() || null}
      activeConversationId={activeConvId}
    />
  );
}

function makeNoticeTool(Drawer: ComponentType<DrawerToolProps & { onNotice: ReturnType<typeof useShowToast> }>) {
  return function NoticeTool({ open, onClose }: DrawerToolProps) {
    return <Drawer open={open} onClose={onClose} onNotice={useShowToast()} />;
  };
}

function SkillsTool({ open, onClose }: DrawerToolProps) {
  const owner = useShellStore((s) => s.skillsOwner);
  const { selectedPresetId, applySkill, useSystemSkill } = useToolServices();
  const ownerSkillId = useChatStore((s) => (owner ? s.trees[owner]?.conversation.skillId ?? null : null));
  return (
    <SkillsDrawer
      open={open}
      onClose={onClose}
      activeSkillId={owner ? ownerSkillId : selectedPresetId}
      onApplySkill={applySkill}
      onUseSystemSkill={useSystemSkill}
    />
  );
}

function BudgetButton({ tool, active, onClick }: TopNavButtonProps) {
  const { t } = useI18n();
  const conversationId = useShellStore(selectActiveConversationId);
  const tree = useChatStore((s) => (conversationId ? s.trees[conversationId] ?? null : null));
  const budget = tree?.budget ?? null;
  const totalTokens = (tree?.activePath.length ?? 0) > 0 ? budget?.totalContextTokens ?? 0 : 0;
  const utilPct = budget?.utilizationPct ?? 0;
  const compactLabel = totalTokens > 0 ? `${Math.max(1, Math.round(utilPct))}%` : null;
  const usageLabel = totalTokens > 0
    ? utilPct >= 50 && budget
      ? `${formatTokens(budget.totalContextTokens)}/${formatContextWindow(budget.contextWindow)} (${Math.round(utilPct)}%)`
      : compactLabel
    : null;
  const utilColor = utilPct >= 80 ? "text-accent-rose" : utilPct >= 50 ? "text-accent-warm" : "text-ink-muted";
  const tooltip = budget
    ? t(resolveBudgetWindowDisplay(budget).systemProtocolMeasured ? "nav.contextTooltip" : "nav.contextTooltipNoSystem", {
        used: formatTokens(budget.totalContextTokens),
        total: formatContextWindow(budget.contextWindow),
        pct: utilPct.toFixed(1),
      })
    : t(tool.labelKey);
  const Icon = tool.icon;
  return (
    <Tooltip label={tooltip}>
      <button type="button" data-tool-entry={tool.id} onClick={onClick}
        aria-label={usageLabel ? `${t("nav.toggleBudgetAria")} ${usageLabel}` : t("nav.toggleBudgetAria")}
        className={cn(
          "flex items-center justify-center gap-1.5 h-8 rounded-md whitespace-nowrap shrink-0 duration-fast ease-spring active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
          PRESS_TRANSITION,
          totalTokens > 0 ? "px-2 sm:px-2.5" : "w-8",
          active ? "bg-subtle text-ink-primary" : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
        )}>
        <Icon className={cn("h-3.5 w-3.5 shrink-0", utilColor)} strokeWidth={1.5} />
        {usageLabel && (
          <>
            <span className="hidden 2xl:inline font-mono text-[11px] tabular-nums text-ink-primary">{usageLabel}</span>
            <span className="hidden sm:inline 2xl:hidden font-mono text-[11px] tabular-nums text-ink-primary">{compactLabel}</span>
          </>
        )}
      </button>
    </Tooltip>
  );
}

function TasksButton({ tool, active, onClick }: TopNavButtonProps) {
  return <BackgroundTasksPill toolEntry={tool.id} onClick={onClick} active={active} />;
}

function SettingsButton({ tool, active, onClick, tooltipSide, tooltipAlign = "end" }: TopNavButtonProps) {
  const { t } = useI18n();
  const shortcut = tool.shortcut ? formatShortcut(tool.shortcut.mac, tool.shortcut.other) : null;
  const Icon = tool.icon;
  return (
    <Tooltip label={shortcut ? `${t(tool.labelKey)} (${shortcut})` : t(tool.labelKey)} align={tooltipAlign} side={tooltipSide}>
      <Button variant="ghost" size="icon" data-tool-entry={tool.id} onClick={onClick}
        className={cn("text-ink-sidebar", active && "text-ink-sidebar-active bg-sidebar-active")}
        aria-label={t("nav.toggleSettingsAria")}>
        <Icon className="h-4 w-4" strokeWidth={1.5} />
      </Button>
    </Tooltip>
  );
}

function FeedbackButton({ tool, active, onClick, tooltipSide, tooltipAlign = "end" }: TopNavButtonProps) {
  const { t } = useI18n();
  const shortcut = tool.shortcut ? formatShortcut(tool.shortcut.mac, tool.shortcut.other) : null;
  const Icon = tool.icon;
  return (
    <Tooltip label={shortcut ? `${t(tool.labelKey)} (${shortcut})` : t(tool.labelKey)} align={tooltipAlign} side={tooltipSide}>
      <Button variant="ghost" size="icon" data-tool-entry={tool.id} onClick={onClick}
        className={cn("text-ink-sidebar", active && "text-ink-sidebar-active bg-sidebar-active")}
        aria-label={t("nav.toggleFeedbackAria")}>
        <Icon className="h-4 w-4" strokeWidth={1.5} />
      </Button>
    </Tooltip>
  );
}

const activeConversationId = () => useShellStore.getState().mainSelection.id;

const TOOL_REGISTRY: readonly ToolDefinition[] = [
  { id: "files", opens: "tool-area", entry: "tool-area", labelKey: "files.tab", icon: FolderOpen },
  { id: "preview", opens: "tool-area", entry: "tool-area", labelKey: "studio.title", icon: Sparkles },
  { id: "browser", opens: "tool-area", entry: "tool-area", labelKey: "browser.tabName", icon: Globe },
  { id: "terminal", opens: "tool-area", entry: "tool-area", labelKey: "nav.terminalShort", icon: Terminal },
  { id: "desktop", opens: "tool-area", entry: "tool-area", labelKey: "computer.tabTitle", icon: Monitor, desktopOnly: true },
  { id: "review", opens: "tool-area", entry: "tool-area", labelKey: "review.tabTitle", icon: GitPullRequest },
  {
    id: "skills", opens: "page", pagePath: "/skills", entry: "sidebar", labelKey: "nav.skillsTooltip", icon: BookOpen, component: SkillsTool,
    onEntry: () => useShellStore.getState().setSkillsOwner(activeConversationId()),
  },
  { id: "memory", opens: "drawer", entry: "sidebar", labelKey: "nav.memoryTooltip", icon: Brain, component: MemoryTool },
  { id: "plugins", opens: "page", pagePath: "/integrations", entry: "sidebar", labelKey: "nav.pluginsTooltip", icon: Plug, component: makeNoticeTool(PluginsDrawer) },
  { id: "roles", opens: "page", pagePath: "/apps", entry: "sidebar", labelKey: "nav.rolesItem", icon: Bot, component: makeNoticeTool(RolesDrawer) },
  { id: "budget", opens: "drawer", entry: "topnav-button", labelKey: "nav.contextEmptyTooltip", icon: Gauge, component: BudgetTool, button: BudgetButton },
  { id: "tasks", opens: "drawer", entry: "topnav-button", labelKey: "nav.tasksTooltip", icon: ListTodo, component: TasksHubDrawer, button: TasksButton },
  {
    id: "feedback", opens: "drawer", entry: "sidebar-footer", labelKey: "nav.feedbackTooltip", icon: Bug,
    component: FeedbackTool, button: FeedbackButton,
  },
  {
    id: "settings", opens: "drawer", entry: "sidebar-footer", labelKey: "nav.settingsTooltip", icon: Settings2,
    component: SettingsTool, button: SettingsButton, shortcut: { key: ",", mac: "⌘,", other: "Ctrl+," },
    requestClose: requestSettingsClose, afterClose: () => useChatStore.getState().clearPendingGatewaySends(),
  },
];

export const DRAWER_TOOLS = TOOL_REGISTRY.filter((tool): tool is DrawerTool => tool.opens === "drawer");

export const ENTITY_TOOLS = TOOL_REGISTRY.filter((tool): tool is EntityTool => tool.opens === "page");
export const SURFACE_TOOLS = TOOL_REGISTRY.filter((tool): tool is SurfaceTool => tool.opens !== "tool-area");

export function toolsWithEntry(entry: NavDrawerTool["entry"]): (NavDrawerTool | EntityTool)[] {
  return SURFACE_TOOLS.filter((tool): tool is NavDrawerTool | EntityTool => tool.entry === entry);
}

const buttonTools = (entry: ButtonDrawerTool["entry"]): ButtonDrawerTool[] =>
  DRAWER_TOOLS.filter((tool): tool is ButtonDrawerTool => tool.entry === entry);

export const TOPNAV_BUTTON_TOOLS = buttonTools("topnav-button");
export const SIDEBAR_FOOTER_TOOLS = buttonTools("sidebar-footer");

export function toolAreaTabs(desktopAvailable: boolean): ToolAreaTool[] {
  return TOOL_REGISTRY.filter(
    (tool): tool is ToolAreaTool => tool.opens === "tool-area" && (!tool.desktopOnly || desktopAvailable),
  );
}

function drawerTool(id: DrawerId): DrawerTool {
  const tool = DRAWER_TOOLS.find((candidate) => candidate.id === id);
  if (!tool) throw new Error(`Drawer ${id} is not in the tool registry`);
  return tool;
}

export function openTool(id: ToolId) {
  const layout = useLayoutStore.getState();
  const tool = TOOL_REGISTRY.find((candidate) => candidate.id === id);
  if (!tool) return;
  if (tool.opens === "tool-area") {
    layout.setActivePage(null);
    layout.setSplitTab(tool.id);
    layout.setSplitOpen(true);
    return;
  }
  tool.onEntry?.();
  layout.collapseCompactSidebar();
  if (tool.opens === "page") layout.setActivePage(tool.id);
  else layout.openDrawer(tool.id);
}

export function openSettingsForGateway() {
  const layout = useLayoutStore.getState();
  layout.collapseCompactSidebar();
  layout.openSettingsSection("account");
  useShellStore.getState().requestApiKeyFocus();
}

export function closeTool() {
  const open = useLayoutStore.getState().activeDrawer;
  if (open) {
    drawerTool(open).afterClose?.();
    useLayoutStore.getState().closeDrawer();
  } else useLayoutStore.getState().setActivePage(null);
}

export function requestCloseTool() {
  const open = useLayoutStore.getState().activeDrawer;
  if (!open) { closeTool(); return; }
  const ask = drawerTool(open).requestClose;
  if (ask) ask();
  else closeTool();
}

export function toggleTool(id: DrawerId | EntityPageId) {
  const layout = useLayoutStore.getState();
  if (layout.activeDrawer === id || (!layout.activeDrawer && layout.activePage === id)) {
    requestCloseTool();
    return;
  }
  openTool(id);
}

export function toolForShortcut(e: { metaKey: boolean; ctrlKey: boolean; shiftKey: boolean; altKey?: boolean; key: string }): DrawerTool | null {
  if (!(e.metaKey || e.ctrlKey) || e.shiftKey || e.altKey) return null;
  return DRAWER_TOOLS.find((tool) => tool.shortcut?.key === e.key) ?? null;
}
