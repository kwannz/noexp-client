/**
 * 职责：应用全局唯一的工具注册表（UI-04 / ADR-010 / ADR-019），驱动侧边栏入口、更多菜单、TopNav 快捷按钮、右侧工作区页签与抽屉挂载。
 * 边界与依赖：位于 `src/app/` 组装层，汇总各业务工具入口与 `@/core/layoutStore`。
 * 核心不变量/约束：每个工具在全应用有且仅有一个入口；桌面专属工具（`desktop`）在 Web/LAN 壳下不渲染页签且不挂载。
 */
import type { ComponentType } from "react";
import {
  Activity,
  BookOpen,
  Bot,
  Brain,
  FolderOpen,
  Gauge,
  GitPullRequest,
  Globe,
  ListTodo,
  Monitor,
  Plug,
  Settings2,
  Shield,
  Sparkles,
  Terminal,
  type LucideIcon,
} from "lucide-react";
import type { TranslationKey } from "@/core/i18n";
import type { SplitPaneTab } from "@/core/layoutModel";
import { useLayoutStore, type DrawerId } from "@/core/layoutStore";
import { getActiveRunIdForConversation } from "@/core/runStore";
import { useChatStore } from "@/features/chat/store";
import { requestSettingsClose } from "@/features/settings/SettingsDrawer";
import { DiagnosticsHubDrawer } from "@/app/DiagnosticsHubDrawer";
import { TasksHubDrawer } from "@/app/TasksHubDrawer";
import { inspectRun } from "@/app/diagnosticsRouting";
import { useShellStore } from "@/app/shellStore";
import {
  BudgetTool,
  MemoryTool,
  PluginsTool,
  RolesTool,
  RulesTool,
  SettingsTool,
  SkillsTool,
  type DrawerToolProps,
} from "@/app/toolDrawers";
import { BudgetButton, SettingsButton, TasksButton, type TopNavButtonProps } from "@/app/toolButtons";

export interface ToolShortcut {
  key: string;
  mac: string;
  other: string;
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
  entry: "sidebar" | "sidebar-more";
}

export interface ButtonDrawerTool extends DrawerToolBase {
  entry: "topnav-button" | "sidebar-footer";
  button: ComponentType<TopNavButtonProps>;
}

export type DrawerTool = NavDrawerTool | ButtonDrawerTool;

export interface ToolAreaTool extends ToolBase {
  id: SplitPaneTab;
  opens: "tool-area";
  entry: "tool-area";
  desktopOnly?: boolean;
}

export type ToolDefinition = DrawerTool | ToolAreaTool;
export type ToolId = ToolDefinition["id"];

const activeConversationId = () => useShellStore.getState().mainSelection.id;

const TOOL_REGISTRY: readonly ToolDefinition[] = [
  { id: "files", opens: "tool-area", entry: "tool-area", labelKey: "files.tab", icon: FolderOpen },
  { id: "preview", opens: "tool-area", entry: "tool-area", labelKey: "studio.title", icon: Sparkles },
  { id: "browser", opens: "tool-area", entry: "tool-area", labelKey: "browser.tabName", icon: Globe },
  { id: "terminal", opens: "tool-area", entry: "tool-area", labelKey: "nav.terminalShort", icon: Terminal },
  { id: "desktop", opens: "tool-area", entry: "tool-area", labelKey: "computer.tabTitle", icon: Monitor, desktopOnly: true },
  { id: "review", opens: "tool-area", entry: "tool-area", labelKey: "review.tabTitle", icon: GitPullRequest },
  {
    id: "skills",
    opens: "drawer",
    entry: "sidebar",
    labelKey: "nav.skillsTooltip",
    icon: BookOpen,
    component: SkillsTool,
    onEntry: () => useShellStore.getState().setSkillsOwner(activeConversationId()),
  },
  { id: "memory", opens: "drawer", entry: "sidebar", labelKey: "nav.memoryTooltip", icon: Brain, component: MemoryTool },
  { id: "plugins", opens: "drawer", entry: "sidebar", labelKey: "nav.pluginsTooltip", icon: Plug, component: PluginsTool },
  { id: "budget", opens: "drawer", entry: "topnav-button", labelKey: "nav.contextEmptyTooltip", icon: Gauge, component: BudgetTool, button: BudgetButton },
  { id: "tasks", opens: "drawer", entry: "topnav-button", labelKey: "nav.tasksTooltip", icon: ListTodo, component: TasksHubDrawer, button: TasksButton },
  {
    id: "diagnostics",
    opens: "drawer",
    entry: "sidebar-more",
    labelKey: "nav.diagnosticsTooltip",
    icon: Activity,
    component: DiagnosticsHubDrawer,
    onEntry: () => inspectRun(getActiveRunIdForConversation(activeConversationId())),
  },
  { id: "rules", opens: "drawer", entry: "sidebar-more", labelKey: "nav.rulesItem", icon: Shield, component: RulesTool },
  { id: "roles", opens: "drawer", entry: "sidebar-more", labelKey: "nav.rolesItem", icon: Bot, component: RolesTool },
  {
    id: "settings",
    opens: "drawer",
    entry: "sidebar-footer",
    labelKey: "nav.settingsTooltip",
    icon: Settings2,
    component: SettingsTool,
    button: SettingsButton,
    shortcut: { key: ",", mac: "⌘,", other: "Ctrl+," },
    requestClose: requestSettingsClose,
    afterClose: () => useChatStore.getState().clearPendingGatewaySends(),
  },
];

export const DRAWER_TOOLS = TOOL_REGISTRY.filter((tool): tool is DrawerTool => tool.opens === "drawer");

export function toolsWithEntry(entry: NavDrawerTool["entry"]): NavDrawerTool[] {
  return DRAWER_TOOLS.filter((tool): tool is NavDrawerTool => tool.entry === entry);
}

function buttonTools(entry: ButtonDrawerTool["entry"]): ButtonDrawerTool[] {
  return DRAWER_TOOLS.filter((tool): tool is ButtonDrawerTool => tool.entry === entry);
}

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
    layout.setSplitTab(tool.id);
    layout.setSplitOpen(true);
    return;
  }
  layout.collapseCompactSidebar();
  layout.openDrawer(tool.id);
}

export function openSettingsForGateway() {
  openTool("settings");
  useShellStore.getState().requestApiKeyFocus();
}

export function closeTool() {
  const open = useLayoutStore.getState().activeDrawer;
  if (open) drawerTool(open).afterClose?.();
  useLayoutStore.getState().closeDrawer();
}

export function requestCloseTool() {
  const open = useLayoutStore.getState().activeDrawer;
  if (!open) return;
  const ask = drawerTool(open).requestClose;
  if (ask) ask();
  else closeTool();
}

export function toggleDrawerTool(id: DrawerId) {
  if (useLayoutStore.getState().activeDrawer === id) {
    requestCloseTool();
    return;
  }
  const tool = drawerTool(id);
  tool.onEntry?.();
  openTool(id);
}

export function toolForShortcut(e: { metaKey: boolean; ctrlKey: boolean; shiftKey: boolean; key: string }): DrawerTool | null {
  if (!(e.metaKey || e.ctrlKey) || e.shiftKey) return null;
  return DRAWER_TOOLS.find((tool) => tool.shortcut?.key === e.key) ?? null;
}
